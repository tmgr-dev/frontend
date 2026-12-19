import type { ManagerChatMessageSpec } from '@/pluginSystem/broker';
import type { ManagerChatActionSnapshot } from '@/pluginSystem/host';
import { Marked, type Token, type Tokens } from 'marked';
import { roomKey, type ChatMessage, type RoomInfo } from './types';

const EXCERPT_MAX = 1500;
const TASK_TITLE_MAX = 255;
const UNSAFE_URL_CHARS = /[\u0000-\u001f\u007f\s<>]/;
const markdownParser = new Marked({ gfm: true, breaks: true, async: false });

export const safeExternalUrl = (
	url: string | undefined,
): string | undefined => {
	if (!url || UNSAFE_URL_CHARS.test(url)) return undefined;
	try {
		const parsed = new URL(url);
		if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
			return undefined;
		}
		return parsed.href.replace(/\(/g, '%28').replace(/\)/g, '%29');
	} catch {
		return undefined;
	}
};

export const isSafeExternalUrl = (url: string | undefined): boolean =>
	safeExternalUrl(url) !== undefined;

export const pluginActionKey = (
	pluginId: string,
	actionId: string,
	messageId: string,
): string => `${pluginId}:${actionId}:${messageId}`;

const escapeMarkdownLiteral = (text: string): string =>
	text
		.replace(/[\\[\]()<>`]/g, '\\$&')
		.replace(/:\/\//g, '\\://')
		.replace(/@/g, '\\@');

const escapeLinkLabel = (text: string): string =>
	text.replace(/[\\[\]()<>`]/g, '').trim();

const renderTokens = (tokens: readonly Token[] | undefined): string => {
	if (!tokens?.length) return '';
	const out: string[] = [];
	for (const token of tokens) {
		switch (token.type) {
			case 'html':
			case 'def':
				break;
			case 'space':
			case 'br':
			case 'hr':
				out.push('\n');
				break;
			case 'link': {
				const link = token as Tokens.Link;
				const label = escapeLinkLabel(
					link.tokens?.length ? renderTokens(link.tokens) : link.text,
				);
				const safeHref = safeExternalUrl(link.href);
				if (safeHref) {
					out.push(
						label && label !== safeHref
							? `[${label}](<${safeHref}>)`
							: `<${safeHref}>`,
					);
				} else if (label) {
					out.push(escapeMarkdownLiteral(label));
				}
				break;
			}
			case 'image': {
				const img = token as Tokens.Image;
				const alt = escapeLinkLabel(img.text);
				if (alt) out.push(escapeMarkdownLiteral(alt));
				break;
			}
			case 'code': {
				const code = token as Tokens.Code;
				out.push(escapeMarkdownLiteral(code.text));
				out.push('\n');
				break;
			}
			case 'codespan': {
				const span = token as Tokens.Codespan;
				out.push(escapeMarkdownLiteral(span.text));
				break;
			}
			case 'paragraph':
			case 'heading': {
				const block = token as Tokens.Paragraph | Tokens.Heading;
				out.push(
					block.tokens?.length
						? renderTokens(block.tokens)
						: escapeMarkdownLiteral(block.text),
				);
				out.push('\n');
				break;
			}
			case 'blockquote': {
				const bq = token as Tokens.Blockquote;
				out.push(renderTokens(bq.tokens));
				break;
			}
			case 'list': {
				const list = token as Tokens.List;
				for (const item of list.items) {
					const itemText = renderTokens(item.tokens).trim();
					if (itemText) out.push(`- ${itemText}\n`);
				}
				break;
			}
			case 'list_item': {
				const item = token as Tokens.ListItem;
				out.push(renderTokens(item.tokens));
				break;
			}
			case 'table': {
				const table = token as Tokens.Table;
				const header = table.header
					.map((c) => renderTokens(c.tokens).trim())
					.join(' | ');
				if (header) out.push(`${header}\n`);
				for (const row of table.rows) {
					out.push(
						`${row.map((c) => renderTokens(c.tokens).trim()).join(' | ')}\n`,
					);
				}
				break;
			}
			case 'strong':
			case 'em':
			case 'del': {
				const inline = token as Tokens.Strong | Tokens.Em | Tokens.Del;
				out.push(renderTokens(inline.tokens));
				break;
			}
			case 'escape': {
				const esc = token as Tokens.Escape;
				out.push(escapeMarkdownLiteral(esc.text));
				break;
			}
			case 'text': {
				const txt = token as Tokens.Text;
				out.push(
					txt.tokens?.length
						? renderTokens(txt.tokens)
						: escapeMarkdownLiteral(txt.text),
				);
				break;
			}
			default: {
				const generic = token as Tokens.Generic;
				if (Array.isArray(generic.tokens)) {
					out.push(renderTokens(generic.tokens));
				} else if (typeof generic.text === 'string') {
					out.push(escapeMarkdownLiteral(generic.text));
				}
				break;
			}
		}
	}
	return out.join('');
};

export const sanitizePluginText = (raw: string): string => {
	if (!raw) return '';
	const tokens = markdownParser.lexer(raw);
	return renderTokens(tokens)
		.replace(/\n{3,}/g, '\n\n')
		.trim();
};

