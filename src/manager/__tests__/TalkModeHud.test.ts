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

	it('renders Standby state, wake hint, Wake button, always-visible close button, and Sleep button when listening', async () => {
		const events: string[] = [];
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('TalkModeHud'), {
					active: true,
					standby: true,
					badge: 'standby',
					wakePhrases: 'hey bro, back to work',
					targetLabel: 'TMGR-AGY-BYPASS',
					bars: [0.1, 0.2, 0.1],
					hasDraft: true,
					sendMode: 'explicit',
					helpOpen: true,
					onWake: () => events.push('wake'),
					onStop: () => events.push('stop'),
				}),
		}).use(i18n);
		app.mount(el);
		await nextTick();

		expect(el.querySelector('.talk-hud.talk-standby')).not.toBeNull();
		expect(el.textContent).toContain('Standby');
		expect(el.textContent).toContain(
			'Say "hey bro / back to work" or "TMGR" to wake',
		);
		expect(el.querySelector('.talk-draft-confirm')).toBeNull();
		expect(el.querySelector('.talk-mute-btn')).toBeNull();
		expect(el.textContent).toContain('sleep / pause / standby');

		const wakeBtn = el.querySelector(
			'.talk-wake-btn',
		) as HTMLButtonElement | null;
		const closeBtn = el.querySelector(
			'.talk-close-btn',
		) as HTMLButtonElement | null;
		expect(wakeBtn).not.toBeNull();
		expect(closeBtn).not.toBeNull();

		wakeBtn!.click();
		closeBtn!.click();
		expect(events).toEqual(['wake', 'stop']);

		app.unmount();
		el.remove();

		// When listening (not standby), Sleep button is rendered and emits sleep
		const events2: string[] = [];
		const el2 = document.createElement('div');
		document.body.appendChild(el2);
		const app2 = createApp({
			render: () =>
				h(load('TalkModeHud'), {
					active: true,
					standby: false,
					badge: 'listening',
					targetLabel: 'TMGR-AGY-BYPASS',
					bars: [0.2, 0.4, 0.2],
					onSleep: () => events2.push('sleep'),
				}),
		}).use(i18n);
		app2.mount(el2);
		await nextTick();

		const sleepBtn = el2.querySelector(
			'.talk-sleep-btn',
		) as HTMLButtonElement | null;
		expect(sleepBtn).not.toBeNull();
		sleepBtn!.click();
		expect(events2).toEqual(['sleep']);

		app2.unmount();
		el2.remove();
	});

	it('renders 3-second pending action countdown bar with Cancel (Esc) and Now buttons', async () => {
		const events: string[] = [];
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('TalkModeHud'), {
					active: true,
					badge: 'listening',
					targetLabel: 'TMGR',
					bars: [0.2, 0.3],
					compact: true,
					pendingActionKind: 'switch-room',
					pendingActionTarget: 'Backend Auth',
					pendingActionProgress: 0.75,
					pendingActionRemainingMs: 2250,
					onCancelPendingAction: () => events.push('cancel-pending'),
					onExecutePendingAction: () => events.push('execute-now'),
				}),
		}).use(i18n);
		app.mount(el);
		await nextTick();

		const banner = el.querySelector('.talk-pending-action');
		expect(banner).not.toBeNull();
		expect(banner!.textContent).toContain('Switch to Backend Auth in 3s…');

		const cancelBtn = el.querySelector(
			'.talk-pending-cancel-btn',
		) as HTMLButtonElement | null;
		const nowBtn = el.querySelector(
			'.talk-pending-now-btn',
		) as HTMLButtonElement | null;
		expect(cancelBtn).not.toBeNull();
		expect(nowBtn).not.toBeNull();

		cancelBtn!.click();
		nowBtn!.click();
		expect(events).toEqual(['cancel-pending', 'execute-now']);

		app.unmount();
		el.remove();
	});

	it('shows the app label, or the spoken word, for app-not-found', async () => {
		const text = async (error: string): Promise<string> => {
			const el = document.createElement('div');
			document.body.appendChild(el);
			const app = createApp({
				render: () =>
					h(load('TalkModeHud'), {
						active: true,
						badge: 'listening',
						targetLabel: 'TMGR',
						bars: [0.2],
						error,
					}),
			}).use(i18n);
			app.mount(el);
			await nextTick();
			const out = el.querySelector('.talk-error')?.textContent ?? '';
			app.unmount();
			el.remove();
			return out;
		};
		expect(await text('app-not-found:vscode')).toContain('VS Code');
		expect(await text('app-not-found:vscode')).not.toContain('vscode');
		expect(await text('app-not-found:Netscape')).toContain('Netscape');
	});
	describe('countdown overlay', () => {
		const mountHud = async (props: Record<string, unknown>) => {
			const el = document.createElement('div');
			document.body.appendChild(el);
			const app = createApp({
				render: () =>
					h(load('TalkModeHud'), {
						active: true,
						badge: 'dictation',
						targetLabel: 'TMGR',
						bars: [0.2],
						...props,
					}),
			}).use(i18n);
			app.mount(el);
			await nextTick();
			return {
				el,
				done: () => {
					app.unmount();
					el.remove();
				},
			};
		};
		const pending = {
			pendingActionKind: 'clear-draft',
			pendingActionProgress: 0.6,
			pendingActionRemainingMs: 1800,
		};

		it('renders an alertdialog overlay with action text, seconds and progress while an action is pending', async () => {
			const { el, done } = await mountHud(pending);
			const overlay = el.querySelector('.talk-overlay');
			expect(overlay).not.toBeNull();
			expect(overlay!.getAttribute('role')).toBe('alertdialog');
			expect(overlay!.getAttribute('aria-live')).toBeTruthy();
			expect(overlay!.textContent).toContain('2');
			expect(overlay!.querySelector('.talk-overlay-bar i')).not.toBeNull();
			expect(el.querySelector('.talk-pending-action')).toBeNull();
			done();
		});

		it('renders the overlay for the auto-send countdown', async () => {
			const { el, done } = await mountHud({
				autoSendProgress: 0.5,
				autoSendRemainingMs: 900,
			});
			expect(el.querySelector('.talk-overlay')).not.toBeNull();
			expect(el.querySelector('.talk-autosend')).toBeNull();
			done();
		});

		it('has no overlay when nothing is pending', async () => {
			const { el, done } = await mountHud({});
			expect(el.querySelector('.talk-overlay')).toBeNull();
			done();
		});

		it('cancels on a click anywhere on the overlay without letting the click through', async () => {
			const events: string[] = [];
			const { el, done } = await mountHud({
				...pending,
				onCancelPendingAction: () => events.push('cancel'),
				onExecutePendingAction: () => events.push('execute'),
			});
			const below = jest.fn();
			document.body.addEventListener('click', below);
			(el.querySelector('.talk-overlay') as HTMLElement).dispatchEvent(
				new MouseEvent('click', { bubbles: true }),
			);
			document.body.removeEventListener('click', below);
			expect(events).toEqual(['cancel']);
			expect(below).not.toHaveBeenCalled();
			done();
		});

		it('cancels the auto-send countdown on click', async () => {
			const events: string[] = [];
			const { el, done } = await mountHud({
				autoSendProgress: 0.5,
				autoSendRemainingMs: 900,
				onCancelAutosend: () => events.push('cancel-autosend'),
			});
			(el.querySelector('.talk-overlay') as HTMLElement).click();
			expect(events).toEqual(['cancel-autosend']);
			done();
		});

		it('cancels on Escape', async () => {
			const events: string[] = [];
			const { done } = await mountHud({
				...pending,
				onCancelPendingAction: () => events.push('cancel'),
			});
			document.dispatchEvent(
				new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
			);
			expect(events).toEqual(['cancel']);
			done();
		});

		it('ignores Space with modifiers (push-to-talk) and Space typed in a text field', async () => {
			const events: string[] = [];
			const { done } = await mountHud({
				...pending,
				onExecutePendingAction: () => events.push('execute'),
			});
			document.dispatchEvent(
				new KeyboardEvent('keydown', {
					key: ' ',
					code: 'Space',
					altKey: true,
					bubbles: true,
				}),
			);
			const input = document.createElement('textarea');
			document.body.appendChild(input);
			input.dispatchEvent(
				new KeyboardEvent('keydown', {
					key: ' ',
					code: 'Space',
					bubbles: true,
				}),
			);
			input.remove();
			expect(events).toEqual([]);
			done();
		});

		it('confirms immediately on Enter and on Space', async () => {
			const events: string[] = [];
			const { done } = await mountHud({
				...pending,
				onExecutePendingAction: () => events.push('execute'),
				onCancelPendingAction: () => events.push('cancel'),
			});
			document.dispatchEvent(
				new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }),
			);
			document.dispatchEvent(
				new KeyboardEvent('keydown', {
					key: ' ',
					code: 'Space',
					bubbles: true,
				}),
			);
			expect(events).toEqual(['execute', 'execute']);
			done();
		});

		it('sends the draft now on Enter during auto-send', async () => {
			const events: string[] = [];
			const { done } = await mountHud({
				autoSendProgress: 0.5,
				autoSendRemainingMs: 900,
				onSendDraft: () => events.push('send-draft'),
			});
			document.dispatchEvent(
				new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }),
			);
			expect(events).toEqual(['send-draft']);
			done();
		});

		it('keeps the HUD bar and shows no overlay in compact mode', async () => {
			const { el, done } = await mountHud({ ...pending, compact: true });
			expect(el.querySelector('.talk-overlay')).toBeNull();
			expect(el.querySelector('.talk-pending-action')).not.toBeNull();
			done();
		});

		it('stops listening to keys once the countdown is over', async () => {
			const events: string[] = [];
			const el = document.createElement('div');
			document.body.appendChild(el);
			const state = reactive({ ...pending });
			const app = createApp({
				render: () =>
					h(load('TalkModeHud'), {
						active: true,
						badge: 'dictation',
						targetLabel: 'TMGR',
						bars: [0.2],
						...state,
						onCancelPendingAction: () => events.push('cancel'),
					}),
			}).use(i18n);
			app.mount(el);
			await nextTick();
			state.pendingActionKind = null as unknown as string;
			state.pendingActionProgress = 0;
			await nextTick();
			document.dispatchEvent(
				new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }),
			);
			expect(events).toEqual([]);
			app.unmount();
			el.remove();
		});
	});

	it('shows the last LLM call status', async () => {
		const label = async (llmStatus: unknown): Promise<string> => {
			const el = document.createElement('div');
			document.body.appendChild(el);
			const app = createApp({
				render: () =>
					h(load('TalkModeHud'), {
						active: true,
						badge: 'dictation',
						bars: [0],
						llmStatus,
					}),
			}).use(i18n);
			app.mount(el);
			await nextTick();
			const text = el.querySelector('.talk-llm')?.textContent?.trim() ?? '';
			app.unmount();
			el.remove();
			return text;
		};
		expect(await label({ kind: 'polish', outcome: 'ok', ms: 850.4 })).toBe(
			'✨ LLM 850 ms',
		);
		expect(await label({ kind: 'polish', outcome: 'timeout', ms: 3000 })).toBe(
			'LLM timeout',
		);
		expect(await label({ kind: 'resolve', outcome: 'error', ms: 12 })).toBe(
			'LLM error',
		);
		expect(await label(null)).toBe('');
	});
});
