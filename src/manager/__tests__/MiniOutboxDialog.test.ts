import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { renderToString } from '@vue/server-renderer';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createSSRApp } from 'vue';

const mockInvoke = jest.fn();

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

const loadMiniOutbox = () => {
	const filename = join(__dirname, '../components/MiniOutboxDialog.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'mini-outbox-dialog' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'mini-outbox-dialog',
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const transpile = (code: string) =>
		ts.transpileModule(code, {
			compilerOptions: {
				module: ts.ModuleKind.CommonJS,
				target: ts.ScriptTarget.ES2020,
			},
		}).outputText;
	const run = (code: string) => {
		const module = { exports: {} as Record<string, any> };
		new Function('require', 'module', 'exports', transpile(code))(
			require,
			module,
			module.exports,
		);
		return module.exports;
	};
	return {
		...run(script.content).default,
		render: run(template.code).render,
	};
};

beforeEach(async () => {
	mockInvoke.mockReset();
	await setLocale('en', { persist: false });
});

describe('MiniOutboxDialog', () => {
	it('renders channel picker, prefilled draft, and Copy & open CTA', async () => {
		const Dialog = loadMiniOutbox();
		const html = await renderToString(
			createSSRApp(Dialog, {
				open: true,
				initialDraft: 'Fix shipped in 0.9.220.',
				initialWho: '@alex_pm',
				initialWhere: 'Manager Chat',
			}).use(i18n),
		);

		expect(html).toContain('data-testid="mini-outbox-dialog"');
		expect(html).toContain('data-testid="mini-outbox-ch-telegram"');
		expect(html).toContain('Fix shipped in 0.9.220.');
		expect(html).toContain('data-testid="mini-outbox-queue-btn"');
		expect(html).toContain('data-testid="mini-outbox-copy-open-btn"');
	});

	it('uses Manager window styles, not Tailwind utilities the window does not load', async () => {
		const Dialog = loadMiniOutbox();
		const html = await renderToString(
			createSSRApp(Dialog, { open: true, initialDraft: 'hi' }).use(i18n),
		);

		expect(html).toContain('class="trust-overlay"');
		expect(html).toContain('trust-dialog');
		expect(html).toMatch(/class="mob-chip on"[^>]*mini-outbox-ch-telegram/);
		expect(html).not.toMatch(/\b(inset-0|bg-surface|border-line|text-ink)\b/);
	});

	it('blocks unsafe deep links and creates Outbox items for valid input', async () => {
		const Dialog = loadMiniOutbox();
		mockInvoke.mockResolvedValue({ id: 'ob_123' });

		const emitted: unknown[] = [];
		const ctx: Record<string, any> = {
			...Dialog.data.call({}),
			channel: 'telegram',
			who: '@alex_pm',
			where: 'Manager Chat',
			deepLink: 'javascript:alert(1)',
			draftText: 'Hello Alex',
			variants: [{ label: '1 · Direct', text: 'Hello Alex' }],
			activeVariantIndex: 0,
			busy: false,
			errorMsg: '',
			canSubmit: true,
			$emit: (ev: string, payload?: unknown) => emitted.push([ev, payload]),
		};

		await Dialog.methods.queueItem.call(ctx);
		expect(mockInvoke).not.toHaveBeenCalled();
		expect(ctx.errorMsg).toBeTruthy();

		ctx.deepLink = 'tg://resolve?domain=alex_pm';
		ctx.errorMsg = '';
		await Dialog.methods.queueItem.call(ctx);
		expect(mockInvoke).toHaveBeenCalledWith('outbox_create', {
			input: expect.objectContaining({
				channel: 'telegram',
				who: '@alex_pm',
				deepLink: 'tg://resolve?domain=alex_pm',
				draftText: 'Hello Alex',
			}),
		});
		expect(emitted).toEqual([
			['queued', { id: 'ob_123' }],
			['close', undefined],
		]);
	});
});
