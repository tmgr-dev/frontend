export const SMART_PASTE_CHAR_THRESHOLD = 600;
export const SMART_PASTE_LINE_THRESHOLD = 10;

export interface PastedBlock {
	id: string;
	text: string;
}

let blockSeq = 0;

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
	const nonEmpty = blocks
		.map((block) => block.text)
		.filter((text) => text.trim().length > 0);
	if (nonEmpty.length === 0) return typedText;
	const joinedBlocks = nonEmpty.join('\n\n');
	if (typedText.trim().length === 0) return joinedBlocks;
	return `${typedText.replace(/\n+$/, '')}\n\n${joinedBlocks}`;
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
