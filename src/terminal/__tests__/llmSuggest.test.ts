/** @jest-environment jsdom */
import { createController } from '@/runner-terminal/controller';
import { createLlmSuggest, LLM_DEBOUNCE_MS } from '../llmSuggest';
import { createSuggestions, type SuggestTerm } from '../suggestions';
import type { ShellCommand, ShellStateView } from '../types';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));

const prompt = (patch: Partial<ShellStateView> = {}): ShellStateView => ({
	integration: true,
	atPrompt: true,
	inputLine: '',
	cwd: '/work',
	...patch,
});

const cmd = (command: string, startedMs: number, exit = 0): ShellCommand => ({
	command,
	cwd: '/work',
	exit,
	startedMs,
});

const flush = async () => {
	for (let i = 0; i < 10; i++) await Promise.resolve();
};

const elapse = async (ms: number = LLM_DEBOUNCE_MS) => {
	await jest.advanceTimersByTimeAsync(ms);
	await flush();
};

const deferred = <T>() => {
	let resolve!: (value: T) => void;
	const promise = new Promise<T>((r) => (resolve = r));
	return { promise, resolve };
};

const unit = (over: { line?: string; atEnd?: boolean } = {}) => {
	const ask = jest.fn().mockResolvedValue('git status');
	const loadFlag = jest.fn().mockResolvedValue(true);
	const offer = jest.fn();
	const state = {
		handle: 'h1' as string | null,
		local: true,
		cursor: { row: 2, col: 3, atEnd: over.atEnd ?? true },
	};
	const llm = createLlmSuggest({
		ask,
		loadFlag,
		handle: () => state.handle,
		local: () => state.local,
		cursor: () => state.cursor,
		offer,
	});
	return { llm, ask, loadFlag, offer, state };
};

