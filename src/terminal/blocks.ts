import type { IBufferLine, IDisposable, IMarker, Terminal } from '@xterm/xterm';
import {
	DEFAULT_MAX_OUTPUT_CHARS,
	redactSecrets,
	truncateOutput,
} from './redact';
import type { ShellStateView } from './types';
import { isInteractiveCommand } from './warpInput';

export type BlockStatus = 'running' | 'done';

export interface StyledSpan {
	text: string;
	fg?: string;
	bg?: string;
	bold?: boolean;
	dim?: boolean;
	italic?: boolean;
	underline?: boolean;
	strikethrough?: boolean;
}

export interface StyledLine {
	text: string;
	spans: StyledSpan[];
	promptTyped?: boolean;
}

export interface CommandBlock {
	id: string;
	command: string;
	cwd: string;
	cwdChanged: boolean;
	startedAt: number;
	finishedAt: number | null;
	durationMs: number | null;
	exitCode: number | null;
	status: BlockStatus;
	output: string;
	outputLines?: StyledLine[];
	lineCount: number;
	collapsed: boolean;
	interactive?: boolean;
	promptMarker: IMarker | null;
	commandMarker: IMarker | null;
	outputStartMarker: IMarker | null;
	outputEndMarker: IMarker | null;
	outputStartCol?: number;
	outputEndCol?: number;
}

export type Osc133Event =
	| { kind: 'A'; cwd?: string }
	| { kind: 'B' }
	| { kind: 'C'; command?: string }
	| { kind: 'D'; exitCode: number | null };

export interface BlockBufferCell {
	getWidth(): number;
	getChars(): string;
	getFgColor(): number;
	getBgColor(): number;
	isFgRGB(): boolean;
	isBgRGB(): boolean;
	isFgPalette(): boolean;
	isBgPalette(): boolean;
	isFgDefault(): boolean;
	isBgDefault(): boolean;
	isBold(): number;
	isDim(): number;
	isItalic(): number;
	isUnderline(): number;
	isInverse(): number;
	isStrikethrough?(): number;
}

export interface BlockBufferLine {
	isWrapped?: boolean;
	length?: number;
	translateToString(
		trimRight?: boolean,
		startColumn?: number,
		endColumn?: number,
	): string;
	getCell?(x: number): BlockBufferCell | undefined;
}

export interface BlockTerm {
	rows: number;
	buffer: {
		active: {
			type?: string;
			baseY: number;
			cursorY: number;
			cursorX?: number;
			length: number;
			getLine(y: number): BlockBufferLine | IBufferLine | undefined;
		};
	};
	registerMarker(cursorYOffset?: number): IMarker | undefined;
	scrollToLine?(line: number): void;
	parser?: {
		registerOscHandler(
			ident: number,
			callback: (data: string) => boolean | Promise<boolean>,
		): IDisposable;
	};
}

export const AUTO_COLLAPSE_LINES = 40;
export const DEFAULT_MAX_BLOCKS = 100;
export const DEFAULT_MAX_OUTPUT_LINES = 2000;
export const DEFAULT_ASK_PROMPT = 'Explain what went wrong and how to fix it.';

const safePercentDecode = (raw: string): string => {
	try {
		return decodeURIComponent(raw);
	} catch {
		return raw;
	}
};

export const parseOsc133 = (data: string): Osc133Event | null => {
	if (!data) return null;
	const parts = data.split(';');
	const kind = parts[0];
	if (kind === 'A') {
		let cwd: string | undefined;
		for (const p of parts.slice(1)) {
			if (p.startsWith('cwd=')) {
				const decoded = safePercentDecode(p.slice(4));
				if (decoded) cwd = decoded;
			}
		}
		return { kind: 'A', cwd };
	}
	if (kind === 'B') return { kind: 'B' };
	if (kind === 'C') {
		let command: string | undefined;
		for (const p of parts.slice(1)) {
			if (p.startsWith('cmdline_url=')) {
				command = safePercentDecode(p.slice(12));
			}
		}
		return { kind: 'C', command };
	}
	if (kind === 'D') {
		let exitCode: number | null = null;
		for (const p of parts.slice(1)) {
			if (!p.includes('=') && /^-?\d+$/.test(p)) {
				const parsed = Number.parseInt(p, 10);
				if (Number.isFinite(parsed)) exitCode = parsed;
				break;
			}
		}
		return { kind: 'D', exitCode };
	}
	return null;
};

const hexByte = (n: number): string =>
	Math.max(0, Math.min(255, n)).toString(16).padStart(2, '0');

const rgbHex = (rgb: number): string =>
	`#${(rgb & 0xffffff).toString(16).padStart(6, '0')}`;

export const ansiPaletteToCss = (idx: number): string | undefined => {
	if (!Number.isInteger(idx) || idx < 0 || idx > 255) return undefined;
	if (idx < 16) return `var(--tm-ansi-${idx})`;
	if (idx < 232) {
		const n = idx - 16;
		const r = Math.floor(n / 36);
		const g = Math.floor((n % 36) / 6);
		const b = n % 6;
		const chan = (v: number) => (v === 0 ? 0 : 55 + v * 40);
		return `#${hexByte(chan(r))}${hexByte(chan(g))}${hexByte(chan(b))}`;
	}
	const gray = 8 + (idx - 232) * 10;
	return `#${hexByte(gray)}${hexByte(gray)}${hexByte(gray)}`;
};

const sameSpanStyle = (a: StyledSpan, b: StyledSpan): boolean =>
	a.fg === b.fg &&
	a.bg === b.bg &&
	a.bold === b.bold &&
	a.dim === b.dim &&
	a.italic === b.italic &&
	a.underline === b.underline &&
	a.strikethrough === b.strikethrough;

const pushSpan = (target: StyledSpan[], span: StyledSpan) => {
	if (!span.text) return;
	const prev = target[target.length - 1];
	if (prev && sameSpanStyle(prev, span)) {
		prev.text += span.text;
	} else {
		target.push({ ...span });
	}
};

const readStyledRow = (
	line: BlockBufferLine | IBufferLine,
	trimRight: boolean,
	startCol = 0,
	endCol?: number,
): StyledLine => {
	if (typeof line.getCell !== 'function' || typeof line.length !== 'number') {
		const raw = line.translateToString(trimRight);
		const sliced =
			startCol > 0 || endCol !== undefined
				? trimRight
					? line.translateToString(false).slice(startCol, endCol).trimEnd()
					: line.translateToString(false).slice(startCol, endCol)
				: raw;
		return {
			text: sliced,
			spans: sliced ? [{ text: sliced }] : [],
		};
	}

	const maxCol = Math.min(endCol ?? line.length, line.length);
	const spans: StyledSpan[] = [];
	for (let x = Math.max(0, startCol); x < maxCol; x += 1) {
		const cell = line.getCell(x);
		if (!cell) break;
		if (cell.getWidth() === 0) continue;
		const ch = cell.getChars() || ' ';
		let fg = cell.isFgDefault()
			? undefined
			: cell.isFgRGB()
				? rgbHex(cell.getFgColor())
				: cell.isFgPalette()
					? ansiPaletteToCss(cell.getFgColor())
					: undefined;
		let bg = cell.isBgDefault()
			? undefined
			: cell.isBgRGB()
				? rgbHex(cell.getBgColor())
				: cell.isBgPalette()
					? ansiPaletteToCss(cell.getBgColor())
					: undefined;
		if (cell.isInverse()) {
			const nextFg = bg ?? 'var(--tm-bg)';
			const nextBg = fg ?? 'var(--tm-ink)';
			fg = nextFg;
			bg = nextBg;
		}
		const span: StyledSpan = { text: ch };
		if (fg) span.fg = fg;
		if (bg) span.bg = bg;
		if (cell.isBold()) span.bold = true;
		if (cell.isDim()) span.dim = true;
		if (cell.isItalic()) span.italic = true;
		if (cell.isUnderline()) span.underline = true;
		if (cell.isStrikethrough?.()) span.strikethrough = true;
		pushSpan(spans, span);
	}

	if (trimRight) {
		while (spans.length > 0) {
			const last = spans[spans.length - 1];
			if (last.bg || last.underline || last.strikethrough) break;
			const trimmed = last.text.replace(/ +$/, '');
			if (trimmed.length === 0) {
				spans.pop();
			} else {
				last.text = trimmed;
				break;
			}
		}
	}

	const text = spans.map((s) => s.text).join('');
	return { text, spans };
};

const readStyledLogicalLines = (
	term: BlockTerm,
	fromLine: number,
	toLineExclusive: number,
): StyledLine[] => {
	const buf = term.buffer.active;
	const end = Math.min(toLineExclusive, buf.length);
	const out: StyledLine[] = [];
	for (let y = Math.max(0, fromLine); y < end; y += 1) {
		const line = buf.getLine(y);
		if (!line) continue;
		const nextLine = y + 1 < end ? buf.getLine(y + 1) : undefined;
		const continues = Boolean(nextLine?.isWrapped);
		const row = readStyledRow(line, !continues);
		if (line.isWrapped && out.length > 0) {
			const prev = out[out.length - 1];
			prev.text += row.text;
			for (const span of row.spans) pushSpan(prev.spans, span);
		} else {
			out.push(row);
		}
	}
	return out;
};

const trimTrailingBlankStyledLines = (lines: StyledLine[]): StyledLine[] => {
	let end = lines.length;
	while (end > 0 && lines[end - 1].text.trim() === '') end -= 1;
	return lines.slice(0, end);
};

const extractStyledMarkerOutput = (
	term: BlockTerm,
	startMarker: IMarker | null,
	endMarker: IMarker | null,
	startCol = 0,
	endCol = 0,
): { text: string; lines: StyledLine[] } | null => {
	if (!startMarker || !endMarker) return null;
	if (startMarker.isDisposed || endMarker.isDisposed) return null;
	if (startMarker.line < 0 || endMarker.line < startMarker.line) return null;

	const buf = term.buffer.active;
	if (startMarker.line === endMarker.line) {
		if (endCol <= startCol) return { text: '', lines: [] };
		const line = buf.getLine(startMarker.line);
		if (!line) return { text: '', lines: [] };
		const row = readStyledRow(line, true, startCol, endCol);
		return { text: row.text, lines: row.text ? [row] : [] };
	}

	const lines = readStyledLogicalLines(term, startMarker.line, endMarker.line);
	if (lines.length > 0 && startCol > 0) {
		const firstLine = buf.getLine(startMarker.line);
		if (firstLine) {
			const nextLine =
				startMarker.line + 1 < endMarker.line
					? buf.getLine(startMarker.line + 1)
					: undefined;
			const continues = Boolean(nextLine?.isWrapped);
			if (!continues) {
				lines[0] = readStyledRow(firstLine, true, startCol);
			} else {
				const slicedText = lines[0].text.slice(startCol);
				lines[0] = {
					text: slicedText,
					spans: slicedText ? [{ text: slicedText }] : [],
				};
			}
		}
	}
	if (endCol > 0 && endMarker.line < buf.length) {
		const endRow = buf.getLine(endMarker.line);
		if (endRow) {
			const tail = readStyledRow(endRow, true, 0, endCol);
			if (tail.text.length > 0) {
				if (endRow.isWrapped && lines.length > 0) {
					const prev = lines[lines.length - 1];
					prev.text += tail.text;
					for (const span of tail.spans) pushSpan(prev.spans, span);
				} else {
					lines.push(tail);
				}
			}
		}
	}
	const trimmed = trimTrailingBlankStyledLines(lines);
	return {
		text: trimmed.map((l) => l.text).join('\n'),
		lines: trimmed,
	};
};

export const extractMarkerOutput = (
	term: BlockTerm,
	startMarker: IMarker | null,
	endMarker: IMarker | null,
	startCol = 0,
	endCol = 0,
): string | null => {
	const res = extractStyledMarkerOutput(
		term,
		startMarker,
		endMarker,
		startCol,
		endCol,
	);
	return res !== null ? res.text : null;
};

const readStyledViewportLines = (term: BlockTerm): StyledLine[] => {
	const buf = term.buffer.active;
	const start = buf.baseY;
	const end = Math.min(buf.length, start + Math.max(1, term.rows));
	return readStyledLogicalLines(term, start, end);
};

const trimTrailingEmptyStyled = <T extends { text: string }>(
	lines: T[],
): T[] => {
	let end = lines.length;
	while (end > 0 && lines[end - 1].text === '') end -= 1;
	return lines.slice(0, end);
};

const spansEqual = (a: StyledSpan[], b: StyledSpan[]): boolean => {
	if (a.length !== b.length) return false;
	for (let i = 0; i < a.length; i += 1) {
		if (a[i].text !== b[i].text || !sameSpanStyle(a[i], b[i])) return false;
	}
	return true;
};

const styledLinesEqual = (a: StyledLine[], b: StyledLine[]): boolean => {
	if (a.length !== b.length) return false;
	for (let i = 0; i < a.length; i += 1) {
		if (a[i].text !== b[i].text || !spansEqual(a[i].spans, b[i].spans)) {
			return false;
		}
	}
	return true;
};

const viewportsEqual = (a: StyledLine[], b: StyledLine[]): boolean =>
	styledLinesEqual(trimTrailingEmptyStyled(a), trimTrailingEmptyStyled(b));

const findSuffixPrefixOverlap = <T extends { text: string }>(
	prev: T[],
	next: T[],
): number => {
	const maxOverlap = Math.min(prev.length, next.length);
	for (let len = maxOverlap; len >= 1; len -= 1) {
		let ok = true;
		for (let i = 0; i < len; i += 1) {
			if (prev[prev.length - len + i].text !== next[i].text) {
				ok = false;
				break;
			}
		}
		if (ok) return len;
	}
	return 0;
};

