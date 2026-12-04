/** @jest-environment jsdom */
import {
	createAutocomplete,
	isSafeCompletion,
	loadAutocompleteFlag,
	saveAutocompleteFlag,
	type AutocompleteEnv,
} from '../autocomplete';
import type { ShellStateView } from '../types';

const env = (patch: Partial<AutocompleteEnv> = {}): AutocompleteEnv => ({
	cursorRow: 2,
	cursorCol: 5,
	cols: 80,
	altScreen: false,
	scrolled: false,
	enabled: true,
	...patch,
});

const shell = (patch: Partial<ShellStateView> = {}): ShellStateView => ({
	integration: true,
	atPrompt: true,
	inputLine: 'git',
	suggest: {
		line: 'git',
		completion: ' status',
		source: 'history',
		row: 2,
		col: 5,
	},
	...patch,
});

const armed = () => {
	const ac = createAutocomplete();
	ac.update(shell());
	expect(ac.visible(env())).toEqual({ row: 2, col: 5, text: ' status' });
	return ac;
};

describe('isSafeCompletion', () => {
	it.each([
		'a\r',
		'a\n',
		'a\u001b[31m',
		'a\tb',
		'a\u007f',
		'a\u0085',
		'a\u2028',
		'a\u202e',
		'a\u200b',
		'a\u2800',
		'a\u3164',
		'a\u115f',
		'a\u1160',
		'a\uffa0',
		'a\u{e0041}',
		'a\u{e007f}',
		'',
		'a'.repeat(257),
	])('rejects %j', (text) => {
		expect(isSafeCompletion(text)).toBe(false);
	});

	it('accepts plain text including unicode and spaces', () => {
		expect(isSafeCompletion(' status --short')).toBe(true);
		expect(isSafeCompletion('ünï')).toBe(true);
		expect(isSafeCompletion('a'.repeat(256))).toBe(true);
	});
});

describe('autocomplete state', () => {
	it('shows a fresh suggestion only when the xterm cursor matches the runner cell', () => {
		const ac = createAutocomplete();
		ac.update(shell());
		expect(ac.visible(env({ cursorCol: 6 }))).toBeNull();
		expect(ac.visible(env())).toBeNull();
		ac.update(shell());
		expect(ac.visible(env({ cursorRow: 3 }))).toBeNull();
	});

	it('does not judge a candidate before the pending writes settled', () => {
		const ac = createAutocomplete();
		ac.update(shell());
		expect(ac.visible(env({ cursorCol: 1 }), false)).toBeNull();
		expect(ac.visible(env())).not.toBeNull();
	});

	it.each([
		['not at prompt', shell({ atPrompt: false })],
		['no integration', shell({ integration: false })],
		['native suggestions', shell({ nativeSuggest: true })],
		['line mismatch', shell({ inputLine: 'gi' })],
		[
			'control chars in completion',
			shell({
				suggest: {
					line: 'git',
					completion: ' x\r',
					source: 'history',
					row: 2,
					col: 5,
				},
			}),
		],
		[
			'empty completion',
			shell({
				suggest: {
					line: 'git',
					completion: '',
					source: 'path',
					row: 2,
					col: 5,
				},
			}),
		],
	])('never shows for %s', (_name, state) => {
		const ac = createAutocomplete();
		ac.update(state);
		expect(ac.visible(env())).toBeNull();
	});

	it.each([
		['alt screen', { altScreen: true }],
		['scrolled back', { scrolled: true }],
		['setting off', { enabled: false }],
	])('hides for %s and stays hidden until the next push', (_name, patch) => {
		const ac = armed();
		expect(ac.visible(env(patch))).toBeNull();
		expect(ac.visible(env())).toBeNull();
	});

	it('hides when the cursor moves away', () => {
		const ac = armed();
		expect(ac.visible(env({ cursorCol: 9 }))).toBeNull();
		expect(ac.visible(env())).toBeNull();
	});

	it('keeps the ghost clipped out at the last column', () => {
		const ac = createAutocomplete();
		ac.update(shell());
		expect(ac.visible(env({ cols: 6 }))).toBeNull();
	});

	it('a new push without a suggestion clears the ghost', () => {
		const ac = armed();
		ac.update(shell({ suggest: undefined }));
		expect(ac.visible(env())).toBeNull();
	});
});

