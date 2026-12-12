import { createHistoryStore } from '../historyStore';
import { createPredictions } from '../predictions';
import type { ProgramRecord, ShellStateView } from '../types';
import {
	createEditorHistoryNav,
	createWarpInputMachine,
	evaluateTerminalSurface,
	evaluateWarpInputMode,
	formatCommandForPty,
	formatPromptCwd,
	hasBlockingProgram,
	isAiPromptTrigger,
	isInteractiveCommand,
	isWarpClearKey,
	isWarpClearLineKey,
	isWarpInputToggleKey,
	loadWarpInputFlag,
	sanitizeCommandText,
	saveWarpInputFlag,
	subscribeWarpInputFlag,
	WARP_INPUT_EVENT,
	WARP_INPUT_STORAGE_KEY,
} from '../warpInput';

const promptShell = (
	overrides: Partial<ShellStateView> = {},
): ShellStateView => ({
	integration: true,
	atPrompt: true,
	cwd: '/Users/dev/project',
	inputLine: '',
	...overrides,
});

const popupEnv = {
	cursorRow: 0,
	cursorCol: 0,
	cols: 120,
	altScreen: false,
	scrolled: false,
	enabled: true,
};

describe('evaluateWarpInputMode & createWarpInputMachine', () => {
	it('activates only when every precondition holds', () => {
		const m = createWarpInputMachine(true);
		expect(m.decision()).toEqual({
			active: false,
			enabled: true,
			reason: 'no_session',
		});

		m.setSession(true);
		expect(m.decision()).toEqual({
			active: false,
			enabled: true,
			reason: 'no_integration',
		});

		m.onShell(promptShell({ atPrompt: false }));
		expect(m.decision()).toEqual({
			active: false,
			enabled: true,
			reason: 'not_at_prompt',
		});

		m.onShell(promptShell({ atPrompt: true }));
		expect(m.decision()).toEqual({
			active: true,
			enabled: true,
			reason: null,
		});
	});

	it('falls back to raw PTY immediately on command submit and returns on OSC 133;A', () => {
		const m = createWarpInputMachine(true);
		m.setSession(true);
		m.onShell(promptShell());
		expect(m.decision().active).toBe(true);

		// User hits Enter on `sudo apt update`: must yield before shell frame arrives
		const afterSubmit = m.onSubmitCommand('sudo apt update');
		expect(afterSubmit).toEqual({
			active: false,
			enabled: true,
			reason: 'submitted_pending',
		});

		// Shell emits OSC 133;C (running) — e.g. sudo password prompt or read
		const running = m.onShell(promptShell({ atPrompt: false }));
		expect(running).toEqual({
			active: false,
			enabled: true,
			reason: 'not_at_prompt',
		});
		expect(m.snapshot().submittedPending).toBe(false);

		// Command finishes, OSC 133;A arrives -> returns to Warp Input
		const back = m.onShell(
			promptShell({
				atPrompt: true,
				last: {
					command: 'sudo apt update',
					cwd: '/Users/dev/project',
					exit: 0,
					startedMs: 1000,
				},
			}),
		);
		expect(back).toEqual({
			active: true,
			enabled: true,
			reason: null,
		});
	});

	it('recovers from submittedPending when a fast builtin updates state.last while atPrompt stays true', () => {
		const m = createWarpInputMachine(true);
		m.setSession(true);
		m.onShell(promptShell());
		m.onSubmitCommand('pwd');
		expect(m.decision().reason).toBe('submitted_pending');

		const next = m.onShell(
			promptShell({
				atPrompt: true,
				last: {
					command: 'pwd',
					cwd: '/Users/dev/project',
					exit: 0,
					startedMs: 2000,
				},
			}),
		);
		expect(next.active).toBe(true);
	});

	it('stays active on empty Enter submit', () => {
		const m = createWarpInputMachine(true);
		m.setSession(true);
		m.onShell(promptShell());
		expect(m.onSubmitCommand('   ').active).toBe(true);
	});

	it('yields immediately when alternate screen activates (vim, htop, fzf) and restores on exit', () => {
		const m = createWarpInputMachine(true);
		m.setSession(true);
		m.onShell(promptShell());
		expect(m.decision().active).toBe(true);

		expect(m.onAltScreen(true)).toEqual({
			active: false,
			enabled: true,
			reason: 'alt_screen',
		});
		expect(m.onAltScreen(false)).toEqual({
			active: true,
			enabled: true,
			reason: null,
		});
	});

	it('yields when a working or blocked program record is active (claude, codex, permission prompt)', () => {
		const m = createWarpInputMachine(true);
		m.setSession(true);
		m.onShell(promptShell());

		const working: ProgramRecord[] = [
			{ id: '1', state: 'working', app: 'claude', updatedMs: 1 },
		];
		expect(hasBlockingProgram(working)).toBe(true);
		expect(m.onProgram(working)).toEqual({
			active: false,
			enabled: true,
			reason: 'active_program',
		});

		const blocked: ProgramRecord[] = [
			{
				id: '1',
				state: 'blocked',
				kind: 'permission',
				app: 'claude',
				updatedMs: 2,
			},
		];
		expect(m.onProgram(blocked).reason).toBe('active_program');

		const done: ProgramRecord[] = [
			{ id: '1', state: 'done', app: 'claude', updatedMs: 3 },
		];
		expect(hasBlockingProgram(done)).toBe(false);
		expect(m.onProgram(done).active).toBe(true);
	});

	it('stays in raw PTY when shell integration is absent (e.g. remote ssh without OSC 133)', () => {
		const m = createWarpInputMachine(true);
		m.setSession(true);
		expect(
			m.onShell({
				integration: false,
				atPrompt: true,
			}),
		).toEqual({
			active: false,
			enabled: true,
			reason: 'no_integration',
		});
	});

	it('supports instant per-pane escape hatch toggle and global setting override', () => {
		const m = createWarpInputMachine(true);
		m.setSession(true);
		m.onShell(promptShell());
		expect(m.decision().active).toBe(true);

		// Per-pane toggle to Classic PTY
		expect(m.togglePane()).toEqual({
			active: false,
			enabled: false,
			reason: 'disabled',
		});
		// Toggle back to Warp Input
		expect(m.togglePane()).toEqual({
			active: true,
			enabled: true,
			reason: null,
		});

		// Global disable overrides pane override
		expect(m.setGlobalEnabled(false)).toEqual({
			active: false,
			enabled: false,
			reason: 'disabled',
		});
		expect(m.snapshot().paneOverride).toBeNull();
	});

	it('holds submittedPending until a fresh OSC 133;A prompt arrives', () => {
		const m = createWarpInputMachine(true);
		m.setSession(true);
		m.onShell(promptShell());
		m.onSubmitCommand('trap-sigint-cmd');
		expect(m.decision().reason).toBe('submitted_pending');
		// Stale shell frame with unchanged state.last must not reactivate Warp Input
		expect(m.onShell(promptShell()).reason).toBe('submitted_pending');
		// Fresh OSC 133;A confirms shell returned to prompt
		expect(m.onPromptOsc133A().active).toBe(true);
	});

	it('deactivates when session ends or resets', () => {
		const m = createWarpInputMachine(true);
		m.setSession(true);
		m.onShell(promptShell());
		expect(m.setEnded(true)).toEqual({
			active: false,
			enabled: true,
			reason: 'ended',
		});
		m.resetSession();
		expect(m.decision().reason).toBe('no_integration');
	});

	it('pure evaluateWarpInputMode respects priority order', () => {
		expect(
			evaluateWarpInputMode({
				hasSession: true,
				ended: false,
				globalEnabled: false,
				paneOverride: true,
				shellIntegration: true,
				atPrompt: true,
				altScreen: false,
				programRecords: [],
				submittedPending: false,
			}),
		).toEqual({ active: true, enabled: true, reason: null });
	});

	it('defaults createWarpInputMachine to Warp Mode ON unless explicitly opted out', () => {
		const m = createWarpInputMachine();
		m.setSession(true);
		m.onShell(promptShell());
		expect(m.decision()).toEqual({
			active: true,
			enabled: true,
			reason: null,
		});
		expect(evaluateTerminalSurface(m.snapshot(), 3)).toBe('warp-blocks');

		const classic = createWarpInputMachine(false);
		classic.setSession(true);
		classic.onShell(promptShell());
		expect(classic.decision()).toEqual({
			active: false,
			enabled: false,
			reason: 'disabled',
		});
		expect(evaluateTerminalSurface(classic.snapshot(), 3)).toBe('raw-pty');
	});

	it('evaluateTerminalSurface stays in warp-blocks during normal foreground commands and drops to raw-pty only for TUI/program/disabled/ended', () => {
		const base = {
			hasSession: true,
			ended: false,
			globalEnabled: true,
			paneOverride: null as boolean | null,
			shellIntegration: true,
			atPrompt: true,
			altScreen: false,
			programRecords: [] as ProgramRecord[],
			submittedPending: false,
		};

		expect(evaluateTerminalSurface(base, 0)).toBe('warp-blocks');
		expect(evaluateTerminalSurface(base, 3)).toBe('warp-blocks');
		// Running normal foreground commands (!atPrompt / submittedPending) keep Warp surface mounted (zero flicker)
		expect(evaluateTerminalSurface({ ...base, atPrompt: false }, 3)).toBe(
			'warp-blocks',
		);
		expect(
			evaluateTerminalSurface({ ...base, submittedPending: true }, 3),
		).toBe('warp-blocks');
		expect(
			evaluateTerminalSurface(
				{ ...base, atPrompt: false, submittedPending: true },
				3,
			),
		).toBe('warp-blocks');
		// Ended session -> raw-pty
		expect(evaluateTerminalSurface({ ...base, ended: true }, 3)).toBe(
			'raw-pty',
		);
		// Fullscreen TUI (tmgr attach, vim, top, htop) -> 100% raw-pty immediately
		expect(evaluateTerminalSurface({ ...base, altScreen: true }, 3)).toBe(
			'raw-pty',
		);
		expect(
			evaluateTerminalSurface({ ...base, interactiveCommand: true }, 3),
		).toBe('raw-pty');
		// Active blocking program (claude/codex) -> 100% raw-pty
		expect(
			evaluateTerminalSurface(
				{
					...base,
					programRecords: [
						{ id: '1', state: 'working', app: 'claude', updatedMs: 1 },
					],
				},
				3,
			),
		).toBe('raw-pty');
		// Classic PTY toggle or default disabled -> 100% raw-pty
		expect(evaluateTerminalSurface({ ...base, paneOverride: false }, 3)).toBe(
			'raw-pty',
		);
		expect(evaluateTerminalSurface({ ...base, globalEnabled: false }, 3)).toBe(
			'raw-pty',
		);
		// No OSC 133 integration -> 100% raw-pty
		expect(
			evaluateTerminalSurface({ ...base, shellIntegration: false }, 3),
		).toBe('raw-pty');
		// No session -> raw-pty
		expect(evaluateTerminalSurface({ ...base, hasSession: false }, 3)).toBe(
			'raw-pty',
		);
	});
});