const computeViewportDelta = <T extends { text: string }>(
	prevViewport: T[],
	nextViewport: T[],
): { lines: T[]; replaceLast: boolean; replacedText: string | null } => {
	const prev = trimTrailingEmptyStyled(prevViewport);
	const next = trimTrailingEmptyStyled(nextViewport);
	if (next.length === 0) {
		return { lines: [], replaceLast: false, replacedText: null };
	}
	if (prev.length === 0) {
		return { lines: next, replaceLast: false, replacedText: null };
	}

	let overlap = findSuffixPrefixOverlap(prev, next);
	if (overlap === 0 && prev.length >= 2 && prev[0].text !== next[0].text) {
		// When the viewport scrolled, prev's last line (the bare prompt) was mutated
		// into "prompt + command", so match against prev without its trailing line.
		overlap = findSuffixPrefixOverlap(prev.slice(0, -1), next);
	}

	if (overlap > 0) {
		return {
			lines: next.slice(overlap),
			replaceLast: false,
			replacedText: null,
		};
	}

	let common = 0;
	while (
		common < prev.length &&
		common < next.length &&
		prev[common].text === next[common].text
	) {
		common += 1;
	}
	if (common === prev.length - 1 && common < next.length) {
		return {
			lines: next.slice(common),
			replaceLast: true,
			replacedText: prev[common].text,
		};
	}
	if (common > 0) {
		return {
			lines: next.slice(common),
			replaceLast: false,
			replacedText: null,
		};
	}
	return { lines: next, replaceLast: false, replacedText: null };
};

const applyViewportDelta = <T extends { text: string }>(
	accumulated: T[],
	delta: { lines: T[]; replaceLast: boolean; replacedText: string | null },
	maxLines = DEFAULT_MAX_OUTPUT_LINES,
): T[] => {
	if (delta.lines.length === 0) return accumulated;
	const base =
		delta.replaceLast &&
		accumulated.length > 0 &&
		accumulated[accumulated.length - 1].text === delta.replacedText
			? accumulated.slice(0, -1)
			: accumulated;
	const combined = [...base, ...delta.lines];
	return combined.length > maxLines ? combined.slice(-maxLines) : combined;
};

const mergeStyledViewportDelta = <T extends { text: string }>(
	accumulated: T[],
	prevViewport: T[],
	nextViewport: T[],
	maxLines = DEFAULT_MAX_OUTPUT_LINES,
): T[] =>
	applyViewportDelta(
		accumulated,
		computeViewportDelta(prevViewport, nextViewport),
		maxLines,
	);

export const mergeViewportDelta = (
	accumulated: string[],
	prevViewport: string[],
	nextViewport: string[],
	maxLines = DEFAULT_MAX_OUTPUT_LINES,
): string[] =>
	mergeStyledViewportDelta(
		accumulated.map((text) => ({ text })),
		prevViewport.map((text) => ({ text })),
		nextViewport.map((text) => ({ text })),
		maxLines,
	).map((l) => l.text);

const CLEAR_COMMAND_RE = /^\s*(?:clear|reset)\s*$/;

export const isClearCommand = (command: string): boolean =>
	CLEAR_COMMAND_RE.test(command);

