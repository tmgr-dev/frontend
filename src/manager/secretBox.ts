export const MAX_SECRET_TEXT_BYTES = 64 * 1024;
export const MAX_SECRET_NOTE_LEN = 120;

export type SecretTextValidationError = 'empty' | 'too_large' | null;

export const sanitizeSecretNote = (note?: string): string => {
	if (!note) return '';
	let out = '';
	for (const ch of note) {
		const code = ch.charCodeAt(0);
		if (code >= 0x20 && code !== 0x7f) out += ch;
	}
	return out.replace(/\s+/g, ' ').trim().slice(0, MAX_SECRET_NOTE_LEN);
};

const utf8ByteLength = (text: string): number => {
	if (typeof TextEncoder !== 'undefined') {
		return new TextEncoder().encode(text).length;
	}
	let bytes = 0;
	for (let i = 0; i < text.length; i++) {
		const code = text.charCodeAt(i);
		if (code < 0x80) bytes += 1;
		else if (code < 0x800) bytes += 2;
		else if (code >= 0xd800 && code <= 0xdbff) {
			bytes += 4;
			i += 1;
		} else bytes += 3;
	}
	return bytes;
};

export const validateSecretText = (text: string): SecretTextValidationError => {
	if (text.trim().length === 0) return 'empty';
	if (utf8ByteLength(text) > MAX_SECRET_TEXT_BYTES) {
		return 'too_large';
	}
	return null;
};

export const formatSecretReference = (url: string, note?: string): string => {
	const label = sanitizeSecretNote(note);
	return label
		? `[One-time secret: ${label}] ${url}`
		: `[One-time secret] ${url}`;
};
