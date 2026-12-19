import type { ChatMessage } from './types';

export interface MessageSelection {
	messageId: string;
	roomKey: string;
	text: string;
}

export interface SelectedQuote {
	id: string;
	sourceId: string;
	roomKey: string;
	preview: string;
	block: string;
	prefix: string;
	start: number;
	source: ChatMessage;
}

const textBox = (node: Node | null): HTMLElement | null => {
	const element =
		node?.nodeType === Node.ELEMENT_NODE
			? (node as Element)
			: node?.parentElement;
	return element?.closest<HTMLElement>('.txt') ?? null;
};

const BLOCK_TAGS = new Set([
	'P',
	'DIV',
	'LI',
	'H1',
	'H2',
	'H3',
	'H4',
	'H5',
	'H6',
	'BLOCKQUOTE',
	'PRE',
	'TR',
]);

function visibleText(node: Node): string {
	if (node.nodeType === Node.TEXT_NODE) return node.textContent ?? '';
	if (
		node.nodeType !== Node.ELEMENT_NODE &&
		node.nodeType !== Node.DOCUMENT_FRAGMENT_NODE
	)
		return '';
	const tag =
		node.nodeType === Node.ELEMENT_NODE ? (node as Element).tagName : '';
	if (tag === 'BR') return '\n';
	const children = Array.from(node.childNodes).map(visibleText).join('');
	return BLOCK_TAGS.has(tag) ? `${children}\n` : children;
}

/** Read the selected rendered text from exactly one message body. */
export function readMessageSelection(
	root: HTMLElement,
	selection: Selection | null,
	roomKey: string,
): MessageSelection | null {
	if (
		!selection ||
		selection.isCollapsed ||
		selection.rangeCount !== 1 ||
		!roomKey
	)
		return null;
	const first = textBox(selection.anchorNode);
	const last = textBox(selection.focusNode);
	if (!first || first !== last || !root.contains(first)) return null;
	const message = first.closest<HTMLElement>('[data-mid]');
	if (!message || !root.contains(message)) return null;
	const range = selection.getRangeAt(0);
	if (
		!first.contains(range.startContainer) ||
		!first.contains(range.endContainer)
	)
		return null;
	const fragment = range.cloneContents();
	fragment
		.querySelectorAll(
			'.blk-tools, .blk-copy, .blk-wrap, .link-copy-btn, .open-in-btn',
		)
		.forEach((button) => button.remove());
	const text = visibleText(fragment).trim();
	return text ? { messageId: message.dataset.mid ?? '', roomKey, text } : null;
}

export function canQuoteMessageId(id: string): boolean {
	return /^m_[0-9a-f]{32}$/.test(id);
}

const MAX_QUOTE_BYTES = 2048;
const MAX_BODY_BYTES = 65536;
const bytes = (value: string): number => new Blob([value]).size;

