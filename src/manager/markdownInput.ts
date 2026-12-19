export interface MarkdownEditResult {
	value: string;
	selectionStart: number;
	selectionEnd: number;
}

export interface MarkdownKeyEvent {
	key: string;
	shiftKey?: boolean;
	ctrlKey?: boolean;
	metaKey?: boolean;
	altKey?: boolean;
	isComposing?: boolean;
	keyCode?: number;
}

const EMPTY_LIST_MARKER_RE = /^(\s*)(?:[-*]|\d+\.)\s*$/;
const BULLET_LIST_RE = /^(\s*)([-*])\s+(.*)$/;
const NUMBERED_LIST_RE = /^(\s*)(\d+)\.\s+(.*)$/;
const LIST_LINE_RE = /^\s*(?:[-*]|\d+\.)\s/;

const SHORTCUT_MARKERS: Record<string, string> = {
	b: '**',
	i: '*',
	e: '`',
};

const WRAP_PAIRS: Record<
	string,
	{ open: string; close: string; insideClose?: boolean }
> = {
	'`': { open: '`', close: '`' },
	'*': { open: '*', close: '*' },
	_: { open: '_', close: '_' },
	'[': { open: '[', close: ']()', insideClose: true },
};

function countTrailing(text: string, ch: string): number {
	let count = 0;
	for (let i = text.length - 1; i >= 0 && text[i] === ch; i -= 1) {
		count += 1;
	}
	return count;
}

function countLeading(text: string, ch: string): number {
	let count = 0;
	for (let i = 0; i < text.length && text[i] === ch; i += 1) {
		count += 1;
	}
	return count;
}

function isWrappedBy(before: string, after: string, marker: string): boolean {
	if (!before.endsWith(marker) || !after.startsWith(marker)) return false;
	if (marker === '*') {
		return (
			countTrailing(before, '*') % 2 === 1 && countLeading(after, '*') % 2 === 1
		);
	}
	if (marker === '`') {
		return countTrailing(before, '`') === 1 && countLeading(after, '`') === 1;
	}
	return true;
}

function selectionContainsMarker(selected: string, marker: string): boolean {
	if (selected.length < marker.length * 2) return false;
	if (!selected.startsWith(marker) || !selected.endsWith(marker)) return false;
	if (marker === '*') {
		return (
			countLeading(selected, '*') % 2 === 1 &&
			countTrailing(selected, '*') % 2 === 1
		);
	}
	if (marker === '`') {
		return (
			countLeading(selected, '`') === 1 && countTrailing(selected, '`') === 1
		);
	}
	return true;
}

function applyFormatShortcut(
	value: string,
	start: number,
	end: number,
	marker: string,
): MarkdownEditResult {
	const before = value.slice(0, start);
	const selected = value.slice(start, end);
	const after = value.slice(end);
	const len = marker.length;

	if (isWrappedBy(before, after, marker)) {
		return {
			value: before.slice(0, -len) + selected + after.slice(len),
			selectionStart: start - len,
			selectionEnd: end - len,
		};
	}

	if (start !== end && selectionContainsMarker(selected, marker)) {
		const unwrapped = selected.slice(len, -len);
		return {
			value: before + unwrapped + after,
			selectionStart: start,
			selectionEnd: end - len * 2,
		};
	}

	return {
		value: before + marker + selected + marker + after,
		selectionStart: start + len,
		selectionEnd: end + len,
	};
}

function applySelectionWrap(
	value: string,
	start: number,
	end: number,
	key: string,
): MarkdownEditResult | null {
	if (start === end) return null;
	const pair = WRAP_PAIRS[key];
	if (!pair) return null;
	const before = value.slice(0, start);
	const selected = value.slice(start, end);
	const after = value.slice(end);
	const nextValue = before + pair.open + selected + pair.close + after;
	if (pair.insideClose) {
		const cursor = end + pair.open.length + pair.close.length - 1;
		return {
			value: nextValue,
			selectionStart: cursor,
			selectionEnd: cursor,
		};
	}
	return {
		value: nextValue,
		selectionStart: start + pair.open.length,
		selectionEnd: end + pair.open.length,
	};
}

function lineStartOf(value: string, pos: number): number {
	return pos <= 0 ? 0 : value.lastIndexOf('\n', pos - 1) + 1;
}

