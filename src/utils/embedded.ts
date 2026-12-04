export const isEmbedded = (
	win:
		(Window & { __TMGR_EMBEDDED__?: unknown }) | undefined = typeof window ===
	'undefined'
		? undefined
		: window,
): boolean => {
	if (!win) return false;
	if (win.__TMGR_EMBEDDED__ === true) return true;
	try {
		return new URLSearchParams(win.location.search).get('embedded') === '1';
	} catch {
		return false;
	}
};

export const applyEmbeddedClass = (
	root: Pick<Element, 'classList'> | null = typeof document === 'undefined'
		? null
		: document.documentElement,
	embedded: boolean = isEmbedded(),
): boolean => {
	if (embedded) root?.classList.add('embedded');
	return embedded;
};

const DRAG_ATTR = 'data-tauri-drag-region';

export const disableDragRegions = (
	root: ParentNode | null = typeof document === 'undefined' ? null : document,
	embedded: boolean = isEmbedded(),
): boolean => {
	if (!embedded || !root) return false;
	const strip = (scope: ParentNode) =>
		scope
			.querySelectorAll(`[${DRAG_ATTR}]`)
			.forEach((el) => el.removeAttribute(DRAG_ATTR));
	strip(root);
	if (typeof MutationObserver === 'undefined') return true;
	new MutationObserver((records) => {
		for (const record of records) {
			if (record.type === 'attributes') {
				(record.target as Element).removeAttribute(DRAG_ATTR);
			}
			record.addedNodes.forEach((node) => {
				if (node.nodeType !== 1) return;
				const el = node as Element;
				el.removeAttribute(DRAG_ATTR);
				strip(el);
			});
		}
	}).observe(root as Node, {
		subtree: true,
		childList: true,
		attributes: true,
		attributeFilter: [DRAG_ATTR],
	});
	return true;
};
