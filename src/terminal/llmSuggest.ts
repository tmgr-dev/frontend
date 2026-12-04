import { invoke } from '@tauri-apps/api/core';
import type { LlmOffer } from './autocomplete';
import type { ShellCommand, ShellStateView } from './types';

export const LLM_DEBOUNCE_MS = 700;
const FLAG_TTL_MS = 30_000;
const RECENT_MAX = 5;

export interface LlmRequest {
	handle: string;
	line: string;
	cwd: string;
	recent: string[];
	lastExit: number | null;
}

export interface LlmCursor {
	row: number;
	col: number;
	cols?: number;
	atEnd: boolean;
}

export interface LlmSuggestDeps {
	ask(request: LlmRequest): Promise<string | null>;
	loadFlag(): Promise<boolean>;
	handle(): string | null;
	local(): boolean;
	cursor(): LlmCursor;
	offer(offer: LlmOffer): void;
}

interface LlmFlagsView {
	llm?: { enabled?: boolean; suggestCommands?: boolean };
}

export const defaultAsk = (request: LlmRequest): Promise<string | null> =>
	invoke<string | null>('terminal_llm_suggest', { ...request });

export const defaultLoadFlag = async (): Promise<boolean> => {
	const view = await invoke<LlmFlagsView>('manager_stt_settings_get');
	return view?.llm?.enabled === true && view?.llm?.suggestCommands === true;
};

const frameKey = (s: ShellStateView): string =>
	[
		s.integration,
		s.atPrompt,
		!!s.nativeSuggest,
		s.inputLine ?? '',
		s.cwd ?? '',
		s.last?.command ?? '',
		s.last?.startedMs ?? '',
	].join('\u0000');

const requestKey = (line: string, cwd: string, last?: ShellCommand): string =>
	[line, cwd, last?.command ?? '', last?.startedMs ?? ''].join('\u0000');

export const createLlmSuggest = (deps: LlmSuggestDeps) => {
	let seq = 0;
	let timer: ReturnType<typeof setTimeout> | null = null;
	let shell: ShellStateView | null = null;
	let lastFrame: string | null = null;
	let lastKey: string | null = null;
	let inflightKey: string | null = null;
	let recent: string[] = [];
	let seenLast: { command: string; startedMs: number } | null = null;
	let flag: { value: Promise<boolean>; at: number } | null = null;

	const cancel = () => {
		if (timer !== null) clearTimeout(timer);
		timer = null;
	};

	const readFlag = (): Promise<boolean> => {
		const now = Date.now();
		if (!flag || now - flag.at >= FLAG_TTL_MS) {
			flag = {
				value: Promise.resolve()
					.then(() => deps.loadFlag())
					.catch(() => false),
				at: now,
			};
		}
		return flag.value;
	};

	const noteLast = (last: ShellCommand | undefined) => {
		if (!last) return;
		if (
			seenLast?.command === last.command &&
			seenLast.startedMs === last.startedMs
		)
			return;
		seenLast = { command: last.command, startedMs: last.startedMs };
		if (/^\s/.test(last.command)) return;
		if (recent[recent.length - 1] !== last.command) recent.push(last.command);
		if (recent.length > RECENT_MAX) recent = recent.slice(-RECENT_MAX);
	};

	const fire = async (): Promise<void> => {
		const at = seq;
		const current = shell;
		const handle = deps.handle();
		if (!current || !handle || !deps.local()) return;
		if (!current.integration || !current.atPrompt || current.nativeSuggest)
			return;
		const line = current.inputLine ?? '';
		const cursor = deps.cursor();
		if (!cursor.atEnd) return;
		if (current.suggest && current.suggest.line === line) return;
		const cwd = current.cwd ?? '';
		const key = requestKey(line, cwd, current.last);
		if (/^\s/.test(line)) return;
		if (key === lastKey || key === inflightKey) return;
		if (!(await readFlag())) return;
		if (at !== seq) return;
		inflightKey = key;
		let command: string | null;
		try {
			command = await deps.ask({
				handle,
				line,
				cwd,
				recent: [...recent],
				lastExit: current.last?.exit ?? null,
			});
		} catch {
			if (inflightKey === key) inflightKey = null;
			return;
		}
		if (inflightKey === key) inflightKey = null;
		lastKey = key;
		if (at !== seq || typeof command !== 'string') return;
		const base = {
			line,
			row: cursor.row,
			col: cursor.col,
			cols: cursor.cols,
			source: 'llm' as const,
		};
		if (line.trim() !== '' && line.trimStart().startsWith('#')) {
			deps.offer({ ...base, text: command, mode: 'replace' });
			return;
		}
		if (!command.startsWith(line)) return;
		const rest = command.slice(line.length);
		if (!rest) return;
		deps.offer({ ...base, text: rest, mode: 'append' });
	};

	const bump = () => {
		seq += 1;
		cancel();
		timer = setTimeout(() => {
			timer = null;
			void fire();
		}, LLM_DEBOUNCE_MS);
	};

	return {
		onShell(state: ShellStateView): void {
			shell = state;
			noteLast(state.last);
			const key = frameKey(state);
			if (key === lastFrame) return;
			lastFrame = key;
			lastKey = null;
			bump();
		},
		onTyped(): void {
			bump();
		},
		reset(): void {
			seq += 1;
			cancel();
			shell = null;
			recent = [];
			seenLast = null;
			lastKey = null;
			inflightKey = null;
			lastFrame = null;
		},
		dispose(): void {
			seq += 1;
			cancel();
			shell = null;
		},
	};
};