function applyListNewline(
	value: string,
	start: number,
	end: number,
): MarkdownEditResult | null {
	const lineStart = lineStartOf(value, start);
	const lineEndIdx = value.indexOf('\n', end);
	const lineEnd = lineEndIdx === -1 ? value.length : lineEndIdx;
	const beforeOnLine = value.slice(lineStart, start);
	const afterOnLine = value.slice(end, lineEnd);

	if (
		start === end &&
		beforeOnLine.length > 0 &&
		EMPTY_LIST_MARKER_RE.test(beforeOnLine) &&
		afterOnLine.trim() === ''
	) {
		return {
			value: value.slice(0, lineStart) + value.slice(lineEnd),
			selectionStart: lineStart,
			selectionEnd: lineStart,
		};
	}

	const bullet = BULLET_LIST_RE.exec(beforeOnLine);
	if (bullet) {
		const insertion = `\n${bullet[1]}${bullet[2]} `;
		const cursor = start + insertion.length;
		return {
			value: value.slice(0, start) + insertion + value.slice(end),
			selectionStart: cursor,
			selectionEnd: cursor,
		};
	}

	const numbered = NUMBERED_LIST_RE.exec(beforeOnLine);
	if (numbered) {
		const nextNum = Number(numbered[2]) + 1;
		const insertion = `\n${numbered[1]}${nextNum}. `;
		const cursor = start + insertion.length;
		return {
			value: value.slice(0, start) + insertion + value.slice(end),
			selectionStart: cursor,
			selectionEnd: cursor,
		};
	}

	return null;
}

function applyListIndent(
	value: string,
	start: number,
	end: number,
	outdent: boolean,
): MarkdownEditResult | null {
	const blockStart = lineStartOf(value, start);
	const trailingNewline = end > start && value[end - 1] === '\n';
	const effectiveEnd = trailingNewline ? end - 1 : end;
	const blockEndIdx = value.indexOf('\n', effectiveEnd);
	const blockEnd = blockEndIdx === -1 ? value.length : blockEndIdx;

	const lines = value.slice(blockStart, blockEnd).split('\n');
	if (!lines.every((line) => LIST_LINE_RE.test(line))) return null;

	if (!outdent) {
		const updated = lines.map((line) => `  ${line}`).join('\n');
		return {
			value: value.slice(0, blockStart) + updated + value.slice(blockEnd),
			selectionStart: start + 2,
			selectionEnd: end + 2 * lines.length,
		};
	}

	const removedCounts: number[] = [];
	const updatedLines = lines.map((line) => {
		const match = line.match(/^(?: {1,2}|\t)/);
		const removed = match ? match[0].length : 0;
		removedCounts.push(removed);
		return line.slice(removed);
	});

	const firstOffset = start - blockStart;
	const nextStart = start - Math.min(firstOffset, removedCounts[0]);

	let nextEnd: number;
	if (lines.length === 1) {
		const endOffset = end - blockStart;
		nextEnd = end - Math.min(endOffset, removedCounts[0]);
	} else if (trailingNewline) {
		const totalRemoved = removedCounts.reduce((sum, n) => sum + n, 0);
		nextEnd = end - totalRemoved;
	} else {
		const priorRemoved = removedCounts
			.slice(0, -1)
			.reduce((sum, n) => sum + n, 0);
		const lastLineStart = lineStartOf(value, end);
		const lastOffset = end - lastLineStart;
		const lastRemoved = removedCounts[removedCounts.length - 1];
		nextEnd = end - priorRemoved - Math.min(lastOffset, lastRemoved);
	}

	return {
		value:
			value.slice(0, blockStart) +
			updatedLines.join('\n') +
			value.slice(blockEnd),
		selectionStart: nextStart,
		selectionEnd: nextEnd,
	};
}

export function applyMarkdownKeydown(
	value: string,
	selectionStart: number,
	selectionEnd: number,
	event: MarkdownKeyEvent,
): MarkdownEditResult | null {
	if (event.isComposing || event.keyCode === 229) return null;

	const hasMod = Boolean(event.metaKey || event.ctrlKey);
	if (hasMod && !event.altKey && !event.shiftKey) {
		const marker = SHORTCUT_MARKERS[event.key.toLowerCase()];
		if (marker) {
			return applyFormatShortcut(value, selectionStart, selectionEnd, marker);
		}
		return null;
	}

	if (hasMod) return null;

	if (event.key === 'Enter' && event.shiftKey && !event.altKey) {
		return applyListNewline(value, selectionStart, selectionEnd);
	}

	if (event.key === 'Tab' && !event.altKey) {
		return applyListIndent(
			value,
			selectionStart,
			selectionEnd,
			Boolean(event.shiftKey),
		);
	}

	return applySelectionWrap(value, selectionStart, selectionEnd, event.key);
}
