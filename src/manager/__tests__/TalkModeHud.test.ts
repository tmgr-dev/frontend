/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';

const dir = join(__dirname, '..', 'components');
const cache = new Map<string, Component>();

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

const load = (name: string): Component => {
	const hit = cache.get(name);
	if (hit) return hit;
	const filename = join(dir, `${name}.vue`);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: name });
	const scriptExports = run(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: name,
		compilerOptions: { mode: 'module' },
	});
	const tplExports = run(toCjs(tpl.code), localRequire);
	comp.render = tplExports.render;
	cache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue'))
		return load(id.replace(/^.*\//, '').replace('.vue', ''));
	if (id === './viewHelpers') return require('../components/viewHelpers');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
});

describe('TalkModeHud.vue', () => {
	it('renders target room, mode badge, big turn-off button, autosend cancel, and stop confirmation', async () => {
		const events: string[] = [];
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('TalkModeHud'), {
					active: true,
					badge: 'dictation',
					targetLabel: 'TMGR-AGY-BYPASS · studio',
					bars: [0.2, 0.6, 0.8],
					lastTranscript: 'check git status',
					hasDraft: true,
					sendMode: 'explicit',
					autoSendProgress: 0,
					autoSendRemainingMs: 0,
					pendingConfirmStop: false,
					helpOpen: true,
					onStop: () => events.push('stop'),
					onToggleMute: () => events.push('mute'),
					onSendDraft: () => events.push('send-draft'),
					onClearDraft: () => events.push('clear-draft'),
				}),
		}).use(i18n);
		app.mount(el);
		await nextTick();

		expect(el.textContent).toContain('TMGR-AGY-BYPASS · studio');
		expect(el.textContent).toContain('Dictation');
		expect(el.textContent).toContain('Turn off Hands-Free');
		expect(el.textContent).toContain('check git status');
		expect(el.textContent).toContain('Send to TMGR-AGY-BYPASS · studio?');
		expect(el.querySelector('.talk-cheatsheet')).not.toBeNull();

		(el.querySelector('.talk-stop-btn') as HTMLButtonElement).click();
		(el.querySelector('.talk-mute-btn') as HTMLButtonElement).click();
		(el.querySelector('.talk-send-now-btn') as HTMLButtonElement).click();
		(el.querySelector('.talk-clear-now-btn') as HTMLButtonElement).click();
		expect(events).toEqual(['stop', 'mute', 'send-draft', 'clear-draft']);

		app.unmount();
		el.remove();
	});

	it('renders close button in unconfigured error state, hides Listening hint, and emits stop cleanly', async () => {
		const events: string[] = [];
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('TalkModeHud'), {
					active: false,
					badge: 'idle',
					targetLabel: 'TMGR-AGY-BYPASS',
					bars: [0, 0, 0],
					lastTranscript: '',
					error: 'model-not-installed',
					onStop: () => events.push('stop'),
					onOpenVoiceSettings: () => events.push('open-voice-settings'),
				}),
		}).use(i18n);
		app.mount(el);
		await nextTick();

		expect(el.textContent).toContain('Setup required');
		expect(el.textContent).not.toContain('Listening…');
		expect(el.textContent).toContain('No local Whisper model is installed yet');
		expect(el.querySelector('.talk-stop-btn')).toBeNull();

		const closeBtn = el.querySelector(
			'.talk-close-btn',
		) as HTMLButtonElement | null;
		expect(closeBtn).not.toBeNull();

		closeBtn!.click();
		expect(events).toEqual(['stop']);

		app.unmount();
		el.remove();
	});
});
