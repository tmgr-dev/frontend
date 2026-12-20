import type { Attachment } from './types';

export type AttachmentKind = 'image' | 'file';

export interface NumberedAttachment {
	attachment: Attachment;
	index: number;
	kind: AttachmentKind;
	number: number;
	token: string;
}

export interface DroppedFilesResult {
	files: File[];
	skippedDirectories: number;
}

const TOKEN_UNSAFE_CHARS = /[\\`*_~[\]<>\r\n\p{Cc}\p{Cf}]/gu;

export const isImageAttachment = (
	attachment: Pick<Attachment, 'mime'>,
): boolean => (attachment.mime || '').trim().toLowerCase().startsWith('image/');

export const sanitizeRefName = (name: string): string =>
	name.replace(TOKEN_UNSAFE_CHARS, '').trim();

export const formatAttachmentRefToken = (
	kind: AttachmentKind,
	number: number,
	name?: string,
): string => {
	if (kind === 'image') return `[Image #${number}]`;
	const safeName = name ? sanitizeRefName(name) : '';
	return safeName ? `[File #${number}: ${safeName}]` : `[File #${number}]`;
};

export const numberAttachments = (
	attachments: readonly Attachment[],
): NumberedAttachment[] => {
	let imageCount = 0;
	let fileCount = 0;
	return attachments.map((attachment, index) => {
		const kind: AttachmentKind = isImageAttachment(attachment)
			? 'image'
			: 'file';
		const number = kind === 'image' ? ++imageCount : ++fileCount;
		return {
			attachment,
			index,
			kind,
			number,
			token: formatAttachmentRefToken(kind, number, attachment.name),
		};
	});
};

const NO_SPACE_BEFORE = /[\s([{'"`]/;
const NO_SPACE_AFTER = /^[\s.,;:!?)\]}'"`]/;

export const insertReferenceAtCursor = (
	value: string,
	selectionStart: number,
	selectionEnd: number,
	token: string,
): { value: string; cursor: number } => {
	const len = value.length;
	const start = Math.max(0, Math.min(len, selectionStart));
	const end = Math.max(start, Math.min(len, selectionEnd));
	const before = value.slice(0, start);
	const after = value.slice(end);
	const needLeadingSpace =
		before.length > 0 && !NO_SPACE_BEFORE.test(before[before.length - 1]);
	const needTrailingSpace =
		after.length === 0 || !NO_SPACE_AFTER.test(after[0]);
	const prefix = needLeadingSpace ? ' ' : '';
	const suffix = needTrailingSpace ? ' ' : '';
	const inserted = `${prefix}${token}${suffix}`;
	return {
		value: `${before}${inserted}${after}`,
		cursor: before.length + inserted.length,
	};
};

export const hasDraggedFiles = (
	data: DataTransfer | null | undefined,
): boolean => {
	if (!data) return false;
	if (data.types && Array.from(data.types).includes('Files')) return true;
	if (data.items && data.items.length > 0) {
		for (const item of Array.from(data.items as ArrayLike<DataTransferItem>)) {
			if (item.kind === 'file') return true;
		}
	}
	return Boolean(data.files && data.files.length > 0);
};

export const extractDroppedFiles = (
	data: DataTransfer | null | undefined,
): DroppedFilesResult => {
	if (!data) return { files: [], skippedDirectories: 0 };
	const files: File[] = [];
	let skippedDirectories = 0;

	if (data.items && data.items.length > 0) {
		for (const rawItem of Array.from(
			data.items as ArrayLike<DataTransferItem>,
		)) {
			if (rawItem.kind !== 'file') continue;
			const entry =
				typeof rawItem.webkitGetAsEntry === 'function'
					? rawItem.webkitGetAsEntry()
					: null;
			if (entry?.isDirectory) {
				skippedDirectories += 1;
				continue;
			}
			const file = rawItem.getAsFile();
			if (file) files.push(file);
		}
	}

	if (
		files.length === 0 &&
		skippedDirectories === 0 &&
		data.files &&
		data.files.length > 0
	) {
		files.push(...Array.from(data.files));
	}

	return { files, skippedDirectories };
};

const ATTACHMENT_REF_RE =
	/\[(Image|File)\s+#([1-9]\d*)(?::\s*([^\]\r\n]+))?\]/gi;

const TRAILING_PUNCT_RE = /^[.,;:!?)\]}]/;
const FENCE_OPEN_RE = /^[ \t]{0,3}(`{3,}|~{3,})(.*)$/;
const INDENTED_CODE_RE = /^(?: {4}|\t)/;

export const splitMarkdownSegments = (
	text: string,
): Array<{ text: string; isCode: boolean }> => {
	const segments: Array<{ text: string; isCode: boolean }> = [];
	const push = (chunk: string, isCode: boolean) => {
		if (!chunk) return;
		const prev = segments[segments.length - 1];
		if (prev && prev.isCode === isCode) {
			prev.text += chunk;
		} else {
			segments.push({ text: chunk, isCode });
		}
	};

	let i = 0;
	let plainStart = 0;
	let atLineStart = true;
	let prevLineBlank = true;

	while (i < text.length) {
		if (atLineStart) {
			const lineEnd = text.indexOf('\n', i);
			const endOfLine = lineEnd === -1 ? text.length : lineEnd;
			const line = text.slice(i, endOfLine);
			const isBlank = /^[ \t]*$/.test(line);

			if (prevLineBlank && INDENTED_CODE_RE.test(line) && !isBlank) {
				push(text.slice(plainStart, i), false);
				const blockStart = i;
				let pos = lineEnd === -1 ? text.length : lineEnd + 1;
				let blockEnd = pos;
				while (pos < text.length) {
					const nextNl = text.indexOf('\n', pos);
					const curEnd = nextNl === -1 ? text.length : nextNl;
					const curLine = text.slice(pos, curEnd);
					if (/^[ \t]*$/.test(curLine)) {
						pos = nextNl === -1 ? text.length : nextNl + 1;
						continue;
					}
					if (INDENTED_CODE_RE.test(curLine)) {
						pos = nextNl === -1 ? text.length : nextNl + 1;
						blockEnd = pos;
						continue;
					}
					break;
				}
				push(text.slice(blockStart, blockEnd), true);
				i = blockEnd;
				plainStart = blockEnd;
				atLineStart = true;
				prevLineBlank = true;
				continue;
			}

			const open = FENCE_OPEN_RE.exec(line);
			if (open) {
				const fenceChar = open[1][0];
				const fenceLen = open[1].length;
				const info = open[2] ?? '';
				const validOpen = fenceChar !== '`' || !info.includes('`');
				if (validOpen) {
					push(text.slice(plainStart, i), false);
					const fenceStart = i;
					let pos = lineEnd === -1 ? text.length : lineEnd + 1;
					while (pos < text.length) {
						const nextNl = text.indexOf('\n', pos);
						const curEnd = nextNl === -1 ? text.length : nextNl;
						const curLine = text.slice(pos, curEnd);
						const trimmed = curLine.replace(/^[ \t]{0,3}/, '');
						let run = 0;
						while (run < trimmed.length && trimmed[run] === fenceChar) {
							run += 1;
						}
						if (run >= fenceLen && /^[ \t]*$/.test(trimmed.slice(run))) {
							pos = nextNl === -1 ? text.length : nextNl + 1;
							break;
						}
						pos = nextNl === -1 ? text.length : nextNl + 1;
					}
					push(text.slice(fenceStart, pos), true);
					i = pos;
					plainStart = pos;
					atLineStart = true;
					prevLineBlank = true;
					continue;
				}
			}

			prevLineBlank = isBlank;
		}

		const ch = text[i];
		if (ch === '`') {
			let ticks = 0;
			while (i + ticks < text.length && text[i + ticks] === '`') {
				ticks += 1;
			}
			let scan = i + ticks;
			let closeEnd = -1;
			while (scan < text.length) {
				if (text[scan] === '`') {
					let run = 0;
					while (scan + run < text.length && text[scan + run] === '`') {
						run += 1;
					}
					if (run === ticks) {
						closeEnd = scan + run;
						break;
					}
					scan += run;
				} else {
					scan += 1;
				}
			}
			if (closeEnd !== -1) {
				push(text.slice(plainStart, i), false);
				push(text.slice(i, closeEnd), true);
				atLineStart = text[closeEnd - 1] === '\n';
				i = closeEnd;
				plainStart = closeEnd;
				continue;
			}
			i += ticks;
			atLineStart = false;
			continue;
		}

		atLineStart = ch === '\n';
		i += 1;
	}

	if (plainStart < text.length) {
		push(text.slice(plainStart), false);
	}
	return segments;
};

