import {
	isSafeCompletion,
	type AcceptKey,
	type Accepted,
	type AutocompleteEnv,
	type LlmOffer,
} from './autocomplete';
import { getSpecCandidates } from './cliSpecs';
import type { HistoryStore } from './historyStore';
import type { ShellStateView, ShellSuggest } from './types';

export type PredictionSource =
	'history' | 'path' | 'git' | 'npm' | 'make' | 'spec' | 'llm';

export interface PredictionItem {
	id: string;
	displayText: string;
	insertText: string;
	mode: 'append' | 'replace';
	source: PredictionSource;
	description: string;
	kind?: 'command' | 'subcommand' | 'option' | 'arg';
	score: number;
}

export interface PopupState {
	visible: boolean;
	items: PredictionItem[];
	selectedIndex: number;
	userNavigated: boolean;
	cursorRow: number;
	cursorCol: number;
}

export type PopupKeyResult =
	| { kind: 'navigated' }
	| { kind: 'dismissed' }
	| { kind: 'accept'; accepted: Accepted };

const MAX_POPUP_ITEMS = 8;

const validShellSuggest = (
	shell: ShellStateView,
	suggest: ShellSuggest | undefined,
): suggest is ShellSuggest =>
	!!suggest &&
	isSafeCompletion(suggest.completion) &&
	typeof suggest.line === 'string' &&
	suggest.line.length > 0 &&
	suggest.line === shell.inputLine;

const SOURCE_DESC: Record<ShellSuggest['source'], string> = {
	history: 'From shell history',
	path: 'Matching file path',
	git: 'Git completion',
	npm: 'npm script',
	make: 'Make target',
};

const stripBracketedPaste = (data: string): string => {
	if (data.startsWith('\x1b[200~') && data.endsWith('\x1b[201~')) {
		return data.slice(6, -6);
	}
	return data;
};

export const applyLocalPromptEdit = (
	current: string,
	rawData: string,
): { line: string; tracked: boolean } => {
	if (!rawData) return { line: current, tracked: true };
	if (rawData === '\x03' || rawData === '\x15' || rawData === '\x05\x15') {
		return { line: '', tracked: true };
	}
	if (rawData === '\x7f' || rawData === '\x08') {
		const chars = Array.from(current);
		chars.pop();
		return { line: chars.join(''), tracked: true };
	}
	const data = stripBracketedPaste(rawData);
	if (/[\u0000-\u001f\u007f]/.test(data)) {
		return { line: current, tracked: false };
	}
	return { line: current + data, tracked: true };
};

export const createPromptMirror = () => {
	let line = '';
	let pendingExpected: string | null = null;
	let shellAuthoritative = false;

	return {
		value: (): string => line,
		onTyped(data: string): string {
			if (data === '\x03' || data === '\x15' || data === '\x05\x15') {
				line = '';
				pendingExpected = '';
				shellAuthoritative = false;
				return line;
			}
			if (shellAuthoritative) {
				pendingExpected = null;
				return line;
			}
			const res = applyLocalPromptEdit(line, data);
			if (res.tracked) {
				line = res.line;
				pendingExpected = res.line;
			} else {
				shellAuthoritative = true;
				pendingExpected = null;
			}
			return line;
		},
		onReplace(next: string): string {
			line = next;
			pendingExpected = next;
			shellAuthoritative = false;
			return line;
		},
		onAppend(suffix: string): string {
			if (shellAuthoritative) {
				pendingExpected = null;
				return line;
			}
			line = line + suffix;
			pendingExpected = line;
			return line;
		},
		onShell(state: ShellStateView): string {
			if (!state.atPrompt) {
				line = '';
				pendingExpected = null;
				shellAuthoritative = false;
				return line;
			}
			const next = state.inputLine ?? '';
			if (shellAuthoritative) {
				line = next;
				return line;
			}
			if (pendingExpected !== null) {
				if (next === pendingExpected) {
					pendingExpected = null;
					line = next;
				}
				return line;
			}
			line = next;
			return line;
		},
		reset(): void {
			line = '';
			pendingExpected = null;
			shellAuthoritative = false;
		},
	};
};

