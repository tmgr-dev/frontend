/** @jest-environment jsdom */
import {
	applyEmbeddedClass,
	disableDragRegions,
	isEmbedded,
} from '../embedded';

const win = (search: string, flag?: unknown) =>
	({ location: { search }, __TMGR_EMBEDDED__: flag }) as any;

describe('isEmbedded', () => {
	it('is true for the injected flag', () => {
		expect(isEmbedded(win('', true))).toBe(true);
	});
	it('is true for embedded=1 in the URL', () => {
		expect(isEmbedded(win('?embedded=1'))).toBe(true);
	});
	it('is false otherwise', () => {
		expect(isEmbedded(win(''))).toBe(false);
		expect(isEmbedded(win('?embedded=0'))).toBe(false);
		expect(isEmbedded(win('', 'yes'))).toBe(false);
		expect(isEmbedded(undefined)).toBe(false);
	});
});

describe('applyEmbeddedClass', () => {
	it('adds the class only when embedded', () => {
		const root = document.createElement('html');
		expect(applyEmbeddedClass(root, false)).toBe(false);
		expect(root.classList.contains('embedded')).toBe(false);
		expect(applyEmbeddedClass(root, true)).toBe(true);
		expect(root.classList.contains('embedded')).toBe(true);
	});
});

describe('disableDragRegions', () => {
	it('leaves a standalone page alone', () => {
		const root = document.createElement('div');
		root.innerHTML = '<b data-tauri-drag-region></b>';
		expect(disableDragRegions(root, false)).toBe(false);
		expect(root.querySelector('[data-tauri-drag-region]')).not.toBeNull();
	});
	it('strips existing and later added drag regions when embedded', async () => {
		const root = document.createElement('div');
		root.innerHTML = '<b data-tauri-drag-region></b>';
		expect(disableDragRegions(root, true)).toBe(true);
		expect(root.querySelector('[data-tauri-drag-region]')).toBeNull();
		const late = document.createElement('div');
		late.innerHTML = '<i data-tauri-drag-region></i>';
		late.setAttribute('data-tauri-drag-region', '');
		root.appendChild(late);
		await Promise.resolve();
		expect(root.querySelector('[data-tauri-drag-region]')).toBeNull();
	});
});
