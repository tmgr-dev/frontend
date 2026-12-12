import type { HistoryStore } from './historyStore';
import type { ProgramRecord, ShellStateView } from './types';

export const WARP_INPUT_STORAGE_KEY = 'tmgr.terminal.warpInput';
export const WARP_INPUT_EVENT = 'tmgr-terminal-warp-input';

const CLEAR_LINE = '\x05\x15';
const BRACKETED_PASTE_START = '\x1b[200~';
const BRACKETED_PASTE_END = '\x1b[201~';
const UNSAFE_CONTROL_CHARS = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/g;
const HOME_PREFIX_RE = /^\/(?:Users|home)\/[^/]+(?=\/|$)/;

export type WarpInputFallbackReason =
	| 'no_session'
	| 'ended'
	| 'disabled'
	| 'no_integration'
	| 'alt_screen'
	| 'active_program'
	| 'submitted_pending'
	| 'not_at_prompt';

export interface WarpInputSnapshot {
	hasSession: boolean;
	ended: boolean;
	globalEnabled: boolean;
	paneOverride: boolean | null;
	shellIntegration: boolean;
	atPrompt: boolean;
	altScreen: boolean;
	interactiveCommand?: boolean;
	programRecords: readonly ProgramRecord[];
	submittedPending: boolean;
}

export interface WarpInputDecision {
	active: boolean;
	enabled: boolean;
	reason: WarpInputFallbackReason | null;
}

export interface WarpToggleKeyLike {
	key: string;
	shiftKey?: boolean;
	metaKey?: boolean;
	ctrlKey?: boolean;
	altKey?: boolean;
	isComposing?: boolean;
}

export const loadWarpInputFlag = (): boolean => {
	try {
		const stored = globalThis.localStorage?.getItem(WARP_INPUT_STORAGE_KEY);
		if (stored === '0') return false;
		return true;
	} catch {
		return true;
	}
};

export const saveWarpInputFlag = (on: boolean): void => {
	try {
		globalThis.localStorage?.setItem(WARP_INPUT_STORAGE_KEY, on ? '1' : '0');
	} catch {}
	try {
		globalThis.dispatchEvent?.(new Event(WARP_INPUT_EVENT));
	} catch {}
};

export const subscribeWarpInputFlag = (
	listener: (enabled: boolean) => void,
): (() => void) => {
	const onCustom = () => listener(loadWarpInputFlag());
	const onStorage = (event: Event) => {
		const key = (event as StorageEvent).key;
		if (key === null || key === WARP_INPUT_STORAGE_KEY) {
			listener(loadWarpInputFlag());
		}
	};
	globalThis.addEventListener?.(WARP_INPUT_EVENT, onCustom);
	globalThis.addEventListener?.('storage', onStorage);
	return () => {
		globalThis.removeEventListener?.(WARP_INPUT_EVENT, onCustom);
		globalThis.removeEventListener?.('storage', onStorage);
	};
};

export const isWarpInputToggleKey = (
	event: WarpToggleKeyLike,
	mac: boolean,
): boolean => {
	if (event.isComposing || !event.shiftKey) return false;
	if (event.key.toLowerCase() !== 'i') return false;
	return mac
		? !!event.metaKey && !event.ctrlKey && !event.altKey
		: !!event.ctrlKey && !!event.altKey && !event.metaKey;
};

export const isWarpClearKey = (
	event: WarpToggleKeyLike,
	mac: boolean,
): boolean => {
	if (event.isComposing) return false;
	if (event.key.toLowerCase() !== 'k') return false;
	return mac
		? !!event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey
		: !!event.ctrlKey && !!event.shiftKey && !event.metaKey && !event.altKey;
};

export const isWarpClearLineKey = (event: WarpToggleKeyLike): boolean =>
	!event.isComposing &&
	!!event.ctrlKey &&
	!event.metaKey &&
	!event.altKey &&
	!event.shiftKey &&
	event.key.toLowerCase() === 'l';

export const hasBlockingProgram = (
	records: readonly ProgramRecord[],
): boolean =>
	records.some((r) => r.state === 'working' || r.state === 'blocked');

