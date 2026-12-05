import { desktopWindowLabel, isDesktopApp } from '@/utils/desktop';

export type Rgb = [number, number, number];

export const parseCssRgb = (value: string): Rgb | null => {
	const m = value.match(
		/^rgba?\(\s*(\d+(?:\.\d+)?)[\s,]+(\d+(?:\.\d+)?)[\s,]+(\d+(?:\.\d+)?)(?:\s*[,/]\s*(\d*\.?\d+%?))?\s*\)$/i,
	);
	if (!m) return null;
	const alpha =
		m[4] === undefined ? 1 : parseFloat(m[4]) / (m[4].endsWith('%') ? 100 : 1);
	if (!(alpha > 0)) return null;
	const [r, g, b] = [m[1], m[2], m[3]].map((n) =>
		Math.min(255, Math.round(Number(n))),
	);
	return [r, g, b];
};

const viaCanvas = (doc: Document, value: string): Rgb | null => {
	try {
		const ctx = doc.createElement('canvas').getContext('2d');
		if (!ctx) return null;
		ctx.fillStyle = '#000';
		ctx.fillStyle = value;
		ctx.clearRect(0, 0, 1, 1);
		ctx.fillRect(0, 0, 1, 1);
		const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
		return a === 255 ? [r, g, b] : null;
	} catch {
		return null;
	}
};

export const resolveBackground = (doc: Document): Rgb | null => {
	const view = doc.defaultView;
	if (!view) return null;
	for (const el of [doc.body, doc.documentElement]) {
		if (!el) continue;
		const value = view.getComputedStyle(el).backgroundColor;
		const rgb = parseCssRgb(value) ?? (value ? viaCanvas(doc, value) : null);
		if (rgb) return rgb;
	}
	return null;
};

export const reportScreenBackground = (
	doc: Document = document,
	dark = false,
): void => {
	const rgb = resolveBackground(doc);
	if (!rgb) return;
	try {
		localStorage.setItem('tmgr.screenBg', `rgb(${rgb.join(',')})`);
		localStorage.setItem('tmgr.screenDark', dark ? '1' : '0');
	} catch {}
	if (!isDesktopApp() || desktopWindowLabel() !== 'main') return;
	void import('@tauri-apps/api/core')
		.then(({ invoke }) =>
			invoke('screens_set_background', { r: rgb[0], g: rgb[1], b: rgb[2] }),
		)
		.catch(() => {});
};
