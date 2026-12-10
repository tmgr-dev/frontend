import { fuzzyMatch, splitHighlight } from '../fuzzy';

describe('fuzzyMatch', () => {
	it('returns empty highlight for empty query', () => {
		expect(fuzzyMatch('', 'git status')).toEqual({ score: 0, indices: [] });
	});

	it('scores exact prefix higher than middle substring and subsequence', () => {
		const prefix = fuzzyMatch('git', 'git status');
		const middle = fuzzyMatch('stat', 'git status');
		const subseq = fuzzyMatch('gts', 'git status');
		expect(prefix).not.toBeNull();
		expect(middle).not.toBeNull();
		expect(subseq).not.toBeNull();
		expect(prefix!.score).toBeGreaterThan(middle!.score);
		expect(middle!.score).toBeGreaterThan(subseq!.score);
		expect(subseq!.indices).toEqual([0, 2, 4]);
	});

	it('returns null when characters do not appear in order', () => {
		expect(fuzzyMatch('xyz', 'git status')).toBeNull();
		expect(fuzzyMatch('statg', 'git status')).toBeNull();
	});

	it('splits highlight segments cleanly', () => {
		expect(splitHighlight('git status', [0, 1, 2, 4])).toEqual([
			{ text: 'git', match: true },
			{ text: ' ', match: false },
			{ text: 's', match: true },
			{ text: 'tatus', match: false },
		]);
	});
});