describe('llm suggest scheduling', () => {
	beforeEach(() => jest.useFakeTimers());
	afterEach(() => jest.useRealTimers());

	it('waits for the typing pause before asking', async () => {
		const u = unit();
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await jest.advanceTimersByTimeAsync(LLM_DEBOUNCE_MS - 1);
		expect(u.ask).not.toHaveBeenCalled();
		await elapse(1);
		expect(u.ask).toHaveBeenCalledTimes(1);
	});

	it('restarts the pause on every keystroke', async () => {
		const u = unit();
		u.llm.onShell(prompt({ inputLine: 'g' }));
		await jest.advanceTimersByTimeAsync(LLM_DEBOUNCE_MS - 100);
		u.llm.onTyped();
		await jest.advanceTimersByTimeAsync(LLM_DEBOUNCE_MS - 100);
		expect(u.ask).not.toHaveBeenCalled();
		await elapse(100);
		expect(u.ask).toHaveBeenCalledTimes(1);
	});

	it('drops a stale result after a newer keystroke', async () => {
		const u = unit();
		const late = deferred<string | null>();
		u.ask.mockReturnValueOnce(late.promise);
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		u.llm.onTyped();
		late.resolve('git status');
		await flush();
		expect(u.offer).not.toHaveBeenCalled();
	});

	it('drops a stale result after a shell frame with a new line', async () => {
		const u = unit();
		const late = deferred<string | null>();
		u.ask.mockReturnValueOnce(late.promise);
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		u.llm.onShell(prompt({ inputLine: 'git sta' }));
		late.resolve('git status');
		await flush();
		expect(u.offer).not.toHaveBeenCalled();
	});

	it('does not restart the pause for an identical shell frame', async () => {
		const u = unit();
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await flush();
		expect(u.ask).toHaveBeenCalledTimes(1);
	});

	it('does not ask again for the same line once requested', async () => {
		const u = unit();
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		u.llm.onTyped();
		await elapse();
		expect(u.ask).toHaveBeenCalledTimes(1);
	});

	it('never asks when the opt-in is off', async () => {
		const u = unit();
		u.loadFlag.mockResolvedValue(false);
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		expect(u.ask).not.toHaveBeenCalled();
	});

	it('never asks for a remote pane', async () => {
		const u = unit();
		u.state.local = false;
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		expect(u.ask).not.toHaveBeenCalled();
	});

	it('never asks without a handle, at a running command, or with native suggest', async () => {
		const u = unit();
		u.state.handle = null;
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		u.state.handle = 'h1';
		u.llm.onShell(prompt({ inputLine: 'git st', atPrompt: false }));
		await elapse();
		u.llm.onShell(prompt({ inputLine: 'git sx', nativeSuggest: true }));
		await elapse();
		expect(u.ask).not.toHaveBeenCalled();
	});

	it('never asks when the cursor is not at the end of the line', async () => {
		const u = unit({ atEnd: false });
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		expect(u.ask).not.toHaveBeenCalled();
	});

	it('does not ask when the runner already has a suggestion for the line', async () => {
		const u = unit();
		u.llm.onShell(
			prompt({
				inputLine: 'git st',
				suggest: {
					line: 'git st',
					completion: 'atus',
					source: 'history',
					row: 2,
					col: 3,
				},
			}),
		);
		await elapse();
		expect(u.ask).not.toHaveBeenCalled();
	});

	it('sends the newest five distinct commands and the last exit code', async () => {
		const u = unit();
		u.llm.onShell(prompt({ last: cmd('a', 1) }));
		u.llm.onShell(prompt({ last: cmd('a', 2) }));
		for (const [i, c] of ['b', 'c', 'd', 'e', 'f'].entries())
			u.llm.onShell(prompt({ last: cmd(c, 10 + i, 3) }));
		u.llm.onShell(prompt({ inputLine: 'git st', last: cmd('f', 99, 3) }));
		await elapse();
		expect(u.ask).toHaveBeenLastCalledWith({
			handle: 'h1',
			line: 'git st',
			cwd: '/work',
			recent: ['b', 'c', 'd', 'e', 'f'],
			lastExit: 3,
		});
	});

	it('never sends commands that start with whitespace', async () => {
		const u = unit();
		u.llm.onShell(prompt({ last: cmd('ls', 1) }));
		u.llm.onShell(prompt({ last: cmd(' mysql -pabc', 2) }));
		u.llm.onShell(prompt({ last: cmd('\tsecret', 3) }));
		u.llm.onShell(prompt({ inputLine: 'git st', last: cmd('\tsecret', 3) }));
		await elapse();
		expect(u.ask).toHaveBeenLastCalledWith(
			expect.objectContaining({ recent: ['ls'] }),
		);
	});

	it('never asks for a line that starts with whitespace', async () => {
		const u = unit();
		u.llm.onShell(prompt({ inputLine: ' git st' }));
		await elapse();
		expect(u.ask).not.toHaveBeenCalled();
	});

	it('retries after a failed request on the next keystroke', async () => {
		const u = unit();
		u.ask.mockRejectedValueOnce(new Error('busy'));
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		u.llm.onTyped();
		await elapse();
		expect(u.ask).toHaveBeenCalledTimes(2);
		expect(u.offer).toHaveBeenCalledTimes(1);
	});

	it('does not loop on an empty answer but retries after the next shell frame', async () => {
		const u = unit();
		u.ask.mockResolvedValue(null);
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		u.llm.onTyped();
		await elapse();
		expect(u.ask).toHaveBeenCalledTimes(1);
		u.llm.onShell(prompt({ inputLine: 'git st', integration: 'zsh' as never }));
		await elapse();
		expect(u.ask).toHaveBeenCalledTimes(2);
	});

	it('does not send a duplicate while the same request is in flight', async () => {
		const u = unit();
		const d = deferred<string | null>();
		u.ask.mockReturnValue(d.promise);
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		u.llm.onTyped();
		await elapse();
		expect(u.ask).toHaveBeenCalledTimes(1);
		d.resolve(null);
	});

	it('forgets pending work and history on reset', async () => {
		const u = unit();
		u.llm.onShell(prompt({ inputLine: 'git st', last: cmd('a', 1) }));
		u.llm.reset();
		await elapse();
		expect(u.ask).not.toHaveBeenCalled();
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		expect(u.ask).toHaveBeenLastCalledWith(
			expect.objectContaining({ recent: [] }),
		);
	});
});

