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
