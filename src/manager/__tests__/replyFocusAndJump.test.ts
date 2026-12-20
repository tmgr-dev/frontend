/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import {
	createApp,
	defineComponent,
	h,
	nextTick,
	ref,
	type Component,
} from 'vue';
import { createI18n } from 'vue-i18n';
import managerEn from '../../locales/en/manager.json';
import {
	EXPLICIT_REPLY_FOCUS_OPTIONS,
	focusComposerForReply,
	focusComposerIfAllowed,
	type ComposerFocusGuardState,
} from '../composerFocus';
import type { ChatMessage } from '../types';

const componentsDir = join(__dirname, '..', 'components');
const sfcCache = new Map<string, Component>();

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
	const hit = sfcCache.get(name);
	if (hit) return hit;
	const filename = join(componentsDir, `${name}.vue`);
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
	comp.render = run(toCjs(tpl.code), localRequire).render;
	sfcCache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue')) {
		return loadComponent(id.replace(/^.*\//, '').replace('.vue', ''));
	}
	if (id.startsWith('./')) return require(`../components/${id.slice(2)}`);
	if (id.startsWith('../')) return require(`../${id.slice(3)}`);
	if (id === '@/utils/desktop') {
		return {
			desktopPlatform: () => 'macos',
			isDesktopApp: () => false,
		};
	}
	if (id === '@/pluginSystem/host') {
		return {};
	}
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager: managerEn } },
});

const makeMsg = (overrides: Partial<ChatMessage> = {}): ChatMessage => ({
	v: 1,
	id: 'm_00000000000000000000000000000001',
	room: { kind: 'manager', machine: 'mx_1' },
	author: { kind: 'manager', id: 'mgr_1' },
	kind: 'text',
	body_md: 'Hello from manager',
	ts_ms: 1700000000000,
	...overrides,
});

const baseGuardState = (): ComposerFocusGuardState => ({
	hasActiveRoom: true,
	ptyActive: false,
	searchOpen: false,
	readOnly: false,
	hasBlockingOverlay: false,
});