const sanitizeInlineLabel = (raw: string): string =>
	sanitizePluginText(raw)
		.replace(/[[\]()<>`]/g, '')
		.replace(/[\r\n]+/g, ' ')
		.replace(/\s+/g, ' ')
		.trim();

export const pluginActionsForMessage = (
	actions: readonly ManagerChatActionSnapshot[],
	message: ChatMessage,
): ManagerChatActionSnapshot[] => {
	if (
		message.author.kind === 'system' ||
		(message.kind !== 'text' && message.kind !== 'decision')
	) {
		return [];
	}
	return actions.filter((action) => {
		if (action.scope === 'all') return true;
		return (
			message.room.kind === 'plugin' &&
			message.room.plugin_id === action.pluginId
		);
	});
};

export const toPluginActionMessage = (
	message: ChatMessage,
): ManagerChatMessageSpec => ({
	id: message.id,
	roomId: message.room.external_room_id ?? roomKey(message.room),
	authorName: message.author.name || message.author.id || 'Unknown',
	authorId: message.author.id || '',
	isSelf: message.author.kind === 'owner',
	tsMs: message.ts_ms,
	bodyMd: message.body_md,
	...(message.reply_to ? { replyToId: message.reply_to } : {}),
});

const clipExcerpt = (body: string, max = EXCERPT_MAX): string => {
	const trimmed = body.trim();
	if (trimmed.length <= max) return trimmed;
	return `${trimmed.slice(0, max - 1).trimEnd()}…`;
};

const toBlockquote = (text: string): string => {
	const clipped = clipExcerpt(text);
	if (!clipped) return '> (empty message)';
	return clipped
		.split('\n')
		.map((line) => `> ${line}`)
		.join('\n');
};

const sourceMeta = (message: ChatMessage, room?: RoomInfo) => {
	const provider =
		sanitizeInlineLabel(
			room?.provider_title ||
				room?.provider_id ||
				message.room.provider_id ||
				'',
		) || 'External chat';
	const roomTitle = sanitizeInlineLabel(
		room?.title || message.room.external_room_id || '',
	);
	const author =
		sanitizeInlineLabel(message.author.name || message.author.id || '') ||
		'Unknown';
	const externalUrl = safeExternalUrl(room?.external_url);
	return { provider, roomTitle, author, externalUrl };
};

export const formatPluginDraftWithAiPrompt = (
	message: ChatMessage,
	room?: RoomInfo,
): string => {
	const { provider, roomTitle, author } = sourceMeta(message, room);
	const where = roomTitle ? `${provider} (${roomTitle})` : provider;
	return [
		`Draft a concise reply to this message from ${where} by ${author}:`,
		'',
		toBlockquote(sanitizePluginText(message.body_md)),
		'',
		'Write only the suggested reply text so I can review and send it myself.',
	].join('\n');
};

export const formatPluginSendToAgentDraft = (
	message: ChatMessage,
	room?: RoomInfo,
): string => {
	const { provider, roomTitle, author, externalUrl } = sourceMeta(
		message,
		room,
	);
	const where = roomTitle ? `${provider} · ${roomTitle}` : provider;
	const lines = [
		`From ${where} (${author}):`,
		toBlockquote(sanitizePluginText(message.body_md)),
	];
	if (externalUrl) lines.push(`Source: ${externalUrl}`);
	lines.push('');
	return `${lines.join('\n')}\n`;
};

export const buildPluginTaskPrefill = (
	message: ChatMessage,
	room?: RoomInfo,
): { title: string; description: string } => {
	const { provider, roomTitle, author, externalUrl } = sourceMeta(
		message,
		room,
	);
	const body = sanitizePluginText(message.body_md).trim();
	const firstLine =
		body
			.split('\n')
			.map((line) => line.replace(/^[#>*\-\s]+/, '').trim())
			.find((line) => line.length > 0) ?? '';
	const fallbackTitle = roomTitle
		? `[${provider}] ${roomTitle}`
		: `Message from ${author}`;
	const title = (firstLine || fallbackTitle).slice(0, TASK_TITLE_MAX);
	const where = roomTitle ? `${provider} · ${roomTitle}` : provider;
	const metaLines = [`Source: ${where} (${author})`];
	if (externalUrl) metaLines.push(externalUrl);
	const description = body
		? `${body}\n\n${metaLines.join('\n')}`
		: metaLines.join('\n');
	return { title, description };
};

export const agentTargetRooms = (rooms: readonly RoomInfo[]): RoomInfo[] => {
	const candidates = rooms.filter(
		(r) => r.room.kind === 'manager' || r.room.kind === 'session',
	);
	return [...candidates].sort((a, b) => {
		const rank = (r: RoomInfo) =>
			r.room.kind === 'manager' ? (r.local ? 0 : 1) : 2;
		return rank(a) - rank(b);
	});
};

export const defaultDraftTargetRoom = (
	rooms: readonly RoomInfo[],
): RoomInfo | undefined => agentTargetRooms(rooms)[0];

export const mergeStagedDraftText = (
	existing: string,
	addition: string,
): string => {
	if (!addition) return existing;
	if (!existing) return addition;
	const sep = existing.endsWith('\n') || existing.endsWith(' ') ? '' : '\n\n';
	return existing + sep + addition;
};
