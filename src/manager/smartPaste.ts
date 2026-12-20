import { splitMarkdownSegments } from './attachmentChips';

export const SMART_PASTE_CHAR_THRESHOLD = 600;
export const SMART_PASTE_LINE_THRESHOLD = 10;

export interface PastedBlock {
	id: string;
	text: string;
}

export interface NumberedPastedBlock {
	block: PastedBlock;
	index: number;
	number: number;
	token: string;
}

let blockSeq = 0;

const PASTED_REF_RE = /\[(Pasted)\s+#([1-9]\d*)\]/gi;
const TRAILING_PUNCT_RE = /^[.,;:!?)\]}]/;

export function formatPastedRefToken(number: number): string {
	return `[Pasted #${number}]`;
}

export function numberPastedBlocks(
	blocks: readonly PastedBlock[],
): NumberedPastedBlock[] {
	return blocks.map((block, index) => {
		const number = index + 1;
		return {
			block,
			index,
			number,
			token: formatPastedRefToken(number),
		};
	});
}

export function normalizePastedText(text: string): string {
	return text.replace(/\r\n?/g, '\n');
}

export function countWords(text: string): number {
	const trimmed = text.trim();
	if (!trimmed) return 0;
	return trimmed.split(/\s+/).length;
}

export function countLines(text: string): number {
	if (!text) return 0;
	return normalizePastedText(text).split('\n').length;
}

export function shouldCollapsePastedText(text: string): boolean {
	if (!text || text.trim().length === 0) return false;
	const normalized = normalizePastedText(text);
	return (
		normalized.length > SMART_PASTE_CHAR_THRESHOLD ||
		countLines(normalized) > SMART_PASTE_LINE_THRESHOLD
	);
}

export function createPastedBlock(text: string): PastedBlock {
	blockSeq += 1;
	return {
		id: `paste_${Date.now().toString(36)}_${blockSeq.toString(36)}`,
		text: normalizePastedText(text),
	};
}

export function combineMessageWithPastedBlocks(
	typedText: string,
	blocks: readonly PastedBlock[],
): string {
	if (blocks.length === 0) return typedText;

	const referenced = new Set<number>();
	const expandedText = typedText.replace(
		PASTED_REF_RE,
		(match, _label: string, rawNum: string) => {
			const idx = Number.parseInt(rawNum, 10) - 1;
			const block = blocks[idx];
			if (!block || block.text.trim().length === 0) return match;
			referenced.add(idx);
			return block.text;
		},
	);

	const unreferenced = blocks
		.filter(
			(block, idx) => !referenced.has(idx) && block.text.trim().length > 0,
		)
		.map((block) => block.text);

	if (unreferenced.length === 0) return expandedText;
	const joinedBlocks = unreferenced.join('\n\n');
	if (expandedText.trim().length === 0) return joinedBlocks;
	return `${expandedText.replace(/\n+$/, '')}\n\n${joinedBlocks}`;
}

const rewritePastedPlainSegment = (
	segment: string,
	removedNumber: number,
	maxCount: number,
): { text: string; changed: boolean } => {
	PASTED_REF_RE.lastIndex = 0;
	let out = '';
	let last = 0;
	let changed = false;
	let match: RegExpExecArray | null = null;

	while ((match = PASTED_REF_RE.exec(segment)) !== null) {
		const [full, rawLabel, rawNum] = match;
		const num = Number.parseInt(rawNum, 10);
		if (num < removedNumber || num > maxCount) continue;

		out += segment.slice(last, match.index);
		last = match.index + full.length;
		changed = true;

		if (num > removedNumber) {
			out += `[${rawLabel} #${num - 1}]`;
			continue;
		}

		const nextChar = segment[last] ?? '';
		const prevChar = out[out.length - 1] ?? '';
		if (prevChar === ' ' && nextChar === ' ') {
			last += 1;
		} else if (prevChar === ' ' && TRAILING_PUNCT_RE.test(nextChar)) {
			out = out.slice(0, -1);
		} else if ((out.length === 0 || prevChar === '\n') && nextChar === ' ') {
			last += 1;
		} else if (prevChar === ' ' && (nextChar === '' || nextChar === '\n')) {
			out = out.slice(0, -1);
		}
	}

	if (!changed) return { text: segment, changed: false };
	out += segment.slice(last);
	return { text: out, changed: true };
};

export function rewriteRefsOnPastedRemoval(
	text: string,
	blocks: readonly PastedBlock[],
	removedIndex: number,
): string {
	if (!text) return text;
	if (removedIndex < 0 || removedIndex >= blocks.length) return text;

	const removedNumber = removedIndex + 1;
	const maxCount = blocks.length;
	let changed = false;
	const out = splitMarkdownSegments(text)
		.map((seg) => {
			if (seg.isCode) return seg.text;
			const res = rewritePastedPlainSegment(seg.text, removedNumber, maxCount);
			if (res.changed) changed = true;
			return res.text;
		})
		.join('');

	return changed ? out : text;
}

export function samePastedBlocks(
	a: readonly PastedBlock[],
	b: readonly PastedBlock[],
): boolean {
	return (
		a.length === b.length &&
		a.every((item, i) => item.id === b[i]?.id && item.text === b[i]?.text)
	);
}

export function mergePastedBlocks(
	existing: readonly PastedBlock[],
	incoming: readonly PastedBlock[],
	prefer: 'incoming' | 'existing' = 'incoming',
): PastedBlock[] {
	const indexById = new Map<string, number>();
	const out = existing.map((b, i) => {
		indexById.set(b.id, i);
		return { ...b };
	});
	for (const block of incoming) {
		const idx = indexById.get(block.id);
		if (idx !== undefined) {
			if (prefer === 'incoming') {
				out[idx] = { ...block };
			}
			continue;
		}
		indexById.set(block.id, out.length);
		out.push({ ...block });
	}
	return out;
}
