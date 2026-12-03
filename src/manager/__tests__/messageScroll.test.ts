import { nextAutoScrollSpeed, planMessageScroll } from '../messageScroll';

const base = { clientHeight: 400, scrollHeight: 3000 };

describe('planMessageScroll next', () => {
	const tops = [0, 300, 1300, 1500];

	it('jumps to the next message top when the current one fits', () => {
		expect(
			planMessageScroll({ ...base, direction: 'next', scrollTop: 0, tops }),
		).toBe(300);
	});

	it('scrolls inside a message taller than the viewport first', () => {
		expect(
			planMessageScroll({ ...base, direction: 'next', scrollTop: 300, tops }),
		).toBe(640);
	});

	it('stops at the end of a tall message, then moves to the next top', () => {
		expect(
			planMessageScroll({ ...base, direction: 'next', scrollTop: 640, tops }),
		).toBe(900);
		expect(
			planMessageScroll({ ...base, direction: 'next', scrollTop: 900, tops }),
		).toBe(1300);
	});

	it('clamps to the bottom after the last message', () => {
		expect(
			planMessageScroll({ ...base, direction: 'next', scrollTop: 2600, tops }),
		).toBe(2600);
		expect(
			planMessageScroll({ ...base, direction: 'next', scrollTop: 1500, tops }),
		).toBe(1840);
	});

	it('returns null without messages', () => {
		expect(
			planMessageScroll({ ...base, direction: 'next', scrollTop: 0, tops: [] }),
		).toBeNull();
	});
});

describe('planMessageScroll prev', () => {
	const tops = [0, 300, 1300, 1500];

	it('scrolls up inside a tall message before leaving it', () => {
		expect(
			planMessageScroll({ ...base, direction: 'prev', scrollTop: 900, tops }),
		).toBe(560);
		expect(
			planMessageScroll({ ...base, direction: 'prev', scrollTop: 560, tops }),
		).toBe(300);
	});

	it('goes to the previous message top from a message top', () => {
		expect(
			planMessageScroll({ ...base, direction: 'prev', scrollTop: 300, tops }),
		).toBe(0);
		expect(
			planMessageScroll({ ...base, direction: 'prev', scrollTop: 1500, tops }),
		).toBe(1300);
	});

	it('reaches the very top from the first message', () => {
		expect(
			planMessageScroll({
				...base,
				direction: 'prev',
				scrollTop: 47,
				tops: [47, 300],
			}),
		).toBe(0);
	});

	it('moves to the top of a message that fits in one step', () => {
		expect(
			planMessageScroll({
				...base,
				direction: 'prev',
				scrollTop: 680,
				tops: [0, 300, 900],
			}),
		).toBe(300);
	});

	it('stays at the first message', () => {
		expect(
			planMessageScroll({ ...base, direction: 'prev', scrollTop: 0, tops }),
		).toBe(0);
	});
});

describe('nextAutoScrollSpeed', () => {
	it('scales relatively and clamps to 8..120', () => {
		expect(nextAutoScrollSpeed(20, 1)).toBeCloseTo(28);
		expect(nextAutoScrollSpeed(20, -1)).toBeCloseTo(14.29, 1);
		expect(nextAutoScrollSpeed(9, -1)).toBe(8);
		expect(nextAutoScrollSpeed(100, 1)).toBe(120);
	});
});