describe('llm suggest modes', () => {
	beforeEach(() => jest.useFakeTimers());
	afterEach(() => jest.useRealTimers());

	it('offers a whole next command on an empty prompt', async () => {
		const u = unit();
		u.ask.mockResolvedValue('ls -la');
		u.llm.onShell(prompt({ inputLine: undefined }));
		await elapse();
		expect(u.offer).toHaveBeenCalledWith({
			line: '',
			row: 2,
			col: 3,
			source: 'llm',
			text: 'ls -la',
			mode: 'append',
		});
	});

	it('offers a replacement for a comment line', async () => {
		const u = unit();
		u.ask.mockResolvedValue('du -ah | sort -rh | head');
		u.llm.onShell(prompt({ inputLine: '# biggest files' }));
		await elapse();
		expect(u.offer).toHaveBeenCalledWith(
			expect.objectContaining({
				line: '# biggest files',
				text: 'du -ah | sort -rh | head',
				mode: 'replace',
			}),
		);
	});

	it('offers only the remainder when the command extends the typed line', async () => {
		const u = unit();
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		expect(u.offer).toHaveBeenCalledWith(
			expect.objectContaining({ text: 'atus', mode: 'append', line: 'git st' }),
		);
	});

	it('offers nothing when the command does not start with the typed line', async () => {
		const u = unit();
		u.ask.mockResolvedValue('npm test');
		u.llm.onShell(prompt({ inputLine: 'git st' }));
		await elapse();
		expect(u.offer).not.toHaveBeenCalled();
	});
});

