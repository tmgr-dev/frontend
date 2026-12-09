/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, reactive, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import type { InteractiveDialog } from '../types';

const dir = join(__dirname, '..', 'components');

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const run = (code: string, requireFn: (id: string) => unknown) => {
	const module = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', code)(
		module,
		module.exports,
		requireFn,
	);
	return module.exports;
};

const loadComponent = (name: string): Component => {
	const src = readFileSync(join(dir, `${name}.vue`), 'utf8');
	const { descriptor } = parse(src, { filename: `${name}.vue` });
	const script = compileScript(descriptor, { id: name });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename: `${name}.vue`,
		id: name,
	});
	const comp = run(toCjs(script.content), (id) => require(id))
		.default as Record<string, unknown>;
	const render = run(toCjs(template.code), (id) => require(id)).render;
	return { ...comp, render } as Component;
};

const InteractiveDialogCard = loadComponent('InteractiveDialogCard');

const sampleDialog: InteractiveDialog = {
	dialog_id: '0123456789abcdef',
	title: 'Bash command · from the general-purpose agent',
	body: 'rm -rf "$TARGET_DIR/old"',
	warning: 'Dangerous rm operation on possibly-empty variable path',
	question: 'Do you want to proceed?',
	options: [
		{ index: 0, key: '1', label: 'Yes', selected: true },
		{ index: 1, key: '2', label: 'No', selected: false },
	],
	cancelable: true,
	dangerous: true,
};

const mountCard = (initialProps: {
	dialog: InteractiveDialog;
	canResolve?: boolean;
	local?: boolean;
	busy?: boolean;
	error?: string;
}) => {
	const host = document.createElement('div');
	document.body.appendChild(host);
	const i18n = createI18n({
		legacy: false,
		locale: 'en',
		messages: { en: { manager } },
	});
	const chosen: number[] = [];
	let cancelled = 0;
	let opened = 0;
	const state = reactive({
		dialog: initialProps.dialog,
		canResolve: initialProps.canResolve ?? true,
		local: initialProps.local ?? true,
		busy: initialProps.busy ?? false,
		error: initialProps.error ?? '',
	});
	const app = createApp({
		render: () =>
			h(InteractiveDialogCard, {
				dialog: state.dialog,
				canResolve: state.canResolve,
				local: state.local,
				busy: state.busy,
				error: state.error,
				onChoose: (idx: number) => chosen.push(idx),
				onCancel: () => {
					cancelled += 1;
				},
				onOpenSettings: () => {
					opened += 1;
				},
			}),
	});
	app.use(i18n);
	app.mount(host);
	return {
		host,
		state,
		chosen,
		getCancelled: () => cancelled,
		opened: () => opened,
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
};

describe('InteractiveDialogCard', () => {
	it('renders Claude subagent dangerous prompt and emits choose / cancel', async () => {
		const { host, chosen, getCancelled, unmount } = mountCard({
			dialog: sampleDialog,
		});
		expect(host.querySelector('.idialog.danger')).not.toBeNull();
		expect(host.textContent).toContain(
			'Bash command · from the general-purpose agent',
		);
		expect(host.textContent).toContain('rm -rf "$TARGET_DIR/old"');
		expect(host.querySelector('.idialog-warn')?.textContent).toContain(
			'Dangerous rm operation',
		);
		expect(host.textContent).toContain('Do you want to proceed?');

		const opts = host.querySelectorAll<HTMLButtonElement>('.idialog-opt');
		expect(opts.length).toBe(2);
		opts[0].click();
		opts[1].click();
		expect(chosen).toEqual([0, 1]);

		const cancelBtn = host.querySelector<HTMLButtonElement>('.idialog-cancel');
		expect(cancelBtn).not.toBeNull();
		cancelBtn!.click();
		expect(getCancelled()).toBe(1);
		unmount();
	});

	it('disables buttons when busy, shows error banner, and handles read-only remote runners', async () => {
		const { host, state, unmount } = mountCard({
			dialog: sampleDialog,
			busy: true,
			error: 'The prompt changed since it was shown',
		});
		const opts = host.querySelectorAll<HTMLButtonElement>('.idialog-opt');
		expect(opts[0].disabled).toBe(true);
		expect(host.querySelector('.idialog-busy')?.textContent).toContain(
			'Sending',
		);
		expect(host.querySelector('.idialog-err')?.textContent).toContain(
			'The prompt changed',
		);

		state.canResolve = false;
		await nextTick();
		expect(host.querySelectorAll('.idialog-opt').length).toBe(0);
		expect(host.querySelector('.idialog-readonly')?.textContent).toContain(
			'Update the remote runner',
		);
		unmount();
	});

	it('shows the Touch ID hint when the dialog carries a presence challenge', () => {
		const { host, unmount } = mountCard({
			dialog: {
				...sampleDialog,
				presence: {
					runner_id: 'mx_0a1b2c',
					runner_fp: 'c'.repeat(64),
					nonce: 'a'.repeat(32),
					exp_ms: 1,
					fps: ['d'.repeat(64)],
				},
			},
		});
		expect(host.textContent).toContain(
			'confirm with Touch ID to answer from this Mac',
		);
		expect(host.querySelector('.idialog-settings')).toBeNull();
		unmount();
	});

	it('offers the settings link instead of the Touch ID hint for a dangerous prompt without presence', async () => {
		const { host, unmount, opened } = mountCard({ dialog: sampleDialog });
		expect(host.textContent).not.toContain('Touch ID');
		expect(host.textContent).not.toContain('permit.toml');
		const link = host.querySelector<HTMLButtonElement>('.idialog-settings');
		expect(link?.textContent).toContain('Open Manager chat settings');
		link!.click();
		expect(opened()).toBe(1);
		unmount();
	});

	it('shows no hint for a prompt that is not dangerous', () => {
		const { host, unmount } = mountCard({
			dialog: { ...sampleDialog, dangerous: false, warning: undefined },
		});
		expect(host.textContent).not.toContain('Dangerous prompt');
		expect(host.querySelector('.idialog-settings')).toBeNull();
		unmount();
	});

	it('hides the settings button and the Desktop may answer hint for a remote runner', () => {
		const { host, unmount } = mountCard({ dialog: sampleDialog, local: false });
		expect(host.querySelector('.idialog-settings')).toBeNull();
		expect(host.textContent).toContain(
			'answer it on the phone or in the terminal',
		);
		expect(host.textContent).not.toContain('Desktop may answer');
		unmount();
	});

	it('shows the dangerous text, not the Touch ID hint, once the backend strips the challenge for this Mac', () => {
		const { host, unmount } = mountCard({
			dialog: { ...sampleDialog, presence: undefined },
		});
		expect(host.textContent).not.toContain('Touch ID');
		expect(host.querySelector('.idialog-settings')).not.toBeNull();
		unmount();
	});

	it('focuses the Desktop may answer control, not the remote policy', () => {
		const read = (f: string) => readFileSync(join(dir, '..', f), 'utf8');
		expect(read('components/PermitPolicy.vue')).toMatch(
			/<div class="mgr-policy mgr-permit-policy">/,
		);
		expect(read('components/RemotePolicy.vue')).not.toContain(
			'mgr-permit-policy',
		);
		expect(read('App.vue')).toContain(
			"document.querySelector('.mgr-permit-policy')",
		);
	});
});