function escapeQuoteLine(line: string): string {
	return line
		.replace(/([\\`*_{}\[\]])/g, '\\$1')
		.replace(/^(\s*)([>#])/, '$1\\$2')
		.replace(/^(\s*)(\d+)\./, '$1$2\\.')
		.replace(/^(\s*)([-+]) /, '$1\\$2 ');
}

/** The byte cap includes the message header, blockquote syntax, and escaped Markdown. */
export function quoteBlock(selection: string, messageId?: string): string {
	const normalized = selection.replace(/\r\n?/g, '\n').trim();
	if (!normalized) return '';
	if (messageId !== undefined && !canQuoteMessageId(messageId)) return '';
	const header = messageId ? `[msg:${messageId}]\n` : '';
	const format = (value: string) =>
		header +
		value
			.split('\n')
			.map((line) => `> ${escapeQuoteLine(line)}`)
			.join('\n') +
		'\n\n';
	let clipped = '';
	for (const char of normalized) {
		if (bytes(format(clipped + char)) > MAX_QUOTE_BYTES) break;
		clipped += char;
	}
	if (clipped.length < normalized.length) {
		while (clipped && bytes(format(`${clipped}…`)) > MAX_QUOTE_BYTES)
			clipped = [...clipped].slice(0, -1).join('');
		clipped += '…';
	}
	return format(clipped);
}

export function appendAutoQuote(
	draft: string,
	nextBlock: string,
): { next: string; prefix: string; start: number } | null {
	if (!nextBlock) return { next: draft, prefix: '', start: draft.length };
	const prefix =
		draft === '' || draft.endsWith('\n\n')
			? ''
			: draft.endsWith('\n')
				? '\n'
				: '\n\n';
	const start = draft.length + prefix.length;
	const next = draft + prefix + nextBlock;
	return bytes(next) <= MAX_BODY_BYTES ? { next, prefix, start } : null;
}

function matchesAt(
	draft: string,
	quote: Pick<SelectedQuote, 'block' | 'start'>,
): boolean {
	return (
		quote.start >= 0 &&
		draft.slice(quote.start, quote.start + quote.block.length) === quote.block
	);
}

export function syncAutoQuotes<
	T extends Pick<SelectedQuote, 'block' | 'start'>,
>(prevDraft: string, nextDraft: string, quotes: readonly T[]): T[] {
	if (prevDraft === nextDraft) {
		return quotes.filter((quote) => matchesAt(nextDraft, quote));
	}
	const minLen = Math.min(prevDraft.length, nextDraft.length);
	let editStart = 0;
	while (editStart < minLen && prevDraft[editStart] === nextDraft[editStart]) {
		editStart += 1;
	}
	let suffix = 0;
	while (
		suffix < minLen - editStart &&
		prevDraft[prevDraft.length - 1 - suffix] ===
			nextDraft[nextDraft.length - 1 - suffix]
	) {
		suffix += 1;
	}
	const prevEditEnd = prevDraft.length - suffix;
	const delta = nextDraft.length - prevDraft.length;
	const out: T[] = [];
	for (const quote of quotes) {
		const quoteEnd = quote.start + quote.block.length;
		if (editStart >= quoteEnd) {
			if (matchesAt(nextDraft, quote)) out.push({ ...quote });
		} else if (prevEditEnd <= quote.start) {
			const shifted = { ...quote, start: quote.start + delta };
			if (matchesAt(nextDraft, shifted)) out.push(shifted);
		}
	}
	return out;
}

/** Only remove an exact auto-inserted quote block at its tracked span; edited text belongs to the user. */
export function removeAutoQuote<
	T extends Pick<SelectedQuote, 'block' | 'prefix' | 'start'>,
>(
	draft: string,
	quotes: readonly T[],
	index: number,
): { next: string; quotes: T[] } {
	if (index < 0 || index >= quotes.length) {
		return { next: draft, quotes: [...quotes] };
	}
	const target = quotes[index];
	const remaining = quotes.map((quote) => ({ ...quote }));
	remaining.splice(index, 1);
	if (!matchesAt(draft, target)) {
		return { next: draft, quotes: remaining };
	}
	const pos = target.start;
	let before = draft.slice(0, pos);
	const after = draft.slice(pos + target.block.length);
	let removedLen = target.block.length;
	if (target.prefix) {
		if (after === '') {
			const precededByQuote = quotes.some(
				(other, otherIndex) =>
					otherIndex < index &&
					matchesAt(draft, other) &&
					other.start + other.block.length === before.length,
			);
			if (!precededByQuote && before.endsWith(target.prefix)) {
				before = before.slice(0, -target.prefix.length);
				removedLen += target.prefix.length;
			}
		} else if (
			index + 1 < quotes.length &&
			quotes[index + 1].start === pos + target.block.length &&
			remaining[index].prefix === ''
		) {
			remaining[index].prefix = target.prefix;
		}
	}
	for (let i = index; i < remaining.length; i += 1) {
		remaining[i].start -= removedLen;
	}
	return { next: before + after, quotes: remaining };
}

export function removeAllAutoQuotes<
	T extends Pick<SelectedQuote, 'block' | 'prefix' | 'start'>,
>(draft: string, quotes: readonly T[]): string {
	let next = draft;
	let current = [...quotes];
	for (let i = current.length - 1; i >= 0; i -= 1) {
		const removed = removeAutoQuote(next, current, i);
		next = removed.next;
		current = removed.quotes;
	}
	return next;
}
