export interface PaneHandle {
	pasteText(text: string): boolean;
	focus(): void;
	openAiCommand?: () => boolean;
	clearTerminal?: () => boolean;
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

export const openAiCommandInPane = (leafId: string): boolean =>
	panes.get(leafId)?.openAiCommand?.() ?? false;

export const clearTerminalInPane = (leafId: string): boolean =>
	panes.get(leafId)?.clearTerminal?.() ?? false;