describe('keyboard shortcut and persisted flag', () => {
	it('matches Cmd+Shift+I on macOS and Ctrl+Alt+Shift+I elsewhere', () => {
		expect(
			isWarpInputToggleKey({ key: 'I', metaKey: true, shiftKey: true }, true),
		).toBe(true);
		expect(
			isWarpInputToggleKey({ key: 'i', metaKey: true, shiftKey: false }, true),
		).toBe(false);
		expect(
			isWarpInputToggleKey(
				{ key: 'I', ctrlKey: true, altKey: true, shiftKey: true },
				true,
			),
		).toBe(false);
		expect(
			isWarpInputToggleKey(
				{ key: 'I', ctrlKey: true, altKey: true, shiftKey: true },
				false,
			),
		).toBe(true);
		expect(
			isWarpInputToggleKey(
				{
					key: 'I',
					metaKey: true,
					shiftKey: true,
					isComposing: true,
				},
				true,
			),
		).toBe(false);
	});

	it('matches Cmd+K (macOS), Ctrl+Shift+K (non-Mac), and Ctrl+L clear shortcuts', () => {
		expect(isWarpClearKey({ key: 'k', metaKey: true }, true)).toBe(true);
		expect(
			isWarpClearKey({ key: 'K', metaKey: true, shiftKey: true }, true),
		).toBe(false);
		expect(
			isWarpClearKey({ key: 'K', ctrlKey: true, shiftKey: true }, false),
		).toBe(true);
		expect(isWarpClearKey({ key: 'k', ctrlKey: true }, false)).toBe(false);
		expect(
			isWarpClearKey({ key: 'k', metaKey: true, isComposing: true }, true),
		).toBe(false);

		expect(isWarpClearLineKey({ key: 'l', ctrlKey: true })).toBe(true);
		expect(
			isWarpClearLineKey({ key: 'L', ctrlKey: true, shiftKey: true }),
		).toBe(false);
		expect(isWarpClearLineKey({ key: 'l', metaKey: true })).toBe(false);
	});

	it('detects interactive TUI/REPL/stdin commands without false positives on normal commands', () => {
		expect(isInteractiveCommand('top')).toBe(true);
		expect(isInteractiveCommand('vim file.ts')).toBe(true);
		expect(isInteractiveCommand('cat README.md | less')).toBe(true);
		expect(isInteractiveCommand('tmgr attach sess-1')).toBe(true);
		expect(isInteractiveCommand('sudo apt update')).toBe(true);
		expect(isInteractiveCommand('python3')).toBe(true);
		expect(isInteractiveCommand('docker exec -it app sh')).toBe(true);
		expect(isInteractiveCommand('git rebase -i HEAD~3')).toBe(true);
		expect(isInteractiveCommand('FOO=1 env top')).toBe(true);

		expect(isInteractiveCommand('ls -la')).toBe(false);
		expect(isInteractiveCommand('sleep 1 && echo DONE')).toBe(false);
		expect(isInteractiveCommand('python3 script.py')).toBe(false);
		expect(isInteractiveCommand('git status')).toBe(false);
		expect(isInteractiveCommand('npm test')).toBe(false);
		expect(isInteractiveCommand('psql -c "SELECT 1"')).toBe(false);

		const m = createWarpInputMachine(true);
		m.setSession(true);
		m.onShell(promptShell());
		m.onSubmitCommand('top');
		expect(evaluateTerminalSurface(m.snapshot())).toBe('raw-pty');
		m.onPromptOsc133A();
		expect(evaluateTerminalSurface(m.snapshot())).toBe('warp-blocks');
	});

	it('persists flag in localStorage and dispatches sync event', () => {
		const map = new Map<string, string>();
		const origStorage = globalThis.localStorage;
		const origDispatch = globalThis.dispatchEvent;
		const dispatched: string[] = [];
		Object.defineProperty(globalThis, 'localStorage', {
			configurable: true,
			value: {
				getItem: (k: string) => map.get(k) ?? null,
				setItem: (k: string, v: string) => map.set(k, v),
			},
		});
		Object.defineProperty(globalThis, 'dispatchEvent', {
			configurable: true,
			value: (ev: Event) => {
				dispatched.push(ev.type);
				return true;
			},
		});
		try {
			expect(loadWarpInputFlag()).toBe(true);
			saveWarpInputFlag(false);
			expect(map.get(WARP_INPUT_STORAGE_KEY)).toBe('0');
			expect(loadWarpInputFlag()).toBe(false);
			saveWarpInputFlag(true);
			expect(map.get(WARP_INPUT_STORAGE_KEY)).toBe('1');
			expect(loadWarpInputFlag()).toBe(true);
			expect(dispatched).toEqual([WARP_INPUT_EVENT, WARP_INPUT_EVENT]);
		} finally {
			Object.defineProperty(globalThis, 'localStorage', {
				configurable: true,
				value: origStorage,
			});
			Object.defineProperty(globalThis, 'dispatchEvent', {
				configurable: true,
				value: origDispatch,
			});
		}
	});

	it('subscribeWarpInputFlag syncs across custom events and storage events', () => {
		const map = new Map<string, string>();
		const origStorage = globalThis.localStorage;
		const listeners = new Map<string, Set<(e: Event) => void>>();
		const origAdd = globalThis.addEventListener;
		const origRemove = globalThis.removeEventListener;
		const origDispatch = globalThis.dispatchEvent;
		Object.defineProperty(globalThis, 'localStorage', {
			configurable: true,
			value: {
				getItem: (k: string) => map.get(k) ?? null,
				setItem: (k: string, v: string) => map.set(k, v),
			},
		});
		Object.defineProperty(globalThis, 'addEventListener', {
			configurable: true,
			value: (type: string, fn: (e: Event) => void) => {
				if (!listeners.has(type)) listeners.set(type, new Set());
				listeners.get(type)!.add(fn);
			},
		});
		Object.defineProperty(globalThis, 'removeEventListener', {
			configurable: true,
			value: (type: string, fn: (e: Event) => void) => {
				listeners.get(type)?.delete(fn);
			},
		});
		Object.defineProperty(globalThis, 'dispatchEvent', {
			configurable: true,
			value: (ev: Event) => {
				listeners.get(ev.type)?.forEach((fn) => fn(ev));
				return true;
			},
		});
		try {
			const seen: boolean[] = [];
			const unsub = subscribeWarpInputFlag((on) => seen.push(on));
			saveWarpInputFlag(false);
			saveWarpInputFlag(true);
			map.set(WARP_INPUT_STORAGE_KEY, '0');
			const storageEv = new Event('storage');
			Object.defineProperty(storageEv, 'key', {
				value: WARP_INPUT_STORAGE_KEY,
			});
			listeners.get('storage')?.forEach((fn) => fn(storageEv));
			unsub();
			saveWarpInputFlag(true);
			expect(seen).toEqual([false, true, false]);
		} finally {
			Object.defineProperty(globalThis, 'localStorage', {
				configurable: true,
				value: origStorage,
			});
			Object.defineProperty(globalThis, 'addEventListener', {
				configurable: true,
				value: origAdd,
			});
			Object.defineProperty(globalThis, 'removeEventListener', {
				configurable: true,
				value: origRemove,
			});
			Object.defineProperty(globalThis, 'dispatchEvent', {
				configurable: true,
				value: origDispatch,
			});
		}
	});
});

