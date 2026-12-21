import { renderMarkdown } from '@/decisions/markdown';
import { findPathSpans, isAbsolutePath, type OpenInScope } from './openInApp';
import type { ChatMessage } from './types';

export type StatusTone = 'working' | 'waiting' | 'failed' | 'idle' | 'done';
export type ShownKind = 'text' | 'decision' | 'system';

export type TimelineItem =
	| { type: 'day'; key: string; ts: number }
	| { type: 'message'; message: ChatMessage; grouped: boolean };

const MONTHS = [
	'Jan',
	'Feb',
	'Mar',
	'Apr',
	'May',
	'Jun',
	'Jul',
	'Aug',
	'Sep',
	'Oct',
	'Nov',
	'Dec',
];

const TONES: readonly StatusTone[] = [
	'working',
	'waiting',
	'failed',
	'idle',
	'done',
];

export const formatCtx = (tokens: number): string =>
	tokens >= 1000 ? `${Math.round(tokens / 1000)}k` : String(tokens);

const pad = (n: number) => String(n).padStart(2, '0');

export const dayKey = (ts: number): string => {
	const d = new Date(ts);
	return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
};

export const formatTime = (ts: number, now: number): string => {
	const d = new Date(ts);
	if (dayKey(ts) === dayKey(now)) {
		return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
	}
	const base = `${MONTHS[d.getMonth()]} ${d.getDate()}`;
	return d.getFullYear() === new Date(now).getFullYear()
		? base
		: `${base}, ${d.getFullYear()}`;
};

export const statusTone = (state?: string): StatusTone =>
	TONES.find((tone) => tone === state) ?? 'idle';

export const shownKind = (message: Pick<ChatMessage, 'kind'>): ShownKind =>
	message.kind === 'text'
		? 'text'
		: message.kind === 'decision'
			? 'decision'
			: 'system';

export const groupMessages = (messages: ChatMessage[]): TimelineItem[] => {
	const items: TimelineItem[] = [];
	let prev: ChatMessage | null = null;
	for (const message of messages) {
		const key = dayKey(message.ts_ms);
		const newDay = !prev || dayKey(prev.ts_ms) !== key;
		if (newDay) items.push({ type: 'day', key, ts: message.ts_ms });
		const grouped =
			!newDay &&
			prev !== null &&
			shownKind(prev) === 'text' &&
			shownKind(message) === 'text' &&
			prev.author.kind === message.author.kind &&
			prev.author.id === message.author.id &&
			!!prev.user_turn === !!message.user_turn;
		items.push({ type: 'message', message, grouped });
		prev = message;
	}
	return items;
};

export const quotePreview = (bodyMd: string, max = 120): string => {
	const text = bodyMd
		.replace(/```/g, ' ')
		.replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
		.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
		.replace(/^\s{0,3}(#{1,6}|>|[-*+]|\d+\.)\s+/gm, '')
		.replace(/[`*_~]/g, '')
		.replace(/\s+/g, ' ')
		.trim();
	return text.length > max ? `${text.slice(0, max - 1)}…` : text;
};

export const renderBody = (bodyMd: string): string => renderMarkdown(bodyMd);

const EXTERNAL_SCHEMES = new Set(['http:', 'https:', 'mailto:']);
const HTTP_SCHEMES = new Set(['http:', 'https:']);

export const isHttpLinkUrl = (href: string): boolean => {
	const trimmed = href.trim();
	if (!trimmed) return false;
	try {
		const parsed = new URL(trimmed);
		return HTTP_SCHEMES.has(parsed.protocol) && parsed.hostname.length > 0;
	} catch {
		return false;
	}
};

export const isExternalUrl = (href: string): boolean => {
	const trimmed = href.trim();
	if (!trimmed) return false;
	try {
		const parsed = new URL(trimmed);
		if (!EXTERNAL_SCHEMES.has(parsed.protocol)) return false;
		if (parsed.protocol === 'mailto:') {
			return parsed.pathname.length > 0 || parsed.search.length > 0;
		}
		return parsed.hostname.length > 0;
	} catch {
		return false;
	}
};

