/** @jest-environment jsdom */
import { compileScript, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import {
	formatSecretReference,
	MAX_SECRET_TEXT_BYTES,
	sanitizeSecretNote,
	validateSecretText,
} from '../secretBox';

const mockInvoke = jest.fn();
jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

const filename = join(__dirname, '..', 'components', 'SecretBoxDialog.vue');
const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
const compiled = compileScript(descriptor, {
	id: 'secret-box-dialog',
	inlineTemplate: true,
});
const transpiled = ts.transpileModule(compiled.content, {
	compilerOptions: {
		module: ts.ModuleKind.CommonJS,
		target: ts.ScriptTarget.ES2020,
		esModuleInterop: true,
	},
}).outputText;

const loadComponent = (): Component => {
	const module = { exports: {} as Record<string, unknown> };
	const localRequire = (id: string): unknown => {
		if (id.endsWith('.vue')) return { render: () => null };
		if (id.startsWith('.'))
			return require(join(__dirname, '..', 'components', id));
		return require(id);
	};
	new Function('module', 'exports', 'require', transpiled)(
		module,
		module.exports,
		localRequire,
	);
	return module.exports.default as Component;
};

const SecretBoxDialog = loadComponent();

const flush = async () => {
	for (let i = 0; i < 6; i++) await Promise.resolve();
	await nextTick();
};

const mountDialog = (handlers: {
	onCreated?: (payload: unknown) => void;
	onClose?: () => void;
}) => {
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({
		render: () =>
			h(SecretBoxDialog, {
				onCreated: handlers.onCreated,
				onClose: handlers.onClose,
			}),
	}).use(
		createI18n({
			legacy: false,
			locale: 'en',
			messages: { en: { manager } },
		}),
	);
	app.mount(el);
	return {
		el,
		unmount: () => {
			app.unmount();
			el.remove();
		},
	};
};

beforeEach(() => {
	mockInvoke.mockReset();
});

describe('secretBox helpers', () => {
	it('formats one-time secret references with sanitized notes', () => {
		const url =
			'https://onetime.aow.space/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV';
		expect(formatSecretReference(url, '  Stripe\n test\t key  ')).toBe(
			`[One-time secret: Stripe test key] ${url}`,
		);
		expect(formatSecretReference(url, '   ')).toBe(`[One-time secret] ${url}`);
		expect(sanitizeSecretNote('ok\x00\x1fnote')).toBe('oknote');
	});

	it('validates empty and oversized secret text', () => {
		expect(validateSecretText('')).toBe('empty');
		expect(validateSecretText('   \n\t ')).toBe('empty');
		expect(validateSecretText('a'.repeat(MAX_SECRET_TEXT_BYTES + 1))).toBe(
			'too_large',
		);
		expect(validateSecretText('valid-secret')).toBeNull();
	});
});

describe('SecretBoxDialog', () => {
	it('encrypts via Tauri, emits only the one-time reference (never the raw secret), and clears buffers', async () => {
		const rawSecret = 'sk_live_never_emit_this_value_999';
		const url =
			'https://onetime.aow.space/v/#K7bQ2mXp9vRt4nLw8zYcABCDEFGHIJKLMNOPQRSTUV';
		mockInvoke.mockResolvedValueOnce({
			url,
			note: 'Stripe test key',
			expires_at_ms: 1_700_000_000_000,
		});

		const onCreated = jest.fn();
		const { el, unmount } = mountDialog({ onCreated });
		try {
			await flush();
			expect(el.textContent).toContain(
				'Encrypted one-time · never stored in chat history',
			);

			const noteInput = el.querySelector(
				'.secret-box-input',
			) as HTMLInputElement;
			const textarea = el.querySelector(
				'.secret-box-textarea',
			) as HTMLTextAreaElement;
			expect(textarea.dataset.masked).toBe('true');

			noteInput.value = 'Stripe test key';
			noteInput.dispatchEvent(new Event('input'));
			textarea.value = rawSecret;
			textarea.dispatchEvent(new Event('input'));
			await flush();

			const submitBtn = el.querySelector('button.primary') as HTMLButtonElement;
			expect(submitBtn.disabled).toBe(false);
			submitBtn.click();
			await flush();

			expect(mockInvoke).toHaveBeenCalledWith('manager_secret_create', {
				text: rawSecret,
				note: 'Stripe test key',
			});
			expect(onCreated).toHaveBeenCalledTimes(1);
			const payload = onCreated.mock.calls[0][0];
			expect(payload).toEqual({
				reference: `[One-time secret: Stripe test key] ${url}`,
				url,
				note: 'Stripe test key',
				expiresAtMs: 1_700_000_000_000,
			});
			expect(JSON.stringify(payload)).not.toContain(rawSecret);
			expect(textarea.value).toBe('');
			expect(noteInput.value).toBe('');
		} finally {
			unmount();
		}
	});

	it('clears the secret buffer on close and toggles visibility', async () => {
		const onClose = jest.fn();
		const { el, unmount } = mountDialog({ onClose });
		try {
			await flush();
			const textarea = el.querySelector(
				'.secret-box-textarea',
			) as HTMLTextAreaElement;
			const toggle = el.querySelector(
				'.secret-box-toggle',
			) as HTMLButtonElement;

			expect(textarea.dataset.masked).toBe('true');
			toggle.click();
			await flush();
			expect(textarea.dataset.masked).toBe('false');
			toggle.click();
			await flush();
			expect(textarea.dataset.masked).toBe('true');

			textarea.value = 'temporary-secret';
			textarea.dispatchEvent(new Event('input'));
			await flush();

			const cancelBtn = el.querySelector(
				'.trust-actions button.btn:not(.primary)',
			) as HTMLButtonElement;
			cancelBtn.click();
			await flush();

			expect(onClose).toHaveBeenCalledTimes(1);
			expect(mockInvoke).not.toHaveBeenCalled();
			expect(textarea.value).toBe('');
		} finally {
			unmount();
		}
	});

	it('shows an error alert when encryption fails, clears buffer immediately, and does not emit created', async () => {
		mockInvoke.mockRejectedValueOnce(
			new Error('one-time service refused the request'),
		);
		const onCreated = jest.fn();
		const { el, unmount } = mountDialog({ onCreated });
		try {
			await flush();
			const textarea = el.querySelector(
				'.secret-box-textarea',
			) as HTMLTextAreaElement;
			textarea.value = 'secret-that-fails';
			textarea.dispatchEvent(new Event('input'));
			await flush();

			(el.querySelector('button.primary') as HTMLButtonElement).click();
			await flush();

			expect(onCreated).not.toHaveBeenCalled();
			expect(textarea.value).toBe('');
			const alert = el.querySelector('[role="alert"]');
			expect(alert?.textContent).toContain(
				'one-time service refused the request',
			);
		} finally {
			unmount();
		}
	});
});
