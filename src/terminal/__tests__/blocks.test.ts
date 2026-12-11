import type { IMarker } from '@xterm/xterm';
import {
	createBlockTracker,
	formatBlocksForChat,
	formatDuration,
	isBlockNavKey,
	mergeViewportDelta,
	parseOsc133,
	selectBlocks,
	type BlockTerm,
} from '../blocks';

interface FakeMarker extends IMarker {
	line: number;
	isDisposed: boolean;
}

const makeFakeTerm = (rows = 10) => {
	let lines: { text: string; isWrapped?: boolean }[] = [];
	let baseY = 0;
	let cursorY = 0;
	let cursorX = 0;
	let bufType: 'normal' | 'alternate' = 'normal';
	let oscHandler: ((data: string) => boolean | Promise<boolean>) | null = null;
	let nextMarkerId = 1;
	const markers: FakeMarker[] = [];
	const scrolledTo: number[] = [];

	const term: BlockTerm = {
		rows,
		buffer: {
			active: {
				get type() {
					return bufType;
				},
				get baseY() {
					return baseY;
				},
				get cursorY() {
					return cursorY;
				},
				get cursorX() {
					return cursorX;
				},
				get length() {
					return lines.length;
				},
				getLine(y: number) {
					const row = lines[y];
					if (!row) return undefined;
					return {
						isWrapped: row.isWrapped ?? false,
						translateToString(trimRight?: boolean) {
							return trimRight ? row.text.trimEnd() : row.text;
						},
					};
				},
			},
		},
		registerMarker(cursorYOffset = 0) {
			const m: FakeMarker = {
				id: nextMarkerId++,
				line: baseY + cursorY + cursorYOffset,
				isDisposed: false,
				onDispose: () => ({ dispose: () => undefined }),
				dispose() {
					this.isDisposed = true;
				},
			};
			markers.push(m);
			return m;
		},
		scrollToLine(line: number) {
			scrolledTo.push(line);
		},
		parser: {
			registerOscHandler(ident, cb) {
				if (ident === 133) oscHandler = cb;
				return {
					dispose: () => {
						if (ident === 133) oscHandler = null;
					},
				};
			},
		},
	};

	return {
		term,
		markers,
		scrolledTo,
		setLines(
			next: (string | { text: string; isWrapped?: boolean })[],
			cy?: number,
			by = 0,
			cx = 0,
		) {
			lines = next.map((x) => (typeof x === 'string' ? { text: x } : x));
			baseY = by;
			cursorY = cy ?? Math.max(0, lines.length - 1 - by);
			cursorX = cx;
		},
		setAlt(alt: boolean) {
			bufType = alt ? 'alternate' : 'normal';
		},
		emitOsc133(data: string) {
			return oscHandler?.(data) ?? false;
		},
	};
};

describe('parseOsc133', () => {
	it('parses A/B/C/D with percent-encoded cwd and cmdline_url', () => {
		expect(
			parseOsc133('A;tmgr=abc;cwd=%2FUsers%2Fdev%2Fmy%20app;sugg=1'),
		).toEqual({
			kind: 'A',
			cwd: '/Users/dev/my app',
		});
		expect(parseOsc133('B;tmgr=abc')).toEqual({ kind: 'B' });
		expect(parseOsc133('C;tmgr=abc;cmdline_url=git%20status%20-s')).toEqual({
			kind: 'C',
			command: 'git status -s',
		});
		expect(parseOsc133('D;127;tmgr=abc')).toEqual({
			kind: 'D',
			exitCode: 127,
		});
		expect(parseOsc133('D;0')).toEqual({ kind: 'D', exitCode: 0 });
		expect(parseOsc133('X;unknown')).toBeNull();
	});
});

