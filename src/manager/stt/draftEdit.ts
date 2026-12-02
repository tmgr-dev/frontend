export interface DraftEdit {
	text: string;
	caret: number;
}

const WORD_CHAR = /[\p{L}\p{N}_]/u;
const NO_SPACE_BEFORE = /^[,.;:!?)\]}»]/;

export const findLastWord = (
	draft: string,
	word: string,
): { start: number; end: number } | null => {
	const needle = word.trim().toLowerCase();
	if (!needle) return null;
	const hay = draft.toLowerCase();
	let from = hay.length;
	while (from >= 0) {
		const idx = hay.lastIndexOf(needle, from);
		if (idx < 0) return null;
		const end = idx + needle.length;
		const leftOk = idx === 0 || !WORD_CHAR.test(hay[idx - 1]);
		const rightOk = end >= hay.length || !WORD_CHAR.test(hay[end]);
		if (leftOk && rightOk) return { start: idx, end };
		from = idx - 1;
	}
	return null;
};

export const insertAfterWord = (
	draft: string,
	word: string,
	insert: string,
): DraftEdit | null => {
	const piece = insert.trim();
	if (!piece) return null;
	const hit = findLastWord(draft, word);
	if (!hit) return null;
	const before = draft.slice(0, hit.end);
	const after = draft.slice(hit.end);
	const sepBefore = NO_SPACE_BEFORE.test(piece) ? '' : ' ';
	const sepAfter = after === '' || /^[\s,.;:!?)\]}»]/.test(after) ? '' : ' ';
	const head = before + sepBefore + piece;
	return { text: head + sepAfter + after, caret: head.length };
};

export const insertAtCaret = (
	draft: string,
	caret: number | null,
	piece: string,
	raw = false,
): DraftEdit => {
	const at = caret === null ? draft.length : Math.min(caret, draft.length);
	const before = draft.slice(0, at);
	const after = draft.slice(at);
	const sepBefore = raw || before === '' || /\s$/.test(before) ? '' : ' ';
	const sepAfter = raw || after === '' || /^\s/.test(after) ? '' : ' ';
	const head = before + sepBefore + piece;
	return { text: head + sepAfter + after, caret: head.length };
};

export const splitLastSentence = (
	draft: string,
): { head: string; tail: string } => {
	const m = /^([\s\S]*[.!?…\n]\s*)([^\n]*)$/.exec(draft);
	return m ? { head: m[1], tail: m[2] } : { head: '', tail: draft };
};
