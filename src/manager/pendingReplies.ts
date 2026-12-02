import { formatArtifactQuote } from './artifacts';
import { canQuoteMessageId, quoteBlock } from './quoteSelection';
import type { ChatMessage } from './types';

export type ReplySourceKind = 'message' | 'artifact';

export interface SelectionRect {
	top: number;
	left: number;
	bottom: number;
	right: number;
	width: number;
	height: number;
}

export interface PendingReply {
	id: string;
	kind: ReplySourceKind;
	roomKey: string;
	messageId?: string;
	source?: ChatMessage;
	artifactName?: string;
	artifactVersion?: number;
	artifactLatestVersion?: number;
	excerpt: string;
	preview: string;
	comment: string;
	startOffset?: number;
	endOffset?: number;
}

export interface NewPendingReply {
	kind: ReplySourceKind;
	roomKey: string;
	messageId?: string;
	source?: ChatMessage;
	artifactName?: string;
	artifactVersion?: number;
	artifactLatestVersion?: number;
	excerpt: string;
	comment?: string;
	startOffset?: number;
	endOffset?: number;
}

export const REPLY_HIGHLIGHT_NAME = 'tmgr-reply-quote';

export function makeReplyPreview(text: string, maxLen = 180): string {
	const collapsed = text.replace(/\s+/g, ' ').trim();
	if (collapsed.length <= maxLen) return collapsed;
	return `${collapsed.slice(0, maxLen - 1).trimEnd()}…`;
}

export function buildPendingReply(
	id: string,
	input: NewPendingReply,
): PendingReply {
	const excerpt = input.excerpt.replace(/\r\n?/g, '\n').trim();
	return {
		id,
		kind: input.kind,
		roomKey: input.roomKey,
		...(input.messageId !== undefined ? { messageId: input.messageId } : {}),
		...(input.source !== undefined ? { source: input.source } : {}),
		...(input.artifactName !== undefined
			? { artifactName: input.artifactName }
			: {}),
		...(input.artifactVersion !== undefined
			? { artifactVersion: input.artifactVersion }
			: {}),
		...(input.artifactLatestVersion !== undefined
			? { artifactLatestVersion: input.artifactLatestVersion }
			: {}),
		excerpt,
		preview: makeReplyPreview(excerpt),
		comment: (input.comment ?? '').trim(),
		...(input.startOffset !== undefined
			? { startOffset: input.startOffset }
			: {}),
		...(input.endOffset !== undefined ? { endOffset: input.endOffset } : {}),
	};
}

export function serializeReplyItem(
	item: Pick<
		PendingReply,
		| 'kind'
		| 'messageId'
		| 'artifactName'
		| 'artifactVersion'
		| 'artifactLatestVersion'
		| 'excerpt'
		| 'comment'
	>,
): string {
	const comment = item.comment.trim();
	let quote = '';
	if (item.kind === 'message') {
		quote = quoteBlock(item.excerpt, item.messageId);
	} else if (item.artifactName) {
		const version = item.artifactVersion ?? 1;
		const latest = item.artifactLatestVersion ?? version;
		quote = formatArtifactQuote(
			item.artifactName,
			version,
			latest,
			item.excerpt,
		);
		if (quote && !quote.endsWith('\n\n')) {
			quote = `${quote.trimEnd()}\n\n`;
		}
	}
	if (!quote) return comment;
	return comment ? `${quote}${comment}\n\n` : quote;
}

export function serializeRepliesAndBody(
	replies: readonly PendingReply[],
	body: string,
): string {
	const parts: string[] = [];
	for (const reply of replies) {
		const serialized = serializeReplyItem(reply).trimEnd();
		if (serialized) parts.push(serialized);
	}
	if (body.trim()) parts.push(body);
	return parts.join('\n\n');
}

export function primaryReplyToId(
	replies: readonly PendingReply[],
	explicitReplyTo?: ChatMessage | null,
): string | undefined {
	if (explicitReplyTo?.id) {
		return explicitReplyTo.id;
	}
	const firstMessage = replies.find(
		(r) =>
			r.kind === 'message' && r.messageId && canQuoteMessageId(r.messageId),
	);
	return firstMessage?.messageId;
}

