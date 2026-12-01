import { clipboardImageName } from '@/utils/clipboardImages';
import { MAX_FILE_BYTES, type FileLike } from './store';
import { MAX_ATTACHMENTS } from './types';

const MAX_NAME_LEN = 180;
const GENERIC_CLIPBOARD_NAME =
	/^(?:blob|(?:image|clipboard|paste|pasted|screenshot)(?:\.[a-z0-9]+)?)$/i;
const WINDOWS_RESERVED_NAME = /^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/i;
const UNSAFE_NAME_CHARS = /[\p{Cc}\p{Cf}]/gu;

const asciiAt = (bytes: Uint8Array, start: number, text: string): boolean => {
	if (bytes.length < start + text.length) return false;
	for (let i = 0; i < text.length; i += 1) {
		if (bytes[start + i] !== text.charCodeAt(i)) return false;
	}
	return true;
};

export const sniffRasterImageMime = (bytes: Uint8Array): string | null => {
	if (
		bytes.length >= 8 &&
		bytes[0] === 0x89 &&
		bytes[1] === 0x50 &&
		bytes[2] === 0x4e &&
		bytes[3] === 0x47 &&
		bytes[4] === 0x0d &&
		bytes[5] === 0x0a &&
		bytes[6] === 0x1a &&
		bytes[7] === 0x0a
	) {
		return 'image/png';
	}
	if (
		bytes.length >= 3 &&
		bytes[0] === 0xff &&
		bytes[1] === 0xd8 &&
		bytes[2] === 0xff
	) {
		return 'image/jpeg';
	}
	if (asciiAt(bytes, 0, 'GIF87a') || asciiAt(bytes, 0, 'GIF89a')) {
		return 'image/gif';
	}
	if (asciiAt(bytes, 0, 'RIFF') && asciiAt(bytes, 8, 'WEBP')) {
		return 'image/webp';
	}
	if (bytes.length >= 2 && bytes[0] === 0x42 && bytes[1] === 0x4d) {
		return 'image/bmp';
	}
	if (bytes.length >= 12 && asciiAt(bytes, 4, 'ftyp')) {
		const boxSize =
			((bytes[0] << 24) | (bytes[1] << 16) | (bytes[2] << 8) | bytes[3]) >>> 0;
		const limit = Math.min(
			bytes.length,
			boxSize >= 12 ? boxSize : bytes.length,
		);
		if (asciiAt(bytes, 8, 'avif') || asciiAt(bytes, 8, 'avis')) {
			return 'image/avif';
		}
		for (let offset = 16; offset + 4 <= limit; offset += 4) {
			if (asciiAt(bytes, offset, 'avif') || asciiAt(bytes, offset, 'avis')) {
				return 'image/avif';
			}
		}
	}
	return null;
};

const htmlHasText = (html: string): boolean => {
	if (!html.trim()) return false;
	if (typeof DOMParser !== 'undefined') {
		const doc = new DOMParser().parseFromString(html, 'text/html');
		return (doc.body?.textContent ?? '').trim() !== '';
	}
	return html.replace(/<[^>]*>/g, '').trim() !== '';
};

const isGenericImageFile = (file: File): boolean => {
	const name = file.name.trim();
	const isImg =
		file.type.startsWith('image/') ||
		/\.(?:png|jpe?g|gif|webp|bmp|avif)$/i.test(name);
	return isImg && (name === '' || GENERIC_CLIPBOARD_NAME.test(name));
};

export const clipboardFiles = (
	data: DataTransfer | null | undefined,
): File[] => {
	if (!data) return [];
	const extracted: File[] = [];
	if (data.items && data.items.length > 0) {
		for (const item of Array.from(data.items as ArrayLike<DataTransferItem>)) {
			if (item.kind !== 'file') continue;
			const file = item.getAsFile();
			if (file) extracted.push(file);
		}
	}
	if (extracted.length === 0 && data.files && data.files.length > 0) {
		extracted.push(...Array.from(data.files));
	}
	if (extracted.length === 0) return [];

	const html = data.getData?.('text/html') ?? '';
	const plain = data.getData?.('text/plain') ?? '';
	if (
		html &&
		plain.trim() !== '' &&
		htmlHasText(html) &&
		extracted.every(isGenericImageFile)
	) {
		return [];
	}

	return extracted;
};

const sanitizeBaseName = (rawName: string): string => {
	const base = rawName.split(/[/\\]/).pop() ?? '';
	const cleaned = base.replace(UNSAFE_NAME_CHARS, '').trim();
	if (cleaned === '.' || cleaned === '..') return '';
	if (WINDOWS_RESERVED_NAME.test(cleaned)) return `file-${cleaned}`;
	return cleaned;
};

const clampNameLength = (name: string): string => {
	if (name.length <= MAX_NAME_LEN) return name;
	const dot = name.lastIndexOf('.');
	if (dot > 0 && name.length - dot <= 16) {
		const ext = name.slice(dot);
		return `${name.slice(0, MAX_NAME_LEN - ext.length)}${ext}`;
	}
	return name.slice(0, MAX_NAME_LEN);
};

