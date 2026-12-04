export interface PttKeyEvent {
	key: string;
	code: string;
	ctrlKey: boolean;
	metaKey: boolean;
	altKey: boolean;
	shiftKey: boolean;
}

export const matchesPttHotkey = (hotkey: string, e: PttKeyEvent): boolean => {
	if (hotkey === 'F9') {
		return e.key === 'F9' && !e.ctrlKey && !e.metaKey && !e.altKey;
	}
	if (hotkey === 'Ctrl+Shift+Space') {
		return (
			e.code === 'Space' && e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey
		);
	}
	return (
		e.code === 'Space' && e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey
	);
};

export const isPttRelease = (
	hotkey: string,
	e: Pick<PttKeyEvent, 'key' | 'code'>,
): boolean =>
	(hotkey === 'F9' && e.key === 'F9') ||
	(hotkey !== 'F9' &&
		(e.code === 'Space' ||
			e.key === 'Alt' ||
			e.key === 'Control' ||
			e.key === 'Shift'));