const rewritePlainSegment = (
	segment: string,
	removedKind: AttachmentKind,
	removedNumber: number,
	maxForKind: number,
): { text: string; changed: boolean } => {
	ATTACHMENT_REF_RE.lastIndex = 0;
	let out = '';
	let last = 0;
	let changed = false;
	let match: RegExpExecArray | null = null;

	while ((match = ATTACHMENT_REF_RE.exec(segment)) !== null) {
		const [full, rawKind, rawNum, rawSuffix] = match;
		const kind: AttachmentKind =
			rawKind.toLowerCase() === 'image' ? 'image' : 'file';
		if (kind !== removedKind) continue;
		const num = Number.parseInt(rawNum, 10);
		if (num < removedNumber || num > maxForKind) continue;

		const beforeChunk = segment.slice(last, match.index);
		out += beforeChunk;
		last = match.index + full.length;
		changed = true;

		if (num > removedNumber) {
			const nextNum = num - 1;
			out +=
				rawSuffix !== undefined
					? `[${rawKind} #${nextNum}: ${rawSuffix}]`
					: `[${rawKind} #${nextNum}]`;
			continue;
		}

		// Removed token: clean up only a single adjacent space if needed.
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

export const rewriteRefsOnAttachmentRemoval = (
	text: string,
	attachments: readonly Attachment[],
	removedIndex: number,
): string => {
	if (!text) return text;
	const numbered = numberAttachments(attachments);
	const removed = numbered[removedIndex];
	if (!removed) return text;

	const maxForKind = numbered.filter((n) => n.kind === removed.kind).length;
	let changed = false;
	const out = splitMarkdownSegments(text)
		.map((seg) => {
			if (seg.isCode) return seg.text;
			const res = rewritePlainSegment(
				seg.text,
				removed.kind,
				removed.number,
				maxForKind,
			);
			if (res.changed) changed = true;
			return res.text;
		})
		.join('');

	return changed ? out : text;
};

const stripForgedAttachmentRefs = (root: DocumentFragment): void => {
	root.querySelectorAll('.att-ref-chip').forEach((el) => {
		el.replaceWith(...Array.from(el.childNodes));
	});
	root.querySelectorAll('[data-att-ref]').forEach((el) => {
		el.removeAttribute('data-att-ref');
	});
};

export const highlightAttachmentRefs = (
	html: string,
	attachments?: readonly Attachment[],
): string => {
	if (!html || typeof document === 'undefined') return html;

	const tpl = document.createElement('template');
	tpl.innerHTML = html;
	stripForgedAttachmentRefs(tpl.content);

	if (!attachments || attachments.length === 0) return tpl.innerHTML;

	const numbered = numberAttachments(attachments);
	const lookup = new Map<string, NumberedAttachment>();
	for (const item of numbered) {
		lookup.set(`${item.kind}-${item.number}`, item);
	}

	const walker = document.createTreeWalker(tpl.content, NodeFilter.SHOW_TEXT);
	const texts: Text[] = [];
	for (let n = walker.nextNode(); n; n = walker.nextNode()) {
		texts.push(n as Text);
	}

	for (const textNode of texts) {
		if (textNode.parentElement?.closest('pre, code, a, .att-ref-chip')) {
			continue;
		}
		const raw = textNode.data;
		ATTACHMENT_REF_RE.lastIndex = 0;
		let match: RegExpExecArray | null = null;
		let last = 0;
		let replaced = false;

		while ((match = ATTACHMENT_REF_RE.exec(raw)) !== null) {
			const kind: AttachmentKind =
				match[1].toLowerCase() === 'image' ? 'image' : 'file';
			const num = Number.parseInt(match[2], 10);
			const target = lookup.get(`${kind}-${num}`);
			if (!target) continue;

			if (match.index > last) {
				textNode.before(document.createTextNode(raw.slice(last, match.index)));
			}
			const chip = document.createElement('span');
			chip.className = `att-ref-chip att-ref-${kind}`;
			chip.dataset.attRef = `${kind}-${num}`;
			chip.title = target.attachment.name;
			chip.textContent = match[0];
			textNode.before(chip);

			last = match.index + match[0].length;
			replaced = true;
		}

		if (replaced) {
			if (last < raw.length) {
				textNode.before(document.createTextNode(raw.slice(last)));
			}
			textNode.remove();
		}
	}

	return tpl.innerHTML;
};
