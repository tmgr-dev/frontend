export interface CopyCandidate {
	id: string;
	body: string;
}

export type CopyWhich = 'last' | 'previous';
export type CodeWhich = 'first' | 'last' | number;

const FENCE_RE = /^(```|~~~)[^\n]*\n([\s\S]*?)^\1[ \t]*$/gm;

export const extractCodeBlocks = (markdown: string): string[] => {
	const blocks: string[] = [];
	for (const m of markdown.matchAll(FENCE_RE)) {
		blocks.push(m[2].replace(/\n$/, ''));
	}
	return blocks;
};

export const stripMarkdown = (markdown: string): string =>
	markdown
		.replace(FENCE_RE, (_m, _f, body: string) => body.replace(/\n$/, ''))
		.replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
		.replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
		.replace(/^#{1,6}\s+/gm, '')
		.replace(/^>\s?/gm, '')
		.replace(/(\*\*|__)(.+?)\1/g, '$2')
		.replace(/(^|[^*\w])\*(?!\s)([^*\n]+?)\*(?!\w)/g, '$1$2')
		.replace(/(^|[^_\w])_(?!\s)([^_\n]+?)_(?!\w)/g, '$1$2')
		.replace(/~~(.+?)~~/g, '$1')
		.replace(/`([^`\n]+)`/g, '$1')
		.replace(/\n{3,}/g, '\n\n')
		.trim();

export const pickMessage = (
	messages: CopyCandidate[],
	which: CopyWhich,
): CopyCandidate | null => {
	const filled = messages.filter((m) => m.body.trim() !== '');
	const idx = which === 'last' ? filled.length - 1 : filled.length - 2;
	return idx >= 0 ? filled[idx] : null;
};

export const pickCodeBlock = (
	messages: CopyCandidate[],
	which: CodeWhich,
): string | null => {
	for (let i = messages.length - 1; i >= 0; i -= 1) {
		const blocks = extractCodeBlocks(messages[i].body);
		if (blocks.length === 0) continue;
		if (which === 'first') return blocks[0];
		if (which === 'last') return blocks[blocks.length - 1];
		return blocks[which - 1] ?? null;
	}
	return null;
};

const fold = (s: string): string => s.toLowerCase().replace(/ё/g, 'е');

const wordsOf = (s: string): string[] => fold(s).match(/[\p{L}\p{N}]+/gu) ?? [];

const STEM_LEN = 5;
const QUERY_STOPWORDS = new Set([
	'про',
	'для',
	'что',
	'как',
	'это',
	'about',
	'with',
	'that',
	'the',
]);

export const findMessageByFragment = (
	messages: CopyCandidate[],
	query: string,
): CopyCandidate | null => {
	const stems = wordsOf(query)
		.filter((w) => w.length >= 3 && !QUERY_STOPWORDS.has(w))
		.map((w) => w.slice(0, STEM_LEN));
	if (stems.length === 0) return null;
	let best: CopyCandidate | null = null;
	let bestScore = 0;
	for (let i = messages.length - 1; i >= 0; i -= 1) {
		const words = wordsOf(messages[i].body);
		const hit = stems.filter((stem) =>
			words.some((w) => w.startsWith(stem)),
		).length;
		const score = hit / stems.length;
		if (score === 1) return messages[i];
		if (score >= 0.6 && score > bestScore) {
			best = messages[i];
			bestScore = score;
		}
	}
	return best;
};
