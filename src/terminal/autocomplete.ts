import type { ShellStateView, ShellSuggest } from './types';

const FLAG_KEY = 'tmgr.terminal.autocomplete';
export const AUTOCOMPLETE_EVENT = 'tmgr-terminal-autocomplete';
const MAX_COMPLETION = 256;

export const loadAutocompleteFlag = (): boolean => {
	try {
		return globalThis.localStorage?.getItem(FLAG_KEY) !== '0';
	} catch {
		return true;
	}
};

export const saveAutocompleteFlag = (on: boolean): void => {
	try {
		globalThis.localStorage?.setItem(FLAG_KEY, on ? '1' : '0');
	} catch {}
	try {
		globalThis.dispatchEvent?.(new Event(AUTOCOMPLETE_EVENT));
	} catch {}
};

const UNSAFE =
	/[\u0000-\u001f\u007f-\u009f\u00ad\u034f\u061c\u180b-\u180f\u200b-\u200f\u2028-\u202e\u2060-\u206f\u2800\u3164\ufe00-\ufe0f\ufeff\ufff9-\ufffb\u115f\u1160\uffa0\u{e0000}-\u{e007f}]/u;

export const isSafeCompletion = (text: unknown): text is string =>
	typeof text === 'string' &&
	text.length > 0 &&
	text.length <= MAX_COMPLETION &&
	!UNSAFE.test(text);

export interface AutocompleteEnv {
	cursorRow: number;
	cursorCol: number;
	cols: number;
	altScreen: boolean;
	scrolled: boolean;
	enabled: boolean;
}

export interface Ghost {
	row: number;
	col: number;
	text: string;
}

export interface AcceptKey {
	key: string;
	shiftKey?: boolean;
	altKey?: boolean;
	ctrlKey?: boolean;
	metaKey?: boolean;
	isComposing?: boolean;
}

export type AcceptMode = 'append' | 'replace';

export interface Accepted {
	mode: AcceptMode;
	text: string;
}

export interface LlmOffer {
	line: string;
	row: number;
	col: number;
	text: string;
	source: 'llm';
	mode: AcceptMode;
	cols?: number;
}

interface LlmSlot {
	line: string;
	mode: AcceptMode;
	text: string;
}

const isInt = (n: unknown): n is number =>
	Number.isInteger(n) && (n as number) >= 0;

const validSuggest = (
	shell: ShellStateView,
	suggest: ShellSuggest | undefined,
): suggest is ShellSuggest =>
	!!suggest &&
	isSafeCompletion(suggest.completion) &&
	isInt(suggest.row) &&
	isInt(suggest.col) &&
	typeof suggest.line === 'string' &&
	suggest.line.length > 0 &&
	suggest.line === shell.inputLine;

export const createAutocomplete = () => {
	let blocked = true;
	let candidate: Ghost | null = null;
	let ghost: Ghost | null = null;
	let pending = 0;
	let llm: LlmSlot | null = null;

	const clear = () => {
		candidate = null;
		ghost = null;
		pending = 0;
		llm = null;
	};

	const visible = (env: AutocompleteEnv, settled = true): Ghost | null => {
		if (blocked || !env.enabled || env.altScreen || env.scrolled) {
			clear();
			return null;
		}
		if (!ghost && !candidate) return null;
		if (candidate && !settled) return null;
		if (candidate) {
			if (env.cursorRow !== candidate.row || env.cursorCol !== candidate.col) {
				clear();
				return null;
			}
			ghost = candidate;
			candidate = null;
			pending = 0;
		}
		const g = ghost as Ghost;
		if (
			env.cursorRow !== g.row ||
			env.cursorCol > g.col ||
			env.cursorCol < g.col - pending
		) {
			clear();
			return null;
		}
		if (env.cursorCol === g.col) pending = 0;
		if (g.col >= env.cols - 1) return null;
		if (llm && Array.from(g.text).length > env.cols - 1 - g.col) return null;
		return { row: g.row, col: g.col, text: g.text };
	};

	return {
		update(shell: ShellStateView | null): void {
			const kept = llm && ghost ? { llm, ghost, pending } : null;
			clear();
			blocked =
				!shell ||
				!shell.integration ||
				!shell.atPrompt ||
				!!shell.nativeSuggest;
			if (blocked || !shell) return;
			if (validSuggest(shell, shell.suggest)) {
				candidate = {
					row: shell.suggest.row,
					col: shell.suggest.col,
					text: shell.suggest.completion,
				};
				return;
			}
			if (kept && (shell.inputLine ?? '') === kept.llm.line) {
				llm = kept.llm;
				ghost = kept.ghost;
				pending = kept.pending;
			}
		},
		visible,
		offer(offer: LlmOffer): void {
			clear();
			if (blocked || !isInt(offer.row) || !isInt(offer.col)) return;
			if (!isSafeCompletion(offer.text) || typeof offer.line !== 'string')
				return;
			const shownText =
				offer.mode === 'replace' ? ` → ${offer.text}` : offer.text;
			if (
				typeof offer.cols === 'number' &&
				Array.from(shownText).length > offer.cols - 1 - offer.col
			)
				return;
			llm = { line: offer.line, mode: offer.mode, text: offer.text };
			ghost = { row: offer.row, col: offer.col, text: shownText };
		},
		typed(data: string): void {
			if (!ghost && !candidate) return;
			if (llm?.mode === 'replace') {
				clear();
				return;
			}
			const g = ghost ?? candidate;
			if (!g) return;
			const [first] = Array.from(data);
			if (
				candidate ||
				Array.from(data).length !== 1 ||
				first !== Array.from(g.text)[0] ||
				UNSAFE.test(first)
			) {
				clear();
				return;
			}
			const rest = Array.from(g.text).slice(1).join('');
			if (!rest) {
				clear();
				return;
			}
			ghost = { row: g.row, col: g.col + 1, text: rest };
			pending += 1;
			if (llm) llm = { line: llm.line + first, mode: llm.mode, text: rest };
		},
		accept(event: AcceptKey, env: AutocompleteEnv): Accepted | null {
			if (
				event.key !== 'ArrowRight' ||
				event.shiftKey ||
				event.altKey ||
				event.ctrlKey ||
				event.metaKey ||
				event.isComposing
			)
				return null;
			const g = visible(env);
			if (!g || env.cursorCol !== g.col) return null;
			const picked: Accepted = llm
				? { mode: llm.mode, text: llm.text }
				: { mode: 'append', text: g.text };
			clear();
			return isSafeCompletion(picked.text) ? picked : null;
		},
		hide(): void {
			clear();
		},
	};
};