export const normalizeAttachmentName = (
	rawName: string,
	mime: string,
	fromClipboard: boolean,
	at = new Date(),
	index = 0,
): string => {
	const cleaned = sanitizeBaseName(rawName);
	if (
		fromClipboard &&
		(cleaned === '' || GENERIC_CLIPBOARD_NAME.test(cleaned))
	) {
		if (mime.startsWith('image/')) {
			const base = clipboardImageName(mime, at);
			if (index <= 0) return base;
			const dot = base.lastIndexOf('.');
			return dot > 0
				? `${base.slice(0, dot)}-${index + 1}${base.slice(dot)}`
				: `${base}-${index + 1}`;
		}
		if (cleaned === '') {
			return index > 0 ? `pasted-file-${index + 1}` : 'pasted-file';
		}
	}
	return clampNameLength(cleaned || 'file');
};

const readBlobBytes = async (blob: Blob): Promise<Uint8Array> => {
	if (typeof blob.arrayBuffer === 'function') {
		return new Uint8Array(await blob.arrayBuffer());
	}
	return new Uint8Array(await new Response(blob).arrayBuffer());
};

const sha256Hex = async (bytes: Uint8Array): Promise<string> => {
	const copy = new Uint8Array(bytes.byteLength);
	copy.set(bytes);
	const digest = await crypto.subtle.digest('SHA-256', copy.buffer);
	return Array.from(new Uint8Array(digest), (b) =>
		b.toString(16).padStart(2, '0'),
	).join('');
};

export type PreparedAttachment =
	{ ok: true; file: FileLike } | { ok: false; error: string };

export const prepareAttachmentFile = async (
	file: File,
	options?: { fromClipboard?: boolean; at?: Date; index?: number },
): Promise<PreparedAttachment> => {
	const fromClipboard = options?.fromClipboard === true;
	const at = options?.at ?? new Date();
	const index = options?.index ?? 0;
	const rawType = (file.type || '').trim().toLowerCase();
	const initialName = normalizeAttachmentName(
		file.name || '',
		rawType || 'application/octet-stream',
		fromClipboard,
		at,
		index,
	);
	if (file.size === 0) {
		return { ok: false, error: `${initialName} is empty` };
	}
	if (file.size > MAX_FILE_BYTES) {
		return { ok: false, error: `${initialName} is larger than 25 MiB` };
	}
	let bytes: Uint8Array;
	try {
		bytes = await readBlobBytes(file);
	} catch {
		return { ok: false, error: `Could not read ${initialName}` };
	}
	if (bytes.byteLength === 0) {
		return { ok: false, error: `${initialName} is empty` };
	}
	if (bytes.byteLength > MAX_FILE_BYTES) {
		return { ok: false, error: `${initialName} is larger than 25 MiB` };
	}
	const sniffed = sniffRasterImageMime(bytes);
	const mime =
		sniffed !== null
			? sniffed
			: rawType.startsWith('image/') && rawType !== 'image/svg+xml'
				? 'application/octet-stream'
				: rawType || 'application/octet-stream';
	const name = normalizeAttachmentName(
		file.name || '',
		mime,
		fromClipboard,
		at,
		index,
	);
	let sha256: string;
	try {
		sha256 = await sha256Hex(bytes);
	} catch {
		return { ok: false, error: `Could not read ${name}` };
	}
	const ownedBytes = new Uint8Array(bytes.byteLength);
	ownedBytes.set(bytes);
	const blob = new Blob([ownedBytes], { type: mime });
	return {
		ok: true,
		file: {
			name,
			type: mime,
			size: ownedBytes.byteLength,
			sha256,
			blob,
			previewable: sniffed !== null,
		},
	};
};

export interface AttachmentDraftTarget {
	activeKey: string | null;
	draftEpoch: number;
	draft: { attachments: Array<unknown> };
	error: string | null;
	addAttachment: (file: FileLike) => void;
}

export const attachFilesToStore = async (
	store: AttachmentDraftTarget,
	files: File[],
	fromClipboard = false,
	prepare: typeof prepareAttachmentFile = prepareAttachmentFile,
): Promise<void> => {
	const targetKey = store.activeKey;
	const targetEpoch = store.draftEpoch;
	const at = new Date();
	for (let i = 0; i < files.length; i += 1) {
		if (store.activeKey !== targetKey || store.draftEpoch !== targetEpoch) {
			return;
		}
		if (store.draft.attachments.length >= MAX_ATTACHMENTS) {
			store.error = `At most ${MAX_ATTACHMENTS} attachments per message`;
			return;
		}
		const prepared = await prepare(files[i], {
			fromClipboard,
			at,
			index: i,
		});
		if (store.activeKey !== targetKey || store.draftEpoch !== targetEpoch) {
			return;
		}
		if (!prepared.ok) {
			store.error = prepared.error;
			continue;
		}
		store.addAttachment(prepared.file);
	}
};
