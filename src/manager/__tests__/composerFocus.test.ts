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
	watch,
	type Component,
} from 'vue';
import { createI18n } from 'vue-i18n';
import managerEn from '../../locales/en/manager.json';
import {
	focusComposerIfAllowed,
	hasActiveTextSelection,
	hasOpenOverlayInDom,
	isEditableElement,
	shouldAutoFocusComposer,
	type ComposerFocusGuardState,
} from '../composerFocus';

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
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager: managerEn } },
});

const baseState = (): ComposerFocusGuardState => ({
	hasActiveRoom: true,
	ptyActive: false,
	searchOpen: false,
	readOnly: false,
	hasBlockingOverlay: false,
});

describe('composerFocus guards', () => {
	afterEach(() => {
		document.body.innerHTML = '';
		window.getSelection()?.removeAllRanges();
	});

	it('focuses composer with preventScroll when all guards pass', () => {
		const textarea = document.createElement('textarea');
		document.body.appendChild(textarea);
		const focusSpy = jest.spyOn(textarea, 'focus');

		const focused = focusComposerIfAllowed(baseState(), textarea);

		expect(focused).toBe(true);
		expect(focusSpy).toHaveBeenCalledWith({ preventScroll: true });
		expect(document.activeElement).toBe(textarea);
	});

	it('moves focus from a sidebar room button to the composer', () => {
		const roomButton = document.createElement('button');
		const textarea = document.createElement('textarea');
		document.body.append(roomButton, textarea);
		roomButton.focus();

		const focused = focusComposerIfAllowed(baseState(), textarea);

		expect(focused).toBe(true);
		expect(document.activeElement).toBe(textarea);
	});

	it('does not re-focus when composer is already focused', () => {
		const textarea = document.createElement('textarea');
		document.body.appendChild(textarea);
		textarea.focus();
		const focusSpy = jest.spyOn(textarea, 'focus');

		const focused = focusComposerIfAllowed(baseState(), textarea);

		expect(focused).toBe(false);
		expect(focusSpy).not.toHaveBeenCalled();
	});

	it('does not steal focus when PTY view, search, readOnly, or state overlay is active', () => {
		const textarea = document.createElement('textarea');
		document.body.appendChild(textarea);

		expect(
			shouldAutoFocusComposer(
				{ ...baseState(), hasActiveRoom: false },
				textarea,
			),
		).toBe(false);
		expect(
			shouldAutoFocusComposer({ ...baseState(), ptyActive: true }, textarea),
		).toBe(false);
		expect(
			shouldAutoFocusComposer({ ...baseState(), searchOpen: true }, textarea),
		).toBe(false);
		expect(
			shouldAutoFocusComposer({ ...baseState(), readOnly: true }, textarea),
		).toBe(false);
		expect(
			shouldAutoFocusComposer(
				{ ...baseState(), hasBlockingOverlay: true },
				textarea,
			),
		).toBe(false);
	});

	it('does not focus when composer is unmounted, disabled, or readOnly', () => {
		const detached = document.createElement('textarea');
		expect(shouldAutoFocusComposer(baseState(), detached)).toBe(false);
		expect(shouldAutoFocusComposer(baseState(), null)).toBe(false);

		const disabled = document.createElement('textarea');
		disabled.disabled = true;
		document.body.appendChild(disabled);
		expect(shouldAutoFocusComposer(baseState(), disabled)).toBe(false);

		const ro = document.createElement('textarea');
		ro.readOnly = true;
		document.body.appendChild(ro);
		expect(shouldAutoFocusComposer(baseState(), ro)).toBe(false);
	});

	it('does not steal focus when any dialog, modal, menu, popover, or dropdown listbox is open in the DOM', () => {
		const textarea = document.createElement('textarea');
		document.body.appendChild(textarea);

		for (const setup of [
			() => {
				const d = document.createElement('div');
				d.setAttribute('role', 'dialog');
				return d;
			},
			() => {
				const d = document.createElement('div');
				d.setAttribute('aria-modal', 'true');
				return d;
			},
			() => {
				const m = document.createElement('div');
				m.setAttribute('role', 'menu');
				return m;
			},
			() => {
				const d = document.createElement('dialog');
				d.setAttribute('open', '');
				return d;
			},
			() => {
				const btn = document.createElement('button');
				btn.setAttribute('aria-haspopup', 'listbox');
				btn.setAttribute('aria-expanded', 'true');
				return btn;
			},
			() => {
				const lb = document.createElement('div');
				lb.setAttribute('role', 'listbox');
				return lb;
			},
		]) {
			const overlay = setup();
			document.body.appendChild(overlay);
			expect(hasOpenOverlayInDom(document)).toBe(true);
			expect(focusComposerIfAllowed(baseState(), textarea)).toBe(false);
			overlay.remove();
		}

		// Native [popover]:popover-open check (mocked for jsdom where :popover-open may not be supported)
		const origQuerySelector = document.querySelector.bind(document);
		const popStub = document.createElement('div');
		const qsSpy = jest
			.spyOn(document, 'querySelector')
			.mockImplementation((sel: string) =>
				sel === '[popover]:popover-open' ? popStub : origQuerySelector(sel),
			);
		expect(hasOpenOverlayInDom(document)).toBe(true);
		expect(focusComposerIfAllowed(baseState(), textarea)).toBe(false);
		qsSpy.mockRestore();

		// Permanent sidebar ChatList (.sl) and composer SlashMenu (.comp) listboxes must NOT block focus
		const chatList = document.createElement('div');
		chatList.className = 'sl';
		chatList.setAttribute('role', 'listbox');
		const compWrap = document.createElement('div');
		compWrap.className = 'comp';
		const slashMenu = document.createElement('div');
		slashMenu.setAttribute('role', 'listbox');
		compWrap.appendChild(slashMenu);
		document.body.append(chatList, compWrap);

		expect(hasOpenOverlayInDom(document)).toBe(false);
		expect(focusComposerIfAllowed(baseState(), textarea)).toBe(true);
	});

	it('does not steal focus from sidebar search, rename input, textarea, select, or contenteditable', () => {
		const composer = document.createElement('textarea');
		document.body.appendChild(composer);

		const searchInput = document.createElement('input');
		searchInput.type = 'search';
		document.body.appendChild(searchInput);
		searchInput.focus();
		expect(isEditableElement(searchInput)).toBe(true);
		expect(focusComposerIfAllowed(baseState(), composer)).toBe(false);
		expect(document.activeElement).toBe(searchInput);

		const otherTextarea = document.createElement('textarea');
		document.body.appendChild(otherTextarea);
		otherTextarea.focus();
		expect(focusComposerIfAllowed(baseState(), composer)).toBe(false);
		expect(document.activeElement).toBe(otherTextarea);

		const select = document.createElement('select');
		document.body.appendChild(select);
		select.focus();
		expect(focusComposerIfAllowed(baseState(), composer)).toBe(false);

		const editor = document.createElement('div');
		editor.setAttribute('contenteditable', 'true');
		editor.tabIndex = 0;
		document.body.appendChild(editor);
		editor.focus();
		expect(isEditableElement(editor)).toBe(true);
		expect(focusComposerIfAllowed(baseState(), composer)).toBe(false);

		const nonEditable = document.createElement('div');
		nonEditable.setAttribute('contenteditable', 'false');
		nonEditable.tabIndex = 0;
		document.body.appendChild(nonEditable);
		nonEditable.focus();
		expect(isEditableElement(nonEditable)).toBe(false);
		expect(focusComposerIfAllowed(baseState(), composer)).toBe(true);
	});

	it('does not steal focus when user has an active non-collapsed text selection on a message bubble', () => {
		const bubble = document.createElement('p');
		bubble.textContent = 'Selectable agent reply text';
		const composer = document.createElement('textarea');
		document.body.append(bubble, composer);

		const range = document.createRange();
		range.setStart(bubble.firstChild!, 0);
		range.setEnd(bubble.firstChild!, 10);
		const selection = window.getSelection()!;
		selection.removeAllRanges();
		selection.addRange(range);

		expect(hasActiveTextSelection(window)).toBe(true);
		expect(focusComposerIfAllowed(baseState(), composer)).toBe(false);
		expect(document.activeElement).not.toBe(composer);
		expect(window.getSelection()?.isCollapsed).toBe(false);
	});
});