export const clickedExternalLink = (event: MouseEvent): string | null => {
	const target = event.target;
	if (!(target instanceof Element)) return null;
	const anchor = target.closest('a[href]');
	if (!anchor) return null;
	event.preventDefault();
	const href = (anchor.getAttribute('href') ?? '').trim();
	return isExternalUrl(href) ? href : null;
};

export interface CopyLabels {
	copy: string;
	copied: string;
}

export interface BlockLabels extends CopyLabels {
	outbox?: string;
	wrap?: string;
}

const AUTO_WRAP_LANGUAGES = new Set([
	'text',
	'plaintext',
	'txt',
	'md',
	'markdown',
]);

export const codeBlockLanguage = (block: Element): string | null => {
	const className = block.querySelector('code')?.getAttribute('class') ?? '';
	return /(?:^|\s)language-(\S+)/.exec(className)?.[1]?.toLowerCase() ?? null;
};

export const shouldAutoWrapCodeBlock = (block: Element): boolean => {
	const language = codeBlockLanguage(block);
	return language !== null && AUTO_WRAP_LANGUAGES.has(language);
};

const COPIED_MS = 1500;
const copyTimers = new WeakMap<HTMLElement, number>();

const copyButton = (labels: CopyLabels): HTMLButtonElement => {
	const btn = document.createElement('button');
	btn.type = 'button';
	btn.className = 'blk-copy';
	btn.textContent = labels.copy;
	btn.setAttribute('aria-label', labels.copy);
	btn.dataset.copyLabel = labels.copy;
	btn.dataset.copiedLabel = labels.copied;
	return btn;
};

const wrapButton = (label: string, wrapped: boolean): HTMLButtonElement => {
	const btn = document.createElement('button');
	btn.type = 'button';
	btn.className = wrapped ? 'blk-wrap active' : 'blk-wrap';
	btn.textContent = label;
	btn.setAttribute('aria-label', label);
	btn.setAttribute('aria-pressed', String(wrapped));
	return btn;
};

const outboxButton = (label: string): HTMLButtonElement => {
	const btn = document.createElement('button');
	btn.type = 'button';
	btn.className = 'blk-outbox';
	btn.textContent = '📤';
	btn.title = label;
	btn.setAttribute('aria-label', label);
	return btn;
};

export const addCopyButtons = (html: string, labels: BlockLabels): string => {
	const tpl = document.createElement('template');
	tpl.innerHTML = html;
	const targets = Array.from(
		tpl.content.querySelectorAll('pre, blockquote, .bigcode'),
	).filter((el) => {
		if (el.tagName === 'PRE') return !el.closest('.bigcode, blockquote');
		if (el.tagName === 'BLOCKQUOTE')
			return !el.parentElement?.closest('blockquote');
		return !el.parentElement?.closest('blockquote');
	});
	for (const el of targets) {
		const blk = document.createElement('div');
		blk.className = 'blk';
		el.before(blk);
		const isCodeBlock = el.tagName !== 'BLOCKQUOTE';
		const wrapped = isCodeBlock && shouldAutoWrapCodeBlock(el);
		if (wrapped) blk.classList.add('blk-wrapped');
		if (isCodeBlock && (labels.outbox || labels.wrap)) {
			const tools = document.createElement('div');
			tools.className = 'blk-tools';
			if (labels.outbox) tools.append(outboxButton(labels.outbox));
			if (labels.wrap) tools.append(wrapButton(labels.wrap, wrapped));
			tools.append(copyButton(labels));
			blk.append(tools, el);
		} else {
			blk.append(copyButton(labels), el);
		}
	}
	return tpl.innerHTML;
};

export const toggleCodeBlockWrap = (btn: HTMLElement): boolean => {
	const block = btn.closest('.blk');
	if (!block) return false;
	const wrapped = block.classList.toggle('blk-wrapped');
	btn.classList.toggle('active', wrapped);
	btn.setAttribute('aria-pressed', String(wrapped));
	return wrapped;
};

const LINK_COPY_ICON_HTML =
	'<svg class="icon-copy" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
	'<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 0 1 2-2h8"/>' +
	'</svg>' +
	'<svg class="icon-check" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
	'<path d="M5 12l5 5 9-10"/>' +
	'</svg>';