describe('autocomplete typing', () => {
	it('shortens locally when the typed char equals the first completion char', () => {
		const ac = armed();
		ac.typed(' ');
		expect(ac.visible(env())).toEqual({ row: 2, col: 6, text: 'status' });
		expect(ac.visible(env({ cursorCol: 6 }))).toEqual({
			row: 2,
			col: 6,
			text: 'status',
		});
	});

	it('hides on a different char, multi-char data, backspace and escape sequences', () => {
		for (const data of ['x', ' s', '\u007f', '\u001b[C', '\r']) {
			const ac = armed();
			ac.typed(data);
			expect(ac.visible(env())).toBeNull();
		}
	});

	it('hides when the last char was typed', () => {
		const ac = createAutocomplete();
		ac.update(
			shell({
				suggest: {
					line: 'git',
					completion: 's',
					source: 'history',
					row: 2,
					col: 5,
				},
			}),
		);
		ac.visible(env());
		ac.typed('s');
		expect(ac.visible(env())).toBeNull();
	});
});

describe('llm offers are never wider than what is shown', () => {
	const offer = (
		text: string,
		cols?: number,
		mode: 'append' | 'replace' = 'append',
	) => ({
		line: 'git',
		row: 2,
		col: 5,
		text,
		source: 'llm' as const,
		mode,
		cols,
	});
	const ready = () => {
		const ac = createAutocomplete();
		ac.update({ integration: true, atPrompt: true, inputLine: 'git' });
		return ac;
	};

	it('refuses an offer wider than cols - 1 - col', () => {
		const ac = ready();
		ac.offer(offer('x'.repeat(10), 15));
		expect(ac.visible(env({ cols: 15 }))).toBeNull();
		ac.offer(offer('x'.repeat(9), 15));
		expect(ac.visible(env({ cols: 15 }))?.text).toBe('x'.repeat(9));
	});

	it('counts the replace arrow in the shown width', () => {
		const ac = ready();
		ac.offer(offer('x'.repeat(8), 15, 'replace'));
		expect(ac.visible(env({ cols: 15 }))).toBeNull();
	});

	it('hides an offer that no longer fits after the terminal narrows', () => {
		const ac = ready();
		ac.offer(offer('x'.repeat(9), 80));
		expect(ac.visible(env({ cols: 80 }))).not.toBeNull();
		expect(ac.visible(env({ cols: 12 }))).toBeNull();
	});
});

describe('autocomplete accept', () => {
	const right = { key: 'ArrowRight' };

	it('returns exactly the completion for a plain ArrowRight', () => {
		const ac = armed();
		expect(ac.accept(right, env())).toEqual({
			mode: 'append',
			text: ' status',
		});
		expect(ac.accept(right, env())).toBeNull();
	});

	it.each([
		['shift', { shiftKey: true }],
		['alt', { altKey: true }],
		['ctrl', { ctrlKey: true }],
		['meta', { metaKey: true }],
	])('ignores ArrowRight with %s', (_name, mods) => {
		const ac = armed();
		expect(ac.accept({ ...right, ...mods }, env())).toBeNull();
		expect(ac.accept(right, env())).toEqual({
			mode: 'append',
			text: ' status',
		});
	});

	it('ignores ArrowRight while an IME is composing', () => {
		const ac = armed();
		expect(ac.accept({ ...right, isComposing: true }, env())).toBeNull();
		expect(ac.accept(right, env())).toEqual({
			mode: 'append',
			text: ' status',
		});
	});

	it('ignores other keys', () => {
		const ac = armed();
		expect(ac.accept({ key: 'Tab' }, env())).toBeNull();
		expect(ac.accept({ key: 'ArrowLeft' }, env())).toBeNull();
	});

	it('refuses while a locally shortened char has not been echoed yet', () => {
		const ac = armed();
		ac.typed(' ');
		expect(ac.accept(right, env({ cursorCol: 5 }))).toBeNull();
	});

	it('refuses a stale cursor and an unsafe state', () => {
		for (const patch of [
			{ cursorCol: 4 },
			{ cursorRow: 1 },
			{ altScreen: true },
			{ scrolled: true },
			{ enabled: false },
		]) {
			const ac = armed();
			expect(ac.accept(right, env(patch))).toBeNull();
		}
	});
});

describe('autocomplete flag', () => {
	beforeEach(() => localStorage.clear());

	it('defaults to on and persists the choice', () => {
		expect(loadAutocompleteFlag()).toBe(true);
		saveAutocompleteFlag(false);
		expect(localStorage.getItem('tmgr.terminal.autocomplete')).toBe('0');
		expect(loadAutocompleteFlag()).toBe(false);
		saveAutocompleteFlag(true);
		expect(loadAutocompleteFlag()).toBe(true);
	});
});
