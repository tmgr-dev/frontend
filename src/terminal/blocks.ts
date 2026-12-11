import type { IBufferLine, IDisposable, IMarker, Terminal } from '@xterm/xterm';
import {
	DEFAULT_MAX_OUTPUT_CHARS,
	redactSecrets,
	truncateOutput,
} from './redact';
import type { ShellStateView } from './types';

export type BlockStatus = 'running' | 'done';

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

export interface BlockBufferLine {
	isWrapped?: boolean;
	translateToString(trimRight?: boolean): string;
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

const readLogicalLines = (
	term: BlockTerm,
	fromLine: number,
	toLineExclusive: number,
): string[] => {
	const buf = term.buffer.active;
	const end = Math.min(toLineExclusive, buf.length);
	const out: string[] = [];
	for (let y = Math.max(0, fromLine); y < end; y += 1) {
		const line = buf.getLine(y);
		if (!line) continue;
		const nextLine = y + 1 < end ? buf.getLine(y + 1) : undefined;
		const continues = Boolean(nextLine?.isWrapped);
		const text = line.translateToString(!continues);
		if (line.isWrapped && out.length > 0) {
			out[out.length - 1] += text;
		} else {
			out.push(text);
		}
	}
	return out;
};

const trimTrailingBlankLines = (lines: string[]): string[] => {
	let end = lines.length;
	while (end > 0 && lines[end - 1].trim() === '') end -= 1;
	return lines.slice(0, end);
};

export const extractMarkerOutput = (
	term: BlockTerm,
	startMarker: IMarker | null,
	endMarker: IMarker | null,
	startCol = 0,
	endCol = 0,
): string | null => {
	if (!startMarker || !endMarker) return null;
	if (startMarker.isDisposed || endMarker.isDisposed) return null;
	if (startMarker.line < 0 || endMarker.line < startMarker.line) return null;

	const buf = term.buffer.active;
	if (startMarker.line === endMarker.line) {
		if (endCol <= startCol) return '';
		const row = buf.getLine(startMarker.line)?.translateToString(false) ?? '';
		return row.slice(startCol, endCol).trimEnd();
	}

	const lines = readLogicalLines(term, startMarker.line, endMarker.line);
	if (lines.length > 0 && startCol > 0) {
		lines[0] = lines[0].slice(startCol);
	}
	if (endCol > 0 && endMarker.line < buf.length) {
		const endRow = buf.getLine(endMarker.line);
		if (endRow) {
			const tail = endRow.translateToString(false).slice(0, endCol).trimEnd();
			if (tail.length > 0) {
				if (endRow.isWrapped && lines.length > 0) {
					lines[lines.length - 1] += tail;
				} else {
					lines.push(tail);
				}
			}
		}
	}
	return trimTrailingBlankLines(lines).join('\n');
};

const readViewportLines = (term: BlockTerm): string[] => {
	const buf = term.buffer.active;
	const start = buf.baseY;
	const end = Math.min(buf.length, start + Math.max(1, term.rows));
	return readLogicalLines(term, start, end);
};

const trimTrailingEmpty = (lines: string[]): string[] => {
	let end = lines.length;
	while (end > 0 && lines[end - 1] === '') end -= 1;
	return lines.slice(0, end);
};

export const mergeViewportDelta = (
	accumulated: string[],
	prevViewport: string[],
	nextViewport: string[],
	maxLines = DEFAULT_MAX_OUTPUT_LINES,
): string[] => {
	const prev = trimTrailingEmpty(prevViewport);
	const next = trimTrailingEmpty(nextViewport);
	if (next.length === 0) return accumulated;
	if (prev.length === 0) {
		const combined = [...accumulated, ...next];
		return combined.length > maxLines ? combined.slice(-maxLines) : combined;
	}

	// Find longest suffix of prev that matches a prefix of next (scrolled viewport)
	let overlap = 0;
	const maxOverlap = Math.min(prev.length, next.length);
	for (let len = maxOverlap; len >= 1; len -= 1) {
		let ok = true;
		for (let i = 0; i < len; i += 1) {
			if (prev[prev.length - len + i] !== next[i]) {
				ok = false;
				break;
			}
		}
		if (ok) {
			overlap = len;
			break;
		}
	}

	let appended: string[];
	if (overlap > 0) {
		appended = next.slice(overlap);
	} else {
		// Check common prefix (in-place growth without scrolling)
		let common = 0;
		while (
			common < prev.length &&
			common < next.length &&
			prev[common] === next[common]
		) {
			common += 1;
		}
		if (common > 0) {
			appended = next.slice(common);
		} else {
			appended = next;
		}
	}

	if (appended.length === 0) return accumulated;
	const combined = [...accumulated, ...appended];
	return combined.length > maxLines ? combined.slice(-maxLines) : combined;
};

const stripBoundaryCommandAndPrompt = (
	lines: string[],
	command: string,
	trailingPromptLine: string | null,
): string[] => {
	let result = [...lines];
	const cmdTrimmed = command.trim();
	if (result.length > 0 && cmdTrimmed) {
		const first = result[0].trim();
		if (first === cmdTrimmed || first.endsWith(cmdTrimmed)) {
			result = result.slice(1);
		}
	}
	result = trimTrailingBlankLines(result);
	if (
		result.length > 0 &&
		trailingPromptLine &&
		trailingPromptLine.trim() !== '' &&
		result[result.length - 1] === trailingPromptLine
	) {
		result = result.slice(0, -1);
	}
	return trimTrailingBlankLines(result);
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
	let activeBlockId: string | null = null;
	let activeStartedMs: number | null = null;
	let lastViewport: string[] = [];
	let capturedLines: string[] = [];
	let lastFinishedKey: string | null = null;
	let altScreenActive = term.buffer.active.type === 'alternate';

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

	const openBlock = (
		command: string,
		cwd: string,
		startedAt: number,
		fromOsc: boolean,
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

		const isAlt = altScreenActive || term.buffer.active.type === 'alternate';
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
		activeBlockId = block.id;
		activeStartedMs = startedAt;
		capturedLines = [];
		lastViewport = isAlt ? [] : readViewportLines(term);
		notify();
		return block;
	};

	const finishBlock = (
		exitCode: number | null,
		finishedAt: number,
		durationMs: number | null,
		fromOsc: boolean,
		fallback?: { command: string; cwd: string; startedAt: number },
	) => {
		let block = findBlock(activeBlockId);
		if (!block && fallback) {
			block = openBlock(
				fallback.command,
				fallback.cwd,
				fallback.startedAt,
				false,
			);
		}
		if (!block) return;

		const wasInteractive = Boolean(
			block.interactive ||
			altScreenActive ||
			term.buffer.active.type === 'alternate',
		);
		if (wasInteractive) {
			block.interactive = true;
			block.output = '';
			block.lineCount = 0;
			block.collapsed = false;
			block.outputStartMarker?.dispose();
			block.outputEndMarker?.dispose();
			block.outputStartMarker = null;
			block.outputEndMarker = null;
		} else {
			if (fromOsc && !block.outputEndMarker) {
				block.outputEndMarker = safeMarker();
				block.outputEndCol = term.buffer.active.cursorX ?? 0;
			}

			// Do one final viewport delta capture if we don't have OSC markers
			const markerText = extractMarkerOutput(
				term,
				block.outputStartMarker,
				block.outputEndMarker,
				block.outputStartCol ?? 0,
				block.outputEndCol ?? 0,
			);
			if (markerText !== null) {
				block.output = markerText;
			} else {
				const nextVp = readViewportLines(term);
				capturedLines = mergeViewportDelta(
					capturedLines,
					lastViewport,
					nextVp,
					maxOutputLines,
				);
				lastViewport = nextVp;
				const buf = term.buffer.active;
				const promptLine =
					buf.getLine(buf.baseY + buf.cursorY)?.translateToString(true) ?? null;
				const cleaned = stripBoundaryCommandAndPrompt(
					capturedLines,
					block.command,
					promptLine,
				);
				block.output = cleaned.join('\n');
			}

			block.lineCount = countLines(block.output);
			if (block.lineCount > AUTO_COLLAPSE_LINES) {
				block.collapsed = true;
			}
		}

		block.exitCode = exitCode;
		block.finishedAt = finishedAt;
		block.durationMs = durationMs ?? Math.max(0, finishedAt - block.startedAt);
		block.status = 'done';

		activeBlockId = null;
		activeStartedMs = null;
		capturedLines = [];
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
			if (state.integration) integration = true;
			atPromptState = state.atPrompt;
			if (state.cwd) currentCwd = state.cwd;

			if (!integration || sawDirectOsc) {
				notify();
				return;
			}

			if (state.running) {
				const { command, cwd, startedMs } = state.running;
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
				const { command, cwd, exit, startedMs, durationMs } = state.last;
				const key = `${startedMs}:${command}:${exit ?? ''}:${durationMs ?? ''}`;
				if (key !== lastFinishedKey) {
					lastFinishedKey = key;
					const finishedAt =
						durationMs !== undefined ? startedMs + durationMs : now();
					finishBlock(exit ?? 0, finishedAt, durationMs ?? null, false, {
						command,
						cwd: cwd || currentCwd,
						startedAt: startedMs,
					});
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
				lastViewport = [];
				const current = findBlock(activeBlockId);
				if (current && current.status === 'running') {
					const changed =
						!current.interactive ||
						current.output !== '' ||
						current.lineCount !== 0;
					current.interactive = true;
					current.output = '';
					current.lineCount = 0;
					current.collapsed = false;
					current.outputStartMarker?.dispose();
					current.outputEndMarker?.dispose();
					current.outputStartMarker = null;
					current.outputEndMarker = null;
					if (changed) notify();
				}
			} else {
				lastViewport = readViewportLines(term);
			}
		},

		onWritten() {
			const current = findBlock(activeBlockId);
			if (!current || current.status !== 'running') return;
			// Skip capturing if alternate screen (vim, less, htop, tmgr attach) is active
			if (altScreenActive || term.buffer.active.type === 'alternate') {
				const changed =
					!current.interactive ||
					current.output !== '' ||
					current.lineCount !== 0;
				current.interactive = true;
				current.output = '';
				current.lineCount = 0;
				current.collapsed = false;
				capturedLines = [];
				if (changed) notify();
				return;
			}
			if (current.interactive) return;
			const nextVp = readViewportLines(term);
			capturedLines = mergeViewportDelta(
				capturedLines,
				lastViewport,
				nextVp,
				maxOutputLines,
			);
			lastViewport = nextVp;
			const cleaned = stripBoundaryCommandAndPrompt(
				capturedLines,
				current.command,
				null,
			);
			const nextOut = cleaned.join('\n');
			if (nextOut !== current.output) {
				current.output = nextOut;
				current.lineCount = countLines(nextOut);
				notify();
			}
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
			lastViewport = [];
			capturedLines = [];
			lastFinishedKey = null;
			altScreenActive = term.buffer.active.type === 'alternate';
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