const linkCopyButton = (
	href: string,
	labels: CopyLabels,
): HTMLButtonElement => {
	const btn = document.createElement('button');
	btn.type = 'button';
	btn.className = 'link-copy-btn';
	btn.setAttribute('data-copy-href', href);
	btn.setAttribute('aria-label', labels.copy);
	btn.setAttribute('title', labels.copy);
	btn.dataset.copyLabel = labels.copy;
	btn.dataset.copiedLabel = labels.copied;
	btn.innerHTML = LINK_COPY_ICON_HTML;
	return btn;
};

export interface OpenInButtonLabels extends OpenInScope {
	label: string;
}

const openInButton = (kind: 'link' | 'path', value: string, label: string) => {
	const btn = document.createElement('button');
	btn.type = 'button';
	btn.className = 'open-in-btn';
	btn.textContent = '▾';
	btn.setAttribute('aria-label', label);
	btn.setAttribute('title', label);
	btn.setAttribute('aria-haspopup', 'menu');
	btn.dataset.openKind = kind;
	btn.dataset.openValue = value;
	return btn;
};

const stripForgedOpenIn = (root: DocumentFragment): void => {
	root.querySelectorAll('.open-in-btn').forEach((el) => el.remove());
	root.querySelectorAll('.open-path').forEach((el) => {
		el.replaceWith(...Array.from(el.childNodes));
	});
	root
		.querySelectorAll('[data-open-path], [data-open-value], [data-open-kind]')
		.forEach((el) => {
			el.removeAttribute('data-open-path');
			el.removeAttribute('data-open-value');
			el.removeAttribute('data-open-kind');
		});
};

const wrapPath = (node: Element | Text, value: string, label: string): void => {
	const span = document.createElement('span');
	span.className = 'open-path';
	span.dataset.openPath = value;
	node.replaceWith(span);
	span.append(node);
	span.after(openInButton('path', value, label));
};

const splitPathText = (node: Text, label: string): void => {
	const text = node.data;
	const spans = findPathSpans(text);
	if (spans.length === 0) return;
	let last = 0;
	for (const span of spans) {
		if (span.start > last)
			node.before(document.createTextNode(text.slice(last, span.start)));
		const piece = document.createTextNode(text.slice(span.start, span.end));
		node.before(piece);
		wrapPath(piece, span.value, label);
		last = span.end;
	}
	if (last < text.length)
		node.before(document.createTextNode(text.slice(last)));
	node.remove();
};

const addPathButtons = (root: DocumentFragment, label: string): void => {
	const codes = Array.from(root.querySelectorAll('code')).filter(
		(code) => !code.closest('pre, a'),
	);
	for (const code of codes) {
		const value = (code.textContent ?? '').trim();
		if (isAbsolutePath(value)) wrapPath(code, value, label);
	}
	const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
	const texts: Text[] = [];
	for (let n = walker.nextNode(); n; n = walker.nextNode())
		texts.push(n as Text);
	for (const text of texts) {
		if (text.parentElement?.closest('a, pre, code, .open-path')) continue;
		splitPathText(text, label);
	}
};

export const addLinkCopyButtons = (
	html: string,
	labels: CopyLabels,
	openIn?: OpenInButtonLabels,
): string => {
	if (!html) return html;
	const tpl = document.createElement('template');
	tpl.innerHTML = html;
	stripForgedOpenIn(tpl.content);
	const anchors = Array.from(tpl.content.querySelectorAll('a[href]'));
	for (const anchor of anchors) {
		if (anchor.closest('pre')) continue;
		const href = (anchor.getAttribute('href') ?? '').trim();
		if (!isHttpLinkUrl(href)) continue;
		const hasCopy =
			anchor.nextElementSibling?.classList.contains('link-copy-btn') ?? false;
		if (!hasCopy) anchor.after(linkCopyButton(href, labels));
		if (!openIn?.links) continue;
		const trigger = anchor.nextElementSibling ?? anchor;
		trigger.after(openInButton('link', href, openIn.label));
	}
	if (openIn?.paths) addPathButtons(tpl.content, openIn.label);
	return tpl.innerHTML;
};

