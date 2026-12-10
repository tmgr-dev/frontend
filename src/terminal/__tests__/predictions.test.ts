import type { AutocompleteEnv } from '../autocomplete';
import { createHistoryStore } from '../historyStore';
import { applyLocalPromptEdit, createPredictions } from '../predictions';
import type { ShellStateView } from '../types';

const env = (patch: Partial<AutocompleteEnv> = {}): AutocompleteEnv => ({
	cursorRow: 3,
	cursorCol: 10,
	cols: 100,
	altScreen: false,
	scrolled: false,
	enabled: true,
	...patch,
});

const shell = (patch: Partial<ShellStateView> = {}): ShellStateView => ({
	integration: true,
	atPrompt: true,
	cwd: '/work/app',
	inputLine: 'git st',
	...patch,
});

describe('createPredictions', () => {
	it('surfaces offline CLI specs immediately and merges shell_suggest + LLM', () => {
		const history = createHistoryStore({ load: () => null, save: () => {} });
		history.record({
			command: 'git status --short',
			cwd: '/work/app',
			exitCode: 0,
		});
		const p = createPredictions({ history });
		p.update(
			shell({
				inputLine: 'git st',
				suggest: {
					line: 'git st',
					completion: 'atus',
					source: 'git',
					row: 3,
					col: 10,
				},
			}),
		);
		p.offerLlm({
			line: 'git st',
			row: 3,
			col: 10,
			text: 'ash pop',
			source: 'llm',
			mode: 'append',
		});

		const st = p.state(env());
		expect(st.visible).toBe(true);
		// shell_suggest wins top spot and inherits spec description
		expect(st.items[0]).toMatchObject({
			source: 'git',
			insertText: 'atus',
			description: 'Git completion',
		});
		expect(st.items.some((i) => i.source === 'llm')).toBe(true);
		expect(st.items.some((i) => i.source === 'history')).toBe(true);
		expect(st.items.some((i) => i.source === 'spec')).toBe(true);
	});

	it('hides cleanly on nativeSuggest, altScreen, scrolled, disabled, or not atPrompt', () => {
		const p = createPredictions();
		p.update(shell({ inputLine: 'git st' }));
		expect(p.state(env()).visible).toBe(true);
		expect(p.state(env({ altScreen: true })).visible).toBe(false);
		expect(p.state(env({ scrolled: true })).visible).toBe(false);
		expect(p.state(env({ enabled: false })).visible).toBe(false);

		p.update(shell({ inputLine: 'git st', nativeSuggest: true }));
		expect(p.state(env()).visible).toBe(false);

		p.update(shell({ inputLine: 'git st', atPrompt: false }));
		expect(p.state(env()).visible).toBe(false);
	});

	it('handles Up/Down navigation, Tab accept, Enter only after navigation, and Esc dismiss', () => {
		const p = createPredictions();
		p.update(shell({ inputLine: 'git ' }));
		const initial = p.state(env());
		expect(initial.visible).toBe(true);
		expect(initial.items.length).toBeGreaterThan(2);

		// Enter before navigating passes through to shell
		expect(p.handleKey({ key: 'Enter' }, env())).toBeNull();

		// ArrowDown navigates and marks userNavigated
		expect(p.handleKey({ key: 'ArrowDown' }, env())).toEqual({
			kind: 'navigated',
		});
		expect(p.state(env()).selectedIndex).toBe(1);
		expect(p.state(env()).userNavigated).toBe(true);

		// Enter after navigating accepts the selected item
		const second = initial.items[1];
		expect(p.handleKey({ key: 'Enter' }, env())).toEqual({
			kind: 'accept',
			accepted: { mode: second.mode, text: second.insertText },
		});
		expect(p.state(env()).visible).toBe(false);

		// Typing a new line re-opens popup; Tab accepts immediately without prior navigation
		p.update(shell({ inputLine: 'git st' }));
		const first = p.state(env()).items[0];
		expect(p.handleKey({ key: 'Tab' }, env())).toEqual({
			kind: 'accept',
			accepted: { mode: first.mode, text: first.insertText },
		});

		// Escape dismisses until line changes
		p.update(shell({ inputLine: 'git c' }));
		expect(p.state(env()).visible).toBe(true);
		expect(p.handleKey({ key: 'Escape' }, env())).toEqual({
			kind: 'dismissed',
		});
		expect(p.state(env()).visible).toBe(false);
	});

	it('invalidates predictions on typed() and ignores delayed pre-keystroke shell frames', () => {
		const p = createPredictions();
		p.update(shell({ inputLine: 'git st' }));
		expect(p.state(env()).visible).toBe(true);

		// Typing a char before shell echoes must invalidate stale suffixes immediately
		p.typed('a');
		expect(p.state(env()).visible).toBe(false);
		expect(p.handleKey({ key: 'Tab' }, env())).toBeNull();

		// A delayed shell frame still reporting the old line must NOT reopen stale predictions
		p.update(shell({ inputLine: 'git st' }));
		expect(p.state(env()).visible).toBe(false);
		expect(p.handleKey({ key: 'Tab' }, env())).toBeNull();

		// Fresh shell state with the new line re-enables with updated suffix
		p.update(shell({ inputLine: 'git sta' }));
		expect(p.state(env()).visible).toBe(true);
		expect(p.state(env()).items[0].insertText).not.toBe('atus ');
	});

	it('mirrors local prompt edits synchronously for fast # ... + Enter', () => {
		let line = '';
		line = applyLocalPromptEdit(line, '# find big');
		line = applyLocalPromptEdit(line, ' files');
		expect(line).toBe('# find big files');
		line = applyLocalPromptEdit(line, '\x7f');
		expect(line).toBe('# find big file');
		line = applyLocalPromptEdit(line, '\x15');
		expect(line).toBe('');
	});

	it('does not open popup on empty line or # AI prompt', () => {
		const p = createPredictions();
		p.update(shell({ inputLine: '' }));
		expect(p.state(env()).visible).toBe(false);

		p.update(shell({ inputLine: '# list large files' }));
		expect(p.state(env()).visible).toBe(false);
	});
});
