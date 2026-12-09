export const LAYOUT_KEY = 'decisions.layout.v1';

export type ColumnId = 'queue' | 'right';

export type Layout = Partial<Record<ColumnId, number>>;

export const QUEUE_DEFAULT = 272;
export const QUEUE_MIN = 200;
export const CONTENT_MIN = 360;
export const RIGHT_MIN = 320;
export const CANVAS_MARGIN = 8;

export const clampWidth = (value: number, min: number, max: number): number =>
	Math.round(
		Math.max(
			min,
			Math.min(Number.isFinite(value) ? value : min, Math.max(min, max)),
		),
	);

export const queueMax = (shellWidth: number, rightWidth: number): number =>
	shellWidth - CANVAS_MARGIN - CONTENT_MIN - rightWidth;

export const rightMax = (canvasWidth: number): number =>
	canvasWidth - CONTENT_MIN;

export const nextKeyWidth = (
	key: string,
	shift: boolean,
	current: number,
	invert: boolean,
): number | null => {
	const step = shift ? 64 : 16;
	if (key === 'ArrowLeft') return current + (invert ? step : -step);
	if (key === 'ArrowRight') return current + (invert ? -step : step);
	return null;
};

export const loadLayout = (storage: Pick<Storage, 'getItem'>): Layout => {
	try {
		const parsed: unknown = JSON.parse(storage.getItem(LAYOUT_KEY) ?? '{}');
		if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
			return {};
		}
		const result: Layout = {};
		for (const id of ['queue', 'right'] as ColumnId[]) {
			const value = (parsed as Record<string, unknown>)[id];
			if (typeof value === 'number' && Number.isFinite(value) && value > 0) {
				result[id] = value;
			}
		}
		return result;
	} catch {
		return {};
	}
};

export const saveLayout = (
	storage: Pick<Storage, 'setItem'>,
	layout: Layout,
): void => {
	try {
		storage.setItem(LAYOUT_KEY, JSON.stringify(layout));
	} catch {
		/* storage unavailable */
	}
};

export const loadStoredLayout = (): Layout => {
	try {
		return loadLayout(window.localStorage);
	} catch {
		return {};
	}
};

export const saveStoredLayout = (layout: Layout): void => {
	try {
		saveLayout(window.localStorage, layout);
	} catch {
		/* storage unavailable */
	}
};
