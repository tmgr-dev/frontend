import type { AutocompleteEnv } from '../autocomplete';
import { createHistoryStore } from '../historyStore';
import {
	applyLocalPromptEdit,
	createPredictions,
	createPromptMirror,
} from '../predictions';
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

	it('stays stale across intermediate shell frames when multiple keystrokes are queued', () => {
		const p = createPredictions();
		p.update(shell({ inputLine: 'git s' }));
		expect(p.state(env()).visible).toBe(true);

		// Type 't' then 'a' before shell catches up
		p.typed('t');
		p.typed('a');
		expect(p.state(env()).visible).toBe(false);

		// Delayed pre-keystroke frame and intermediate 'git st' frame must stay stale
		p.update(shell({ inputLine: 'git s' }));
		expect(p.state(env()).visible).toBe(false);
		p.update(shell({ inputLine: 'git st' }));
		expect(p.state(env()).visible).toBe(false);
		expect(p.handleKey({ key: 'Tab' }, env())).toBeNull();

		// Authoritative 'git sta' frame re-enables with fresh suffix
		p.update(shell({ inputLine: 'git sta' }));
		expect(p.state(env()).visible).toBe(true);
		expect(p.state(env()).items[0].insertText).not.toBe('atus ');
	});

	it('mirrors local prompt edits, bracketed paste, and atomic replacements against delayed frames', () => {
		const mirror = createPromptMirror();
		mirror.onTyped('# find');
		mirror.onTyped('\x1b[200~ big files\x1b[201~');
		expect(mirror.value()).toBe('# find big files');

		// Delayed intermediate frame must not overwrite the local mirror
		mirror.onShell(shell({ inputLine: '# find' }));
		expect(mirror.value()).toBe('# find big files');

		// Atomic replacement updates mirror immediately and ignores stale '#' frame
		mirror.onReplace('find . -size +50M');
		mirror.onShell(shell({ inputLine: '# find big files' }));
		expect(mirror.value()).toBe('find . -size +50M');

		// Acknowledged shell frame reconciles cleanly
		mirror.onShell(shell({ inputLine: 'find . -size +50M' }));
		expect(mirror.value()).toBe('find . -size +50M');

		expect(applyLocalPromptEdit('abc', '\x7f')).toEqual({
			line: 'ab',
			tracked: true,
		});
		expect(applyLocalPromptEdit('abc', '\x05\x15')).toEqual({
			line: '',
			tracked: true,
		});
	});

	it('enters shell-authoritative mode after mid-line cursor movement (Left + Backspace)', () => {
		const mirror = createPromptMirror();
		mirror.onShell(shell({ inputLine: 'abc' }));
		expect(mirror.value()).toBe('abc');

		// Left arrow is an untracked control -> switches to shell-authoritative mode
		mirror.onTyped('\x1b[D');
		// Subsequent Backspace must NOT establish a wrong optimistic 'ab' expectation
		mirror.onTyped('\x7f');
		// Authoritative shell frame 'ac' must be accepted cleanly
		mirror.onShell(shell({ inputLine: 'ac' }));
		expect(mirror.value()).toBe('ac');

		// Further edits remain shell-authoritative until prompt finishes or is replaced
		mirror.onShell(shell({ inputLine: 'axc' }));
		expect(mirror.value()).toBe('axc');
	});

	it('reconciles atomic prompt replacement in predictions without sticking stale', () => {
		const p = createPredictions();
		p.update(shell({ inputLine: '# list pods' }));
		expect(p.state(env()).visible).toBe(false);

		p.replaced('kubectl get ');
		expect(p.state(env()).visible).toBe(false);

		// Delayed old frame must stay ignored
		p.update(shell({ inputLine: '# list pods' }));
		expect(p.state(env()).visible).toBe(false);

		// Authoritative replaced frame re-enables predictions immediately
		p.update(shell({ inputLine: 'kubectl get ' }));
		expect(p.state(env()).visible).toBe(true);
		expect(p.state(env()).items.some((i) => i.displayText === 'pods')).toBe(
			true,
		);

		// Programmatic append marks expected full line so partial echo frames stay stale
		p.replaced('kubectl get pods ');
		p.update(shell({ inputLine: 'kubectl get po' }));
		expect(p.state(env()).visible).toBe(false);
		p.update(shell({ inputLine: 'kubectl get pods ' }));
		expect(p.state(env()).visible).toBe(true);
	});

	it('stays blocked after mid-line cursor movement until prompt resets or full replacement occurs', () => {
		const p = createPredictions();
		p.update(shell({ inputLine: 'git t' }));
		p.typed('\x1b[D'); // Left arrow
		p.typed('s'); // Mid-line insert -> shell produces 'git st' with cursor before 't'
		p.update(shell({ inputLine: 'git st' }));
		expect(p.state(env()).visible).toBe(false);
		expect(p.handleKey({ key: 'Tab' }, env())).toBeNull();

		// Prompt cycle reset (atPrompt -> false then true) re-enables predictions cleanly
		p.update(shell({ atPrompt: false, inputLine: '' }));
		p.update(shell({ atPrompt: true, inputLine: 'git st' }));
		expect(p.state(env()).visible).toBe(true);
	});

	it('does not open popup on empty line or # AI prompt', () => {
		const p = createPredictions();
		p.update(shell({ inputLine: '' }));
		expect(p.state(env()).visible).toBe(false);

		p.update(shell({ inputLine: '# list large files' }));
		expect(p.state(env()).visible).toBe(false);
	});
});