const codeText = (code: Element | null): string =>
	(code?.textContent ?? '').replace(/\n$/, '');

const BLOCK_TAGS = new Set([
	'P',
	'LI',
	'H1',
	'H2',
	'H3',
	'H4',
	'H5',
	'H6',
	'UL',
	'OL',
	'BLOCKQUOTE',
	'DIV',
	'TR',
	'TABLE',
	'HR',
]);

const walkText = (node: Node): string => {
	if (node.nodeType === Node.TEXT_NODE) return node.textContent ?? '';
	if (node.nodeType !== Node.ELEMENT_NODE) return '';
	const el = node as Element;
	if (el.tagName === 'BR') return '\n';
	if (el.tagName === 'SUMMARY') return '';
	if (el.tagName === 'PRE') return `${codeText(el.querySelector('code'))}\n`;
	const inner = Array.from(el.childNodes).map(walkText).join('');
	if (el.tagName === 'TD' || el.tagName === 'TH') return `${inner}\t`;
	return BLOCK_TAGS.has(el.tagName) ? `${inner}\n` : inner;
};

const quoteText = (quote: Element): string => {
	const clone = quote.cloneNode(true) as Element;
	clone
		.querySelectorAll(
			'.blk-tools, .blk-copy, .blk-wrap, .link-copy-btn, .open-in-btn, .bigcode > pre',
		)
		.forEach((el) => el.remove());
	return walkText(clone)
		.replace(/\t+\n/g, '\n')
		.trim()
		.replace(/\n{3,}/g, '\n\n');
};

export const copyBlockText = (block: Element | null): string => {
	const target = block?.lastElementChild;
	if (!target) return '';
	if (target.tagName === 'BLOCKQUOTE') return quoteText(target);
	if (target.classList.contains('bigcode'))
		return codeText(target.querySelector('details pre code'));
	return codeText(target.querySelector('code'));
};

const execCopy = (text: string): boolean => {
	const area = document.createElement('textarea');
	area.value = text;
	area.setAttribute('readonly', '');
	area.style.position = 'fixed';
	area.style.opacity = '0';
	document.body.appendChild(area);
	area.select();
	try {
		return document.execCommand('copy');
	} catch {
		return false;
	} finally {
		area.remove();
	}
};

export const copyText = async (text: string): Promise<boolean> => {
	try {
		await navigator.clipboard.writeText(text);
		return true;
	} catch {
		return execCopy(text);
	}
};

const setButtonLabel = (btn: HTMLElement, label: string): void => {
	btn.textContent = label;
	btn.setAttribute('aria-label', label);
};

export const flashCopied = (btn: HTMLElement): void => {
	window.clearTimeout(copyTimers.get(btn));
	setButtonLabel(btn, btn.dataset.copiedLabel ?? '');
	copyTimers.set(
		btn,
		window.setTimeout(
			() => setButtonLabel(btn, btn.dataset.copyLabel ?? ''),
			COPIED_MS,
		),
	);
};

const setLinkButtonState = (
	btn: HTMLElement,
	copied: boolean,
	label: string,
): void => {
	btn.classList.toggle('copied', copied);
	btn.setAttribute('aria-label', label);
	btn.setAttribute('title', label);
};

export const flashLinkCopied = (btn: HTMLElement): void => {
	window.clearTimeout(copyTimers.get(btn));
	setLinkButtonState(btn, true, btn.dataset.copiedLabel ?? '');
	copyTimers.set(
		btn,
		window.setTimeout(
			() => setLinkButtonState(btn, false, btn.dataset.copyLabel ?? ''),
			COPIED_MS,
		),
	);
};

const DECISION_CARD_ID_EXACT = /^c_[0-9a-f]{32}$/;
const DECISION_CARD_PREFIX_EXACT = /^c_[0-9a-f]{8,31}$/;
const DECISION_CARD_ID_INLINE = /\bc_[0-9a-f]{32}\b/g;
const DECISION_CARD_PREFIX_INLINE = /\bc_[0-9a-f]{8,31}\b/g;
const DECISION_CARD_TOKEN_INLINE = /\bc_[0-9a-f]{8,32}\b/g;