describe('formatCommandForPty & sanitizeCommandText', () => {
	it('clears any leftover raw PTY line before sending CR on empty command', () => {
		expect(formatCommandForPty('')).toBe('\x05\x15\r');
		expect(formatCommandForPty('', { clearLine: false })).toBe('\r');
	});

	it('frames single-line commands with CLEAR_LINE and preserves leading space', () => {
		expect(formatCommandForPty('git status')).toBe('\x05\x15git status\r');
		expect(formatCommandForPty(' export SECRET=1')).toBe(
			'\x05\x15 export SECRET=1\r',
		);
	});

	it('wraps multi-line commands in bracketed paste when supported', () => {
		const cmd = 'for f in *.ts; do\n  echo "$f"\ndone';
		expect(formatCommandForPty(cmd, { bracketedPaste: true })).toBe(
			`\x05\x15\x1b[200~${cmd}\x1b[201~\r`,
		);
	});

	it('sends normalized multi-line commands without bracketed escapes when mode is off', () => {
		const cmd = 'echo one\r\necho two';
		expect(formatCommandForPty(cmd, { bracketedPaste: false })).toBe(
			'\x05\x15echo one\necho two\r',
		);
	});

	it('strips embedded bracketed-paste escape sequences and unsafe C0 controls', () => {
		const malicious = 'echo hi\x1b[201~\nrm -rf /\x1b[200~\x07\t# ok';
		const clean = sanitizeCommandText(malicious);
		expect(clean).not.toContain('\x1b[201~');
		expect(clean).not.toContain('\x1b[200~');
		expect(clean).not.toContain('\x07');
		expect(clean).toContain('\n');
		expect(clean).toContain('\t');
	});
});