describe('createBlockTracker (direct OSC 133 + markers)', () => {
	it('extracts clean C..D output excluding prompt and command line, joining wrapped lines', () => {
		const fake = makeFakeTerm(20);
		let clock = 1000;
		const tracker = createBlockTracker({
			term: fake.term,
			now: () => clock,
		});

		fake.setLines(['user@host ~/repo $ '], 0);
		fake.emitOsc133('A;cwd=%2Frepo');
		fake.emitOsc133('B');

		fake.setLines(['user@host ~/repo $ npm test', ''], 1);
		fake.emitOsc133('C;cmdline_url=npm%20test');

		clock = 2450;
		fake.setLines(
			[
				'user@host ~/repo $ npm test',
				'FAIL src/foo.test.ts',
				{ text: '  Expected: 1, ', isWrapped: false },
				{ text: 'Received: 2', isWrapped: true },
				'user@host ~/repo $ ',
			],
			4,
		);
		fake.emitOsc133('D;1');

		expect(tracker.hasIntegration()).toBe(true);
		const blocks = tracker.blocks();
		expect(blocks).toHaveLength(1);
		expect(blocks[0].command).toBe('npm test');
		expect(blocks[0].cwd).toBe('/repo');
		expect(blocks[0].cwdChanged).toBe(true);
		expect(blocks[0].exitCode).toBe(1);
		expect(blocks[0].durationMs).toBe(1450);
		expect(blocks[0].status).toBe('done');
		expect(tracker.getOutput(blocks[0].id)).toBe(
			'FAIL src/foo.test.ts\n  Expected: 1, Received: 2',
		);

		expect(tracker.scrollToBlock(blocks[0].id)).toBe(0);
		expect(fake.scrolledTo).toEqual([0]);
		tracker.dispose();
	});

	it('extracts unterminated output when C and D occur on the same row', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['$ printf foo', ''], 1, 0, 0);
		fake.emitOsc133('C;cmdline_url=printf%20foo');

		fake.setLines(['$ printf foo', 'foo'], 1, 0, 3);
		fake.emitOsc133('D;0');

		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.getOutput(tracker.blocks()[0].id)).toBe('foo');
		tracker.dispose();
	});

	it('does not create duplicate blocks when both OSC 133 and ShellState report the same command', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term, now: () => 2000 });

		fake.setLines(['$ echo hi', ''], 1, 0, 0);
		fake.emitOsc133('C;cmdline_url=echo%20hi');
		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/repo',
			running: { command: 'echo hi', cwd: '/repo', startedMs: 1995 },
		});

		fake.setLines(['$ echo hi', 'hi', '$ '], 2, 0, 0);
		fake.emitOsc133('D;0');
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo hi',
				cwd: '/repo',
				exit: 0,
				startedMs: 1995,
				durationMs: 10,
			},
		});

		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.atPrompt()).toBe(true);
		tracker.dispose();
	});

	it('upgrades an active ShellState block in-place when OSC 133 C arrives after onShell(running)', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term, now: () => 2000 });

		fake.setLines(['$ echo ordered', ''], 1, 0, 0);
		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/repo',
			running: { command: 'echo ordered', cwd: '/repo', startedMs: 1995 },
		});
		fake.emitOsc133('C;cmdline_url=echo%20ordered');

		fake.setLines(['$ echo ordered', 'ordered', '$ '], 2, 0, 0);
		fake.emitOsc133('D;0');
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo ordered',
				cwd: '/repo',
				exit: 0,
				startedMs: 1995,
				durationMs: 10,
			},
		});

		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.getOutput(tracker.blocks()[0].id)).toBe('ordered');
		tracker.dispose();
	});

	it('joins wrapped lines in viewport capture without inserting false newlines', () => {
		const fake = makeFakeTerm(6);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['$ echo long', ''], 0);
		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/repo',
			running: { command: 'echo long', cwd: '/repo', startedMs: 10 },
		});

		fake.setLines(
			[
				'$ echo long',
				{ text: 'hello ', isWrapped: false },
				{ text: 'world', isWrapped: true },
				'$ ',
			],
			3,
		);
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo long',
				cwd: '/repo',
				exit: 0,
				startedMs: 10,
				durationMs: 5,
			},
		});

		expect(tracker.blocks()[0].output).toBe('hello world');
		tracker.dispose();
	});

	it('falls back cleanly with zero blocks when OSC 133 integration is absent', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });
		fake.setLines(['$ ls', 'file.txt', '$ '], 2);
		tracker.onShell({ integration: false, atPrompt: false });
		tracker.onWritten();

		expect(tracker.hasIntegration()).toBe(false);
		expect(tracker.blocks()).toHaveLength(0);
		tracker.dispose();
	});
});

