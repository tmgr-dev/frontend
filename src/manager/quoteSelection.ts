export interface MessageSelection {
	messageId: string;
	roomKey: string;
	text: string;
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
	fragment.querySelectorAll('.blk-copy').forEach((button) => button.remove());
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

/** The byte cap includes blockquote syntax and escaped Markdown. */
export function quoteBlock(selection: string): string {
	const normalized = selection.replace(/\r\n?/g, '\n').trim();
	if (!normalized) return '';
	const format = (value: string) =>
		value
			.split('\n')
			.map((line) => `> ${escapeQuoteLine(line)}`)
			.join('\n') + '\n\n';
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

/** Only remove a byte-for-byte auto-inserted prefix; edited text belongs to the user. */
export function replaceAutoQuote(
	draft: string,
	nextBlock: string,
	previousBlock: string | null,
): string | null {
	const rest =
		previousBlock && draft.startsWith(previousBlock)
			? draft.slice(previousBlock.length)
			: draft;
	const next = nextBlock + rest;
	return bytes(next) <= MAX_BODY_BYTES ? next : null;
}