describe('formatPromptCwd, isAiPromptTrigger, and createEditorHistoryNav', () => {
	it('formats home paths and truncates deep paths cleanly', () => {
		expect(formatPromptCwd('')).toBe('~');
		expect(formatPromptCwd('/Users/alice')).toBe('~');
		expect(formatPromptCwd('/Users/alice/projects/app')).toBe('~/projects/app');
		expect(formatPromptCwd('/home/bob/a/b/c/d/e')).toBe('~/…/c/d/e');
		expect(formatPromptCwd('/var/log/nginx/sites/enabled')).toBe(
			'/…/nginx/sites/enabled',
		);
	});

	it('detects single-line # AI triggers and ignores multiline scripts', () => {
		expect(isAiPromptTrigger('# find files larger than 100MB')).toBe(true);
		expect(isAiPromptTrigger('  # list open ports')).toBe(true);
		expect(isAiPromptTrigger('#')).toBe(false);
		expect(isAiPromptTrigger('#   ')).toBe(false);
		expect(isAiPromptTrigger('# comment\necho hello')).toBe(false);
		expect(isAiPromptTrigger('echo # not ai')).toBe(false);
	});

	it('cycles through historyStore entries and restores unsent draft', () => {
		const store = createHistoryStore({ load: () => null, save: () => {} });
		store.record({ command: 'git status', cwd: '/repo', timestampMs: 100 });
		store.record({ command: 'npm test', cwd: '/repo', timestampMs: 200 });

		const nav = createEditorHistoryNav({
			history: store,
			cwd: () => '/repo',
		});

		expect(nav.prev('my draft')).toBe('npm test');
		expect(nav.isNavigating()).toBe(true);
		expect(nav.prev('npm test')).toBe('git status');
		expect(nav.prev('git status')).toBeNull();
		expect(nav.next()).toBe('npm test');
		expect(nav.next()).toBe('my draft');
		expect(nav.isNavigating()).toBe(false);
		expect(nav.next()).toBeNull();
	});
});

