/** @jest-environment jsdom */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import type { ChatMessage } from '../types';

const mockInvoke = jest.fn();
jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

const filename = join(__dirname, '..', 'components', 'SecretDropCard.vue');
const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
const transpile = (code: string) =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;
const run = (code: string) => {
	const module = { exports: {} as Record<string, unknown> };
	const localRequire = (id: string): unknown =>
		id.endsWith('.vue') ? { render: () => null } : require(id);
	new Function('module', 'exports', 'require', code)(
		module,
		module.exports,
		localRequire,
	);
	return module.exports;
};
const component = run(
	transpile(compileScript(descriptor, { id: 'secret-drop-card' }).content),
).default as Component & { render?: unknown };
component.render = run(
	transpile(
		compileTemplate({
			source: descriptor.template!.content,
			filename,
			id: 'secret-drop-card',
			compilerOptions: { mode: 'module' },
		}).code,
	),
).render;

const message: ChatMessage = {
	v: 1,
	id: 'card-hidden-reveal',
	room: { kind: 'manager', machine: 'mx_test' },
	author: { kind: 'system', id: 'runner', machine: 'mx_test' },
	ts_ms: Date.now(),
	kind: 'system',
	body_md: '',
	secret_drop: {
		v: 1,
		content_kind: 'text',
		expires_at_ms: Date.now() + 60_000,
		cap_sha256: '0'.repeat(64),
	},
};
const flush = async () => {
	for (let i = 0; i < 8; i++) await Promise.resolve();
	await nextTick();
};

it('retains a consumed result while hidden and requires fresh auth before showing it', async () => {
	let hidden = false;
	Object.defineProperty(document, 'hidden', {
		configurable: true,
		get: () => hidden,
	});
	let resolveReveal!: (value: { kind: 'text'; text: string }) => void;
	mockInvoke.mockImplementation((command: string) => {
		if (command === 'manager_secret_drop_status')
			return Promise.resolve('ready');
		if (command === 'manager_secret_drop_reveal')
			return new Promise((resolve) => {
				resolveReveal = resolve;
			});
		if (command === 'manager_secret_drop_reauth') return Promise.resolve();
		throw new Error(`Unexpected command ${command}`);
	});
	const el = document.createElement('div');
	document.body.appendChild(el);
	const makeApp = () =>
		createApp({ render: () => h(component, { message }) }).use(
			createI18n({ legacy: true, locale: 'en', messages: { en: { manager } } }),
		);
	let app = makeApp();
	try {
		app.mount(el);
		await flush();
		(el.querySelector('.secret-drop > button') as HTMLButtonElement).click();
		await flush();
		(
			el.querySelector('.secret-drop-modal button.primary') as HTMLButtonElement
		).click();
		await flush();
		hidden = true;
		document.dispatchEvent(new Event('visibilitychange'));
		resolveReveal({ kind: 'text', text: 'test-secret' });
		await flush();
		expect(el.textContent).not.toContain('test-secret');
		app.unmount();
		app = makeApp();
		app.mount(el);
		await flush();
		hidden = false;
		document.dispatchEvent(new Event('visibilitychange'));
		await flush();
		expect(el.textContent).toContain('Unlock received secret');
		expect(el.textContent).not.toContain('test-secret');
		(el.querySelector('.secret-drop > button') as HTMLButtonElement).click();
		await flush();
		expect(mockInvoke).toHaveBeenCalledWith('manager_secret_drop_reauth');
		expect(el.textContent).toContain('test-secret');
	} finally {
		app.unmount();
		el.remove();
	}
});

it('offers an explicit native retry for a file consumed before a save error', async () => {
	Object.defineProperty(document, 'hidden', {
		configurable: true,
		get: () => false,
	});
	const file = {
		...message,
		id: 'card-file-retry',
		secret_drop: { ...message.secret_drop!, content_kind: 'file' as const },
	};
	mockInvoke.mockImplementation((command: string) => {
		if (command === 'manager_secret_drop_status')
			return Promise.resolve('save_pending');
		if (command === 'manager_secret_drop_retry_save')
			return Promise.resolve({
				kind: 'file',
				saved_path: '/tmp/test-only-file',
			});
		throw new Error(`Unexpected command ${command}`);
	});
	const el = document.createElement('div');
	document.body.appendChild(el);
	const app = createApp({ render: () => h(component, { message: file }) }).use(
		createI18n({ legacy: true, locale: 'en', messages: { en: { manager } } }),
	);
	try {
		app.mount(el);
		await flush();
		expect(el.textContent).toContain('Choose another folder and save');
		(el.querySelector('.secret-drop > button') as HTMLButtonElement).click();
		await flush();
		expect(mockInvoke).toHaveBeenCalledWith('manager_secret_drop_retry_save', {
			cardId: file.id,
			room: file.room,
		});
		expect(el.textContent).toContain('Saved to /tmp/test-only-file');
	} finally {
		app.unmount();
		el.remove();
	}
});