describe('Reply auto-focus composer', () => {
	const Composer = loadComponent('Composer');
	const MessageBubble = loadComponent('MessageBubble');

	afterEach(() => {
		document.body.innerHTML = '';
		window.getSelection()?.removeAllRanges();
	});

	it('focusComposerIfAllowed with ignoreSelection & ignoreActiveEditable focuses composer even with text selected', () => {
		const bubble = document.createElement('p');
		bubble.textContent = 'Selected agent message text';
		const searchInput = document.createElement('input');
		const composer = document.createElement('textarea');
		document.body.append(bubble, searchInput, composer);
		searchInput.focus();

		const range = document.createRange();
		range.setStart(bubble.firstChild!, 0);
		range.setEnd(bubble.firstChild!, 12);
		const sel = window.getSelection()!;
		sel.removeAllRanges();
		sel.addRange(range);

		expect(focusComposerIfAllowed(baseGuardState(), composer)).toBe(false);

		const focusSpy = jest.spyOn(composer, 'focus');
		const focused = focusComposerIfAllowed(
			baseGuardState(),
			composer,
			document,
			window,
			{ ignoreSelection: true, ignoreActiveEditable: true },
		);

		expect(focused).toBe(true);
		expect(focusSpy).toHaveBeenCalledWith({ preventScroll: true });
		expect(document.activeElement).toBe(composer);
	});

	it('still respects readOnly, ptyActive, and blocking dialogs even with explicit reply options', () => {
		const composer = document.createElement('textarea');
		document.body.appendChild(composer);
		const opts = { ignoreSelection: true, ignoreActiveEditable: true };

		expect(
			focusComposerIfAllowed(
				{ ...baseGuardState(), readOnly: true },
				composer,
				document,
				window,
				opts,
			),
		).toBe(false);
		expect(
			focusComposerIfAllowed(
				{ ...baseGuardState(), ptyActive: true },
				composer,
				document,
				window,
				opts,
			),
		).toBe(false);
		expect(
			focusComposerIfAllowed(
				{ ...baseGuardState(), hasBlockingOverlay: true },
				composer,
				document,
				window,
				opts,
			),
		).toBe(false);

		const dialog = document.createElement('div');
		dialog.setAttribute('role', 'dialog');
		document.body.appendChild(dialog);
		expect(
			focusComposerIfAllowed(
				baseGuardState(),
				composer,
				document,
				window,
				opts,
			),
		).toBe(false);
	});

	it('focuses Composer textarea when clicking Reply or Quote Selection even with active text selection', async () => {
		const msg = makeMsg({ body_md: 'Selectable reply target message' });
		const replyTo = ref<ChatMessage | undefined>(undefined);
		const composerRef = ref<{
			inputElement?: () => HTMLTextAreaElement | null;
		} | null>(null);

		const focusForReply = () => {
			void nextTick(() => {
				focusComposerForReply(
					baseGuardState(),
					composerRef.value?.inputElement?.() ?? null,
					document,
					window,
				);
			});
		};

		const Host = defineComponent({
			setup() {
				return () =>
					h('div', { class: 'manager' }, [
						h(MessageBubble, {
							message: msg,
							selectedText: 'Selectable',
							onReply: (m: ChatMessage) => {
								replyTo.value = m;
								focusForReply();
							},
							onQuoteSelection: () => {
								replyTo.value = msg;
								focusForReply();
							},
						}),
						h(Composer, {
							ref: composerRef,
							modelValue: '',
							replyTo: replyTo.value,
						}),
					]);
			},
		});

		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp(Host).use(i18n);
		app.mount(container);

		try {
			const textarea = container.querySelector(
				'.comp textarea',
			) as HTMLTextAreaElement;
			const focusSpy = jest.spyOn(textarea, 'focus');

			// Simulate active text selection on the message body
			const txt = container.querySelector('.txt')!;
			const range = document.createRange();
			range.setStart(txt.firstChild!, 0);
			range.setEnd(txt.firstChild!, 10);
			const sel = window.getSelection()!;
			sel.removeAllRanges();
			sel.addRange(range);

			// 1. Click whole-message Reply button
			const replyBtn = container.querySelector(
				'button[aria-label="Reply"]',
			) as HTMLButtonElement;
			replyBtn.click();
			await nextTick();
			await nextTick();

			expect(focusSpy).toHaveBeenCalledWith({ preventScroll: true });
			expect(document.activeElement).toBe(textarea);
			expect(window.getSelection()?.isCollapsed).toBe(true);

			// 2. Blur and simulate selection + Quote selection click
			textarea.blur();
			focusSpy.mockClear();
			const range2 = document.createRange();
			range2.setStart(txt.firstChild!, 0);
			range2.setEnd(txt.firstChild!, 10);
			sel.removeAllRanges();
			sel.addRange(range2);

			const quoteBtn = container.querySelector(
				'button[aria-label="Quote selection"]',
			) as HTMLButtonElement;
			quoteBtn.click();
			await nextTick();
			await nextTick();

			expect(focusSpy).toHaveBeenCalledWith({ preventScroll: true });
			expect(document.activeElement).toBe(textarea);
		} finally {
			app.unmount();
			container.remove();
		}
	});

	it('focuses Composer textarea after floating Reply popover adds a pending reply', async () => {
		const MessageList = loadComponent('MessageList');
		const msg = makeMsg({ body_md: 'Floating reply target message' });
		const composerRef = ref<{
			inputElement?: () => HTMLTextAreaElement | null;
		} | null>(null);
		const addedPayloads: unknown[] = [];

		const Host = defineComponent({
			setup() {
				return () =>
					h('div', { class: 'manager' }, [
						h(MessageList, {
							messages: [msg],
							roomKey: 'manager:mx_1',
							onAddPendingReply: (payload: unknown) => {
								addedPayloads.push(payload);
								void nextTick(() => {
									focusComposerIfAllowed(
										baseGuardState(),
										composerRef.value?.inputElement?.() ?? null,
										document,
										window,
										EXPLICIT_REPLY_FOCUS_OPTIONS,
									);
								});
							},
						}),
						h(Composer, {
							ref: composerRef,
							modelValue: '',
						}),
					]);
			},
		});

		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp(Host).use(i18n);
		app.mount(container);

		try {
			await nextTick();
			const textarea = container.querySelector(
				'.comp textarea',
			) as HTMLTextAreaElement;
			const focusSpy = jest.spyOn(textarea, 'focus');

			const txt = container.querySelector('.txt')!;
			const range = document.createRange();
			range.setStart(txt.firstChild!, 0);
			range.setEnd(txt.firstChild!, 14);
			range.getBoundingClientRect = () =>
				({
					top: 220,
					bottom: 240,
					left: 160,
					right: 320,
					width: 160,
					height: 20,
					x: 160,
					y: 220,
					toJSON: () => ({}),
				}) as DOMRect;
			const sel = window.getSelection()!;
			sel.removeAllRanges();
			sel.addRange(range);

			document.dispatchEvent(new Event('selectionchange'));
			await nextTick();

			const pillBtn = container.querySelector<HTMLButtonElement>(
				'.reply-float-pill .reply-pill-btn',
			);
			expect(pillBtn).not.toBeNull();
			pillBtn!.click();
			await nextTick();

			const popoverInput = container.querySelector<HTMLTextAreaElement>(
				'.reply-inline-popover .reply-popover-input',
			);
			expect(popoverInput).not.toBeNull();
			popoverInput!.value = 'Check this part';
			popoverInput!.dispatchEvent(new Event('input'));
			popoverInput!.dispatchEvent(
				new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }),
			);
			await nextTick();
			await nextTick();

			expect(addedPayloads).toHaveLength(1);
			expect(container.querySelector('.reply-inline-popover')).toBeNull();
			expect(focusSpy).toHaveBeenCalledWith({ preventScroll: true });
			expect(document.activeElement).toBe(textarea);
		} finally {
			app.unmount();
			container.remove();
		}
	});

	it('wires App.vue reply, quote-selection, and add-pending-reply handlers to focus composer', () => {
		const appSource = readFileSync(join(__dirname, '..', 'App.vue'), 'utf8');
		expect(appSource).toContain('@reply="onReplyMessage"');
		expect(appSource).toContain('@quote-selection="onQuoteSelection"');
		expect(appSource).toContain('@add-pending-reply="onAddPendingReply"');
		expect(appSource).toContain(
			'this.scheduleComposerFocus(EXPLICIT_REPLY_FOCUS_OPTIONS);',
		);
	});
});