export type TerminalSurfaceMode = 'warp-blocks' | 'warp-empty' | 'raw-pty';

const ALWAYS_INTERACTIVE_BINS = new Set([
	'top',
	'htop',
	'btop',
	'atop',
	'glances',
	'vim',
	'nvim',
	'vi',
	'view',
	'vimdiff',
	'nano',
	'pico',
	'micro',
	'helix',
	'hx',
	'emacs',
	'kak',
	'less',
	'more',
	'most',
	'man',
	'info',
	'tmux',
	'screen',
	'byobu',
	'zellij',
	'ssh',
	'mosh',
	'telnet',
	'sftp',
	'ftp',
	'fzf',
	'sk',
	'lazygit',
	'lazydocker',
	'k9s',
	'tig',
	'ranger',
	'mc',
	'lf',
	'nnn',
	'yazi',
	'vifm',
	'watch',
	'ncdu',
	'gdb',
	'lldb',
	'cgdb',
	'claude',
	'codex',
	'opencode',
	'agy',
	'aider',
	'sudo',
	'su',
	'passwd',
	'read',
	'vared',
]);

const BARE_REPL_BINS = new Set([
	'python',
	'python3',
	'ipython',
	'node',
	'irb',
	'pry',
	'ghci',
	'iex',
	'lua',
	'julia',
	'bash',
	'zsh',
	'sh',
	'fish',
]);

const DB_CLI_BINS = new Set([
	'psql',
	'mysql',
	'mariadb',
	'sqlite3',
	'redis-cli',
	'mongosh',
]);

const WRAPPER_BINS = new Set(['env', 'command', 'exec', 'nohup', 'time']);

const isInteractiveSegment = (segment: string): boolean => {
	const tokens = segment.trim().split(/\s+/).filter(Boolean);
	let i = 0;
	while (i < tokens.length) {
		const tok = tokens[i];
		if (/^[A-Za-z_][A-Za-z0-9_]*=/.test(tok)) {
			i += 1;
			continue;
		}
		const base = tok.split('/').pop() ?? tok;
		if (WRAPPER_BINS.has(base)) {
			i += 1;
			continue;
		}
		break;
	}
	if (i >= tokens.length) return false;
	const bin = (tokens[i].split('/').pop() ?? tokens[i]).toLowerCase();
	const args = tokens.slice(i + 1);

	if (ALWAYS_INTERACTIVE_BINS.has(bin)) return true;
	if (BARE_REPL_BINS.has(bin) && args.length === 0) return true;
	if (
		DB_CLI_BINS.has(bin) &&
		!args.some((a) => a === '-c' || a === '-e' || a.startsWith('--execute'))
	) {
		return true;
	}
	if (bin === 'tmgr' && args.includes('attach')) return true;
	if (
		(bin === 'docker' || bin === 'podman' || bin === 'kubectl') &&
		(args[0] === 'edit' ||
			((args[0] === 'exec' || args[0] === 'run' || args[0] === 'attach') &&
				args.some(
					(a) =>
						a === '-it' ||
						a === '-ti' ||
						a === '-t' ||
						a === '--tty' ||
						a === '-i' ||
						a === '--interactive',
				)))
	) {
		return true;
	}
	if (bin === 'git') {
		const sub = args[0];
		if (
			sub === 'rebase' &&
			args.some((a) => a === '-i' || a === '--interactive')
		) {
			return true;
		}
		if (
			sub === 'add' &&
			args.some(
				(a) =>
					a === '-p' || a === '--patch' || a === '-i' || a === '--interactive',
			)
		) {
			return true;
		}
	}
	return false;
};

export const isInteractiveCommand = (command: string): boolean => {
	const trimmed = command.trim();
	if (!trimmed) return false;
	const segments = trimmed.split(/(?:\|\||&&|[|;])/);
	return segments.some((seg) => isInteractiveSegment(seg));
};

export const evaluateTerminalSurface = (
	snap: WarpInputSnapshot,
	_blocksCount?: number,
): TerminalSurfaceMode => {
	const enabled = snap.paneOverride ?? snap.globalEnabled;
	if (
		!snap.hasSession ||
		snap.ended ||
		!enabled ||
		!snap.shellIntegration ||
		snap.altScreen ||
		snap.interactiveCommand ||
		hasBlockingProgram(snap.programRecords)
	) {
		return 'raw-pty';
	}
	return 'warp-blocks';
};

