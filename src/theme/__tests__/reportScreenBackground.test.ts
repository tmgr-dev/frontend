import { parseCssRgb } from '../reportScreenBackground';

describe('parseCssRgb', () => {
	it('parses rgb and rgba computed colors', () => {
		expect(parseCssRgb('rgb(17, 24, 39)')).toEqual([17, 24, 39]);
		expect(parseCssRgb('rgba(255, 255, 255, 1)')).toEqual([255, 255, 255]);
		expect(parseCssRgb('rgb(0 0 0 / 50%)')).toEqual([0, 0, 0]);
	});

	it('rejects fully transparent colors', () => {
		expect(parseCssRgb('rgba(0, 0, 0, 0)')).toBeNull();
		expect(parseCssRgb('rgb(0 0 0 / 0%)')).toBeNull();
	});

	it('rejects non-rgb values', () => {
		expect(parseCssRgb('transparent')).toBeNull();
		expect(parseCssRgb('')).toBeNull();
	});
});
