export interface FuzzyMatch {
	score: number;
	indices: number[];
}

const isBoundary = (text: string, index: number): boolean => {
	if (index === 0) return true;
	const prev = text[index - 1];
	return (
		prev === ' ' ||
		prev === '-' ||
		prev === '_' ||
		prev === '/' ||
		prev === '.' ||
		prev === ':'
	);
};

export const fuzzyMatch = (
	query: string,
	target: string,
): FuzzyMatch | null => {
	const q = query.trim().toLowerCase();
	if (!q) return { score: 0, indices: [] };
	const t = target.toLowerCase();
	if (q.length > t.length) return null;

	// Fast path: exact substring match gets a strong bonus
	const subIdx = t.indexOf(q);
	if (subIdx !== -1) {
		const indices: number[] = [];
		for (let i = 0; i < q.length; i++) indices.push(subIdx + i);
		let score = 100 + q.length * 6;
		if (subIdx === 0) score += 60;
		else if (isBoundary(target, subIdx)) score += 30;
		if (q.length === t.length) score += 40;
		score -= Math.min(40, t.length - q.length);
		return { score, indices };
	}

	// Subsequence fuzzy match with consecutive and word-boundary bonuses
	const indices: number[] = [];
	let qi = 0;
	let score = 0;
	let consecutive = 0;

	for (let ti = 0; ti < t.length && qi < q.length; ti++) {
		if (t[ti] === q[qi]) {
			indices.push(ti);
			let pts = 10;
			if (ti === 0) pts += 24;
			else if (isBoundary(target, ti)) pts += 16;
			if (consecutive > 0) pts += 12 + consecutive * 4;
			score += pts;
			consecutive += 1;
			qi += 1;
		} else {
			consecutive = 0;
		}
	}

	if (qi !== q.length) return null;
	// Penalize spread and extra length
	const spread = indices[indices.length - 1] - indices[0] + 1 - q.length;
	score -= Math.min(35, spread * 2);
	score -= Math.min(25, Math.floor((t.length - q.length) / 2));
	return { score: Math.max(1, score), indices };
};

export interface HighlightSegment {
	text: string;
	match: boolean;
}

export const splitHighlight = (
	text: string,
	indices: readonly number[],
): HighlightSegment[] => {
	if (!text) return [];
	if (indices.length === 0) return [{ text, match: false }];
	const set = new Set(indices);
	const out: HighlightSegment[] = [];
	let cur = '';
	let curMatch = set.has(0);
	for (let i = 0; i < text.length; i++) {
		const isM = set.has(i);
		if (isM !== curMatch) {
			if (cur) out.push({ text: cur, match: curMatch });
			cur = text[i];
			curMatch = isM;
		} else {
			cur += text[i];
		}
	}
	if (cur) out.push({ text: cur, match: curMatch });
	return out;
};
