import { computeLineDiff } from './artifacts';

export const AUTOSAVE_DEBOUNCE_MS = 1200;
export const LIVE_HIGHLIGHT_MS = 5000;

export type ArtifactAutosaveStatus =
	'idle' | 'dirty' | 'saving' | 'saved' | 'conflict' | 'error';

export interface LiveDiffResult {
	changedLineIndices: Set<number>;
	changedBlockTexts: string[];
}

function stripMarkdownPrefix(line: string): string {
	return line
		.replace(/^\s{0,3}#{1,6}\s+/, '')
		.replace(/^\s{0,3}>\s?/, '')
		.replace(/^\s*(?:[-*+]|\d+\.)\s+(?:\[[ xX]\]\s+)?/, '')
		.trim();
}

export function computeChangedLinesAndBlocks(
	prevContent: string,
	nextContent: string,
): LiveDiffResult {
	const changedLineIndices = new Set<number>();
	const blockSet = new Set<string>();
	if (prevContent === nextContent) {
		return { changedLineIndices, changedBlockTexts: [] };
	}
	const diff = computeLineDiff(prevContent, nextContent);
	let nextIdx = 0;
	for (const line of diff) {
		if (line.kind === 'same') {
			nextIdx += 1;
		} else if (line.kind === 'add') {
			changedLineIndices.add(nextIdx);
			nextIdx += 1;
			const plain = stripMarkdownPrefix(line.text);
			if (plain && !/^```|^---+$|^\*\*\*+$/.test(plain)) {
				blockSet.add(plain.replace(/\s+/g, ' '));
			}
		}
	}
	return {
		changedLineIndices,
		changedBlockTexts: Array.from(blockSet),
	};
}

export function applyLiveBlockHighlights(
	container: HTMLElement,
	blockTexts: readonly string[],
	className = 'artifact-live-highlight',
): () => void {
	const highlighted: Element[] = [];
	if (blockTexts.length === 0) return () => {};
	const normalizedTargets = blockTexts
		.map((t) => t.replace(/\s+/g, ' ').trim())
		.filter((t) => t.length >= 2);
	if (normalizedTargets.length === 0) return () => {};

	const children = Array.from(container.children);
	for (const child of children) {
		const text = (child.textContent ?? '').replace(/\s+/g, ' ').trim();
		if (!text) continue;
		const matched = normalizedTargets.some(
			(target) => text.includes(target) || target.includes(text),
		);
		if (matched) {
			child.classList.add(className);
			highlighted.push(child);
		}
	}
	return () => {
		for (const el of highlighted) {
			el.classList.remove(className);
		}
	};
}