describe('Click reply reference -> scroll & highlight original message', () => {
	const MessageList = loadComponent('MessageList');
	const MessageBubble = loadComponent('MessageBubble');

	beforeEach(() => {
		jest.useFakeTimers();
	});

	afterEach(() => {
		jest.useRealTimers();
		document.body.innerHTML = '';
		window.getSelection()?.removeAllRanges();
	});

	it('scrolls smoothly to original message and pulses highlight for ~1.6s on click and keyboard', async () => {
		const original = makeMsg({
			id: 'm_00000000000000000000000000000001',
			author: { kind: 'manager', id: 'mgr_1' },
			body_md: 'Original message body',
			ts_ms: 1700000000000,
		});
		const second = makeMsg({
			id: 'm_00000000000000000000000000000002',
			author: { kind: 'owner', id: 'owner_1' },
			body_md: 'Owner reply referencing original',
			reply_to: original.id,
			ts_ms: 1700000010000,
		});
		const third = makeMsg({
			id: 'm_00000000000000000000000000000003',
			author: { kind: 'manager', id: 'mgr_1' },
			body_md: 'Manager reply referencing owner reply',
			reply_to: second.id,
			ts_ms: 1700000020000,
		});

		const roomKeyRef = ref('manager:mx_1');
		const listRef = ref<{
			jumpToMessage?: (id: string) => boolean;
		} | null>(null);

		const Host = defineComponent({
			setup() {
				return () =>
					h('div', { class: 'manager' }, [
						h(MessageList, {
							ref: listRef,
							messages: [original, second, third],
							roomKey: roomKeyRef.value,
						}),
					]);
			},
		});

		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp(Host).use(i18n);
		app.mount(container);

		try {
			await nextTick();
			const originalEl = container.querySelector<HTMLElement>(
				`[data-mid="${original.id}"]`,
			)!;
			const secondEl = container.querySelector<HTMLElement>(
				`[data-mid="${second.id}"]`,
			)!;
			const thirdEl = container.querySelector<HTMLElement>(
				`[data-mid="${third.id}"]`,
			)!;

			const scrollOriginal = jest.fn();
			const scrollSecond = jest.fn();
			originalEl.scrollIntoView = scrollOriginal;
			secondEl.scrollIntoView = scrollSecond;

			// Owner bubble reply quote is clickable and accessible
			const ownerQuote = secondEl.querySelector<HTMLElement>('.qt')!;
			expect(ownerQuote.getAttribute('role')).toBe('button');
			expect(ownerQuote.getAttribute('tabindex')).toBe('0');
			expect(ownerQuote.getAttribute('aria-label')).toContain('Manager');

			ownerQuote.click();
			await nextTick();

			expect(scrollOriginal).toHaveBeenCalledWith({
				behavior: 'smooth',
				block: 'center',
			});
			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(true);

			// Highlight clears after 1600ms
			jest.advanceTimersByTime(1600);
			await nextTick();
			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(false);

			// Keyboard Enter on manager bubble reply quote scrolls to second message
			const mgrQuote = thirdEl.querySelector<HTMLElement>('.qt')!;
			mgrQuote.dispatchEvent(
				new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }),
			);
			await nextTick();

			expect(scrollSecond).toHaveBeenCalledWith({
				behavior: 'smooth',
				block: 'center',
			});
			expect(secondEl.classList.contains('reply-jump-highlight')).toBe(true);

			// Jumping to another message replaces the highlight cleanly
			ownerQuote.dispatchEvent(
				new KeyboardEvent('keydown', { key: ' ', bubbles: true }),
			);
			await nextTick();
			expect(secondEl.classList.contains('reply-jump-highlight')).toBe(false);
			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(true);

			// Switching rooms clears highlight immediately
			roomKeyRef.value = 'manager:mx_2';
			await nextTick();
			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(false);
		} finally {
			app.unmount();
			container.remove();
		}
	});

	it('respects prefers-reduced-motion when scrolling to replied message', async () => {
		const original = makeMsg({
			id: 'm_00000000000000000000000000000011',
			author: { kind: 'manager', id: 'mgr_1' },
			body_md: 'Original for reduced motion',
			ts_ms: 1700000000000,
		});
		const reply = makeMsg({
			id: 'm_00000000000000000000000000000012',
			author: { kind: 'owner', id: 'owner_1' },
			body_md: 'Reply for reduced motion',
			reply_to: original.id,
			ts_ms: 1700000010000,
		});

		const origMatchMedia = window.matchMedia;
		window.matchMedia = jest.fn().mockReturnValue({
			matches: true,
			media: '(prefers-reduced-motion: reduce)',
			addEventListener: jest.fn(),
			removeEventListener: jest.fn(),
		}) as unknown as typeof window.matchMedia;

		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp({
			render: () =>
				h('div', { class: 'manager' }, [
					h(MessageList, {
						messages: [original, reply],
						roomKey: 'manager:mx_1',
					}),
				]),
		}).use(i18n);
		app.mount(container);

		try {
			await nextTick();
			const originalEl = container.querySelector<HTMLElement>(
				`[data-mid="${original.id}"]`,
			)!;
			const scrollSpy = jest.fn();
			originalEl.scrollIntoView = scrollSpy;

			const quote = container.querySelector<HTMLElement>(
				`[data-mid="${reply.id}"] .qt`,
			)!;
			quote.click();
			await nextTick();

			expect(scrollSpy).toHaveBeenCalledWith({
				behavior: 'auto',
				block: 'center',
			});
			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(true);
		} finally {
			window.matchMedia = origMatchMedia;
			app.unmount();
			container.remove();
		}
	});

	it('cancels deferred same-target highlight cleanly on room switch or unmount', async () => {
		const original = makeMsg({
			id: 'm_00000000000000000000000000000021',
			author: { kind: 'manager', id: 'mgr_1' },
			body_md: 'Original for repeat click',
			ts_ms: 1700000000000,
		});
		const reply = makeMsg({
			id: 'm_00000000000000000000000000000022',
			author: { kind: 'owner', id: 'owner_1' },
			body_md: 'Reply for repeat click',
			reply_to: original.id,
			ts_ms: 1700000010000,
		});

		const roomKeyRef = ref('manager:mx_1');
		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp({
			setup() {
				return () =>
					h('div', { class: 'manager' }, [
						h(MessageList, {
							messages: [original, reply],
							roomKey: roomKeyRef.value,
						}),
					]);
			},
		}).use(i18n);
		app.mount(container);

		try {
			await nextTick();
			const originalEl = container.querySelector<HTMLElement>(
				`[data-mid="${original.id}"]`,
			)!;
			originalEl.scrollIntoView = jest.fn();
			const quote = container.querySelector<HTMLElement>(
				`[data-mid="${reply.id}"] .qt`,
			)!;

			// First click highlights, second click reapplies highlight and restarts the 1.6s timer
			quote.click();
			await nextTick();
			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(true);

			jest.advanceTimersByTime(1000);
			quote.click();
			await nextTick();
			await nextTick();
			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(true);

			// Still highlighted 1000ms after second click (total 2000ms > 1600ms from first click)
			jest.advanceTimersByTime(1000);
			await nextTick();
			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(true);

			// Clears 600ms later (1600ms after second click)
			jest.advanceTimersByTime(600);
			await nextTick();
			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(false);

			// Now verify cancellation on room switch
			quote.click();
			await nextTick();
			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(true);

			quote.click();
			roomKeyRef.value = 'manager:mx_2';
			await nextTick();
			await nextTick();

			expect(originalEl.classList.contains('reply-jump-highlight')).toBe(false);
			expect(jest.getTimerCount()).toBe(0);

			// Repeat click immediately followed by unmount leaves no timers
			quote.click();
			await nextTick();
			quote.click();
			app.unmount();
			await nextTick();
			await nextTick();
			expect(jest.getTimerCount()).toBe(0);
		} finally {
			container.remove();
		}
	});

	it('degrades gracefully when original message is not loaded, absent from DOM, or has no resolvable id', async () => {
		const original = makeMsg({
			id: 'm_00000000000000000000000000000008',
			author: { kind: 'manager', id: 'mgr_1' },
			body_md: 'Original that gets removed from DOM',
			ts_ms: 1700000000000,
		});
		const replyOnly = makeMsg({
			id: 'm_00000000000000000000000000000009',
			author: { kind: 'owner', id: 'owner_1' },
			body_md: 'Reply to an unloaded older message',
			reply_to: original.id,
			ts_ms: 1700000010000,
		});

		const listRef = ref<{
			jumpToMessage?: (id: string) => boolean;
		} | null>(null);

		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp({
			render: () =>
				h('div', { class: 'manager' }, [
					h(MessageList, {
						ref: listRef,
						messages: [original, replyOnly],
						roomKey: 'manager:mx_1',
					}),
				]),
		}).use(i18n);
		app.mount(container);

		try {
			await nextTick();
			// Remove target DOM node so reply quote has a valid ID but absent DOM target
			container.querySelector(`[data-mid="${original.id}"]`)?.remove();
			const qt = container.querySelector<HTMLElement>(
				`[data-mid="${replyOnly.id}"] .qt`,
			)!;
			expect(() => qt.click()).not.toThrow();
			await nextTick();
			expect(
				listRef.value?.jumpToMessage?.('m_00000000000000000000000000000000'),
			).toBe(false);
			expect(listRef.value?.jumpToMessage?.('')).toBe(false);
			expect(container.querySelector('.reply-jump-highlight')).toBeNull();
		} finally {
			app.unmount();
			container.remove();
		}

		// Non-clickable reply preview when replyTo has no id
		const onJump = jest.fn();
		const bubbleHost = document.createElement('div');
		document.body.appendChild(bubbleHost);
		const bubbleApp = createApp({
			render: () =>
				h(MessageBubble, {
					message: replyOnly,
					replyTo: makeMsg({ id: '', body_md: 'Unresolvable' }),
					onJumpToMessage: onJump,
				}),
		}).use(i18n);
		bubbleApp.mount(bubbleHost);

		try {
			await nextTick();
			const qt = bubbleHost.querySelector<HTMLElement>('.qt')!;
			expect(qt.getAttribute('role')).toBeNull();
			expect(qt.getAttribute('tabindex')).toBeNull();
			qt.click();
			expect(onJump).not.toHaveBeenCalled();
		} finally {
			bubbleApp.unmount();
			bubbleHost.remove();
		}
	});
});
