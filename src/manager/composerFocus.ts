export interface ComposerFocusGuardState {
	hasActiveRoom: boolean;
	ptyActive: boolean;
	searchOpen: boolean;
	readOnly: boolean;
	hasBlockingOverlay: boolean;
}

export const BLOCKING_OVERLAY_SELECTOR =
	'[role="dialog"], [aria-modal="true"], [role="menu"], dialog[open], [aria-haspopup][aria-expanded="true"]';

const hasOpenNativePopover = (doc: Document): boolean => {
	try {
		return doc.querySelector('[popover]:popover-open') !== null;
	} catch {
		return false;
	}
};

const hasOpenDropdownListbox = (doc: Document): boolean => {
	const listboxes = doc.querySelectorAll('[role="listbox"]');
	for (let i = 0; i < listboxes.length; i += 1) {
		const el = listboxes[i];
		if (el.classList.contains('sl') || el.closest('.comp')) {
			continue;
		}
		return true;
	}
	return false;
};

export const hasOpenOverlayInDom = (doc: Document): boolean =>
	doc.querySelector(BLOCKING_OVERLAY_SELECTOR) !== null ||
	hasOpenNativePopover(doc) ||
	hasOpenDropdownListbox(doc);

export const isEditableElement = (el: Element | null): boolean => {
	if (!el) return false;
	const tag = el.tagName?.toLowerCase();
	if (tag === 'input' || tag === 'textarea' || tag === 'select') {
		return true;
	}
	const htmlEl = el as HTMLElement;
	if (htmlEl.isContentEditable) return true;
	if (typeof htmlEl.closest === 'function') {
		const editable = htmlEl.closest('[contenteditable]');
		if (editable) {
			const attr = editable.getAttribute('contenteditable');
			if (attr !== null && attr.toLowerCase() !== 'false') {
				return true;
			}
		}
	}
	return false;
};

export const hasActiveTextSelection = (
	win: Window | null | undefined,
): boolean => {
	const sel = win?.getSelection?.();
	return Boolean(sel && sel.isCollapsed === false);
};

export const isFocusableComposerInput = (
	el: HTMLTextAreaElement | null | undefined,
): el is HTMLTextAreaElement => {
	if (!el) return false;
	if (!el.isConnected) return false;
	if (el.disabled || el.readOnly) return false;
	return true;
};

export interface ComposerFocusOptions {
	ignoreSelection?: boolean;
	ignoreActiveEditable?: boolean;
}

export const EXPLICIT_REPLY_FOCUS_OPTIONS: Readonly<ComposerFocusOptions> = {
	ignoreSelection: true,
	ignoreActiveEditable: true,
};

export const focusComposerForReply = (
	state: ComposerFocusGuardState,
	composerEl: HTMLTextAreaElement | null | undefined,
	doc: Document = document,
	win: Window | null = typeof window === 'undefined' ? null : window,
): boolean => {
	win?.getSelection?.()?.removeAllRanges();
	return focusComposerIfAllowed(
		state,
		composerEl,
		doc,
		win,
		EXPLICIT_REPLY_FOCUS_OPTIONS,
	);
};

export const shouldAutoFocusComposer = (
	state: ComposerFocusGuardState,
	composerEl: HTMLTextAreaElement | null | undefined,
	doc: Document = document,
	win: Window | null = typeof window === 'undefined' ? null : window,
	options?: ComposerFocusOptions,
): boolean => {
	if (
		!state.hasActiveRoom ||
		state.ptyActive ||
		state.searchOpen ||
		state.readOnly ||
		state.hasBlockingOverlay
	) {
		return false;
	}
	if (!isFocusableComposerInput(composerEl)) return false;
	if (hasOpenOverlayInDom(doc)) return false;
	if (!options?.ignoreSelection && hasActiveTextSelection(win)) return false;
	const active = doc.activeElement;
	if (active === composerEl) return false;
	if (!options?.ignoreActiveEditable && active && isEditableElement(active))
		return false;
	return true;
};

export const focusComposerIfAllowed = (
	state: ComposerFocusGuardState,
	composerEl: HTMLTextAreaElement | null | undefined,
	doc: Document = document,
	win: Window | null = typeof window === 'undefined' ? null : window,
	options?: ComposerFocusOptions,
): boolean => {
	if (!shouldAutoFocusComposer(state, composerEl, doc, win, options)) {
		return false;
	}
	composerEl!.focus({ preventScroll: true });
	return true;
};
