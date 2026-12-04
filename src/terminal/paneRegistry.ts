export interface PaneHandle {
	pasteText(text: string): boolean;
	focus(): void;
}

const panes = new Map<string, PaneHandle>();

export const registerPane = (leafId: string, handle: PaneHandle) => {
	panes.set(leafId, handle);
	return () => {
		if (panes.get(leafId) === handle) panes.delete(leafId);
	};
};

export const pasteIntoPane = (leafId: string, text: string): boolean =>
	panes.get(leafId)?.pasteText(text) ?? false;

export const focusPane = (leafId: string): boolean => {
	const pane = panes.get(leafId);
	pane?.focus();
	return !!pane;
};