describe('createBlockTracker (tmgr-runner ShellState + viewport scrollback:0)', () => {
	it('captures clean output across scrolled viewport frames without prompt or command', () => {
		const fake = makeFakeTerm(4);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['~/app $ seq 1 6', '', '', ''], 0);
		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/app',
			running: { command: 'seq 1 6', cwd: '/app', startedMs: 5000 },
		});

		fake.setLines(['~/app $ seq 1 6', '1', '2', '3'], 3);
		tracker.onWritten();

		// Viewport scrolled down as more output arrived
		fake.setLines(['2', '3', '4', '5'], 3);
		tracker.onWritten();

		fake.setLines(['4', '5', '6', '~/app $ '], 3);
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/app',
			last: {
				command: 'seq 1 6',
				cwd: '/app',
				exit: 0,
				startedMs: 5000,
				durationMs: 120,
			},
		});

		const blocks = tracker.blocks();
		expect(blocks).toHaveLength(1);
		expect(blocks[0].command).toBe('seq 1 6');
		expect(blocks[0].exitCode).toBe(0);
		expect(blocks[0].durationMs).toBe(120);
		expect(blocks[0].output).toBe('1\n2\n3\n4\n5\n6');
		expect(tracker.atPrompt()).toBe(true);
		tracker.dispose();
	});

	it('tracks cwdChanged only when cwd changes between blocks', () => {
		const fake = makeFakeTerm(6);
		const tracker = createBlockTracker({ term: fake.term });

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/a',
			last: { command: 'pwd', cwd: '/a', exit: 0, startedMs: 1, durationMs: 5 },
		});
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/a',
			last: { command: 'ls', cwd: '/a', exit: 0, startedMs: 2, durationMs: 5 },
		});
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/b',
			last: { command: 'pwd', cwd: '/b', exit: 0, startedMs: 3, durationMs: 5 },
		});

		expect(tracker.blocks().map((b) => b.cwdChanged)).toEqual([
			true,
			false,
			true,
		]);
		tracker.dispose();
	});

	it('marks alternate-screen TUI commands as interactive and never captures TUI frames', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term, now: () => 5000 });

		fake.setLines(['$ tmgr attach', ''], 1, 0, 0);
		fake.emitOsc133('C;cmdline_url=tmgr%20attach');

		// TUI enters alternate screen and draws full-screen frames
		fake.setAlt(true);
		tracker.onAltScreen(true);
		fake.setLines(['╭─ TMGR TUI ─╮', '│ status ok  │', '╰────────────╯'], 2);
		tracker.onWritten();

		// TUI exits alternate screen before OSC 133;D
		fake.setAlt(false);
		tracker.onAltScreen(false);
		fake.setLines(['$ tmgr attach', 'leftover normal line', '$ '], 2, 0, 0);
		fake.emitOsc133('D;0');

		const blocks = tracker.blocks();
		expect(blocks).toHaveLength(1);
		expect(blocks[0].command).toBe('tmgr attach');
		expect(blocks[0].interactive).toBe(true);
		expect(blocks[0].output).toBe('');
		expect(blocks[0].lineCount).toBe(0);
		expect(tracker.getOutput(blocks[0].id)).toBe('');

		const formatted = formatBlocksForChat([blocks[0]]);
		expect(formatted.markdown).toContain('_(interactive TUI session)_');

		// Subsequent normal command still captures clean output
		fake.setLines(['$ echo after', ''], 1, 0, 0);
		fake.emitOsc133('C;cmdline_url=echo%20after');
		fake.setLines(['$ echo after', 'after', '$ '], 2, 0, 0);
		fake.emitOsc133('D;0');

		const after = tracker.blocks()[1];
		expect(after.interactive).toBe(false);
		expect(tracker.getOutput(after.id)).toBe('after');
		tracker.dispose();
	});
});

describe('mergeViewportDelta', () => {
	it('stitches overlapping scrolled viewports cleanly', () => {
		const acc = mergeViewportDelta(
			['a', 'b'],
			['a', 'b', 'c'],
			['b', 'c', 'd', 'e'],
		);
		expect(acc).toEqual(['a', 'b', 'd', 'e']);
	});
});