export const evaluateWarpInputMode = (
	snap: WarpInputSnapshot,
): WarpInputDecision => {
	const enabled = snap.paneOverride ?? snap.globalEnabled;
	if (!snap.hasSession) {
		return { active: false, enabled, reason: 'no_session' };
	}
	if (snap.ended) {
		return { active: false, enabled, reason: 'ended' };
	}
	if (!enabled) {
		return { active: false, enabled, reason: 'disabled' };
	}
	if (!snap.shellIntegration) {
		return { active: false, enabled, reason: 'no_integration' };
	}
	if (snap.altScreen) {
		return { active: false, enabled, reason: 'alt_screen' };
	}
	if (hasBlockingProgram(snap.programRecords)) {
		return { active: false, enabled, reason: 'active_program' };
	}
	if (snap.submittedPending) {
		return { active: false, enabled, reason: 'submitted_pending' };
	}
	if (!snap.atPrompt) {
		return { active: false, enabled, reason: 'not_at_prompt' };
	}
	return { active: true, enabled, reason: null };
};

const shellLastKey = (state: ShellStateView | null | undefined): string => {
	if (!state?.last?.command) return '';
	return `${state.last.startedMs}:${state.last.command}`;
};

export const createWarpInputMachine = (initialGlobalEnabled = true) => {
	const snap: WarpInputSnapshot = {
		hasSession: false,
		ended: false,
		globalEnabled: initialGlobalEnabled,
		paneOverride: null,
		shellIntegration: false,
		atPrompt: false,
		altScreen: false,
		interactiveCommand: false,
		programRecords: [],
		submittedPending: false,
	};
	let lastSeenKey = '';
	let submittedAtKey = '';

	const decision = (): WarpInputDecision => evaluateWarpInputMode(snap);

	return {
		decision,
		snapshot: (): WarpInputSnapshot => ({
			...snap,
			programRecords: [...snap.programRecords],
		}),
		setSession(hasSession: boolean): WarpInputDecision {
			snap.hasSession = hasSession;
			if (!hasSession) {
				snap.ended = false;
				snap.shellIntegration = false;
				snap.atPrompt = false;
				snap.altScreen = false;
				snap.interactiveCommand = false;
				snap.programRecords = [];
				snap.submittedPending = false;
				lastSeenKey = '';
				submittedAtKey = '';
			}
			return decision();
		},
		setEnded(ended: boolean): WarpInputDecision {
			snap.ended = ended;
			if (ended) {
				snap.submittedPending = false;
				snap.interactiveCommand = false;
			}
			return decision();
		},
		setGlobalEnabled(enabled: boolean): WarpInputDecision {
			snap.globalEnabled = enabled;
			snap.paneOverride = null;
			return decision();
		},
		setPaneOverride(override: boolean | null): WarpInputDecision {
			snap.paneOverride = override;
			return decision();
		},
		togglePane(): WarpInputDecision {
			const current = snap.paneOverride ?? snap.globalEnabled;
			snap.paneOverride = !current;
			return decision();
		},
		onShell(state: ShellStateView): WarpInputDecision {
			snap.shellIntegration = !!state.integration;
			snap.atPrompt = !!state.atPrompt;
			const key = shellLastKey(state);
			if (!snap.atPrompt) {
				snap.submittedPending = false;
				if (
					state.running?.command &&
					isInteractiveCommand(state.running.command)
				) {
					snap.interactiveCommand = true;
				}
			} else if (snap.submittedPending && key && key !== submittedAtKey) {
				snap.submittedPending = false;
				snap.interactiveCommand = false;
			} else if (!snap.submittedPending) {
				snap.interactiveCommand = false;
			}
			if (key) lastSeenKey = key;
			return decision();
		},
		onAltScreen(altScreen: boolean): WarpInputDecision {
			snap.altScreen = altScreen;
			if (altScreen) snap.submittedPending = false;
			return decision();
		},
		onProgram(records: readonly ProgramRecord[]): WarpInputDecision {
			snap.programRecords = [...records];
			if (hasBlockingProgram(records)) {
				snap.submittedPending = false;
			}
			return decision();
		},
		onSubmitCommand(command: string): WarpInputDecision {
			if (command.trim().length > 0) {
				snap.submittedPending = true;
				snap.interactiveCommand = isInteractiveCommand(command);
				submittedAtKey = lastSeenKey;
			}
			return decision();
		},
		onPromptOsc133A(): WarpInputDecision {
			snap.atPrompt = true;
			snap.submittedPending = false;
			snap.interactiveCommand = false;
			return decision();
		},
		resetSession(): WarpInputDecision {
			snap.ended = false;
			snap.shellIntegration = false;
			snap.atPrompt = false;
			snap.altScreen = false;
			snap.interactiveCommand = false;
			snap.programRecords = [];
			snap.submittedPending = false;
			lastSeenKey = '';
			submittedAtKey = '';
			return decision();
		},
	};
};