describe('llm suggest in the pane', () => {
	beforeEach(() => jest.useFakeTimers());
	afterEach(() => jest.useRealTimers());

	const makeTerm = () => {
		const state = { cursorX: 2, cursorY: 2, line: '$ ' };
		const decorations: {
			disposed: boolean;
			render: (el: HTMLElement) => void;
		}[] = [];
		const term = {
			cols: 80,
			buffer: {
				active: {
					get cursorX() {
						return state.cursorX;
					},
					get cursorY() {
						return state.cursorY;
					},
					baseY: 0,
					type: 'normal',
					getLine: () => ({
						translateToString: () => state.line.padEnd(80),
					}),
				},
			},
			options: { fontFamily: 'Menlo', fontSize: 13 },
			write: jest.fn((_data: string, cb?: () => void) => cb?.()),
			registerMarker: jest.fn(() => ({ dispose: jest.fn() })),
			registerDecoration: jest.fn(() => {
				const entry = {
					disposed: false,
					render: (_el: HTMLElement): void => undefined,
				};
				decorations.push(entry);
				return {
					dispose: () => {
						entry.disposed = true;
					},
					onRender: (cb: (el: HTMLElement) => void) => {
						entry.render = cb;
					},
				};
			}),
		};
		const ghost = () => {
			const live = decorations.filter((d) => !d.disposed);
			const el = document.createElement('div');
			live[0]?.render(el);
			return live.length ? el.textContent : null;
		};
		return { term, state, ghost };
	};

	const setup = (
		options: { ask?: jest.Mock; local?: boolean; line?: string } = {},
	) => {
		const t = makeTerm();
		const ask = options.ask ?? jest.fn().mockResolvedValue('git status');
		const paste = jest.fn();
		const suggestions = createSuggestions({
			term: t.term as unknown as SuggestTerm,
			isScrolled: () => false,
			isEnabled: () => true,
			handle: () => 'h1',
			local: () => options.local ?? true,
			llm: { ask, loadFlag: jest.fn().mockResolvedValue(true) },
		});
		const api = {
			ack: jest.fn().mockResolvedValue(undefined),
			input: jest.fn().mockResolvedValue(undefined),
			scroll: jest.fn().mockResolvedValue(undefined),
			detach: jest.fn().mockResolvedValue(undefined),
			openLink: jest.fn().mockResolvedValue(undefined),
		};
		const controller = createController({
			term: { write: jest.fn(), rows: 24 },
			api,
			view: {
				setHeader: jest.fn(),
				setScrollText: jest.fn(),
				setNotice: jest.fn(),
				showClosed: jest.fn(),
				hideClosed: jest.fn(),
				closeWindow: jest.fn(),
			},
			acceptSuggestion: (event) => suggestions.accept(event),
			paste,
		});
		const frame = (patch: Partial<ShellStateView>) => {
			suggestions.onShell(prompt(patch));
		};
		const right = () =>
			controller.handleKey({ key: 'ArrowRight', shiftKey: false });
		return { ...t, ask, api, paste, controller, suggestions, frame, right };
	};

	it('shows the ghost after the pause and Enter alone does not insert it', async () => {
		const s = setup();
		s.state.line = '$ git st';
		s.state.cursorX = 8;
		s.frame({ inputLine: 'git st' });
		await elapse();
		expect(s.ghost()).toBe('atus');
		expect(s.controller.handleKey({ key: 'Enter', shiftKey: false })).toBe(
			false,
		);
		await flush();
		expect(s.api.input).not.toHaveBeenCalled();
		expect(s.paste).not.toHaveBeenCalled();
	});

	it('keeps the offer across an identical shell frame', async () => {
		const s = setup();
		s.state.line = '$ git st';
		s.state.cursorX = 8;
		s.frame({ inputLine: 'git st' });
		await elapse();
		s.frame({ inputLine: 'git st' });
		await flush();
		expect(s.ghost()).toBe('atus');
	});

	it('accepts an append offer by writing only the remainder', async () => {
		const s = setup();
		s.state.line = '$ git st';
		s.state.cursorX = 8;
		s.frame({ inputLine: 'git st' });
		await elapse();
		expect(s.right()).toBe(true);
		await flush();
		expect(s.api.input).toHaveBeenCalledTimes(1);
		expect(s.api.input).toHaveBeenCalledWith('atus');
		expect(s.paste).not.toHaveBeenCalled();
	});

	it('replaces a comment line with Ctrl-U and then pastes the command', async () => {
		const s = setup({ ask: jest.fn().mockResolvedValue('ls -la') });
		s.state.line = '$ # list files';
		s.state.cursorX = 14;
		s.frame({ inputLine: '# list files' });
		await elapse();
		expect(s.ghost()).toBe(' → ls -la');
		expect(s.right()).toBe(true);
		await flush();
		expect(s.api.input.mock.calls).toEqual([['\x15']]);
		expect(s.paste).toHaveBeenCalledWith('ls -la');
	});

	it('never lets a control sequence from the suggestion reach the shell', async () => {
		const s = setup({ ask: jest.fn().mockResolvedValue('ls\r\nrm -rf x') });
		s.state.line = '$ # list files';
		s.state.cursorX = 14;
		s.frame({ inputLine: '# list files' });
		await elapse();
		expect(s.ghost()).toBeNull();
		expect(s.right()).toBe(false);
		await flush();
		expect(s.api.input).not.toHaveBeenCalled();
		expect(s.paste).not.toHaveBeenCalled();
	});

	it('never asks for a remote pane', async () => {
		const s = setup({ local: false });
		s.state.line = '$ git st';
		s.state.cursorX = 8;
		s.frame({ inputLine: 'git st' });
		await elapse();
		expect(s.ask).not.toHaveBeenCalled();
		expect(s.ghost()).toBeNull();
	});

	it('never shows or accepts a suggestion wider than the visible width', async () => {
		const s = setup({
			ask: jest.fn().mockResolvedValue('git st' + 'x'.repeat(30)),
		});
		s.term.cols = 20;
		s.state.line = '$ git st';
		s.state.cursorX = 8;
		s.frame({ inputLine: 'git st' });
		await elapse();
		expect(s.ghost()).toBeNull();
		expect(s.right()).toBe(false);
	});

	it('clears the offer when typing diverges', async () => {
		const s = setup();
		s.state.line = '$ git st';
		s.state.cursorX = 8;
		s.frame({ inputLine: 'git st' });
		await elapse();
		s.suggestions.onTyped('x');
		expect(s.ghost()).toBeNull();
	});
});