export const isDecisionCardId = (value: string): boolean =>
	DECISION_CARD_ID_EXACT.test(value);

export const isDecisionCardPrefix = (value: string): boolean =>
	DECISION_CARD_PREFIX_EXACT.test(value);

const stripForgedDecisionCards = (root: DocumentFragment): void => {
	root.querySelectorAll('.decision-card-pill').forEach((el) => {
		el.replaceWith(...Array.from(el.childNodes));
	});
	root.querySelectorAll('[data-decision-card]').forEach((el) => {
		el.removeAttribute('data-decision-card');
	});
};

export const DECISION_CARD_TITLE_MAX_LEN = 56;

export const truncateDecisionCardTitle = (
	title: string,
	max = DECISION_CARD_TITLE_MAX_LEN,
): string => {
	const normalized = title.replace(/\s+/g, ' ').trim();
	if (!normalized) return '';
	const chars = Array.from(normalized);
	if (chars.length <= max) return normalized;
	return `${chars
		.slice(0, Math.max(1, max - 1))
		.join('')
		.trimEnd()}…`;
};

const decisionCardPill = (
	cardId: string,
	label?: string,
	resolvedTitle?: string | null,
): HTMLButtonElement => {
	const btn = document.createElement('button');
	btn.type = 'button';
	btn.className = 'decision-card-pill';
	btn.dataset.decisionCard = cardId;
	const fullTitle =
		typeof resolvedTitle === 'string'
			? resolvedTitle.replace(/\s+/g, ' ').trim()
			: '';
	if (fullTitle) {
		btn.classList.add('has-title');
		btn.textContent = truncateDecisionCardTitle(fullTitle);
		const tooltip = `${fullTitle} (${cardId})`;
		btn.title = tooltip;
		btn.setAttribute('aria-label', label ? `${label}: ${tooltip}` : tooltip);
	} else {
		btn.textContent = cardId;
		if (label) {
			btn.title = label;
			btn.setAttribute('aria-label', `${label}: ${cardId}`);
		}
	}
	return btn;
};

const splitDecisionCardText = (
	node: Text,
	label?: string,
	resolveTitle?: (cardId: string) => string | null | undefined,
	resolvePrefix?: (prefix: string) => string | null | undefined,
): void => {
	const text = node.data;
	DECISION_CARD_TOKEN_INLINE.lastIndex = 0;
	let match = DECISION_CARD_TOKEN_INLINE.exec(text);
	if (!match) return;
	const parts: Array<string | HTMLButtonElement> = [];
	let last = 0;
	let replaced = false;
	while (match) {
		const start = match.index;
		const token = match[0];
		let fullId: string | null = null;
		if (isDecisionCardId(token)) {
			fullId = token;
		} else if (resolvePrefix) {
			const resolved = resolvePrefix(token);
			if (resolved && isDecisionCardId(resolved)) {
				fullId = resolved;
			}
		}
		if (fullId) {
			if (start > last) parts.push(text.slice(last, start));
			parts.push(decisionCardPill(fullId, label, resolveTitle?.(fullId)));
			last = start + token.length;
			replaced = true;
		}
		match = DECISION_CARD_TOKEN_INLINE.exec(text);
	}
	if (!replaced) return;
	if (last < text.length) parts.push(text.slice(last));
	for (const part of parts) {
		node.before(
			typeof part === 'string' ? document.createTextNode(part) : part,
		);
	}
	node.remove();
};

const DECISION_CARD_SKIP_SELECTOR =
	'a, pre, code, .decision-card-pill, .open-in-btn, .link-copy-btn, .blk-tools';
const DECISION_CARD_CODE_SKIP_SELECTOR =
	'pre, a, .decision-card-pill, .open-in-btn, .link-copy-btn, .blk-tools';

export const extractDecisionCardIds = (html: string): string[] => {
	if (!html || !html.includes('c_')) return [];
	const tpl = document.createElement('template');
	tpl.innerHTML = html;
	stripForgedDecisionCards(tpl.content);
	const walker = document.createTreeWalker(tpl.content, NodeFilter.SHOW_TEXT);
	const ids = new Set<string>();
	for (let n = walker.nextNode(); n; n = walker.nextNode()) {
		const text = n as Text;
		if (text.parentElement?.closest(DECISION_CARD_SKIP_SELECTOR)) continue;
		DECISION_CARD_ID_INLINE.lastIndex = 0;
		for (
			let match = DECISION_CARD_ID_INLINE.exec(text.data);
			match;
			match = DECISION_CARD_ID_INLINE.exec(text.data)
		) {
			ids.add(match[0]);
		}
	}
	return Array.from(ids);
};