export const createPredictions = (deps?: { history?: HistoryStore }) => {
	let blocked = true;
	let shell: ShellStateView | null = null;
	let llmOffer: LlmOffer | null = null;
	let lastLine = '';
	let dismissed = false;
	let stale = false;
	let cursorUnknown = false;
	let staleLine: string | null = null;
	let expectedLine: string | null = null;
	let selectedIndex = 0;
	let userNavigated = false;
	let items: PredictionItem[] = [];
	let editorMode = false;
	let editorLine = '';
	let editorAtEnd = true;
	let editorCwd = '';

	const rebuild = () => {
		if (editorMode) {
			if (!editorAtEnd || editorLine.includes('\n')) {
				items = [];
				selectedIndex = 0;
				userNavigated = false;
				return;
			}
		} else if (blocked || !shell) {
			items = [];
			selectedIndex = 0;
			userNavigated = false;
			return;
		}
		const line = editorMode ? editorLine : (shell?.inputLine ?? '');
		const cwd = editorMode ? editorCwd || shell?.cwd || '' : (shell?.cwd ?? '');
		if (!line || /^\s/.test(line) || line.trimStart().startsWith('#')) {
			items = [];
			selectedIndex = 0;
			userNavigated = false;
			return;
		}

		const byResult = new Map<string, PredictionItem>();

		const addCandidate = (item: PredictionItem) => {
			if (!isSafeCompletion(item.insertText)) return;
			const resultKey = (
				item.mode === 'replace' ? item.insertText : line + item.insertText
			)
				.trimEnd()
				.toLowerCase();
			if (!resultKey) return;
			const existing = byResult.get(resultKey);
			if (!existing) {
				byResult.set(resultKey, item);
				return;
			}
			// Keep higher score, but preserve spec description if winner lacked one
			if (item.score > existing.score) {
				byResult.set(resultKey, {
					...item,
					description: item.description || existing.description,
				});
			} else if (!existing.description && item.description) {
				existing.description = item.description;
			}
		};

		// 1. Offline 0-5ms CLI specs (add first so descriptions can enrich higher-ranked matches)
		const specs = getSpecCandidates(line, MAX_POPUP_ITEMS);
		for (const sp of specs) {
			addCandidate({
				id: `spec:${sp.kind}:${sp.displayText}`,
				displayText: sp.displayText,
				insertText: sp.insertText,
				mode: 'append',
				source: 'spec',
				description: sp.description,
				kind: sp.kind,
				score: sp.score,
			});
		}

		// 2. shell_suggest.v1 candidate
		if (!editorMode && shell && validShellSuggest(shell, shell.suggest)) {
			const s = shell.suggest;
			addCandidate({
				id: `shell:${s.source}:${s.completion}`,
				displayText: line + s.completion,
				insertText: s.completion,
				mode: 'append',
				source: s.source,
				description: SOURCE_DESC[s.source] ?? '',
				score: 360,
			});
		}

		// 3. Local history store prefix matches
		if (deps?.history) {
			const hist = deps.history.prefixMatches(line, {
				cwd,
				limit: 4,
			});
			for (let i = 0; i < hist.length; i++) {
				const h = hist[i];
				const suffix = h.command.slice(line.length);
				if (!suffix) continue;
				const sameCwd = !!cwd && h.cwd === cwd.replace(/\/+$/, '');
				addCandidate({
					id: `hist:${h.command}`,
					displayText: h.command,
					insertText: suffix,
					mode: 'append',
					source: 'history',
					description: sameCwd ? 'Recent in this folder' : 'Recent command',
					score: 310 - i * 8 + (sameCwd ? 15 : 0),
				});
			}
		}

		// 4. Pause LLM prediction (150-400ms)
		if (llmOffer && llmOffer.line === line) {
			addCandidate({
				id: `llm:${llmOffer.text}`,
				displayText:
					llmOffer.mode === 'replace' ? llmOffer.text : line + llmOffer.text,
				insertText: llmOffer.text,
				mode: llmOffer.mode,
				source: 'llm',
				description: 'AI prediction',
				score: 340,
			});
		}

		items = Array.from(byResult.values())
			.sort((a, b) => b.score - a.score)
			.slice(0, MAX_POPUP_ITEMS);
		if (selectedIndex >= items.length) {
			selectedIndex = 0;
			userNavigated = false;
		}
	};

	const isShown = (env: AutocompleteEnv): boolean => {
		if (editorMode) {
			return (
				editorAtEnd &&
				env.enabled &&
				!env.altScreen &&
				!env.scrolled &&
				!dismissed &&
				items.length > 0
			);
		}
		return (
			!blocked &&
			!stale &&
			!cursorUnknown &&
			env.enabled &&
			!env.altScreen &&
			!env.scrolled &&
			!dismissed &&
			items.length > 0
		);
	};

	return {
		update(next: ShellStateView | null): void {
			blocked =
				!next || !next.integration || !next.atPrompt || !!next.nativeSuggest;
			shell = blocked ? null : next;
			const nextLine = shell?.inputLine ?? '';
			if (blocked) {
				stale = false;
				cursorUnknown = false;
				staleLine = null;
				expectedLine = null;
			} else if (cursorUnknown) {
				items = [];
				lastLine = nextLine;
				return;
			} else if (stale) {
				if (expectedLine !== null) {
					// Stay stale across intermediate frames until the authoritative optimistic line arrives
					if (nextLine !== expectedLine) {
						items = [];
						return;
					}
				} else if (nextLine === staleLine) {
					items = [];
					return;
				}
				stale = false;
				staleLine = null;
				expectedLine = null;
			}
			if (nextLine !== lastLine) {
				lastLine = nextLine;
				dismissed = false;
				selectedIndex = 0;
				userNavigated = false;
				if (llmOffer && llmOffer.line !== nextLine) {
					llmOffer = null;
				}
			}
			rebuild();
		},

		offerLlm(offer: LlmOffer): void {
			if (!isSafeCompletion(offer.text)) return;
			if (editorMode) {
				if (!editorAtEnd || offer.line !== editorLine) return;
				llmOffer = offer;
				rebuild();
				return;
			}
			if (blocked || stale || cursorUnknown || !shell) return;
			if (offer.line !== (shell.inputLine ?? '')) return;
			llmOffer = offer;
			rebuild();
		},

		setEditorInput(line: string, atEnd: boolean, cwd?: string): void {
			editorMode = true;
			editorAtEnd = atEnd;
			if (cwd !== undefined) editorCwd = cwd;
			if (line !== editorLine) {
				editorLine = line;
				dismissed = false;
				selectedIndex = 0;
				userNavigated = false;
				if (llmOffer && llmOffer.line !== line) {
					llmOffer = null;
				}
			}
			stale = false;
			cursorUnknown = false;
			rebuild();
		},

		clearEditorInput(): void {
			if (!editorMode) return;
			editorMode = false;
			editorLine = '';
			editorAtEnd = true;
			editorCwd = '';
			rebuild();
		},

		typed(data: string): void {
			// Invalidate all predictions and track the latest optimistic line until onShell acknowledges it
			if (data === '\x03' || data === '\x15' || data === '\x05\x15') {
				cursorUnknown = false;
				staleLine = lastLine;
				expectedLine = '';
				stale = true;
				llmOffer = null;
				items = [];
				selectedIndex = 0;
				userNavigated = false;
				return;
			}
			const base = stale ? expectedLine : lastLine;
			if (!stale) staleLine = lastLine;
			if (!cursorUnknown && base !== null) {
				const edited = applyLocalPromptEdit(base, data);
				if (edited.tracked) {
					expectedLine = edited.line;
				} else {
					// Untracked cursor/control edit (e.g. Left arrow): stay blocked until prompt resets or full replace
					cursorUnknown = true;
					expectedLine = null;
				}
			} else {
				cursorUnknown = true;
				expectedLine = null;
			}
			stale = true;
			llmOffer = null;
			items = [];
			selectedIndex = 0;
			userNavigated = false;
			if (data === '\x1b') {
				dismissed = true;
			}
		},

		replaced(nextLine: string): void {
			if (!stale) staleLine = lastLine;
			cursorUnknown = false;
			expectedLine = nextLine;
			stale = true;
			llmOffer = null;
			items = [];
			selectedIndex = 0;
			userNavigated = false;
		},

		state(env: AutocompleteEnv): PopupState {
			const visible = isShown(env);
			return {
				visible,
				items: visible ? items : [],
				selectedIndex: visible ? selectedIndex : 0,
				userNavigated: visible ? userNavigated : false,
				cursorRow: env.cursorRow,
				cursorCol: env.cursorCol,
			};
		},

		setSelected(index: number): void {
			if (index >= 0 && index < items.length) {
				selectedIndex = index;
				userNavigated = true;
			}
		},

		acceptIndex(index: number, env: AutocompleteEnv): Accepted | null {
			if (!isShown(env)) return null;
			const item = items[index];
			if (!item || !isSafeCompletion(item.insertText)) return null;
			const accepted: Accepted = {
				mode: item.mode,
				text: item.insertText,
			};
			dismissed = true;
			userNavigated = false;
			selectedIndex = 0;
			return accepted;
		},

		handleKey(event: AcceptKey, env: AutocompleteEnv): PopupKeyResult | null {
			if (!isShown(env)) return null;
			if (event.ctrlKey || event.metaKey || event.altKey || event.isComposing) {
				return null;
			}
			if (event.key === 'ArrowDown' && !event.shiftKey) {
				selectedIndex = (selectedIndex + 1) % items.length;
				userNavigated = true;
				return { kind: 'navigated' };
			}
			if (event.key === 'ArrowUp' && !event.shiftKey) {
				selectedIndex = (selectedIndex - 1 + items.length) % items.length;
				userNavigated = true;
				return { kind: 'navigated' };
			}
			if (event.key === 'Escape') {
				dismissed = true;
				userNavigated = false;
				return { kind: 'dismissed' };
			}
			if (event.key === 'Tab' && !event.shiftKey) {
				const accepted = this.acceptIndex(selectedIndex, env);
				if (accepted) return { kind: 'accept', accepted };
				return null;
			}
			if (event.key === 'Enter' && !event.shiftKey && userNavigated) {
				const accepted = this.acceptIndex(selectedIndex, env);
				if (accepted) return { kind: 'accept', accepted };
				return null;
			}
			return null;
		},

		hide(): void {
			dismissed = true;
			userNavigated = false;
		},

		reset(): void {
			blocked = true;
			shell = null;
			llmOffer = null;
			lastLine = '';
			dismissed = false;
			stale = false;
			cursorUnknown = false;
			staleLine = null;
			expectedLine = null;
			selectedIndex = 0;
			userNavigated = false;
			items = [];
			editorMode = false;
			editorLine = '';
			editorAtEnd = true;
			editorCwd = '';
		},
	};
};