describe('ManagerComposer auto-focus integration', () => {
	const Composer = loadComponent('Composer');

	afterEach(() => {
		document.body.innerHTML = '';
		window.getSelection()?.removeAllRanges();
	});

	const mountHost = () => {
		const activeRoomId = ref<string | null>('session:mac:a');
		const showPty = ref(false);
		const readOnly = ref(false);
		const disabled = ref(false);
		const modalOpen = ref(false);
		const searchOpen = ref(false);
		const composerRef = ref<{
			inputElement?: () => HTMLTextAreaElement | null;
		} | null>(null);

		const scheduleFocus = () => {
			void nextTick(() => {
				focusComposerIfAllowed(
					{
						hasActiveRoom: Boolean(activeRoomId.value),
						ptyActive: showPty.value,
						searchOpen: searchOpen.value,
						readOnly: readOnly.value,
						hasBlockingOverlay: modalOpen.value,
					},
					composerRef.value?.inputElement?.() ?? null,
				);
			});
		};

		const onFocus = () => scheduleFocus();
		const onVis = () => {
			if (!document.hidden) scheduleFocus();
		};
		window.addEventListener('focus', onFocus);
		document.addEventListener('visibilitychange', onVis);

		const Host = defineComponent({
			setup() {
				watch(activeRoomId, (next) => {
					if (next) scheduleFocus();
				});
				watch(showPty, (next, prev) => {
					if (prev && !next) scheduleFocus();
				});

				return () =>
					h('div', { class: 'manager' }, [
						h('input', {
							class: 'sidebar-search',
							type: 'search',
							placeholder: 'Search messages',
						}),
						h('p', { class: 'msg-bubble' }, 'Copyable message text'),
						showPty.value
							? h('textarea', { class: 'xterm-helper-textarea' })
							: h(Composer, {
									ref: composerRef,
									modelValue: '',
									readOnly: readOnly.value,
									disabled: disabled.value,
								}),
						modalOpen.value
							? h('div', { role: 'dialog', 'aria-modal': 'true' }, [
									h('input', { class: 'modal-input' }),
								])
							: null,
					]);
			},
		});

		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp(Host).use(i18n);
		app.mount(container);

		const getComposerTextarea = () =>
			container.querySelector('.comp textarea') as HTMLTextAreaElement | null;

		return {
			container,
			activeRoomId,
			showPty,
			readOnly,
			disabled,
			modalOpen,
			searchOpen,
			getComposerTextarea,
			unmount: () => {
				window.removeEventListener('focus', onFocus);
				document.removeEventListener('visibilitychange', onVis);
				app.unmount();
				container.remove();
			},
		};
	};

	it('focuses composer on window focus, room switch (including writable plugin room), and PTY -> Chat toggle', async () => {
		const host = mountHost();
		try {
			const textarea = host.getComposerTextarea()!;
			const focusSpy = jest.spyOn(textarea, 'focus');

			window.dispatchEvent(new Event('focus'));
			await nextTick();
			expect(focusSpy).toHaveBeenCalledWith({ preventScroll: true });
			expect(document.activeElement).toBe(textarea);

			textarea.blur();
			expect(document.activeElement).not.toBe(textarea);

			host.activeRoomId.value = 'plugin:telegram:chat-1';
			await nextTick();
			await nextTick();
			expect(document.activeElement).toBe(textarea);

			host.showPty.value = true;
			await nextTick();
			expect(host.getComposerTextarea()).toBeNull();

			host.showPty.value = false;
			await nextTick();
			await nextTick();
			const remounted = host.getComposerTextarea()!;
			expect(document.activeElement).toBe(remounted);
		} finally {
			host.unmount();
		}
	});

	it('does not steal focus when PTY is active, modal is open, sidebar search is focused, or text is selected', async () => {
		const host = mountHost();
		try {
			const searchInput = host.container.querySelector(
				'.sidebar-search',
			) as HTMLInputElement;
			searchInput.focus();
			window.dispatchEvent(new Event('focus'));
			await nextTick();
			expect(document.activeElement).toBe(searchInput);

			searchInput.blur();
			host.modalOpen.value = true;
			await nextTick();
			const modalInput = host.container.querySelector(
				'.modal-input',
			) as HTMLInputElement;
			modalInput.focus();
			window.dispatchEvent(new Event('focus'));
			await nextTick();
			expect(document.activeElement).toBe(modalInput);

			host.modalOpen.value = false;
			await nextTick();

			const bubble = host.container.querySelector('.msg-bubble')!;
			const range = document.createRange();
			range.setStart(bubble.firstChild!, 0);
			range.setEnd(bubble.firstChild!, 8);
			const sel = window.getSelection()!;
			sel.removeAllRanges();
			sel.addRange(range);
			window.dispatchEvent(new Event('focus'));
			await nextTick();
			expect(document.activeElement).not.toBe(host.getComposerTextarea());
			sel.removeAllRanges();

			host.showPty.value = true;
			await nextTick();
			const ptyInput = host.container.querySelector(
				'.xterm-helper-textarea',
			) as HTMLTextAreaElement;
			ptyInput.focus();
			window.dispatchEvent(new Event('focus'));
			await nextTick();
			expect(document.activeElement).toBe(ptyInput);

			host.showPty.value = false;
			host.readOnly.value = true;
			await nextTick();
			host.activeRoomId.value = 'plugin:readonly:1';
			await nextTick();
			await nextTick();
			expect(host.getComposerTextarea()).toBeNull();
		} finally {
			host.unmount();
		}
	});
});

describe('Manager App.vue auto-focus wiring', () => {
	const appSource = readFileSync(join(__dirname, '..', 'App.vue'), 'utf8');

	it('wires focusComposerIfAllowed across window focus, visibilitychange, Tauri focus, room change, and PTY toggle', () => {
		expect(appSource).toMatch(
			/import\s*\{[\s\S]*?focusComposerIfAllowed[\s\S]*?\}\s*from\s*'\.\/composerFocus';/,
		);
		expect(appSource).toContain('scheduleComposerFocus()');
		expect(appSource).toContain('onFocusChanged');
		expect(appSource).toContain('this.unlistenWindowFocus?.()');
		expect(appSource).toContain('showPty(next: boolean, prev: boolean)');
		expect(appSource).toContain('hasBlockingOverlay(): boolean');
	});
});