export const extractDecisionCardPrefixes = (html: string): string[] => {
	if (!html || !html.includes('c_')) return [];
	const tpl = document.createElement('template');
	tpl.innerHTML = html;
	stripForgedDecisionCards(tpl.content);
	const prefixes = new Set<string>();
	for (const code of Array.from(tpl.content.querySelectorAll('code'))) {
		if (code.childElementCount > 0) continue;
		if (code.closest(DECISION_CARD_CODE_SKIP_SELECTOR)) continue;
		const token = (code.textContent ?? '').trim();
		if (isDecisionCardPrefix(token)) prefixes.add(token);
	}
	const walker = document.createTreeWalker(tpl.content, NodeFilter.SHOW_TEXT);
	for (let n = walker.nextNode(); n; n = walker.nextNode()) {
		const text = n as Text;
		if (text.parentElement?.closest(DECISION_CARD_SKIP_SELECTOR)) continue;
		DECISION_CARD_PREFIX_INLINE.lastIndex = 0;
		for (
			let match = DECISION_CARD_PREFIX_INLINE.exec(text.data);
			match;
			match = DECISION_CARD_PREFIX_INLINE.exec(text.data)
		) {
			prefixes.add(match[0]);
		}
	}
	return Array.from(prefixes);
};

export const addDecisionCardPills = (
	html: string,
	label?: string,
	resolveTitle?: (cardId: string) => string | null | undefined,
	resolvePrefix?: (prefix: string) => string | null | undefined,
): string => {
	if (!html) return html;
	const tpl = document.createElement('template');
	tpl.innerHTML = html;
	stripForgedDecisionCards(tpl.content);
	if (resolvePrefix) {
		for (const code of Array.from(tpl.content.querySelectorAll('code'))) {
			if (code.childElementCount > 0) continue;
			if (code.closest(DECISION_CARD_CODE_SKIP_SELECTOR)) continue;
			const token = (code.textContent ?? '').trim();
			if (!isDecisionCardPrefix(token)) continue;
			const fullId = resolvePrefix(token);
			if (!fullId || !isDecisionCardId(fullId)) continue;
			code.replaceWith(decisionCardPill(fullId, label, resolveTitle?.(fullId)));
		}
	}
	const walker = document.createTreeWalker(tpl.content, NodeFilter.SHOW_TEXT);
	const texts: Text[] = [];
	for (let n = walker.nextNode(); n; n = walker.nextNode())
		texts.push(n as Text);
	for (const text of texts) {
		if (text.parentElement?.closest(DECISION_CARD_SKIP_SELECTOR)) continue;
		splitDecisionCardText(text, label, resolveTitle, resolvePrefix);
	}
	return tpl.innerHTML;
};

export const clickedDecisionCard = (event: MouseEvent): string | null => {
	const target = event.target;
	if (!(target instanceof Element)) return null;
	const pill = target.closest<HTMLElement>(
		'.decision-card-pill[data-decision-card]',
	);
	if (!pill) return null;
	const cardId = (pill.getAttribute('data-decision-card') ?? '').trim();
	if (!isDecisionCardId(cardId)) return null;
	event.preventDefault();
	event.stopPropagation();
	return cardId;
};

export const handleLinkCopyClick = (event: MouseEvent): boolean => {
	const target = event.target;
	if (!(target instanceof Element)) return false;
	const btn = target.closest<HTMLElement>('.link-copy-btn');
	if (!btn) return false;
	event.preventDefault();
	event.stopPropagation();
	const href = (btn.getAttribute('data-copy-href') ?? '').trim();
	if (isHttpLinkUrl(href)) {
		void copyText(href).then((ok) => {
			if (ok) flashLinkCopied(btn);
		});
	}
	return true;
};