describe('formatBlocksForChat', () => {
	it('formats multiple blocks, redacts secrets, and prepends debugging prompt when requested', () => {
		const authHeader = ['Authorization:', 'Bearer', 'sample_tok_123456'].join(
			' ',
		);
		const res = formatBlocksForChat(
			[
				{
					id: 'blk-1',
					command: `curl -H "${authHeader}" https://api.test`,
					cwd: '/repo',
					cwdChanged: true,
					startedAt: 1000,
					finishedAt: 2400,
					durationMs: 1400,
					exitCode: 22,
					status: 'done',
					output:
						'HTTP 401 Unauthorized\n' + ['API_KEY', 'sampleval123'].join('='),
					lineCount: 2,
					collapsed: false,
					promptMarker: null,
					commandMarker: null,
					outputStartMarker: null,
					outputEndMarker: null,
				},
			],
			{ askWhatsWrong: true },
		);

		expect(res.redactedCount).toBe(2);
		expect(res.truncated).toBe(false);
		expect(res.markdown).toContain(
			'Explain what went wrong and how to fix it.',
		);
		expect(res.markdown).toContain('Authorization: Bearer [REDACTED]');
		expect(res.markdown).toContain('API_KEY=[REDACTED]');
		expect(res.markdown).toContain('cwd: `/repo`');
		expect(res.markdown).toContain('exit: `22`');
		expect(res.markdown).toContain('duration: 1.4s');
	});

	it('redacts secrets in user-editable prompt and cwd and enforces total UTF-8 byte budget', () => {
		const tok = ['ghp', '1234567890abcdefghij1234567890'].join('_');
		const many = Array.from({ length: 100 }, (_, i) => ({
			id: `blk-${i}`,
			command: `cmd-${i}`,
			cwd: `/tmp/${tok}/proj`,
			cwdChanged: i === 0,
			startedAt: 1000 + i,
			finishedAt: 1010 + i,
			durationMs: 10,
			exitCode: 0,
			status: 'done' as const,
			output: '🔥'.repeat(400),
			lineCount: 1,
			collapsed: false,
			promptMarker: null,
			commandMarker: null,
			outputStartMarker: null,
			outputEndMarker: null,
		}));

		const res = formatBlocksForChat(many, {
			prompt: `Check why ${tok} failed`,
			maxPayloadBytes: 8_000,
		});
		expect(res.markdown).not.toContain(tok);
		expect(res.redactedCount).toBeGreaterThanOrEqual(101);
		expect(res.truncated).toBe(true);
		expect(new TextEncoder().encode(res.markdown).length).toBeLessThanOrEqual(
			8_000,
		);
	});
});

describe('selectBlocks & isBlockNavKey & formatDuration', () => {
	it('handles single click, Cmd+Click toggle, and Shift+Click range selection', () => {
		const ids = ['b1', 'b2', 'b3', 'b4'];
		const s1 = selectBlocks([], ids, 'b2', {}, null);
		expect(s1).toEqual({ selected: ['b2'], anchor: 'b2' });

		const s2 = selectBlocks(s1.selected, ids, 'b4', { shift: true }, s1.anchor);
		expect(s2).toEqual({ selected: ['b2', 'b3', 'b4'], anchor: 'b2' });

		const s3 = selectBlocks(s2.selected, ids, 'b3', { meta: true }, s2.anchor);
		expect(s3).toEqual({ selected: ['b2', 'b4'], anchor: 'b3' });

		const s4 = selectBlocks(['b1'], ids, 'b1', {}, 'b1');
		expect(s4).toEqual({ selected: [], anchor: null });
	});

	it('recognizes Cmd+Up/Down on macOS and Ctrl+Alt+Up/Down on non-Mac', () => {
		expect(isBlockNavKey({ key: 'ArrowUp', metaKey: true }, true)).toBe('up');
		expect(isBlockNavKey({ key: 'ArrowDown', metaKey: true }, true)).toBe(
			'down',
		);
		expect(
			isBlockNavKey({ key: 'ArrowUp', ctrlKey: true, altKey: true }, false),
		).toBe('up');
		expect(isBlockNavKey({ key: 'ArrowUp', metaKey: true }, false)).toBeNull();
		expect(
			isBlockNavKey({ key: 'ArrowUp', metaKey: true, shiftKey: true }, true),
		).toBeNull();
	});

	it('formats durations cleanly', () => {
		expect(formatDuration(0.4)).toBe('<1ms');
		expect(formatDuration(42)).toBe('42ms');
		expect(formatDuration(1400)).toBe('1.4s');
		expect(formatDuration(135000)).toBe('2m 15s');
		expect(formatDuration(null)).toBe('');
	});
});
