import {
	isPttRelease,
	matchesPttHotkey,
	type PttKeyEvent,
} from '../stt/pttHotkey';

const ev = (over: Partial<PttKeyEvent>): PttKeyEvent => ({
	key: '',
	code: '',
	ctrlKey: false,
	metaKey: false,
	altKey: false,
	shiftKey: false,
	...over,
});

describe('ptt hotkey matcher', () => {
	it('matches Alt+Space as the default', () => {
		const e = ev({ code: 'Space', key: ' ', altKey: true });
		expect(matchesPttHotkey('Alt+Space', e)).toBe(true);
		expect(matchesPttHotkey('anything-else', e)).toBe(true);
		expect(matchesPttHotkey('Alt+Space', { ...e, shiftKey: true })).toBe(false);
		expect(matchesPttHotkey('Alt+Space', ev({ code: 'Space' }))).toBe(false);
	});

	it('matches Ctrl+Shift+Space exactly', () => {
		const e = ev({ code: 'Space', ctrlKey: true, shiftKey: true });
		expect(matchesPttHotkey('Ctrl+Shift+Space', e)).toBe(true);
		expect(matchesPttHotkey('Ctrl+Shift+Space', { ...e, altKey: true })).toBe(
			false,
		);
		expect(matchesPttHotkey('Alt+Space', e)).toBe(false);
	});

	it('matches bare F9 only', () => {
		expect(matchesPttHotkey('F9', ev({ key: 'F9' }))).toBe(true);
		expect(matchesPttHotkey('F9', ev({ key: 'F9', ctrlKey: true }))).toBe(
			false,
		);
		expect(matchesPttHotkey('F9', ev({ key: 'F8' }))).toBe(false);
	});

	it('releases on the space or modifier keyup', () => {
		expect(isPttRelease('Alt+Space', { key: ' ', code: 'Space' })).toBe(true);
		expect(isPttRelease('Alt+Space', { key: 'Alt', code: 'AltLeft' })).toBe(
			true,
		);
		expect(isPttRelease('Alt+Space', { key: 'a', code: 'KeyA' })).toBe(false);
		expect(isPttRelease('F9', { key: 'F9', code: 'F9' })).toBe(true);
		expect(isPttRelease('F9', { key: 'Alt', code: 'AltLeft' })).toBe(false);
	});
});
