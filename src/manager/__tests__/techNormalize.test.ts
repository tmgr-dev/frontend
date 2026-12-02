import { normalizeTechTerms } from '../stt/techNormalize';

describe('normalizeTechTerms', () => {
	it('normalizes common mixed RU+EN dev terms', () => {
		expect(
			normalizeTechTerms(
				'сделай ребейз и открой пулл реквест через гит в ворктри',
			),
		).toBe('сделай rebase и открой PR через git в worktree');
		expect(
			normalizeTechTerms('попроси кодекс, клод, аги и опенкод проверить тмгр'),
		).toBe('попроси codex, claude, agy и opencode проверить tmgr');
	});

	it('does not corrupt substrings inside unrelated words', () => {
		expect(normalizeTechTerms('гитара и логит и клодет')).toBe(
			'гитара и логит и клодет',
		);
	});
});
