import { deadlineGuard, toAppLink } from '../appLinks';

describe('toAppLink', () => {
	it('maps task web links to themselves', () => {
		expect(toAppLink('https://tmgr.dev/tmgrdev/tasks/11604')).toBe(
			'https://tmgr.dev/tmgrdev/tasks/11604',
		);
	});

	it('maps other app paths to open urls', () => {
		expect(toAppLink('https://tmgr.dev/tmgrdev/TM/1227')).toBe(
			'tmgr://open?path=%2Ftmgrdev%2FTM%2F1227',
		);
		expect(toAppLink('https://tmgr.dev/tmgrdev/board/')).toBe(
			'tmgr://open?path=%2Ftmgrdev%2Fboard',
		);
		expect(toAppLink('https://tmgr.dev/tmgrdev/pages/slug?a=1#b')).toBe(
			'tmgr://open?path=%2Ftmgrdev%2Fpages%2Fslug',
		);
	});

	it.each([
		'tmgr://open?path=%2Fa%2Fb',
		'tmgr://task/w/1',
		'http://tmgr.dev/w/tasks/1',
		'https://tmgr.dev.evil.com/w/tasks/1',
		'https://www.tmgr.dev/w/tasks/1',
		'https://example.com/w/tasks/1',
		'https://tmgr.dev:8443/w/tasks/1',
		'https://user@tmgr.dev/w/tasks/1',
		'https://tmgr.dev/docs',
		'https://tmgr.dev/login',
		'https://tmgr.dev/',
		'https://tmgr.dev/a/b/c/d/e',
		'https://tmgr.dev/a//b',
		'https://tmgr.dev/a/b%20c',
		'not a url',
		'',
	])('rejects %s', (href) => {
		expect(toAppLink(href)).toBeNull();
	});
});

describe('deadlineGuard', () => {
	it('runs the function before the deadline', () => {
		const fn = jest.fn((a: number) => a + 1);
		expect(deadlineGuard(1000, () => 999)(fn)(1)).toBe(2);
		expect(fn).toHaveBeenCalledTimes(1);
	});

	it('throws without running the function after the deadline', () => {
		const fn = jest.fn();
		expect(() => deadlineGuard(1000, () => 1001)(fn)()).toThrow();
		expect(fn).not.toHaveBeenCalled();
	});

	it('never expires without a deadline', () => {
		const fn = jest.fn(() => 'ok');
		expect(deadlineGuard(null, () => Number.MAX_SAFE_INTEGER)(fn)()).toBe('ok');
		expect(deadlineGuard(undefined)(fn)()).toBe('ok');
	});
});
