/** @jest-environment jsdom */
import { applyEmbeddedClass, isEmbedded } from '../embedded';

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
