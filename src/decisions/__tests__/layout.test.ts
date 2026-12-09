import { readFileSync } from 'fs';
import { join } from 'path';
import {
	CANVAS_MARGIN,
	CONTENT_MIN,
	LAYOUT_KEY,
	clampWidth,
	loadLayout,
	nextKeyWidth,
	queueMax,
	rightMax,
	saveLayout,
} from '../layout';

const read = (name: string): string =>
	readFileSync(join(__dirname, '..', name), 'utf8');

const memory = () => {
	const data: Record<string, string> = {};
	return {
		getItem: (k: string) => data[k] ?? null,
		setItem: (k: string, v: string) => {
			data[k] = v;
		},
	};
};

describe('layout widths', () => {
	it('clamps to min and max', () => {
		expect(clampWidth(100, 200, 480)).toBe(200);
		expect(clampWidth(900, 200, 480)).toBe(480);
		expect(clampWidth(300.4, 200, 480)).toBe(300);
		expect(clampWidth(NaN, 200, 480)).toBe(200);
	});

	it('never lets max drop below min', () => {
		expect(clampWidth(300, 200, 50)).toBe(200);
	});

	it('keeps the content column at its minimum', () => {
		expect(queueMax(1200, 400)).toBe(1200 - CANVAS_MARGIN - CONTENT_MIN - 400);
		expect(rightMax(900)).toBe(900 - CONTENT_MIN);
	});

	it('persists and restores', () => {
		const storage = memory();
		saveLayout(storage, { queue: 300, right: 450 });
		expect(loadLayout(storage)).toEqual({ queue: 300, right: 450 });
		expect(storage.getItem(LAYOUT_KEY)).toContain('300');
	});

	it('ignores corrupt or invalid stored data', () => {
		const bad = (value: string) => ({ getItem: () => value });
		expect(loadLayout(bad('not json'))).toEqual({});
		expect(loadLayout(bad('[1]'))).toEqual({});
		expect(loadLayout(bad('{"queue":"x","right":-5}'))).toEqual({});
	});

	it('survives throwing storage', () => {
		const throwing = {
			getItem: () => {
				throw new Error('denied');
			},
			setItem: () => {
				throw new Error('denied');
			},
		};
		expect(loadLayout(throwing)).toEqual({});
		expect(() => saveLayout(throwing, { queue: 1 })).not.toThrow();
	});

	it('arrow keys step, shift steps bigger, invert flips', () => {
		expect(nextKeyWidth('ArrowRight', false, 300, false)).toBe(316);
		expect(nextKeyWidth('ArrowLeft', true, 300, false)).toBe(236);
		expect(nextKeyWidth('ArrowLeft', false, 300, true)).toBe(316);
		expect(nextKeyWidth('Enter', false, 300, false)).toBeNull();
	});
});

describe('layout wiring', () => {
	const app = read('components/App.vue');
	const handle = read('components/ResizeHandle.vue');
	const css = read('decisions.css');

	it('has handles for queue and right column that reset on double click', () => {
		expect(app).toContain('@reset="resetColumn(\'queue\')"');
		expect(app).toContain('@reset="resetColumn(\'right\')"');
		expect(handle).toContain('role="separator"');
		expect(handle).toContain('tabindex="0"');
		expect(handle).toContain('@dblclick="$emit(\'reset\')"');
	});

	it('applies widths through css variables with a clamp', () => {
		expect(css).toContain('var(--queue-w, 272px)');
		expect(css).toMatch(/clamp\(320px, var\(--right-w, 40%\)/);
	});

	it('pins card and right pane to their own grid cells', () => {
		expect(css).toMatch(/\.canvas > \.card \{\s*grid-area: 1 \/ 1;/);
		expect(css).toMatch(/\.canvas > \.right \{\s*grid-area: 1 \/ 2;/);
	});

	it('re-measures when the selected card changes', () => {
		expect(app).toMatch(
			/'current\.id'\(\) \{\s*this\.\$nextTick\(this\.measure\)/,
		);
	});

	it('imports the handle component', () => {
		expect(app).toContain("import ResizeHandle from './ResizeHandle.vue'");
	});

	it('persists every change', () => {
		expect(app).toMatch(/saveStoredLayout\(next\)/);
		expect(app).toContain('loadStoredLayout()');
	});
});
