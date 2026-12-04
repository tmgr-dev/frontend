/** @jest-environment jsdom */
jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
import { createController } from '@/runner-terminal/controller';
import { createSuggestions, type SuggestTerm } from '../suggestions';
import type { ShellStateView } from '../types';

const makeTerm = () => {
	const state = { cursorX: 5, cursorY: 2, type: 'normal', cols: 80 };
	const decorations: {
		opts: { x?: number; width?: number };
		disposed: boolean;
		render: (el: HTMLElement) => void;
	}[] = [];
	const term = {
		get cols() {
			return state.cols;
		},
		buffer: {
			active: {
				get cursorX() {
					return state.cursorX;
				},
				get cursorY() {
					return state.cursorY;
				},
				get type() {
					return state.type;
				},
			},
		},
		options: { fontFamily: 'Menlo', fontSize: 13 },
		write: jest.fn((_data: string, cb?: () => void) => cb?.()),
		registerMarker: jest.fn(() => ({ dispose: jest.fn() })),
		registerDecoration: jest.fn((opts: { x?: number; width?: number }) => {
			const entry = {
				opts,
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
	const live = () => decorations.filter((d) => !d.disposed);
	const text = () => {
		const el = document.createElement('div');
		live()[0]?.render(el);
		return el.textContent;
	};
	return { term, state, decorations, live, text };
};

const frame = (patch: Partial<ShellStateView> = {}): ShellStateView => ({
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

const setup = (scrolled = false) => {
	const t = makeTerm();
	const flags = { scrolled, enabled: true };
	const suggestions = createSuggestions({
		term: t.term as unknown as SuggestTerm,
		isScrolled: () => flags.scrolled,
		isEnabled: () => flags.enabled,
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
	});
	const key = (init: Record<string, unknown>) =>
		controller.handleKey({ key: 'ArrowRight', shiftKey: false, ...init });
	return { ...t, suggestions, api, controller, flags, key };
};

describe('terminal suggestions', () => {
	it('draws a ghost for a suggest frame at the cursor cell', () => {
		const s = setup();
		s.suggestions.onShell(frame());
		expect(s.live()).toHaveLength(1);
		expect(s.live()[0].opts).toMatchObject({ x: 5, width: 7 });
		expect(s.text()).toBe(' status');
	});

	it('ArrowRight writes exactly the completion through onInput and swallows the key', async () => {
		const s = setup();
		s.suggestions.onShell(frame());
		expect(s.key({})).toBe(true);
		await Promise.resolve();
		expect(s.api.input).toHaveBeenCalledTimes(1);
		expect(s.api.input).toHaveBeenCalledWith(' status');
		expect(s.api.input.mock.calls[0][0]).not.toMatch(/[\r\n\u001b]/);
		expect(s.live()).toHaveLength(0);
		expect(s.key({})).toBe(false);
	});

	it('leaves ArrowRight alone without a ghost and with modifiers', () => {
		const s = setup();
		expect(s.key({})).toBe(false);
		s.suggestions.onShell(frame());
		for (const mod of ['shiftKey', 'altKey', 'ctrlKey', 'metaKey']) {
			expect(s.key({ [mod]: true })).toBe(false);
		}
		expect(s.api.input).not.toHaveBeenCalled();
		expect(s.live()).toHaveLength(1);
	});

	it('keeps the existing scroll keys working', () => {
		const s = setup();
		s.controller.handleFrame({ type: 'scroll', offset: 0, max: 100 });
		expect(s.controller.handleKey({ key: 'PageUp', shiftKey: true })).toBe(
			true,
		);
		expect(s.api.scroll).toHaveBeenCalled();
		expect(s.controller.handleKey({ key: 'PageUp', shiftKey: false })).toBe(
			false,
		);
	});

	it('never draws or accepts an unsafe completion', () => {
		const s = setup();
		s.suggestions.onShell(
			frame({
				suggest: {
					line: 'git',
					completion: ' x\r',
					source: 'history',
					row: 2,
					col: 5,
				},
			}),
		);
		expect(s.live()).toHaveLength(0);
		expect(s.key({})).toBe(false);
	});

	it('hides a stale ghost when the cursor is somewhere else', () => {
		const s = setup();
		s.state.cursorX = 6;
		s.suggestions.onShell(frame());
		expect(s.live()).toHaveLength(0);
		expect(s.key({})).toBe(false);
	});

	it('hides when the cursor moves after the ghost was drawn', () => {
		const s = setup();
		s.suggestions.onShell(frame());
		s.state.cursorX = 8;
		s.suggestions.onWritten();
		expect(s.live()).toHaveLength(0);
		expect(s.key({})).toBe(false);
	});

	it('hides for alt screen, scrolled back and nativeSuggest', () => {
		const alt = setup();
		alt.state.type = 'alternate';
		alt.suggestions.onShell(frame());
		expect(alt.live()).toHaveLength(0);
		expect(alt.key({})).toBe(false);

		const scrolled = setup(true);
		scrolled.suggestions.onShell(frame());
		expect(scrolled.live()).toHaveLength(0);
		expect(scrolled.key({})).toBe(false);

		const native = setup();
		native.suggestions.onShell(frame({ nativeSuggest: true }));
		expect(native.live()).toHaveLength(0);
		expect(native.key({})).toBe(false);
	});

	it('hides when scrolled back or disabled after being shown', () => {
		const s = setup();
		s.suggestions.onShell(frame());
		s.flags.scrolled = true;
		s.suggestions.onWritten();
		expect(s.live()).toHaveLength(0);

		const off = setup();
		off.suggestions.onShell(frame());
		off.flags.enabled = false;
		off.suggestions.onWritten();
		expect(off.live()).toHaveLength(0);
		expect(off.key({})).toBe(false);
	});

	it('hides when the prompt is left', () => {
		const s = setup();
		s.suggestions.onShell(frame());
		s.suggestions.onShell(frame({ atPrompt: false }));
		expect(s.live()).toHaveLength(0);
	});

	it('clips the ghost one column before the right edge', () => {
		const s = setup();
		s.state.cols = 10;
		s.suggestions.onShell(frame());
		expect(s.live()[0].opts).toMatchObject({ x: 5, width: 4 });
		expect(s.text()).toBe(' sta');
		s.state.cols = 6;
		s.suggestions.onShell(frame());
		expect(s.live()).toHaveLength(0);
	});

	it('shortens on a matching char and hides on a different one', () => {
		const s = setup();
		s.suggestions.onShell(frame());
		s.suggestions.onTyped(' ');
		expect(s.text()).toBe('status');
		expect(s.live()[0].opts).toMatchObject({ x: 6 });
		s.state.cursorX = 6;
		s.suggestions.onWritten();
		expect(s.key({})).toBe(true);
		expect(s.api.input).toHaveBeenCalledWith('status');

		const other = setup();
		other.suggestions.onShell(frame());
		other.suggestions.onTyped('x');
		expect(other.live()).toHaveLength(0);
	});

	it('does not touch the Enter path', () => {
		const s = setup();
		s.suggestions.onShell(frame());
		expect(s.key({ key: 'Enter' })).toBe(false);
		s.suggestions.onTyped('\r');
		expect(s.live()).toHaveLength(0);
		s.controller.onInput('\r');
		expect(s.api.input).toHaveBeenCalledWith('\r');
	});

	it('removes the ghost on dispose', () => {
		const s = setup();
		s.suggestions.onShell(frame());
		s.suggestions.dispose();
		expect(s.live()).toHaveLength(0);
	});
});