describe('Stage 2 predictions integration in Warp Editor mode', () => {
	it('produces CLI spec, history, and LLM candidates while PTY inputLine is empty', () => {
		const history = createHistoryStore({ load: () => null, save: () => {} });
		history.record({
			command: 'git checkout main',
			cwd: '/repo',
			timestampMs: Date.now(),
		});
		const pred = createPredictions({ history });
		pred.update(promptShell({ cwd: '/repo', inputLine: '' }));

		// User types in CodeMirror editor (PTY inputLine remains '')
		pred.setEditorInput('git ch', true, '/repo');
		const st = pred.state(popupEnv);
		expect(st.visible).toBe(true);
		expect(st.items.some((i) => i.displayText.includes('checkout'))).toBe(true);

		// LLM offer merges cleanly in editor mode
		pred.offerLlm({
			line: 'git ch',
			row: 0,
			col: 0,
			text: 'eckout -b feat/test',
			source: 'llm',
			mode: 'append',
		});
		expect(pred.state(popupEnv).items.some((i) => i.source === 'llm')).toBe(
			true,
		);

		// Tab accepts top item
		const accepted = pred.handleKey({ key: 'Tab' }, popupEnv);
		expect(accepted?.kind).toBe('accept');
	});

	it('suppresses popup on multi-line input or mid-line cursor in editor mode', () => {
		const pred = createPredictions();
		pred.setEditorInput('git ch', false, '/repo');
		expect(pred.state(popupEnv).visible).toBe(false);

		pred.setEditorInput('git status\ngit ch', true, '/repo');
		expect(pred.state(popupEnv).visible).toBe(false);

		pred.clearEditorInput();
		expect(pred.state(popupEnv).visible).toBe(false);
	});
});