const PROMPT_SIGIL_BOUNDARY_RE = /(?:^|\s)[%$#❯➜>]$/;
const BARE_USER_HOST_PROMPT_RE =
	/^(?:\([^)]+\)\s+)?[A-Za-z0-9._-]+@[A-Za-z0-9._-]+(?:\s+\S+|:\S*)\s*[%$#❯➜]$/;

const promptSigil = (prompt: string): string | null => {
	const t = prompt.trimEnd();
	const spaced = /(?:^|\s)([%$#❯➜>])$/.exec(t);
	if (spaced) return spaced[1];
	// Standard POSIX/Bash prompts attach the sigil directly to cwd (e.g. "user@host:~$ " or "~/repo$ ")
	const attached = /([%$#❯➜>])$/.exec(t);
	if (attached && t.length > 1) return attached[1];
	return null;
};

const promptTerminator = (prompt: string): string | null => {
	const sigil = promptSigil(prompt);
	if (sigil) return sigil;
	const t = prompt.trimEnd();
	if (t === '') return null;
	const tokens = t.split(/\s+/);
	const lastTok = tokens[tokens.length - 1];
	if (lastTok && lastTok.length <= 4 && !/^[a-zA-Z0-9_/.-]+$/.test(lastTok)) {
		return lastTok;
	}
	return null;
};

const isVerifiedPromptPrefix = (
	prefix: string,
	lastPromptText: string,
	strictKnown = false,
): boolean => {
	const trimmed = prefix.trimEnd();
	if (strictKnown) {
		if (trimmed === '') return false;
		if (lastPromptText !== '') {
			const known = lastPromptText.trimEnd();
			if (trimmed === known) return true;
			const prevSigil = promptTerminator(known);
			const curSigil = promptTerminator(trimmed);
			const anchor = known.split(/\s+/, 1)[0];
			if (
				prevSigil &&
				curSigil === prevSigil &&
				anchor &&
				trimmed.startsWith(anchor)
			) {
				return true;
			}
			return false;
		}
		return PROMPT_SIGIL_BOUNDARY_RE.test(trimmed);
	}
	if (trimmed === '') return true;
	if (lastPromptText !== '' && trimmed === lastPromptText.trimEnd()) {
		return true;
	}
	return PROMPT_SIGIL_BOUNDARY_RE.test(trimmed);
};

const refreshStyledSuffix = (
	accumulated: StyledLine[],
	nextViewport: StyledLine[],
): StyledLine[] => {
	const next = trimTrailingEmptyStyled(nextViewport);
	if (accumulated.length === 0 || next.length === 0) return accumulated;
	const maxLen = Math.min(accumulated.length, next.length);
	for (let len = maxLen; len >= 1; len -= 1) {
		let ok = true;
		for (let i = 0; i < len; i += 1) {
			if (accumulated[accumulated.length - len + i].text !== next[i].text) {
				ok = false;
				break;
			}
		}
		if (ok) {
			let anyDiff = false;
			for (let i = 0; i < len; i += 1) {
				if (
					!spansEqual(
						accumulated[accumulated.length - len + i].spans,
						next[i].spans,
					)
				) {
					anyDiff = true;
					break;
				}
			}
			if (!anyDiff) return accumulated;
			const updated = [...accumulated];
			for (let i = 0; i < len; i += 1) {
				const prev = updated[updated.length - len + i];
				updated[updated.length - len + i] = prev.promptTyped
					? { ...next[i], promptTyped: true }
					: next[i];
			}
			return updated;
		}
	}
	return accumulated;
};

const DYNAMIC_PROMPT_TOKEN_RE =
	/^(?:\d{1,2}:\d{2}(?::\d{2})?|\([^)]+\)|\[[^\]]+\]|\d+)$/;

const CWD_PLACEHOLDER = '__TMGR_CWD__';

const escapeRegex = (s: string): string =>
	s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

const normalizeCwdSegment = (prompt: string, cwd: string): string => {
	const clean = cwd.replace(/\/+$/, '');
	if (!clean) return prompt;
	const base = clean.split('/').filter(Boolean).pop() ?? '';
	const candidates = [clean, base].filter((s) => s.length >= 2);
	for (const seg of candidates) {
		const re = new RegExp(
			`(^|[\\s:])${escapeRegex(seg)}(?=$|[\\s%$#❯➜>])`,
			'g',
		);
		if (re.test(prompt)) {
			return prompt.replace(re, `$1${CWD_PLACEHOLDER}`);
		}
	}
	return prompt;
};

const tokenReflectsCwd = (token: string, cwd: string): boolean => {
	if (token.includes(CWD_PLACEHOLDER)) return true;
	const clean = cwd.replace(/\/+$/, '');
	if (!clean) return token.includes('/') || token.includes('~');
	const base = clean.split('/').filter(Boolean).pop() ?? '';
	if (base && token.includes(base)) return true;
	if (token.includes(clean)) return true;
	if (token.includes('~')) return true;
	return false;
};

const isPlausibleDynamicPrompt = (
	known: string,
	candidate: string,
	cwdChanged: boolean,
	cwd = '',
	prevCwd = '',
	allowBoundedDynamicToken = false,
): boolean => {
	const normalizedKnown =
		cwdChanged && prevCwd ? normalizeCwdSegment(known, prevCwd) : known;
	const kTokens = normalizedKnown.split(/\s+/);
	const normalizedCandidate =
		cwdChanged && cwd ? normalizeCwdSegment(candidate, cwd) : candidate;
	const cTokens = normalizedCandidate.split(/\s+/);
	const tokensEquivalent = (kTok: string, cTok: string): boolean => {
		if (kTok === cTok) return true;
		if (
			DYNAMIC_PROMPT_TOKEN_RE.test(kTok) &&
			DYNAMIC_PROMPT_TOKEN_RE.test(cTok)
		) {
			return true;
		}
		if (cwdChanged && tokenReflectsCwd(cTok, cwd)) return true;
		return false;
	};
	if (kTokens.length !== cTokens.length) {
		const kFinal = kTokens[kTokens.length - 1];
		const cFinal = cTokens[cTokens.length - 1];
		const kFinalTerm = promptTerminator(kFinal);
		const finalTokensCompatible =
			kFinalTerm !== null &&
			kFinalTerm === promptTerminator(cFinal) &&
			(kFinal === cFinal || kFinal.length > kFinalTerm.length);
		if (
			!allowBoundedDynamicToken ||
			Math.abs(kTokens.length - cTokens.length) !== 1 ||
			Math.min(kTokens.length, cTokens.length) < 1 ||
			!finalTokensCompatible
		) {
			return false;
		}
		const kLonger = kTokens.length > cTokens.length;
		const longerLen = kLonger ? kTokens.length : cTokens.length;
		const shorterLen = kLonger ? cTokens.length : kTokens.length;
		for (let skipIdx = 0; skipIdx < longerLen - 1; skipIdx += 1) {
			if (
				shorterLen === 1 &&
				!kLonger &&
				kFinal === kFinalTerm &&
				!DYNAMIC_PROMPT_TOKEN_RE.test(cTokens[skipIdx])
			) {
				continue;
			}
			let allMatch = true;
			let subs = 0;
			for (let i = 0; i < shorterLen; i += 1) {
				const li = i >= skipIdx ? i + 1 : i;
				const kTok = kLonger ? kTokens[li] : kTokens[i];
				const cTok = kLonger ? cTokens[i] : cTokens[li];
				if (tokensEquivalent(kTok, cTok)) continue;
				if (subs === 0) {
					subs += 1;
					continue;
				}
				allMatch = false;
				break;
			}
			if (allMatch) return true;
		}
		return false;
	}
	let diffs = 0;
	let arbitraryDiffs = 0;
	for (let i = 0; i < kTokens.length; i += 1) {
		if (kTokens[i] === cTokens[i]) continue;
		diffs += 1;
		const bothDynamic =
			DYNAMIC_PROMPT_TOKEN_RE.test(kTokens[i]) &&
			DYNAMIC_PROMPT_TOKEN_RE.test(cTokens[i]);
		if (bothDynamic) continue;
		if (cwdChanged && tokenReflectsCwd(cTokens[i], cwd)) continue;
		const isFinalToken = i === kTokens.length - 1;
		const kTerm = isFinalToken ? promptTerminator(kTokens[i]) : null;
		if (
			allowBoundedDynamicToken &&
			arbitraryDiffs === 0 &&
			(!isFinalToken ||
				(kTerm !== null &&
					kTokens[i].length > kTerm.length &&
					kTerm === promptTerminator(cTokens[i])))
		) {
			arbitraryDiffs += 1;
			continue;
		}
		return false;
	}
	return (
		diffs > 0 || normalizedKnown !== known || normalizedCandidate !== candidate
	);
};

const findVerifiedPromptSuffixStart = (
	lineText: string,
	lastPromptText: string,
	cwdChanged = false,
	cwd = '',
	prevCwd = '',
): number => {
	const trimmed = lineText.trimEnd();
	if (trimmed === '') return -1;
	if (lastPromptText !== '') {
		const known = lastPromptText.trimEnd();
		if (trimmed === known) return 0;
		if (known.length >= 1 && trimmed.endsWith(known)) {
			return trimmed.length - known.length;
		}
		const prevSigil = promptTerminator(known);
		const curSigil = promptTerminator(trimmed);
		if (prevSigil && curSigil === prevSigil) {
			const tokens = known.split(/\s+/).filter((t) => t.length >= 2);
			const colonIdx = known.indexOf(':');
			if (colonIdx >= 2) {
				tokens.unshift(known.slice(0, colonIdx + 1));
			}
			// Try exact anchor tokens from the known prompt (excluding the bare sigil)
			for (const tok of tokens) {
				if (tok === prevSigil) continue;
				const idx = trimmed.lastIndexOf(tok);
				if (idx < 0) continue;
				// If a non-leading token matched (e.g. ~/repo after leading 12:01),
				// derive candidateStart from the anchor's offset in the known prompt so
				// same-line output like "hello12:01 ~/repo % " keeps "hello".
				if (idx > 0 && tok !== tokens[0]) {
					const knownOffset = known.indexOf(tok);
					if (knownOffset > 0 && idx >= knownOffset) {
						const candidateStart = idx - knownOffset;
						const candidate = trimmed.slice(candidateStart);
						if (
							promptTerminator(candidate) === prevSigil &&
							isPlausibleDynamicPrompt(
								known,
								candidate,
								cwdChanged,
								cwd,
								prevCwd,
								true,
							)
						) {
							return candidateStart;
						}
					}
				}
				const candidate = trimmed.slice(idx);
				if (
					promptTerminator(candidate) === prevSigil &&
					isPlausibleDynamicPrompt(
						known,
						candidate,
						cwdChanged,
						cwd,
						prevCwd,
						idx > 0,
					)
				) {
					return idx;
				}
			}
			// Handle single-token prompts whose entire body changed with cwd/time (e.g. "~/repo$ " -> "~/tmp$ ")
			if (isPlausibleDynamicPrompt(known, trimmed, cwdChanged, cwd, prevCwd)) {
				return 0;
			}
		}
		return -1;
	}
	return PROMPT_SIGIL_BOUNDARY_RE.test(trimmed) ||
		BARE_USER_HOST_PROMPT_RE.test(trimmed)
		? 0
		: -1;
};

const isPositivelyPromptLine = (
	cursorLine: string | null,
	atPrompt: boolean,
	lastPromptText: string,
	command: string,
	cwdChanged = false,
	cwd = '',
	prevCwd = '',
): boolean => {
	if (!atPrompt || !cursorLine) return false;
	const trimmed = cursorLine.trimEnd();
	if (trimmed === '') return false;
	const cmdTrimmed = command.trim();
	if (cmdTrimmed && (trimmed === cmdTrimmed || trimmed.endsWith(cmdTrimmed))) {
		return false;
	}
	return (
		findVerifiedPromptSuffixStart(
			trimmed,
			lastPromptText,
			cwdChanged,
			cwd,
			prevCwd,
		) >= 0
	);
};

const sliceStyledLinePrefix = (
	line: StyledLine,
	keepChars: number,
): StyledLine => {
	if (keepChars <= 0) return { text: '', spans: [] };
	if (keepChars >= line.text.length) return line;
	const spans: StyledSpan[] = [];
	let remaining = keepChars;
	for (const span of line.spans) {
		if (remaining <= 0) break;
		if (span.text.length <= remaining) {
			spans.push({ ...span });
			remaining -= span.text.length;
		} else {
			spans.push({ ...span, text: span.text.slice(0, remaining) });
			remaining = 0;
		}
	}
	const text = spans.map((s) => s.text).join('');
	return { text, spans };
};

const rpromptMatchesObserved = (
	candidate: string,
	observed: string,
): boolean => {
	const c = candidate.trim();
	const o = observed.trim();
	if (c === '' || o === '') return false;
	if (c === o) return true;
	const cTokens = c.split(/\s+/);
	const oTokens = o.split(/\s+/);
	if (cTokens.length !== oTokens.length) return false;
	for (let i = 0; i < oTokens.length; i += 1) {
		if (cTokens[i] === oTokens[i]) continue;
		if (
			DYNAMIC_PROMPT_TOKEN_RE.test(oTokens[i]) &&
			DYNAMIC_PROMPT_TOKEN_RE.test(cTokens[i])
		) {
			continue;
		}
		const oColon = oTokens[i].indexOf(':');
		if (oColon > 0 && cTokens[i].startsWith(oTokens[i].slice(0, oColon + 1))) {
			continue;
		}
		return false;
	}
	return true;
};

const stripRetainedRprompt = (
	lineText: string,
	observedRprompt: string,
): string => {
	const trimmed = lineText.trimEnd();
	if (observedRprompt === '') return trimmed;
	const re = /\s{2,}(?=\S)/g;
	let lastMatch: RegExpExecArray | null = null;
	let m: RegExpExecArray | null = re.exec(trimmed);
	while (m !== null) {
		lastMatch = m;
		m = re.exec(trimmed);
	}
	if (!lastMatch || lastMatch.index <= 0) return trimmed;
	const rhs = trimmed.slice(lastMatch.index + lastMatch[0].length);
	return rpromptMatchesObserved(rhs, observedRprompt)
		? trimmed.slice(0, lastMatch.index).trimEnd()
		: trimmed;
};

const lineMatchesCommand = (
	lineText: string,
	command: string,
	lastPromptText = '',
	requirePromptPrefix = false,
	observedRprompt = '',
): boolean => {
	const cmdTrimmed = command.trim();
	const cmdFirstLine = cmdTrimmed.split(/\r?\n/, 1)[0].trim();
	if (!cmdFirstLine) return false;
	const checkCandidate = (cand: string): boolean => {
		const t = cand.trim();
		if (!requirePromptPrefix && (t === cmdTrimmed || t === cmdFirstLine)) {
			return true;
		}
		const checkSuffix = (suffix: string): boolean => {
			if (!t.endsWith(suffix)) return false;
			const prefix = t.slice(0, t.length - suffix.length);
			return isVerifiedPromptPrefix(
				prefix,
				lastPromptText,
				requirePromptPrefix,
			);
		};
		return checkSuffix(cmdTrimmed) || checkSuffix(cmdFirstLine);
	};
	if (checkCandidate(lineText)) return true;
	if (observedRprompt !== '') {
		const withoutRprompt = stripRetainedRprompt(lineText, observedRprompt);
		if (withoutRprompt !== lineText.trimEnd()) {
			return checkCandidate(withoutRprompt);
		}
	}
	return false;
};

const sliceStyledLineSuffix = (
	line: StyledLine,
	startChar: number,
): StyledLine => {
	if (startChar <= 0) return line;
	if (startChar >= line.text.length) return { text: '', spans: [] };
	const spans: StyledSpan[] = [];
	let skip = startChar;
	for (const span of line.spans) {
		if (skip >= span.text.length) {
			skip -= span.text.length;
			continue;
		}
		if (skip > 0) {
			spans.push({ ...span, text: span.text.slice(skip) });
			skip = 0;
		} else {
			spans.push({ ...span });
		}
	}
	const text = spans.map((s) => s.text).join('');
	return { text, spans };
};

const findPromptCommandStart = (
	lineText: string,
	command: string,
	lastPromptText: string,
	cwdChanged = false,
	cwd = '',
	prevCwd = '',
	observedRprompt = '',
): number => {
	const cmdTrimmed = command.trim();
	const cmdFirstLine = cmdTrimmed.split(/\r?\n/, 1)[0].trim();
	if (!cmdFirstLine) return -1;
	const candidates = [lineText.trimEnd()];
	if (observedRprompt !== '') {
		const stripped = stripRetainedRprompt(lineText, observedRprompt);
		if (stripped !== candidates[0]) candidates.push(stripped);
	}
	for (const trimmed of candidates) {
		for (const suffix of [cmdTrimmed, cmdFirstLine]) {
			if (!trimmed.endsWith(suffix)) continue;
			const prefix = trimmed.slice(0, trimmed.length - suffix.length);
			if (prefix.trimEnd() === '') continue;
			const start = findVerifiedPromptSuffixStart(
				prefix,
				lastPromptText,
				cwdChanged,
				cwd,
				prevCwd,
			);
			if (start >= 0) return start;
		}
	}
	return -1;
};

const findBestPromptCommandBoundary = (
	lines: StyledLine[],
	startIdx: number,
	command: string,
	lastPromptText: string,
	cwdChanged = false,
	cwd = '',
	prevCwd = '',
	observedRprompt = '',
): { idx: number; col: number } => {
	let embeddedIdx = -1;
	let embeddedCol = 0;
	for (let k = startIdx; k < lines.length; k += 1) {
		const col = findPromptCommandStart(
			lines[k].text,
			command,
			lastPromptText,
			cwdChanged,
			cwd,
			prevCwd,
			observedRprompt,
		);
		if (col === 0) {
			return { idx: k, col: 0 };
		}
		if (col > 0 && embeddedIdx < 0) {
			embeddedIdx = k;
			embeddedCol = col;
		}
	}
	return { idx: embeddedIdx, col: embeddedCol };
};

const isPromptPrefixedTypedLine = (
	lineText: string,
	lastPromptText: string,
	cwdChanged = false,
	cwd = '',
	prevCwd = '',
): boolean => {
	const lpTrim = lastPromptText.trimEnd();
	if (lpTrim === '') return false;
	const hasTrailingSpace = lastPromptText.length > lpTrim.length;
	const t = lineText.trimEnd();
	if (t.startsWith(lpTrim) && t.length > lpTrim.length) {
		if (!hasTrailingSpace || /\s/.test(t[lpTrim.length])) {
			return true;
		}
	}
	const prevSigil = promptTerminator(lpTrim);
	if (prevSigil) {
		let idx = t.indexOf(prevSigil);
		while (idx >= 0 && idx + prevSigil.length < t.length) {
			const afterIdx = idx + prevSigil.length;
			const afterChar = t[afterIdx];
			if (!hasTrailingSpace || /\s/.test(afterChar)) {
				const prefix = t.slice(0, afterIdx);
				if (
					isPlausibleDynamicPrompt(
						lpTrim,
						prefix,
						cwdChanged,
						cwd,
						prevCwd,
						true,
					)
				) {
					return true;
				}
			}
			idx = t.indexOf(prevSigil, afterIdx);
		}
	}
	return false;
};

const PS2_CONTINUATION_RE = /^[^>]*>(?:\s|$)/;

const hasUnclosedShellContinuation = (lineText: string): boolean => {
	const t = lineText.trimEnd();
	if (t.endsWith('\\')) return true;
	let inSingle = false;
	let inDouble = false;
	for (let i = 0; i < t.length; i += 1) {
		const ch = t[i];
		if (ch === '\\' && !inSingle) {
			i += 1;
			continue;
		}
		if (ch === "'" && !inDouble) inSingle = !inSingle;
		else if (ch === '"' && !inSingle) inDouble = !inDouble;
	}
	return inSingle || inDouble;
};

const PROMPT_ASSIGNMENT_RE = /(?:^|[;&|]\s*)(?:export\s+)?(?:PS1|PROMPT)=/;

const stripBoundaryCommandAndPrompt = (
	lines: StyledLine[],
	command: string,
	trailingPromptLine: string | null,
	lastPromptText = '',
	cwdChanged = false,
	cwd = '',
	prevCwd = '',
	quarantineTrailingTyped = false,
	observedRprompt = '',
): {
	lines: StyledLine[];
	strippedCommand: boolean;
	strippedPrompt: boolean;
	strippedCoalescedEpoch: boolean;
	extractedPrompt: string | null;
	quarantinedTail: StyledLine[] | null;
} => {
	let result = [...lines];
	let strippedCommand = false;
	let strippedPrompt = false;
	let strippedCoalescedEpoch = false;
	let quarantinedTail: StyledLine[] | null = null;
	if (
		result.length > 0 &&
		lineMatchesCommand(
			result[0].text,
			command,
			lastPromptText,
			false,
			observedRprompt,
		)
	) {
		result = result.slice(1);
		strippedCommand = true;
		const cmdLines = command.trim().split(/\r?\n/);
		for (let ci = 1; ci < cmdLines.length && result.length > 0; ci += 1) {
			const expected = cmdLines[ci].trim();
			const rowTrim = result[0].text.trim();
			if (expected === '') {
				if (rowTrim === '' || PS2_CONTINUATION_RE.test(rowTrim)) {
					result = result.slice(1);
				} else {
					break;
				}
			} else if (rowTrim === expected || rowTrim.endsWith(expected)) {
				const prefix = rowTrim.slice(0, rowTrim.length - expected.length);
				if (
					prefix === '' ||
					/\s$/.test(prefix) ||
					/[>:]$/.test(prefix.trimEnd())
				) {
					result = result.slice(1);
				} else {
					break;
				}
			} else {
				break;
			}
		}
	}
	const lpTrim = lastPromptText.trimEnd();
	let extractedPrompt: string | null = null;
	for (let i = 0; i < result.length; i += 1) {
		const line = result[i];
		const t = line.text.trimEnd();
		const isTypedPrefix = isPromptPrefixedTypedLine(
			line.text,
			lastPromptText,
			cwdChanged,
			cwd,
			prevCwd,
		);
		const isCanceledPrompt =
			lpTrim !== '' && t.startsWith(lpTrim) && /\^C\s*$/.test(t);
		const hasTrailingBarePrompt =
			i + 1 < result.length &&
			isPositivelyPromptLine(
				result[result.length - 1].text,
				true,
				lastPromptText,
				command,
				cwdChanged,
				cwd,
				prevCwd,
			);
		const isCoalescedPromptEpoch =
			isTypedPrefix &&
			hasTrailingBarePrompt &&
			!command.includes(t) &&
			(i === result.length - 2 ||
				(i < result.length - 2 && hasUnclosedShellContinuation(line.text)));
		const isPromptChangeTrailing =
			i === result.length - 1 &&
			quarantineTrailingTyped &&
			(PROMPT_ASSIGNMENT_RE.test(command) ||
				/^.{1,40}[%$#❯➜>λ»→]\s+\S/.test(t));
		const isTrailingTypedPrompt =
			(isTypedPrefix ||
				(i === result.length - 1 &&
					quarantineTrailingTyped &&
					lpTrim !== '' &&
					t.startsWith(lpTrim) &&
					t.length > lpTrim.length &&
					!/^\d/.test(t.slice(lpTrim.length))) ||
				isPromptChangeTrailing) &&
			(trailingPromptLine !== null || quarantineTrailingTyped) &&
			(i === result.length - 1 ||
				hasUnclosedShellContinuation(line.text) ||
				PS2_CONTINUATION_RE.test(result[i + 1]?.text ?? '')) &&
			findVerifiedPromptSuffixStart(
				t,
				lastPromptText,
				cwdChanged,
				cwd,
				prevCwd,
			) < 0;
		if (
			line.promptTyped ||
			isCanceledPrompt ||
			isCoalescedPromptEpoch ||
			isTrailingTypedPrompt
		) {
			if (isCanceledPrompt || isCoalescedPromptEpoch) {
				strippedPrompt = true;
				strippedCoalescedEpoch = true;
				if (isCoalescedPromptEpoch) {
					extractedPrompt = result[result.length - 1].text.trimEnd();
				}
			} else if (isTrailingTypedPrompt) {
				quarantinedTail = result.slice(i);
			}
			result = result.slice(0, i);
			break;
		}
	}
	result = trimTrailingBlankStyledLines(result);
	if (
		!strippedPrompt &&
		result.length > 0 &&
		trailingPromptLine &&
		trailingPromptLine.trim() !== ''
	) {
		const lastLine = result[result.length - 1];
		const lastTrimmed = lastLine.text.trimEnd();
		const promptTrimmed = trailingPromptLine.trimEnd();
		if (lastTrimmed === promptTrimmed) {
			const suffixStart = findVerifiedPromptSuffixStart(
				lastTrimmed,
				lastPromptText,
				cwdChanged,
				cwd,
				prevCwd,
			);
			if (suffixStart > 0) {
				extractedPrompt = lastTrimmed.slice(suffixStart);
				result[result.length - 1] = sliceStyledLinePrefix(
					lastLine,
					suffixStart,
				);
				strippedPrompt = true;
			} else if (suffixStart === 0) {
				extractedPrompt = lastTrimmed;
				result = result.slice(0, -1);
				strippedPrompt = true;
			} else if (
				lpTrim !== '' &&
				lastTrimmed.startsWith(lpTrim) &&
				/^\s{2,}\S/.test(lastTrimmed.slice(lpTrim.length))
			) {
				// Prompt row with right-aligned RPROMPT (e.g. "$               12:00")
				extractedPrompt = lpTrim;
				result = result.slice(0, -1);
				strippedPrompt = true;
			}
		}
	}
	if (!strippedPrompt && result.length > 0) {
		const allowGeneralPromptStrip =
			trailingPromptLine !== null || quarantineTrailingTyped;
		if (allowGeneralPromptStrip) {
			const lastLine = result[result.length - 1];
			const lastTrimmed = lastLine.text.trimEnd();
			if (
				isPositivelyPromptLine(
					lastTrimmed,
					true,
					lastPromptText,
					command,
					cwdChanged,
					cwd,
					prevCwd,
				)
			) {
				const suffixStart = findVerifiedPromptSuffixStart(
					lastTrimmed,
					lastPromptText,
					cwdChanged,
					cwd,
					prevCwd,
				);
				if (suffixStart > 0) {
					extractedPrompt = lastTrimmed.slice(suffixStart);
					result[result.length - 1] = sliceStyledLinePrefix(
						lastLine,
						suffixStart,
					);
					strippedPrompt = true;
				} else if (suffixStart === 0) {
					extractedPrompt = lastTrimmed;
					result = result.slice(0, -1);
					strippedPrompt = true;
				}
			}
		}
	}
	return {
		lines: trimTrailingBlankStyledLines(result),
		strippedCommand,
		strippedPrompt,
		strippedCoalescedEpoch,
		extractedPrompt,
		quarantinedTail,
	};
};

const countLines = (text: string): number =>
	text === '' ? 0 : text.split('\n').length;

const disposeBlockMarkers = (b: CommandBlock) => {
	b.promptMarker?.dispose();
	b.commandMarker?.dispose();
	b.outputStartMarker?.dispose();
	b.outputEndMarker?.dispose();
	b.promptMarker = null;
	b.commandMarker = null;
	b.outputStartMarker = null;
	b.outputEndMarker = null;
};

export interface BlockTrackerOptions {
	term: BlockTerm;
	maxBlocks?: number;
	maxOutputLines?: number;
	now?: () => number;
	onChange?: () => void;
}

export const createBlockTracker = (options: BlockTrackerOptions) => {
	const { term } = options;
	const maxBlocks = options.maxBlocks ?? DEFAULT_MAX_BLOCKS;
	const maxOutputLines = options.maxOutputLines ?? DEFAULT_MAX_OUTPUT_LINES;
	const now = options.now ?? (() => Date.now());
	const notify = () => options.onChange?.();

	let list: CommandBlock[] = [];
	let integration = false;
	let sawDirectOsc = false;
	let atPromptState = false;
	let currentCwd = '';
	let lastBlockCwd = '';
	let nextSeq = 1;

	// Pending OSC 133 markers for direct xterm stream
	let pendingPromptMarker: IMarker | null = null;
	let pendingCommandMarker: IMarker | null = null;

	// Viewport capture state for tmgr-runner (scrollback: 0)
	interface PendingTail {
		blockId: string;
		captured: StyledLine[];
		promptCandidate?: string | null;
		tentativeTyped?: StyledLine[] | null;
		fromIdenticalFallback?: boolean;
	}
	let activeBlockId: string | null = null;
	let activeStartedMs: number | null = null;
	let baselineViewport: StyledLine[] = [];
	let lastViewport: StyledLine[] = [];
	let capturedLines: StyledLine[] = [];
	let capturedFromIdenticalFallback = false;
	let pendingTails: PendingTail[] = [];
	let unclaimedLines: StyledLine[] = [];
	let lastSettledBlockId: string | null = null;
	let seededAlreadySettled = false;
	let lastPromptText = '';
	let lastPromptHasSpace = false;
	let lastRpromptText = '';
	let lastPromptCwd = '';
	let awaitingPromptCapture = true;
	let sawAltScreenSinceLastBlock = false;
	let lastFinishedKey: string | null = null;
	let lastFinishedHasAuthoritativeOutput = false;
	let altScreenActive = term.buffer.active.type === 'alternate';
	let pendingSubmittedCommand: string | null = null;
	let identicalViewportCandidate: StyledLine[] = [];

	const setLastPrompt = (rawOrTrimmed: string, fromRaw = false) => {
		const trimmed = rawOrTrimmed.trimEnd();
		if (trimmed === '') return;
		if (fromRaw) {
			lastPromptHasSpace = rawOrTrimmed.length > trimmed.length;
			lastPromptText = rawOrTrimmed;
		} else {
			lastPromptText = lastPromptHasSpace ? `${trimmed} ` : trimmed;
		}
	};

	const currentCursorLineText = (): string | null => {
		const buf = term.buffer.active;
		return (
			buf.getLine(buf.baseY + buf.cursorY)?.translateToString(true) ?? null
		);
	};

	const currentCursorPromptInfo = (): {
		prefix: string | null;
		rprompt: string;
	} => {
		const buf = term.buffer.active;
		const line = buf.getLine(buf.baseY + buf.cursorY);
		if (!line) return { prefix: null, rprompt: '' };
		const full = line.translateToString(true);
		const cx = buf.cursorX;
		if (typeof cx === 'number' && cx > 0) {
			const left = line.translateToString(false, 0, cx);
			if (left.trim() !== '') {
				const rMatch =
					left.length < full.length
						? /^\s{2,}(\S[\s\S]*)$/.exec(full.slice(left.trimEnd().length))
						: null;
				return { prefix: left, rprompt: rMatch ? rMatch[1].trim() : '' };
			}
		}
		const raw = line.translateToString(false);
		const trimmed = raw.trimEnd();
		return {
			prefix: raw.length > trimmed.length ? `${trimmed} ` : trimmed,
			rprompt: '',
		};
	};

	const currentCursorPromptPrefix = (): string | null =>
		currentCursorPromptInfo().prefix;

	const resolveTrailingPrompt = (block: CommandBlock): string | null => {
		const cursorLine = currentCursorLineText();
		if (
			isPositivelyPromptLine(
				cursorLine,
				atPromptState,
				lastPromptText,
				block.command,
				block.cwdChanged,
				block.cwd,
				lastPromptCwd,
			)
		) {
			lastRpromptText = '';
			return cursorLine;
		}
		const buf = term.buffer.active;
		const cx = buf.cursorX;
		if (atPromptState && cursorLine && typeof cx === 'number' && cx > 0) {
			const { prefix: left, rprompt } = currentCursorPromptInfo();
			if (
				left &&
				rprompt !== '' &&
				isPositivelyPromptLine(
					left,
					atPromptState,
					lastPromptText,
					block.command,
					block.cwdChanged,
					block.cwd,
					lastPromptCwd,
				)
			) {
				lastRpromptText = rprompt;
				return cursorLine;
			}
		}
		return null;
	};

	const reconcilePendingWithDelta = (
		delta: {
			lines: StyledLine[];
			replaceLast: boolean;
			replacedText: string | null;
		},
		activeBlock: CommandBlock | undefined,
		allowFinalPromptSettle: boolean,
	): {
		remainingForActive: {
			lines: StyledLine[];
			replaceLast: boolean;
			replacedText: string | null;
		};
		changed: boolean;
	} => {
		let changed = false;
		let cursor = 0;
		const workingLines = [...delta.lines];

		const nextPending: PendingTail[] = [];
		for (let i = 0; i < pendingTails.length; i += 1) {
			const entry = pendingTails[i];
			const tailBlock = findBlock(entry.blockId);
			if (!tailBlock || tailBlock.interactive) continue;

			// Include interactive successor blocks in boundary discovery so A never
			// consumes B's command echo before B enters the alternate screen.
			let nextCmd: string | null = null;
			for (let j = i + 1; j < pendingTails.length; j += 1) {
				const nb = findBlock(pendingTails[j].blockId);
				if (nb && nb.command) {
					nextCmd = nb.command;
					break;
				}
			}
			if (nextCmd === null) {
				// Also check any newer interactive block already recorded in list
				const tailIdxInList = list.findIndex((b) => b.id === tailBlock.id);
				if (tailIdxInList >= 0) {
					for (let j = tailIdxInList + 1; j < list.length; j += 1) {
						if (list[j].command) {
							nextCmd = list[j].command;
							break;
						}
					}
				}
			}
			if (nextCmd === null && activeBlock && activeBlock.command) {
				nextCmd = activeBlock.command;
			}

			let splitIdx = -1;
			let splitCol = 0;
			if (nextCmd !== null) {
				let searchStart = cursor;
				if (entry.captured.length === 0 && tailBlock.command.trim() !== '') {
					let firstNonEmpty = cursor;
					while (
						firstNonEmpty < workingLines.length &&
						workingLines[firstNonEmpty].text.trim() === ''
					) {
						firstNonEmpty += 1;
					}
					if (
						firstNonEmpty < workingLines.length &&
						lineMatchesCommand(
							workingLines[firstNonEmpty].text,
							tailBlock.command,
							lastPromptText,
						)
					) {
						searchStart = firstNonEmpty + 1;
					}
				}
				const boundary = findBestPromptCommandBoundary(
					workingLines,
					searchStart,
					nextCmd,
					lastPromptText,
					tailBlock.cwdChanged,
					tailBlock.cwd,
					lastPromptCwd,
					lastRpromptText,
				);
				splitIdx = boundary.idx;
				splitCol = boundary.col;
			}

			if (entry.fromIdenticalFallback) {
				if (splitIdx === 0) {
					entry.fromIdenticalFallback = false;
					lastSettledBlockId = tailBlock.id;
					continue;
				}
				entry.captured = [];
				entry.promptCandidate = null;
				entry.tentativeTyped = null;
				entry.fromIdenticalFallback = false;
			}

			if (
				splitIdx < 0 &&
				nextCmd !== null &&
				entry.promptCandidate &&
				entry.captured.length > 0 &&
				!delta.replaceLast &&
				cursor === 0 &&
				workingLines.length >= 2
			) {
				lastSettledBlockId = tailBlock.id;
				continue;
			}

			const sliceEnd = splitIdx >= 0 ? splitIdx : workingLines.length;
			const chunk = workingLines.slice(cursor, sliceEnd);
			if (splitIdx >= 0 && splitCol > 0) {
				const fullLine = workingLines[splitIdx];
				chunk.push(sliceStyledLinePrefix(fullLine, splitCol));
				workingLines[splitIdx] = sliceStyledLineSuffix(fullLine, splitCol);
			}
			const isFirstChunk = cursor === 0;
			cursor = sliceEnd;

			const isLastConsumer = nextCmd === null;

			// If this tail already observed a prompt candidate and the new delta extends
			// that row in-place (e.g. "$ " -> "$ foo"), hold it in tentativeTyped rather
			// than leaking it to output OR prematurely settling:
			// - If user keeps typing or next command starts, tailBlock stays clean.
			// - If a later write appends a real prompt (proving "$ foo" was stdout),
			//   tentativeTyped is promoted back into entry.captured.
			const appendedPromptCol =
				!entry.tentativeTyped && entry.promptCandidate && chunk.length === 1
					? findVerifiedPromptSuffixStart(
							chunk[0].text,
							lastPromptText,
							tailBlock.cwdChanged,
							tailBlock.cwd,
							lastPromptCwd,
						)
					: -1;
			const replacedTrim = delta.replacedText?.trimEnd() ?? '';
			const promptTrim = entry.promptCandidate?.trimEnd() ?? '';
			const isSameRowAppendedPrompt =
				appendedPromptCol > 0 &&
				appendedPromptCol >= Math.max(promptTrim.length, replacedTrim.length);

			const lastTentative =
				entry.tentativeTyped && entry.tentativeTyped.length > 0
					? entry.tentativeTyped[entry.tentativeTyped.length - 1]
					: null;
			const replacedMatchesCandidate =
				promptTrim !== '' &&
				(replacedTrim === promptTrim || replacedTrim.endsWith(promptTrim));
			if (
				!isSameRowAppendedPrompt &&
				isLastConsumer &&
				allowFinalPromptSettle &&
				entry.promptCandidate &&
				isFirstChunk &&
				delta.replaceLast &&
				chunk.length === 1 &&
				(replacedMatchesCandidate ||
					(lastTentative && replacedTrim === lastTentative.text.trimEnd())) &&
				(chunk[0].text.startsWith(replacedTrim) ||
					(lastTentative !== null && PS2_CONTINUATION_RE.test(chunk[0].text)))
			) {
				if (entry.tentativeTyped && /\^C\s*$/.test(chunk[0].text)) {
					entry.tentativeTyped = null;
					lastSettledBlockId = tailBlock.id;
					continue;
				}
				entry.tentativeTyped = entry.tentativeTyped
					? [...entry.tentativeTyped.slice(0, -1), chunk[0]]
					: [chunk[0]];
				nextPending.push(entry);
				continue;
			}

			if (entry.tentativeTyped && entry.tentativeTyped.length > 0) {
				// Fail closed on ambiguous tentative prompt input (including Ctrl-C with
				// stty -echoctl where no literal "^C" is drawn): never leak unexecuted
				// typed input into the preceding block's output.
				const prevTentative = entry.tentativeTyped;
				const tentativeIsNextCmd =
					nextCmd !== null &&
					findPromptCommandStart(
						prevTentative[0].text,
						nextCmd,
						lastPromptText,
						tailBlock.cwdChanged,
						tailBlock.cwd,
						lastPromptCwd,
						lastRpromptText,
					) >= 0;
				entry.tentativeTyped = null;
				if (!tentativeIsNextCmd && splitIdx < 0) {
					if (isLastConsumer && chunk.length > 0) {
						const isFreshBarePrompt =
							chunk.length === 1 &&
							isPositivelyPromptLine(chunk[0].text, true, lastPromptText, '');
						if (!isFreshBarePrompt) {
							unclaimedLines = applyViewportDelta(
								unclaimedLines,
								{
									lines: [...prevTentative, ...chunk],
									replaceLast: false,
									replacedText: null,
								},
								maxOutputLines,
							);
						}
					}
					lastSettledBlockId = tailBlock.id;
					continue;
				}
			}

			if (chunk.length > 0) {
				entry.captured = applyViewportDelta(
					entry.captured,
					{
						lines: chunk,
						replaceLast: isFirstChunk && delta.replaceLast,
						replacedText: delta.replacedText,
					},
					maxOutputLines,
				);
			} else if (
				isFirstChunk &&
				delta.replaceLast &&
				entry.captured.length > 0
			) {
				entry.captured = entry.captured.slice(0, -1);
			}

			const promptLine =
				splitIdx >= 0
					? null
					: isLastConsumer && allowFinalPromptSettle
						? resolveTrailingPrompt(tailBlock)
						: (() => {
								const lastLine =
									entry.captured[entry.captured.length - 1]?.text ?? null;
								return lastLine &&
									isPositivelyPromptLine(
										lastLine,
										true,
										lastPromptText,
										tailBlock.command,
									)
									? lastLine
									: lastPromptText || null;
							})();

			const prevLines = tailBlock.outputLines ?? [];
			const {
				lines: cleaned,
				strippedPrompt,
				strippedCoalescedEpoch,
				extractedPrompt,
				quarantinedTail,
			} = stripBoundaryCommandAndPrompt(
				entry.captured,
				tailBlock.command,
				promptLine,
				lastPromptText,
				tailBlock.cwdChanged,
				tailBlock.cwd,
				lastPromptCwd,
				isLastConsumer && allowFinalPromptSettle && atPromptState,
				lastRpromptText,
			);
			applyStyledOutput(tailBlock, cleaned);
			if (quarantinedTail && quarantinedTail.length > 0) {
				entry.captured = entry.captured.slice(
					0,
					Math.max(0, entry.captured.length - quarantinedTail.length),
				);
				entry.promptCandidate =
					entry.promptCandidate ?? (lastPromptText || null);
				entry.tentativeTyped = quarantinedTail;
			}
			if (strippedPrompt && extractedPrompt) {
				const rawCursor = atPromptState ? currentCursorPromptPrefix() : null;
				if (rawCursor && rawCursor.trimEnd() === extractedPrompt.trimEnd()) {
					setLastPrompt(rawCursor, true);
				} else {
					setLastPrompt(extractedPrompt);
				}
				if (tailBlock.cwd) lastPromptCwd = tailBlock.cwd;
				awaitingPromptCapture = false;
			} else if (splitIdx >= 0 && nextCmd !== null) {
				const boundaryText = lastRpromptText
					? stripRetainedRprompt(workingLines[splitIdx].text, lastRpromptText)
					: workingLines[splitIdx].text.trimEnd();
				const nextFirst = nextCmd.trim().split(/\r?\n/, 1)[0].trim();
				const suffixLen = boundaryText.endsWith(nextCmd.trim())
					? nextCmd.trim().length
					: boundaryText.endsWith(nextFirst)
						? nextFirst.length
						: 0;
				if (suffixLen > 0) {
					const rawPrefix = boundaryText.slice(
						0,
						boundaryText.length - suffixLen,
					);
					if (rawPrefix.trimEnd() !== '') {
						setLastPrompt(rawPrefix, true);
						if (tailBlock.cwd) lastPromptCwd = tailBlock.cwd;
						awaitingPromptCapture = false;
					}
				}
			}
			if (!styledLinesEqual(prevLines, cleaned)) {
				changed = true;
			}

			const confirmedPrompt =
				isLastConsumer &&
				allowFinalPromptSettle &&
				atPromptState &&
				strippedPrompt &&
				strippedCoalescedEpoch &&
				chunk.length > 0;
			if (
				isLastConsumer &&
				allowFinalPromptSettle &&
				atPromptState &&
				strippedPrompt
			) {
				entry.promptCandidate = extractedPrompt ?? promptLine;
			}

			const settled = splitIdx >= 0 || confirmedPrompt;
			if (settled) {
				if (confirmedPrompt) {
					lastSettledBlockId = tailBlock.id;
				}
			} else {
				nextPending.push(entry);
			}
		}

		pendingTails = nextPending;
		return {
			remainingForActive: {
				lines: workingLines.slice(cursor),
				replaceLast: cursor === 0 && delta.replaceLast,
				replacedText: delta.replacedText,
			},
			changed,
		};
	};

	const findBlock = (id: string | null): CommandBlock | undefined =>
		id ? list.find((b) => b.id === id) : undefined;

	const trimOldBlocks = () => {
		while (list.length > maxBlocks) {
			const removed = list.shift();
			if (removed) disposeBlockMarkers(removed);
		}
	};

	const safeMarker = (): IMarker | null => {
		try {
			return term.registerMarker(0) ?? null;
		} catch {
			return null;
		}
	};

	const applyStyledOutput = (block: CommandBlock, lines: StyledLine[]) => {
		block.outputLines = lines;
		block.output = lines.map((l) => l.text).join('\n');
		block.lineCount = countLines(block.output);
	};

	const markPromptTypedDelta = (
		delta: {
			lines: StyledLine[];
			replaceLast: boolean;
			replacedText: string | null;
		},
		existing: StyledLine[],
	): {
		lines: StyledLine[];
		replaceLast: boolean;
		replacedText: string | null;
	} => {
		if (!delta.replaceLast || delta.lines.length === 0) return delta;
		const replacedText = delta.replacedText?.trimEnd() ?? '';
		const prevLast =
			existing.length > 0 ? existing[existing.length - 1] : undefined;
		const wasBarePrompt =
			replacedText !== '' &&
			isPositivelyPromptLine(replacedText, true, lastPromptText, '');
		const wasPromptTyped = Boolean(prevLast?.promptTyped);
		if (!wasBarePrompt && !wasPromptTyped) return delta;
		const firstLine = delta.lines[0];
		if (
			wasBarePrompt &&
			isPromptPrefixedTypedLine(firstLine.text, lastPromptText)
		) {
			const appendedPromptCol = findVerifiedPromptSuffixStart(
				firstLine.text,
				lastPromptText,
			);
			const isSameRowAppendedPrompt =
				appendedPromptCol > 0 && appendedPromptCol >= replacedText.length;
			if (!isSameRowAppendedPrompt) {
				return {
					...delta,
					lines: [{ ...firstLine, promptTyped: true }, ...delta.lines.slice(1)],
				};
			}
		} else if (wasPromptTyped) {
			return {
				...delta,
				lines: [{ ...firstLine, promptTyped: true }, ...delta.lines.slice(1)],
			};
		}
		return delta;
	};

	const canClaimIdenticalViewport = (
		command: string,
		vp: StyledLine[],
		excludeBlockId?: string,
	): boolean => {
		const trimmedCmd = command.trim();
		if (!trimmedCmd) return false;
		const trimmedVp = trimTrailingEmptyStyled(vp);
		if (trimmedVp.length < Math.max(2, term.rows - 1)) return false;
		const prevIdx =
			list.length >= 2 && list[list.length - 1].id === excludeBlockId
				? list.length - 2
				: list.length - 1;
		const prev = prevIdx >= 0 ? list[prevIdx] : undefined;
		if (
			!prev ||
			prev.id === excludeBlockId ||
			prev.status !== 'done' ||
			prev.interactive ||
			prev.command.trim() !== trimmedCmd ||
			!prev.outputLines ||
			prev.outputLines.length === 0
		) {
			return false;
		}
		return true;
	};

	const claimScrolledEpoch = (
		lines: StyledLine[],
		command: string,
	): StyledLine[] => {
		if (lines.length === 0) return [];
		const lpTrim = lastPromptText.trimEnd();
		let epochStart = 0;
		for (let i = lines.length - 2; i >= 0; i -= 1) {
			if (
				isPositivelyPromptLine(lines[i].text, true, lastPromptText, command)
			) {
				epochStart = i + 1;
				break;
			}
		}
		const epoch = lines.slice(epochStart);
		const hasAmbiguousPromptInput = epoch.slice(0, -1).some((l) => {
			if (l.promptTyped) return true;
			const t = l.text.trimEnd();
			if (/\^C\s*$/.test(t)) return true;
			if (lpTrim !== '' && t.startsWith(lpTrim)) return true;
			return false;
		});
		const singleIsPrompt =
			epoch.length === 1 &&
			(Boolean(epoch[0].promptTyped) ||
				isPositivelyPromptLine(epoch[0].text, true, lastPromptText, command) ||
				/\^C\s*$/.test(epoch[0].text) ||
				(lpTrim !== '' && epoch[0].text.trimEnd().startsWith(lpTrim)));
		if (!hasAmbiguousPromptInput && epoch.length > 0 && !singleIsPrompt) {
			return epoch;
		}
		return [];
	};

	const claimUnclaimedLines = (
		command: string,
		cwdChanged = false,
		cwd = '',
		prevCwd = '',
	): StyledLine[] => {
		if (unclaimedLines.length === 0) return [];
		const promptCwdChanged =
			cwdChanged || (cwd !== '' && prevCwd !== '' && cwd !== prevCwd);
		const cmdBoundary = findBestPromptCommandBoundary(
			unclaimedLines,
			0,
			command,
			lastPromptText,
			promptCwdChanged,
			cwd,
			prevCwd,
			lastRpromptText,
		);
		let claimed: StyledLine[] = [];
		let remaining: StyledLine[] = [];
		const lpTrim = lastPromptText.trimEnd();
		if (cmdBoundary.idx >= 0) {
			let endIdx = unclaimedLines.length;
			for (let j = cmdBoundary.idx + 1; j < unclaimedLines.length; j += 1) {
				const line = unclaimedLines[j];
				const t = line.text.trimEnd();
				const isTypedPrefix = isPromptPrefixedTypedLine(
					line.text,
					lastPromptText,
					cwdChanged,
					cwd,
					prevCwd,
				);
				const isCanceledPrompt =
					(isTypedPrefix || (lpTrim !== '' && t.startsWith(lpTrim))) &&
					/\^C\s*$/.test(t);
				let nextBarePromptIdx = -1;
				for (let k = j + 1; k < unclaimedLines.length; k += 1) {
					if (
						isPositivelyPromptLine(
							unclaimedLines[k].text,
							true,
							lastPromptText,
							'',
							cwdChanged,
							cwd,
							prevCwd,
						)
					) {
						nextBarePromptIdx = k;
						break;
					}
				}
				const followedByBarePrompt = nextBarePromptIdx >= 0;
				const isTrailingNoSpaceTyped =
					j === unclaimedLines.length - 1 &&
					((lpTrim !== '' &&
						t.startsWith(lpTrim) &&
						t.length > lpTrim.length &&
						!/^\d/.test(t.slice(lpTrim.length))) ||
						PROMPT_ASSIGNMENT_RE.test(command) ||
						/^.{1,40}[%$#❯➜>λ»→]\s+\S/.test(t));
				const isTypedBoundary =
					isTypedPrefix &&
					(j === unclaimedLines.length - 1 ||
						nextBarePromptIdx === j + 1 ||
						hasUnclosedShellContinuation(line.text) ||
						PS2_CONTINUATION_RE.test(unclaimedLines[j + 1]?.text ?? '') ||
						(followedByBarePrompt &&
							nextBarePromptIdx > j + 1 &&
							findPromptCommandStart(
								line.text,
								unclaimedLines[j].text.slice(
									Math.max(0, line.text.indexOf(' ') + 1),
								),
								lastPromptText,
								promptCwdChanged,
								cwd,
								prevCwd,
								lastRpromptText,
							) >= 0));
				if (
					line.promptTyped ||
					isCanceledPrompt ||
					isTypedBoundary ||
					isTrailingNoSpaceTyped
				) {
					endIdx = j;
					if (PROMPT_ASSIGNMENT_RE.test(command)) {
						awaitingPromptCapture = true;
						if (
							followedByBarePrompt &&
							nextBarePromptIdx + 1 < unclaimedLines.length
						) {
							remaining = unclaimedLines.slice(nextBarePromptIdx + 1);
						}
					} else if (isCanceledPrompt) {
						if (followedByBarePrompt) {
							if (nextBarePromptIdx + 1 < unclaimedLines.length) {
								remaining = unclaimedLines.slice(nextBarePromptIdx + 1);
							}
						} else if (j + 1 < unclaimedLines.length) {
							remaining = unclaimedLines.slice(j + 1);
						}
					} else if (nextBarePromptIdx === j + 1) {
						if (j + 2 < unclaimedLines.length) {
							remaining = unclaimedLines.slice(j + 2);
						}
					} else {
						remaining = unclaimedLines.slice(j);
					}
					break;
				}
			}
			claimed = unclaimedLines.slice(cmdBoundary.idx, endIdx);
			if (cmdBoundary.col > 0 && claimed.length > 0) {
				claimed[0] = sliceStyledLineSuffix(claimed[0], cmdBoundary.col);
			}
			if (claimed.length > 0) {
				const seedText = lastRpromptText
					? stripRetainedRprompt(claimed[0].text, lastRpromptText)
					: claimed[0].text.trimEnd();
				const cmdTrim = command.trim();
				const cmdFirst = cmdTrim.split(/\r?\n/, 1)[0].trim();
				const suffixLen = seedText.endsWith(cmdTrim)
					? cmdTrim.length
					: seedText.endsWith(cmdFirst)
						? cmdFirst.length
						: 0;
				if (suffixLen > 0) {
					const rawPrefix = seedText.slice(0, seedText.length - suffixLen);
					if (rawPrefix.trimEnd() !== '') {
						setLastPrompt(rawPrefix, true);
						if (cwd) lastPromptCwd = cwd;
						awaitingPromptCapture = false;
					}
				}
			}
		} else {
			// Segment by verified bare-prompt epochs before the final line so an
			// earlier canceled prompt (e.g. "$ secret^C" -> "$ ") is never included.
			claimed = claimScrolledEpoch(unclaimedLines, command);
		}
		unclaimedLines = remaining;
		return claimed;
	};

	const repartitionPreviousFor = (
		command: string,
		excludeBlockId?: string,
	): { seed: StyledLine[]; alreadySettled: boolean } => {
		if (!command.trim()) return { seed: [], alreadySettled: false };
		if (pendingTails.length > 0) {
			const lastEntry = pendingTails[pendingTails.length - 1];
			const tailBlock = findBlock(lastEntry.blockId);
			if (tailBlock && !tailBlock.interactive) {
				if (
					lastEntry.tentativeTyped &&
					lastEntry.tentativeTyped.length > 0 &&
					findPromptCommandStart(
						lastEntry.tentativeTyped[0].text,
						command,
						lastPromptText,
						tailBlock.cwdChanged,
						tailBlock.cwd,
						lastPromptCwd,
						lastRpromptText,
					) >= 0
				) {
					const seed = lastEntry.tentativeTyped;
					lastEntry.tentativeTyped = null;
					const seedText = lastRpromptText
						? stripRetainedRprompt(seed[0].text, lastRpromptText)
						: seed[0].text.trimEnd();
					const cmdFirst = command.trim().split(/\r?\n/, 1)[0].trim();
					const suffixLen = seedText.endsWith(command.trim())
						? command.trim().length
						: seedText.endsWith(cmdFirst)
							? cmdFirst.length
							: 0;
					if (suffixLen > 0) {
						const rawPrefix = seedText.slice(0, seedText.length - suffixLen);
						if (rawPrefix.trimEnd() !== '') {
							setLastPrompt(rawPrefix, true);
							if (tailBlock.cwd) lastPromptCwd = tailBlock.cwd;
							awaitingPromptCapture = false;
						}
					}
					lastSettledBlockId = tailBlock.id;
					pendingTails.pop();
					return { seed, alreadySettled: false };
				}
				let pendingSearchStart = 0;
				if (tailBlock.command.trim() !== '') {
					let firstNonEmpty = 0;
					while (
						firstNonEmpty < lastEntry.captured.length &&
						lastEntry.captured[firstNonEmpty].text.trim() === ''
					) {
						firstNonEmpty += 1;
					}
					if (
						firstNonEmpty < lastEntry.captured.length &&
						lineMatchesCommand(
							lastEntry.captured[firstNonEmpty].text,
							tailBlock.command,
							lastPromptText,
						)
					) {
						pendingSearchStart = firstNonEmpty + 1;
					}
				}
				const pendingBoundary = findBestPromptCommandBoundary(
					lastEntry.captured,
					pendingSearchStart,
					command,
					lastPromptText,
					tailBlock.cwdChanged,
					tailBlock.cwd,
					lastPromptCwd,
					lastRpromptText,
				);
				if (pendingBoundary.idx >= 0) {
					const k = pendingBoundary.idx;
					const col = pendingBoundary.col;
					const kept = lastEntry.captured.slice(0, k);
					const seed = lastEntry.captured.slice(k);
					if (col > 0) {
						const full = lastEntry.captured[k];
						kept.push(sliceStyledLinePrefix(full, col));
						seed[0] = sliceStyledLineSuffix(full, col);
					}
					const { lines: cleaned } = stripBoundaryCommandAndPrompt(
						kept,
						tailBlock.command,
						null,
						lastPromptText,
						tailBlock.cwdChanged,
						tailBlock.cwd,
						lastPromptCwd,
						false,
						lastRpromptText,
					);
					applyStyledOutput(tailBlock, cleaned);
					const seedText = lastRpromptText
						? stripRetainedRprompt(seed[0].text, lastRpromptText)
						: seed[0].text.trimEnd();
					const cmdFirst = command.trim().split(/\r?\n/, 1)[0].trim();
					const suffixLen = seedText.endsWith(command.trim())
						? command.trim().length
						: seedText.endsWith(cmdFirst)
							? cmdFirst.length
							: 0;
					if (suffixLen > 0) {
						const rawPrefix = seedText.slice(0, seedText.length - suffixLen);
						if (rawPrefix.trimEnd() !== '') {
							setLastPrompt(rawPrefix, true);
							if (tailBlock.cwd) lastPromptCwd = tailBlock.cwd;
							awaitingPromptCapture = false;
						}
					}
					pendingTails.pop();
					return { seed, alreadySettled: false };
				}
			}
			return { seed: [], alreadySettled: false };
		}

		// Restrict settled-block repartitioning strictly to the immediately preceding
		// block when it was just settled from the current viewport (never past intervening blocks).
		const prevIdx =
			list.length >= 2 && list[list.length - 1].id === excludeBlockId
				? list.length - 2
				: list.length - 1;
		const prevBlock = prevIdx >= 0 ? list[prevIdx] : undefined;
		if (
			!prevBlock ||
			prevBlock.id === excludeBlockId ||
			prevBlock.id !== lastSettledBlockId ||
			prevBlock.status !== 'done' ||
			prevBlock.interactive ||
			!prevBlock.outputLines ||
			prevBlock.outputLines.length === 0
		) {
			return { seed: [], alreadySettled: false };
		}
		const lines = prevBlock.outputLines;
		const settledBoundary = findBestPromptCommandBoundary(
			lines,
			0,
			command,
			lastPromptText,
			prevBlock.cwdChanged,
			prevBlock.cwd,
			lastPromptCwd,
			lastRpromptText,
		);
		if (settledBoundary.idx >= 0) {
			const k = settledBoundary.idx;
			const col = settledBoundary.col;
			const kept = lines.slice(0, k);
			const seed = lines.slice(k);
			if (col > 0) {
				const full = lines[k];
				kept.push(sliceStyledLinePrefix(full, col));
				seed[0] = sliceStyledLineSuffix(full, col);
			}
			applyStyledOutput(prevBlock, trimTrailingBlankStyledLines(kept));
			const seedText = lastRpromptText
				? stripRetainedRprompt(seed[0].text, lastRpromptText)
				: seed[0].text.trimEnd();
			const cmdFirst = command.trim().split(/\r?\n/, 1)[0].trim();
			const suffixLen = seedText.endsWith(command.trim())
				? command.trim().length
				: seedText.endsWith(cmdFirst)
					? cmdFirst.length
					: 0;
			if (suffixLen > 0) {
				const rawPrefix = seedText.slice(0, seedText.length - suffixLen);
				if (rawPrefix.trimEnd() !== '') {
					setLastPrompt(rawPrefix, true);
					if (prevBlock.cwd) lastPromptCwd = prevBlock.cwd;
					awaitingPromptCapture = false;
				}
			}
			lastSettledBlockId = null;
			return { seed, alreadySettled: true };
		}
		return { seed: [], alreadySettled: false };
	};

	const claimFromInitialViewport = (
		vp: StyledLine[],
		command: string,
		allowScrolledFallback = false,
	): StyledLine[] => {
		const trimmedVp = trimTrailingEmptyStyled(vp);
		if (trimmedVp.length === 0 || !command.trim()) return [];
		let match = findBestPromptCommandBoundary(
			trimmedVp,
			0,
			command,
			lastPromptText,
		);
		if (match.idx < 0 && lastPromptText !== '') {
			match = findBestPromptCommandBoundary(trimmedVp, 0, command, '');
		}
		if (match.idx < 0) {
			return allowScrolledFallback
				? claimScrolledEpoch(trimmedVp, command)
				: [];
		}
		const claimed = trimmedVp.slice(match.idx);
		if (match.col > 0) {
			claimed[0] = sliceStyledLineSuffix(claimed[0], match.col);
		}
		const seedText = claimed[0].text.trimEnd();
		const cmdTrim = command.trim();
		const cmdFirst = cmdTrim.split(/\r?\n/, 1)[0].trim();
		const suffixLen = seedText.endsWith(cmdTrim)
			? cmdTrim.length
			: seedText.endsWith(cmdFirst)
				? cmdFirst.length
				: 0;
		if (suffixLen > 0) {
			const rawPrefix = seedText.slice(0, seedText.length - suffixLen);
			if (rawPrefix.trimEnd() !== '') {
				setLastPrompt(rawPrefix, true);
				awaitingPromptCapture = false;
			}
		}
		return claimed;
	};

	const openBlock = (
		command: string,
		cwd: string,
		startedAt: number,
		fromOsc: boolean,
		preserveBaseline = false,
		skipViewportCapture = false,
	): CommandBlock => {
		const effectiveCwd = cwd || currentCwd;
		const cwdChanged =
			effectiveCwd !== '' &&
			(lastBlockCwd === '' || effectiveCwd !== lastBlockCwd);
		if (effectiveCwd) {
			currentCwd = effectiveCwd;
			lastBlockCwd = effectiveCwd;
		}

		// Close any previously running block gracefully if a new one starts
		const prevActive = findBlock(activeBlockId);
		if (prevActive && prevActive.status === 'running') {
			prevActive.status = 'done';
			prevActive.finishedAt = startedAt;
			prevActive.durationMs = Math.max(0, startedAt - prevActive.startedAt);
		}

		const isAlt =
			altScreenActive ||
			sawAltScreenSinceLastBlock ||
			term.buffer.active.type === 'alternate' ||
			isInteractiveCommand(command);
		sawAltScreenSinceLastBlock = false;
		const block: CommandBlock = {
			id: `blk-${nextSeq++}`,
			command,
			cwd: effectiveCwd,
			cwdChanged,
			startedAt,
			finishedAt: null,
			durationMs: null,
			exitCode: null,
			status: 'running',
			output: '',
			outputLines: [],
			lineCount: 0,
			collapsed: false,
			interactive: isAlt,
			promptMarker: fromOsc ? pendingPromptMarker : null,
			commandMarker: fromOsc ? pendingCommandMarker : null,
			outputStartMarker: fromOsc && !isAlt ? safeMarker() : null,
			outputEndMarker: null,
			outputStartCol: fromOsc ? (term.buffer.active.cursorX ?? 0) : 0,
			outputEndCol: 0,
		};
		pendingPromptMarker = null;
		pendingCommandMarker = null;

		list.push(block);
		trimOldBlocks();
		if (lastPromptText !== '' && command.trim() !== '') {
			const cmdTrim = command.trim();
			const cmdFirst = cmdTrim.split(/\r?\n/, 1)[0].trim();
			const lpTrim = lastPromptText.trimEnd();
			const matchedSuffix = lpTrim.endsWith(cmdTrim)
				? cmdTrim
				: lpTrim.endsWith(cmdFirst)
					? cmdFirst
					: '';
			if (matchedSuffix && lpTrim.length > matchedSuffix.length) {
				const rawInferred = lpTrim.slice(
					0,
					lpTrim.length - matchedSuffix.length,
				);
				if (rawInferred.trimEnd() !== '') {
					setLastPrompt(rawInferred, true);
				}
			}
		}

		activeBlockId = block.id;
		activeStartedMs = startedAt;
		capturedLines = [];
		capturedFromIdenticalFallback = false;
		seededAlreadySettled = false;
		if (isAlt) {
			lastSettledBlockId = null;
			// Preserve pendingTails and lastViewport so earlier primary-buffer blocks
			// still reconcile when primary returns.
		} else if (skipViewportCapture) {
			const curVp = readStyledViewportLines(term);
			lastViewport = curVp;
			baselineViewport = curVp;
		} else if (preserveBaseline) {
			if (pendingTails.length > 0) {
				const curVp = readStyledViewportLines(term);
				if (!viewportsEqual(lastViewport, curVp)) {
					const delta = computeViewportDelta(lastViewport, curVp);
					lastViewport = curVp;
					baselineViewport = curVp;
					const { remainingForActive } = reconcilePendingWithDelta(
						delta,
						block,
						false,
					);
					capturedLines = applyViewportDelta(
						[],
						remainingForActive,
						maxOutputLines,
					);
				} else {
					const rep = repartitionPreviousFor(command, block.id);
					if (rep.seed.length > 0) {
						capturedLines = rep.seed;
						seededAlreadySettled = rep.alreadySettled;
					} else if (unclaimedLines.length > 0) {
						capturedLines = claimUnclaimedLines(
							command,
							cwdChanged,
							effectiveCwd,
							lastPromptCwd,
						);
						if (capturedLines.length > 0) {
							pendingTails = [];
						}
					}
				}
			} else {
				const claimed = claimUnclaimedLines(
					command,
					cwdChanged,
					effectiveCwd,
					lastPromptCwd,
				);
				if (claimed.length > 0) {
					capturedLines = claimed;
					lastViewport = readStyledViewportLines(term);
					baselineViewport = lastViewport;
				} else {
					const rep = repartitionPreviousFor(command, block.id);
					if (rep.seed.length > 0) {
						capturedLines = rep.seed;
						seededAlreadySettled = rep.alreadySettled;
						lastViewport = readStyledViewportLines(term);
						baselineViewport = lastViewport;
					} else if (list.length === 1) {
						const curVp = readStyledViewportLines(term);
						const initialClaim = claimFromInitialViewport(
							curVp,
							command,
							baselineViewport.length === 0 &&
								pendingSubmittedCommand !== null &&
								pendingSubmittedCommand === command.trim(),
						);
						if (initialClaim.length > 0) {
							capturedLines = initialClaim;
							lastViewport = curVp;
							baselineViewport = curVp;
						} else if (baselineViewport.length === 0) {
							lastViewport = curVp;
							baselineViewport = curVp;
						} else {
							lastViewport = baselineViewport;
						}
					} else {
						lastViewport = baselineViewport;
					}
				}
			}
		} else if (pendingTails.length > 0) {
			const rep = repartitionPreviousFor(command, block.id);
			capturedLines = rep.seed;
			seededAlreadySettled = rep.alreadySettled;
		} else {
			lastSettledBlockId = null;
			const claimed = claimUnclaimedLines(
				command,
				cwdChanged,
				effectiveCwd,
				lastPromptCwd,
			);
			const curVp = readStyledViewportLines(term);
			if (claimed.length > 0) {
				capturedLines = claimed;
			}
			if (
				baselineViewport.length > 0 &&
				!viewportsEqual(baselineViewport, curVp)
			) {
				capturedLines = refreshStyledSuffix(capturedLines, curVp);
				capturedLines = mergeStyledViewportDelta(
					capturedLines,
					baselineViewport,
					curVp,
					maxOutputLines,
				);
			} else if (capturedLines.length === 0 && list.length === 1) {
				capturedLines = claimFromInitialViewport(curVp, command);
			}
			lastViewport = curVp;
			baselineViewport = curVp;
		}
		if (
			!isAlt &&
			capturedLines.length === 0 &&
			identicalViewportCandidate.length > 0 &&
			canClaimIdenticalViewport(command, identicalViewportCandidate, block.id)
		) {
			const epoch = claimScrolledEpoch(
				trimTrailingEmptyStyled(identicalViewportCandidate),
				command,
			);
			if (epoch.length > 0) {
				capturedLines = epoch;
				capturedFromIdenticalFallback = true;
			}
		}
		identicalViewportCandidate = [];
		pendingSubmittedCommand = null;
		notify();
		return block;
	};

	const clearBlocks = () => {
		for (const b of list) disposeBlockMarkers(b);
		pendingPromptMarker?.dispose();
		pendingCommandMarker?.dispose();
		pendingPromptMarker = null;
		pendingCommandMarker = null;
		list = [];
		activeBlockId = null;
		activeStartedMs = null;
		const vp = readStyledViewportLines(term);
		baselineViewport = vp;
		lastViewport = vp;
		capturedLines = [];
		capturedFromIdenticalFallback = false;
		pendingTails = [];
		unclaimedLines = [];
		lastSettledBlockId = null;
		seededAlreadySettled = false;
		pendingSubmittedCommand = null;
		identicalViewportCandidate = [];
		notify();
	};

	const finishBlock = (
		exitCode: number | null,
		finishedAt: number,
		durationMs: number | null,
		fromOsc: boolean,
		fallback?: { command: string; cwd: string; startedAt: number },
		authoritative?: { output?: string; interactive?: boolean },
	) => {
		let block = findBlock(activeBlockId);
		if (
			(block && isClearCommand(block.command)) ||
			(fallback && isClearCommand(fallback.command))
		) {
			clearBlocks();
			return;
		}
		const hasAuthoritative = Boolean(
			authoritative &&
			(authoritative.interactive || authoritative.output !== undefined),
		);
		if (!block && fallback) {
			block = openBlock(
				fallback.command,
				fallback.cwd,
				fallback.startedAt,
				false,
				true,
				hasAuthoritative,
			);
		}
		if (!block) return;

		const wasInteractive = Boolean(
			authoritative?.interactive ||
			block.interactive ||
			altScreenActive ||
			term.buffer.active.type === 'alternate' ||
			isInteractiveCommand(block.command),
		);
		if (wasInteractive) {
			block.interactive = true;
			block.output = '';
			block.outputLines = [];
			block.lineCount = 0;
			block.collapsed = false;
			block.outputStartMarker?.dispose();
			block.outputEndMarker?.dispose();
			block.outputStartMarker = null;
			block.outputEndMarker = null;
			if (authoritative?.interactive) {
				lastSettledBlockId = block.id;
				const curVp = readStyledViewportLines(term);
				lastViewport = curVp;
				baselineViewport = curVp;
				unclaimedLines = [];
				identicalViewportCandidate = [];
				seededAlreadySettled = false;
				capturedFromIdenticalFallback = false;
			}
		} else if (authoritative?.output !== undefined) {
			block.output = authoritative.output;
			block.outputLines = [];
			block.lineCount = countLines(block.output);
			lastSettledBlockId = block.id;
			const curVp = readStyledViewportLines(term);
			lastViewport = curVp;
			baselineViewport = curVp;
			unclaimedLines = [];
			identicalViewportCandidate = [];
			seededAlreadySettled = false;
			capturedFromIdenticalFallback = false;
		} else {
			if (fromOsc && !block.outputEndMarker) {
				block.outputEndMarker = safeMarker();
				block.outputEndCol = term.buffer.active.cursorX ?? 0;
			}

			const markerStyled = extractStyledMarkerOutput(
				term,
				block.outputStartMarker,
				block.outputEndMarker,
				block.outputStartCol ?? 0,
				block.outputEndCol ?? 0,
			);
			if (markerStyled !== null) {
				block.output = markerStyled.text;
				block.outputLines = markerStyled.lines;
				block.lineCount = countLines(block.output);
			} else {
				const prevVp = lastViewport;
				const nextVp = readStyledViewportLines(term);
				const viewportChanged = !viewportsEqual(prevVp, nextVp);
				if (viewportChanged) {
					lastViewport = nextVp;
					baselineViewport = nextVp;
					const delta = computeViewportDelta(prevVp, nextVp);
					if (pendingTails.length > 0) {
						for (const entry of pendingTails) {
							entry.captured = refreshStyledSuffix(entry.captured, nextVp);
						}
						const { remainingForActive } = reconcilePendingWithDelta(
							delta,
							block,
							false,
						);
						capturedLines = applyViewportDelta(
							capturedLines,
							remainingForActive,
							maxOutputLines,
						);
					} else {
						capturedLines = refreshStyledSuffix(capturedLines, nextVp);
						capturedLines = applyViewportDelta(
							capturedLines,
							delta,
							maxOutputLines,
						);
					}
				} else if (
					capturedLines.length === 0 &&
					identicalViewportCandidate.length > 0 &&
					canClaimIdenticalViewport(
						block.command,
						identicalViewportCandidate,
						block.id,
					)
				) {
					const epoch = claimScrolledEpoch(
						trimTrailingEmptyStyled(identicalViewportCandidate),
						block.command,
					);
					if (epoch.length > 0) {
						capturedLines = epoch;
						capturedFromIdenticalFallback = true;
					}
					identicalViewportCandidate = [];
				}
				const promptLine = resolveTrailingPrompt(block);
				const {
					lines: cleaned,
					strippedPrompt,
					extractedPrompt,
					quarantinedTail,
				} = stripBoundaryCommandAndPrompt(
					capturedLines,
					block.command,
					promptLine,
					lastPromptText,
					block.cwdChanged,
					block.cwd,
					lastPromptCwd,
					atPromptState,
					lastRpromptText,
				);
				applyStyledOutput(block, cleaned);
				if (strippedPrompt && extractedPrompt) {
					const rawCursor = atPromptState ? currentCursorPromptPrefix() : null;
					if (rawCursor && rawCursor.trimEnd() === extractedPrompt.trimEnd()) {
						setLastPrompt(rawCursor, true);
					} else {
						setLastPrompt(extractedPrompt);
					}
					if (block.cwd) lastPromptCwd = block.cwd;
					awaitingPromptCapture = false;
				}

				const waitingForScreenPush = !sawDirectOsc && !seededAlreadySettled;
				if (waitingForScreenPush) {
					pendingTails.push({
						blockId: block.id,
						captured:
							quarantinedTail && quarantinedTail.length > 0
								? capturedLines.slice(
										0,
										Math.max(0, capturedLines.length - quarantinedTail.length),
									)
								: capturedLines,
						promptCandidate: strippedPrompt
							? (extractedPrompt ?? promptLine)
							: quarantinedTail
								? lastPromptText || null
								: null,
						tentativeTyped: quarantinedTail,
						fromIdenticalFallback: capturedFromIdenticalFallback || undefined,
					});
				} else if (strippedPrompt || seededAlreadySettled) {
					lastSettledBlockId = block.id;
				}
				seededAlreadySettled = false;
				capturedFromIdenticalFallback = false;
			}
		}

		block.exitCode = exitCode;
		block.finishedAt = finishedAt;
		block.durationMs = durationMs ?? Math.max(0, finishedAt - block.startedAt);
		block.status = 'done';

		if (PROMPT_ASSIGNMENT_RE.test(block.command)) {
			awaitingPromptCapture = true;
		}
		activeBlockId = null;
		activeStartedMs = null;
		capturedLines = [];
		sawAltScreenSinceLastBlock = false;
		notify();
	};

	const handleOsc133 = (data: string): boolean => {
		const ev = parseOsc133(data);
		if (!ev) return false;
		integration = true;
		if (ev.kind === 'A') {
			atPromptState = false;
			if (ev.cwd) currentCwd = ev.cwd;
			pendingPromptMarker?.dispose();
			pendingPromptMarker = safeMarker();
			notify();
			return true;
		}
		if (ev.kind === 'B') {
			atPromptState = true;
			pendingCommandMarker?.dispose();
			pendingCommandMarker = safeMarker();
			notify();
			return true;
		}
		if (ev.kind === 'C') {
			sawDirectOsc = true;
			atPromptState = false;
			let command = ev.command ?? '';
			if (
				!command &&
				pendingCommandMarker &&
				!pendingCommandMarker.isDisposed
			) {
				const buf = term.buffer.active;
				const cmdLine = buf.getLine(pendingCommandMarker.line);
				if (cmdLine) command = cmdLine.translateToString(true).trim();
			}
			const existing = findBlock(activeBlockId);
			if (
				existing &&
				existing.status === 'running' &&
				!existing.outputStartMarker &&
				!existing.interactive &&
				!altScreenActive &&
				term.buffer.active.type !== 'alternate'
			) {
				if (command && !existing.command) existing.command = command;
				existing.promptMarker = pendingPromptMarker;
				existing.commandMarker = pendingCommandMarker;
				existing.outputStartMarker = safeMarker();
				existing.outputStartCol = term.buffer.active.cursorX ?? 0;
				pendingPromptMarker = null;
				pendingCommandMarker = null;
				notify();
				return true;
			}
			if (isClearCommand(command)) {
				clearBlocks();
				return true;
			}
			openBlock(command, currentCwd, now(), true);
			return true;
		}
		if (ev.kind === 'D') {
			sawDirectOsc = true;
			atPromptState = false;
			finishBlock(ev.exitCode, now(), null, true);
			return true;
		}
		return false;
	};

	const oscDisposable =
		term.parser?.registerOscHandler(133, handleOsc133) ?? null;

	return {
		onShell(state: ShellStateView) {
			const prevAtPrompt = atPromptState;
			if (state.integration) integration = true;
			atPromptState = state.atPrompt;
			if (state.atPrompt && !prevAtPrompt) {
				awaitingPromptCapture = true;
			}
			if (state.cwd) currentCwd = state.cwd;

			if (!integration || sawDirectOsc) {
				notify();
				return;
			}

			if (state.running) {
				const { command, cwd, startedMs } = state.running;
				if (isClearCommand(command)) {
					clearBlocks();
					return;
				}
				const current = findBlock(activeBlockId);
				if (
					!current ||
					current.status !== 'running' ||
					activeStartedMs !== startedMs
				) {
					openBlock(command, cwd || currentCwd, startedMs, false);
				} else if (command && !current.command) {
					current.command = command;
					notify();
				}
			} else if (state.last) {
				const {
					command,
					cwd,
					exit,
					startedMs,
					durationMs,
					output,
					interactive,
				} = state.last;
				const key = `${startedMs}:${command}:${exit ?? ''}:${durationMs ?? ''}`;
				if (key !== lastFinishedKey) {
					lastFinishedKey = key;
					lastFinishedHasAuthoritativeOutput =
						output !== undefined || Boolean(interactive);
					if (isClearCommand(command)) {
						clearBlocks();
						return;
					}
					const finishedAt =
						durationMs !== undefined ? startedMs + durationMs : now();
					finishBlock(
						exit ?? 0,
						finishedAt,
						durationMs ?? null,
						false,
						{
							command,
							cwd: cwd || currentCwd,
							startedAt: startedMs,
						},
						output !== undefined || interactive
							? { output, interactive }
							: undefined,
					);
				} else if (
					!lastFinishedHasAuthoritativeOutput &&
					(output !== undefined || interactive)
				) {
					lastFinishedHasAuthoritativeOutput = true;
					const lastBlock = list[list.length - 1];
					if (lastBlock && lastBlock.status === 'done') {
						if (interactive) {
							lastBlock.interactive = true;
							lastBlock.output = '';
							lastBlock.outputLines = [];
							lastBlock.lineCount = 0;
							lastBlock.collapsed = false;
						} else if (output !== undefined) {
							lastBlock.interactive = false;
							lastBlock.output = output;
							lastBlock.outputLines = [];
							lastBlock.lineCount = countLines(output);
							lastBlock.collapsed = false;
						}
						pendingTails = pendingTails.filter(
							(e) => e.blockId !== lastBlock.id,
						);
						lastSettledBlockId = lastBlock.id;
						const vp = readStyledViewportLines(term);
						lastViewport = vp;
						baselineViewport = vp;
					}
					notify();
				} else {
					notify();
				}
			} else {
				notify();
			}
		},

		onAltScreen(active: boolean) {
			altScreenActive = active;
			if (active) {
				capturedLines = [];
				lastSettledBlockId = null;
				const current = findBlock(activeBlockId);
				if (current && current.status === 'running') {
					const changed =
						!current.interactive ||
						current.output !== '' ||
						current.lineCount !== 0;
					current.interactive = true;
					current.output = '';
					current.outputLines = [];
					current.lineCount = 0;
					current.collapsed = false;
					current.outputStartMarker?.dispose();
					current.outputEndMarker?.dispose();
					current.outputStartMarker = null;
					current.outputEndMarker = null;
					if (changed) notify();
				} else {
					sawAltScreenSinceLastBlock = true;
				}
			} else if (pendingTails.length === 0) {
				const vp = readStyledViewportLines(term);
				lastViewport = vp;
				baselineViewport = vp;
			}
		},

		onWritten() {
			if (altScreenActive || term.buffer.active.type === 'alternate') {
				const current = findBlock(activeBlockId);
				if (current && current.status === 'running') {
					const changed =
						!current.interactive ||
						current.output !== '' ||
						current.lineCount !== 0;
					current.interactive = true;
					current.output = '';
					current.outputLines = [];
					current.lineCount = 0;
					current.collapsed = false;
					capturedLines = [];
					if (changed) notify();
				} else {
					sawAltScreenSinceLastBlock = true;
				}
				return;
			}

			const nextVp = readStyledViewportLines(term);
			const current = findBlock(activeBlockId);
			const activeNonInteractive =
				current && current.status === 'running' && !current.interactive
					? current
					: undefined;

			if (activeNonInteractive || pendingTails.length > 0) {
				if (viewportsEqual(lastViewport, nextVp)) {
					if (activeNonInteractive) {
						if (capturedLines.length === 0 && nextVp.length > 0) {
							identicalViewportCandidate = nextVp;
						}
					} else if (pendingTails.length > 0) {
						const lastEntry = pendingTails[pendingTails.length - 1];
						if (lastEntry.captured.length === 0 && !lastEntry.promptCandidate) {
							const tailBlock = findBlock(lastEntry.blockId);
							if (
								tailBlock &&
								!tailBlock.interactive &&
								canClaimIdenticalViewport(
									tailBlock.command,
									nextVp,
									tailBlock.id,
								)
							) {
								const epoch = claimScrolledEpoch(
									trimTrailingEmptyStyled(nextVp),
									tailBlock.command,
								);
								if (epoch.length > 0) {
									lastEntry.captured = epoch;
									const promptLine = resolveTrailingPrompt(tailBlock);
									const {
										lines: cleaned,
										strippedPrompt,
										extractedPrompt,
									} = stripBoundaryCommandAndPrompt(
										lastEntry.captured,
										tailBlock.command,
										promptLine,
										lastPromptText,
										tailBlock.cwdChanged,
										tailBlock.cwd,
										lastPromptCwd,
										atPromptState,
										lastRpromptText,
									);
									applyStyledOutput(tailBlock, cleaned);
									if (strippedPrompt && extractedPrompt) {
										setLastPrompt(extractedPrompt);
										if (tailBlock.cwd) lastPromptCwd = tailBlock.cwd;
										awaitingPromptCapture = false;
									}
									lastEntry.promptCandidate = strippedPrompt
										? (extractedPrompt ?? promptLine)
										: null;
									lastEntry.fromIdenticalFallback = true;
									notify();
								}
							}
						}
					}
					return;
				}
				identicalViewportCandidate = [];
				const prevVp = lastViewport;
				lastViewport = nextVp;
				baselineViewport = nextVp;
				const delta = computeViewportDelta(prevVp, nextVp);

				let changed = false;
				if (pendingTails.length > 0) {
					for (const entry of pendingTails) {
						entry.captured = refreshStyledSuffix(entry.captured, nextVp);
					}
					const res = reconcilePendingWithDelta(
						delta,
						current && current.status === 'running' ? current : undefined,
						!activeNonInteractive,
					);
					if (res.changed) changed = true;
					if (activeNonInteractive) {
						capturedLines = refreshStyledSuffix(capturedLines, nextVp);
						capturedLines = applyViewportDelta(
							capturedLines,
							markPromptTypedDelta(res.remainingForActive, capturedLines),
							maxOutputLines,
						);
					}
				} else if (activeNonInteractive) {
					capturedLines = refreshStyledSuffix(capturedLines, nextVp);
					capturedLines = applyViewportDelta(
						capturedLines,
						markPromptTypedDelta(delta, capturedLines),
						maxOutputLines,
					);
				}

				if (activeNonInteractive) {
					const prevLines = activeNonInteractive.outputLines ?? [];
					const { lines: cleaned } = stripBoundaryCommandAndPrompt(
						capturedLines,
						activeNonInteractive.command,
						null,
						lastPromptText,
						activeNonInteractive.cwdChanged,
						activeNonInteractive.cwd,
						lastPromptCwd,
						true,
						lastRpromptText,
					);
					if (!styledLinesEqual(prevLines, cleaned)) {
						applyStyledOutput(activeNonInteractive, cleaned);
						changed = true;
					}
				}
				if (
					!activeNonInteractive &&
					pendingTails.length === 0 &&
					awaitingPromptCapture &&
					atPromptState
				) {
					const { prefix: cursorLine, rprompt } = currentCursorPromptInfo();
					if (cursorLine && cursorLine.trim() !== '') {
						setLastPrompt(cursorLine, true);
						lastRpromptText = rprompt;
						awaitingPromptCapture = false;
					}
				}
				if (changed) notify();
				return;
			}

			const prevIdleVp = baselineViewport;
			if (prevIdleVp.length > 0 && !viewportsEqual(prevIdleVp, nextVp)) {
				identicalViewportCandidate = [];
				unclaimedLines = refreshStyledSuffix(unclaimedLines, nextVp);
				const idleDelta = markPromptTypedDelta(
					computeViewportDelta(prevIdleVp, nextVp),
					unclaimedLines,
				);
				if (
					!idleDelta.replaceLast &&
					idleDelta.lines.length === 1 &&
					isPositivelyPromptLine(
						idleDelta.lines[0].text,
						true,
						lastPromptText,
						'',
					)
				) {
					// Fresh bare prompt while idle: discard the immediately preceding
					// unexecuted/canceled prompt-typed row while preserving any earlier
					// completed command output whose delayed onShell(last) hasn't arrived yet.
					const lastUnclaimed = unclaimedLines[unclaimedLines.length - 1];
					const lpTrim = lastPromptText.trimEnd();
					const lastIsCanceled =
						lastUnclaimed &&
						(Boolean(lastUnclaimed.promptTyped) ||
							/\^C\s*$/.test(lastUnclaimed.text) ||
							(lpTrim !== '' &&
								lastUnclaimed.text.trimEnd().startsWith(lpTrim)));
					if (lastIsCanceled) {
						unclaimedLines = unclaimedLines.slice(0, -1);
					} else {
						unclaimedLines = applyViewportDelta(
							unclaimedLines,
							idleDelta,
							maxOutputLines,
						);
					}
				} else {
					unclaimedLines = applyViewportDelta(
						unclaimedLines,
						idleDelta,
						maxOutputLines,
					);
				}
			} else if (
				prevIdleVp.length > 0 &&
				pendingSubmittedCommand !== null &&
				unclaimedLines.length === 0 &&
				nextVp.length > 0
			) {
				identicalViewportCandidate = nextVp;
			}
			lastViewport = nextVp;
			baselineViewport = nextVp;
			if (awaitingPromptCapture && (atPromptState || list.length === 0)) {
				const { prefix: cursorLine, rprompt } = currentCursorPromptInfo();
				if (cursorLine && cursorLine.trim() !== '') {
					setLastPrompt(cursorLine, true);
					lastRpromptText = rprompt;
					awaitingPromptCapture = false;
				}
			}
		},

		onSubmittedCommand(command: string) {
			const trimmed = command.trim();
			if (!trimmed) return;
			if (lastPromptText === '') {
				const { prefix: cursorLine, rprompt } = currentCursorPromptInfo();
				if (cursorLine && cursorLine.trim() !== '') {
					setLastPrompt(cursorLine, true);
					lastRpromptText = rprompt;
					awaitingPromptCapture = false;
				}
			}
			if (isClearCommand(trimmed)) {
				clearBlocks();
				return;
			}
			if (baselineViewport.length === 0) {
				const vp = readStyledViewportLines(term);
				if (vp.length > 0) {
					baselineViewport = vp;
					lastViewport = vp;
				}
			}
			if (pendingTails.length > 0) {
				const remaining: PendingTail[] = [];
				for (const entry of pendingTails) {
					if (entry.promptCandidate && !entry.fromIdenticalFallback) {
						lastSettledBlockId = entry.blockId;
					} else {
						remaining.push(entry);
					}
				}
				pendingTails = remaining;
			}
			unclaimedLines = [];
			pendingSubmittedCommand = trimmed;
			identicalViewportCandidate = [];
		},

		blocks(): readonly CommandBlock[] {
			return list;
		},

		hasIntegration(): boolean {
			return integration;
		},

		atPrompt(): boolean {
			return atPromptState;
		},

		getOutput(id: string): string {
			const block = findBlock(id);
			if (!block || block.interactive) return '';
			const fromMarkers = extractMarkerOutput(
				term,
				block.outputStartMarker,
				block.outputEndMarker,
				block.outputStartCol ?? 0,
				block.outputEndCol ?? 0,
			);
			return fromMarkers !== null ? fromMarkers : block.output;
		},

		toggleCollapse(id: string) {
			const block = findBlock(id);
			if (!block) return;
			block.collapsed = !block.collapsed;
			notify();
		},

		scrollToBlock(id: string): number | null {
			const block = findBlock(id);
			if (!block) return null;
			const marker =
				block.promptMarker ?? block.commandMarker ?? block.outputStartMarker;
			if (marker && !marker.isDisposed && marker.line >= 0) {
				term.scrollToLine?.(marker.line);
				return marker.line;
			}
			return null;
		},

		clearBlocks,

		reset() {
			for (const b of list) disposeBlockMarkers(b);
			pendingPromptMarker?.dispose();
			pendingCommandMarker?.dispose();
			pendingPromptMarker = null;
			pendingCommandMarker = null;
			list = [];
			integration = false;
			sawDirectOsc = false;
			atPromptState = false;
			currentCwd = '';
			lastBlockCwd = '';
			activeBlockId = null;
			activeStartedMs = null;
			baselineViewport = [];
			lastViewport = [];
			capturedLines = [];
			capturedFromIdenticalFallback = false;
			pendingTails = [];
			unclaimedLines = [];
			lastSettledBlockId = null;
			seededAlreadySettled = false;
			lastPromptText = '';
			lastPromptHasSpace = false;
			lastRpromptText = '';
			lastPromptCwd = '';
			awaitingPromptCapture = true;
			sawAltScreenSinceLastBlock = false;
			lastFinishedKey = null;
			lastFinishedHasAuthoritativeOutput = false;
			altScreenActive = term.buffer.active.type === 'alternate';
			pendingSubmittedCommand = null;
			identicalViewportCandidate = [];
			notify();
		},

		dispose() {
			oscDisposable?.dispose();
			for (const b of list) disposeBlockMarkers(b);
			pendingPromptMarker?.dispose();
			pendingCommandMarker?.dispose();
			pendingPromptMarker = null;
			pendingCommandMarker = null;
			list = [];
		},
	};
};

export const formatDuration = (ms: number | null | undefined): string => {
	if (ms === null || ms === undefined || ms < 0) return '';
	if (ms < 1) return '<1ms';
	if (ms < 1000) return `${Math.round(ms)}ms`;
	const secs = ms / 1000;
	if (secs < 60) return `${secs.toFixed(1)}s`;
	const mins = Math.floor(secs / 60);
	const rem = Math.round(secs % 60);
	return rem > 0 ? `${mins}m ${rem}s` : `${mins}m`;
};

export const MAX_CHAT_PAYLOAD_BYTES = 60_000;

const utf8ByteLength = (text: string): number =>
	new TextEncoder().encode(text).length;

const clampUtf8Bytes = (
	text: string,
	maxBytes: number,
): { text: string; truncated: boolean } => {
	if (utf8ByteLength(text) <= maxBytes) return { text, truncated: false };
	const suffix = '\n\n… [payload truncated to fit limit]';
	const suffixBytes = utf8ByteLength(suffix);
	const budget = Math.max(0, maxBytes - suffixBytes);
	const enc = new TextEncoder();
	let used = 0;
	let out = '';
	for (const ch of text) {
		const len = enc.encode(ch).length;
		if (used + len > budget) break;
		out += ch;
		used += len;
	}
	return { text: out.trimEnd() + suffix, truncated: true };
};

export interface FormatBlocksOptions {
	askWhatsWrong?: boolean;
	prompt?: string;
	maxOutputChars?: number;
	maxPayloadBytes?: number;
	getOutput?: (block: CommandBlock) => string;
}

export interface FormattedBlocksResult {
	markdown: string;
	redactedCount: number;
	truncated: boolean;
}

export const formatBlocksForChat = (
	blocks: CommandBlock[],
	options: FormatBlocksOptions = {},
): FormattedBlocksResult => {
	if (blocks.length === 0) {
		return { markdown: '', redactedCount: 0, truncated: false };
	}

	const maxTotal = options.maxOutputChars ?? DEFAULT_MAX_OUTPUT_CHARS;
	const maxBytes = options.maxPayloadBytes ?? MAX_CHAT_PAYLOAD_BYTES;
	const perBlockBudget = Math.max(
		64,
		Math.floor(maxTotal / Math.max(1, blocks.length)),
	);
	let totalRedacted = 0;
	let anyTruncated = false;

	const sections: string[] = [];
	const rawLead =
		options.prompt?.trim() || (options.askWhatsWrong ? DEFAULT_ASK_PROMPT : '');
	if (rawLead) {
		const leadRedacted = redactSecrets(rawLead);
		totalRedacted += leadRedacted.redactedCount;
		sections.push(leadRedacted.text);
	}

	for (const block of blocks) {
		const cmdRedacted = redactSecrets(block.command);
		totalRedacted += cmdRedacted.redactedCount;

		const cwdRedacted = redactSecrets(block.cwd);
		totalRedacted += cwdRedacted.redactedCount;

		const rawOutput = options.getOutput
			? options.getOutput(block)
			: block.output;
		const outRedacted = redactSecrets(rawOutput);
		totalRedacted += outRedacted.redactedCount;

		const trunc = truncateOutput(outRedacted.text, perBlockBudget);
		if (trunc.truncated) anyTruncated = true;

		const meta: string[] = [];
		if (cwdRedacted.text) meta.push(`cwd: \`${cwdRedacted.text}\``);
		if (block.exitCode !== null) {
			meta.push(`exit: \`${block.exitCode}\``);
		} else if (block.status === 'running') {
			meta.push('status: `running`');
		}
		const dur = formatDuration(block.durationMs);
		if (dur) meta.push(`duration: ${dur}`);

		const lines: string[] = [];
		lines.push(`**Command:** \`${cmdRedacted.text || '(unknown)'}\``);
		if (meta.length > 0) lines.push(meta.join(' · '));
		if (trunc.text.trim() !== '') {
			lines.push('```');
			lines.push(trunc.text);
			lines.push('```');
		} else if (block.interactive) {
			lines.push('_(interactive TUI session)_');
		} else {
			lines.push('_(no output)_');
		}
		sections.push(lines.join('\n'));
	}

	const clamped = clampUtf8Bytes(sections.join('\n\n'), maxBytes);
	return {
		markdown: clamped.text,
		redactedCount: totalRedacted,
		truncated: anyTruncated || clamped.truncated,
	};
};

export interface SelectModifiers {
	meta?: boolean;
	ctrl?: boolean;
	shift?: boolean;
	checkbox?: boolean;
}

export const selectBlocks = (
	current: string[],
	orderedIds: string[],
	clickedId: string,
	modifiers: SelectModifiers,
	anchorId: string | null,
): { selected: string[]; anchor: string | null } => {
	if (!orderedIds.includes(clickedId)) {
		return { selected: current, anchor: anchorId };
	}

	if (modifiers.shift && anchorId && orderedIds.includes(anchorId)) {
		const a = orderedIds.indexOf(anchorId);
		const b = orderedIds.indexOf(clickedId);
		const [lo, hi] = a <= b ? [a, b] : [b, a];
		const range = orderedIds.slice(lo, hi + 1);
		if (modifiers.meta || modifiers.ctrl) {
			const merged = new Set([...current, ...range]);
			return {
				selected: orderedIds.filter((id) => merged.has(id)),
				anchor: anchorId,
			};
		}
		return { selected: range, anchor: anchorId };
	}

	if (modifiers.meta || modifiers.ctrl || modifiers.checkbox) {
		const set = new Set(current);
		if (set.has(clickedId)) set.delete(clickedId);
		else set.add(clickedId);
		return {
			selected: orderedIds.filter((id) => set.has(id)),
			anchor: clickedId,
		};
	}

	if (current.length === 1 && current[0] === clickedId) {
		return { selected: [], anchor: null };
	}
	return { selected: [clickedId], anchor: clickedId };
};

export const isBlockNavKey = (
	event: {
		key: string;
		metaKey?: boolean;
		ctrlKey?: boolean;
		altKey?: boolean;
		shiftKey?: boolean;
	},
	mac: boolean,
): 'up' | 'down' | null => {
	if (event.shiftKey) return null;
	const mod = mac
		? !!event.metaKey && !event.ctrlKey && !event.altKey
		: !!event.ctrlKey && !!event.altKey && !event.metaKey;
	if (!mod) return null;
	if (event.key === 'ArrowUp') return 'up';
	if (event.key === 'ArrowDown') return 'down';
	return null;
};

export type BlockTracker = ReturnType<typeof createBlockTracker>;
export type { Terminal };