/** Compute character start/end offsets of a DOM Range relative to root's textContent. */
export function rangeTextOffsets(
	root: HTMLElement,
	range: Range,
): { startOffset: number; endOffset: number } | null {
	if (
		!root.contains(range.startContainer) ||
		!root.contains(range.endContainer)
	) {
		return null;
	}
	try {
		const preStart = document.createRange();
		preStart.selectNodeContents(root);
		preStart.setEnd(range.startContainer, range.startOffset);
		const startOffset = preStart.toString().length;

		const preEnd = document.createRange();
		preEnd.selectNodeContents(root);
		preEnd.setEnd(range.endContainer, range.endOffset);
		const endOffset = preEnd.toString().length;
		return endOffset > startOffset ? { startOffset, endOffset } : null;
	} catch {
		return null;
	}
}

function createRangeFromOffsets(
	root: HTMLElement,
	startOffset: number,
	endOffset: number,
): Range | null {
	if (startOffset < 0 || endOffset <= startOffset) return null;
	const doc = root.ownerDocument;
	const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
	let pos = 0;
	let startNode: Text | null = null;
	let startNodeOffset = 0;
	let endNode: Text | null = null;
	let endNodeOffset = 0;

	let current = walker.nextNode() as Text | null;
	while (current) {
		const len = current.nodeValue?.length ?? 0;
		const nextPos = pos + len;
		if (!startNode && startOffset <= nextPos && len > 0) {
			startNode = current;
			startNodeOffset = Math.max(0, startOffset - pos);
		}
		if (startNode && endOffset <= nextPos && len > 0) {
			endNode = current;
			endNodeOffset = Math.max(0, endOffset - pos);
			break;
		}
		pos = nextPos;
		current = walker.nextNode() as Text | null;
	}
	if (!startNode || !endNode) return null;
	const range = doc.createRange();
	range.setStart(startNode, startNodeOffset);
	range.setEnd(endNode, endNodeOffset);
	return range;
}

export function findReplyHighlightRanges(
	root: HTMLElement,
	items: readonly Pick<PendingReply, 'excerpt' | 'startOffset' | 'endOffset'>[],
): Range[] {
	const ranges: Range[] = [];
	const fullText = root.textContent ?? '';
	if (!fullText) return ranges;

	for (const item of items) {
		const needle = item.excerpt.trim();
		if (!needle) continue;
		if (
			item.startOffset !== undefined &&
			item.endOffset !== undefined &&
			item.endOffset > item.startOffset
		) {
			const candidate = fullText.slice(item.startOffset, item.endOffset).trim();
			if (
				candidate &&
				(candidate === needle ||
					candidate.replace(/\s+/g, ' ') === needle.replace(/\s+/g, ' '))
			) {
				const range = createRangeFromOffsets(
					root,
					item.startOffset,
					item.endOffset,
				);
				if (range) {
					ranges.push(range);
					continue;
				}
			}
		}
		const idx = fullText.indexOf(needle);
		if (idx !== -1) {
			const range = createRangeFromOffsets(root, idx, idx + needle.length);
			if (range) ranges.push(range);
		}
	}
	return ranges;
}

type HighlightRegistryLike = Map<string, unknown> & {
	set(name: string, highlight: unknown): void;
	delete(name: string): boolean;
};

const ownerHighlights = new Map<string, Map<string, Range[]>>();

export function setOwnerHighlightRanges(
	name: string,
	ownerId: string,
	ranges: readonly Range[],
): void {
	let byOwner = ownerHighlights.get(name);
	if (!byOwner) {
		byOwner = new Map<string, Range[]>();
		ownerHighlights.set(name, byOwner);
	}
	if (ranges.length === 0) {
		byOwner.delete(ownerId);
		if (byOwner.size === 0) ownerHighlights.delete(name);
	} else {
		byOwner.set(ownerId, [...ranges]);
	}
	const combined: Range[] = [];
	if (byOwner) {
		for (const list of byOwner.values()) {
			combined.push(...list);
		}
	}
	syncCustomHighlight(name, combined);
}

export function syncCustomHighlight(
	name: string,
	ranges: readonly Range[],
): void {
	if (typeof CSS === 'undefined') return;
	const cssAny = CSS as unknown as { highlights?: HighlightRegistryLike };
	const HighlightCtor = (
		globalThis as unknown as { Highlight?: new (...r: Range[]) => unknown }
	).Highlight;
	if (!cssAny.highlights || typeof HighlightCtor !== 'function') return;
	if (ranges.length === 0) {
		cssAny.highlights.delete(name);
		return;
	}
	cssAny.highlights.set(name, new HighlightCtor(...ranges));
}