export type WarpInputMachine = ReturnType<typeof createWarpInputMachine>;

export const sanitizeCommandText = (raw: string): string => {
	const normalized = raw.replace(/\r\n?/g, '\n');
	// Remove bracketed-paste markers before stripping C0 controls so embedded
	// escape sequences cannot break out of bracketed paste framing.
	const withoutPasteMarkers = normalized
		.replace(/\x1b\[200~/g, '')
		.replace(/\x1b\[201~/g, '');
	return withoutPasteMarkers.replace(UNSAFE_CONTROL_CHARS, '');
};

export const formatCommandForPty = (
	rawCommand: string,
	options?: { bracketedPaste?: boolean; clearLine?: boolean },
): string => {
	const clean = sanitizeCommandText(rawCommand);
	const prefix = options?.clearLine === false ? '' : CLEAR_LINE;
	if (clean.length === 0) return `${prefix}\r`;
	if (!clean.includes('\n')) {
		return `${prefix}${clean}\r`;
	}
	if (options?.bracketedPaste) {
		return `${prefix}${BRACKETED_PASTE_START}${clean}${BRACKETED_PASTE_END}\r`;
	}
	return `${prefix}${clean}\r`;
};

export const formatPromptCwd = (cwd: string, maxSegments = 3): string => {
	const trimmed = cwd.trim();
	if (!trimmed) return '~';
	const withHome = trimmed.replace(HOME_PREFIX_RE, '~');
	if (withHome === '~' || withHome === '/') return withHome;
	const clean = withHome.replace(/\/+$/, '');
	const parts = clean.split('/').filter(Boolean);
	if (parts.length <= maxSegments) return clean;
	const head = parts[0] === '~' ? '~/' : '/';
	const tail = parts.slice(-maxSegments).join('/');
	return `${head}…/${tail}`;
};

export const isAiPromptTrigger = (text: string): boolean => {
	if (text.includes('\n')) return false;
	const trimmed = text.trimStart();
	if (!trimmed.startsWith('#')) return false;
	return trimmed.replace(/^#\s*/, '').trim().length > 0;
};

export const createEditorHistoryNav = (deps: {
	history: HistoryStore;
	cwd: () => string;
}) => {
	let index = -1;
	let draft = '';
	let entries: string[] = [];

	const loadEntries = (): string[] => {
		const list = deps.history.search('', { cwd: deps.cwd(), limit: 100 });
		return list.map((m) => m.entry.command);
	};

	return {
		prev(currentText: string): string | null {
			if (index === -1) {
				entries = loadEntries();
				if (entries.length === 0) return null;
				draft = currentText;
				index = 0;
				return entries[0];
			}
			if (index + 1 >= entries.length) return null;
			index += 1;
			return entries[index];
		},
		next(): string | null {
			if (index === -1) return null;
			if (index === 0) {
				index = -1;
				const restored = draft;
				draft = '';
				return restored;
			}
			index -= 1;
			return entries[index];
		},
		reset(): void {
			index = -1;
			draft = '';
			entries = [];
		},
		isNavigating: (): boolean => index !== -1,
	};
};
