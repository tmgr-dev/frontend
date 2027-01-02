import type { IMarker } from '@xterm/xterm';
import {
	ansiPaletteToCss,
	createBlockTracker,
	formatBlocksForChat,
	formatDuration,
	isBlockNavKey,
	mergeViewportDelta,
	parseOsc133,
	selectBlocks,
	type BlockBufferCell,
	type BlockTerm,
} from '../blocks';

interface FakeCellSpec {
	ch: string;
	width?: number;
	fgPalette?: number;
	bgPalette?: number;
	fgRgb?: number;
	bgRgb?: number;
	bold?: boolean;
	dim?: boolean;
	italic?: boolean;
	underline?: boolean;
	inverse?: boolean;
	strikethrough?: boolean;
}

const makeFakeCell = (spec: FakeCellSpec): BlockBufferCell => ({
	getWidth: () => spec.width ?? 1,
	getChars: () => spec.ch,
	getFgColor: () => spec.fgRgb ?? spec.fgPalette ?? 0,
	getBgColor: () => spec.bgRgb ?? spec.bgPalette ?? 0,
	isFgRGB: () => spec.fgRgb !== undefined,
	isBgRGB: () => spec.bgRgb !== undefined,
	isFgPalette: () => spec.fgPalette !== undefined,
	isBgPalette: () => spec.bgPalette !== undefined,
	isFgDefault: () => spec.fgRgb === undefined && spec.fgPalette === undefined,
	isBgDefault: () => spec.bgRgb === undefined && spec.bgPalette === undefined,
	isBold: () => (spec.bold ? 1 : 0),
	isDim: () => (spec.dim ? 1 : 0),
	isItalic: () => (spec.italic ? 1 : 0),
	isUnderline: () => (spec.underline ? 1 : 0),
	isInverse: () => (spec.inverse ? 1 : 0),
	isStrikethrough: () => (spec.strikethrough ? 1 : 0),
});

interface FakeRowSpec {
	text: string;
	isWrapped?: boolean;
	cells?: FakeCellSpec[];
}

interface FakeMarker extends IMarker {
	line: number;
	isDisposed: boolean;
}

const makeFakeTerm = (rows = 10) => {
	let lines: FakeRowSpec[] = [];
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
					if (row.cells) {
						const built = row.cells.map(makeFakeCell);
						return {
							isWrapped: row.isWrapped ?? false,
							length: built.length,
							getCell(x: number) {
								return built[x];
							},
							translateToString(
								trimRight?: boolean,
								startColumn?: number,
								endColumn?: number,
							) {
								const sliced =
									startColumn !== undefined || endColumn !== undefined
										? row.text.slice(startColumn ?? 0, endColumn)
										: row.text;
								return trimRight ? sliced.trimEnd() : sliced;
							},
						};
					}
					return {
						isWrapped: row.isWrapped ?? false,
						translateToString(
							trimRight?: boolean,
							startColumn?: number,
							endColumn?: number,
						) {
							const sliced =
								startColumn !== undefined || endColumn !== undefined
									? row.text.slice(startColumn ?? 0, endColumn)
									: row.text;
							return trimRight ? sliced.trimEnd() : sliced;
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
		setLines(next: (string | FakeRowSpec)[], cy?: number, by = 0, cx = 0) {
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

	it('captures output for fast <1ms commands when onShell(last) arrives without onShell(running) and ScreenPush flushes asynchronously', () => {
		const fake = makeFakeTerm(8);
		let changes = 0;
		const tracker = createBlockTracker({
			term: fake.term,
			onChange: () => {
				changes += 1;
			},
		});

		// Idle at prompt before command
		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		// Fast <1ms command finishes via onShell(last) before xterm.write parses ScreenPush
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'echo WARP_MODE_WORKS',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 1000,
				durationMs: 0,
			},
		});
		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.blocks()[0].output).toBe('');

		// Now xterm finishes parsing the queued ScreenPush frame
		const changesBefore = changes;
		fake.setLines(
			[
				'admin@Mac ~ % echo WARP_MODE_WORKS',
				'WARP_MODE_WORKS',
				'admin@Mac ~ % ',
			],
			2,
		);
		tracker.onWritten();

		expect(changes).toBeGreaterThan(changesBefore);
		expect(tracker.blocks()[0].output).toBe('WARP_MODE_WORKS');
		expect(tracker.blocks()[0].lineCount).toBe(1);

		// Subsequent typing at prompt must not leak into the settled block
		fake.setLines(
			[
				'admin@Mac ~ % echo WARP_MODE_WORKS',
				'WARP_MODE_WORKS',
				'admin@Mac ~ % ls',
			],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('WARP_MODE_WORKS');
		tracker.dispose();
	});

	it('captures output when onShell(last) arrives without onShell(running) after ScreenPush already parsed', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		// ScreenPush parsed AND onWritten() ran BEFORE onShell(last)
		fake.setLines(
			[
				'admin@Mac ~ % ls /nonexistent-dir',
				'ls: /nonexistent-dir: No such file or directory',
				'admin@Mac ~ % ',
			],
			2,
		);
		tracker.onWritten();
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'ls /nonexistent-dir',
				cwd: '/Users/admin',
				exit: 1,
				startedMs: 2000,
				durationMs: 2,
			},
		});

		const block = tracker.blocks()[0];
		expect(block.exitCode).toBe(1);
		expect(block.output).toBe(
			'ls: /nonexistent-dir: No such file or directory',
		);
		expect(block.lineCount).toBe(1);
		tracker.dispose();
	});

	it('captures clean delta on a full scrolled viewport where the bottom prompt line was overwritten by command', () => {
		const fake = makeFakeTerm(5);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['old-1', 'old-2', 'old-3', 'old-4', 'admin@Mac ~ % '], 4);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/Users/admin',
			running: { command: 'echo fresh', cwd: '/Users/admin', startedMs: 3000 },
		});

		fake.setLines(
			['old-3', 'old-4', 'admin@Mac ~ % echo fresh', 'fresh', 'admin@Mac ~ % '],
			4,
		);
		tracker.onWritten();
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'echo fresh',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 3000,
				durationMs: 1,
			},
		});

		expect(tracker.blocks()[0].output).toBe('fresh');
		tracker.dispose();
	});

	it('extracts colored ANSI spans into outputLines while keeping plain text for output and getOutput', () => {
		const fake = makeFakeTerm(6);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['$ '], 0);
		tracker.onWritten();

		const coloredLine = 'drwxr-xr-x Desktop';
		const cells: FakeCellSpec[] = [
			...'drwxr-xr-x '.split('').map((ch) => ({ ch })),
			...'Desktop'.split('').map((ch) => ({ ch, fgPalette: 4, bold: true })),
			{ ch: ' ' },
			{ ch: ' ' },
		];

		fake.setLines(['$ ls -laG', { text: coloredLine, cells }, '$ '], 2);
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'ls -laG',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 4000,
				durationMs: 4,
			},
		});

		const block = tracker.blocks()[0];
		expect(block.output).toBe('drwxr-xr-x Desktop');
		expect(tracker.getOutput(block.id)).toBe('drwxr-xr-x Desktop');
		expect(block.outputLines).toEqual([
			{
				text: 'drwxr-xr-x Desktop',
				spans: [
					{ text: 'drwxr-xr-x ' },
					{ text: 'Desktop', fg: 'var(--tm-ansi-4)', bold: true },
				],
			},
		]);
		expect(ansiPaletteToCss(196)).toBe('#ff0000');
		expect(ansiPaletteToCss(232)).toBe('#080808');
		tracker.dispose();
	});

	it('captures multi-chunk command echo, stdout chunks, and prompt delivered across separate onWritten() calls after onShell(last)', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		// ShellState(last) arrives before ScreenPush frames flush
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'printf "line1\\nline2\\n"',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 5000,
				durationMs: 1,
			},
		});

		// Chunk 1: command echo only
		fake.setLines(['admin@Mac ~ % printf "line1\\nline2\\n"'], 0);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('');

		// Chunk 2: first stdout line (cursor sits on line1 — must NOT be stripped as prompt!)
		fake.setLines(['admin@Mac ~ % printf "line1\\nline2\\n"', 'line1'], 1);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('line1');

		// Chunk 3: second stdout line (must still append, not settle early!)
		fake.setLines(
			['admin@Mac ~ % printf "line1\\nline2\\n"', 'line1', 'line2'],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('line1\nline2');

		// Chunk 4: final prompt arrives and settles the block
		fake.setLines(
			[
				'admin@Mac ~ % printf "line1\\nline2\\n"',
				'line1',
				'line2',
				'admin@Mac ~ % ',
			],
			3,
		);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('line1\nline2');

		// Subsequent typing at prompt does not leak into settled block
		fake.setLines(
			[
				'admin@Mac ~ % printf "line1\\nline2\\n"',
				'line1',
				'line2',
				'admin@Mac ~ % next-cmd',
			],
			3,
		);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('line1\nline2');
		tracker.dispose();
	});

	it('preserves pending tail output for command A when command B starts before A flushes', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		// Command A finishes before xterm parses its ScreenPush
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'echo A',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 6000,
				durationMs: 0,
			},
		});

		// Command B starts while A's output is still queued in xterm
		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/Users/admin',
			running: {
				command: 'echo B',
				cwd: '/Users/admin',
				startedMs: 6010,
			},
		});

		// Combined ScreenPush flushes both A and B
		fake.setLines(
			[
				'admin@Mac ~ % echo A',
				'A',
				'admin@Mac ~ % echo B',
				'B',
				'admin@Mac ~ % ',
			],
			4,
		);
		tracker.onWritten();
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'echo B',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 6010,
				durationMs: 1,
			},
		});

		expect(tracker.blocks()).toHaveLength(2);
		expect(tracker.blocks()[0].output).toBe('A');
		expect(tracker.blocks()[1].output).toBe('B');
		tracker.dispose();
	});

	it('marks a fallback onShell(last) block as interactive when alt-screen entered and exited beforehand', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		// TUI enters and exits alt-screen before onShell(last) arrives without onShell(running)
		fake.setAlt(true);
		tracker.onAltScreen(true);
		fake.setLines(['top - 12:00:00'], 0);
		tracker.onWritten();
		fake.setAlt(false);
		tracker.onAltScreen(false);
		fake.setLines(['admin@Mac ~ % top', 'admin@Mac ~ % '], 1);

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'top',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 7000,
				durationMs: 500,
			},
		});

		const block = tracker.blocks()[0];
		expect(block.interactive).toBe(true);
		expect(block.output).toBe('');
		expect(block.outputLines).toEqual([]);
		tracker.dispose();
	});

	it('reconciles an ordered queue of multiple pending tails when A and B both finish before xterm flushes', () => {
		const fake = makeFakeTerm(12);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'echo first',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 8000,
				durationMs: 0,
			},
		});
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'make test',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 8010,
				durationMs: 0,
			},
		});

		// Note: A's output includes "$ make test" and "100%" (neither should split or strip as prompt!)
		fake.setLines(
			[
				'admin@Mac ~ % echo first',
				'cost $ make test',
				'100%',
				'admin@Mac ~ % make test',
				'PASS',
				'admin@Mac ~ % ',
			],
			5,
		);
		tracker.onWritten();

		expect(tracker.blocks()).toHaveLength(2);
		expect(tracker.blocks()[0].output).toBe('cost $ make test\n100%');
		expect(tracker.blocks()[1].output).toBe('PASS');
		tracker.dispose();
	});

	it('updates trailing rows in-place for pending tails and supports custom prompts like λ without corrupting on typed $', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['dev λ '], 0);
		tracker.onWritten();

		// User types a command ending in $ while idle — must NOT overwrite lastPromptText
		fake.setLines(['dev λ echo $'], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'echo $',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 8200,
				durationMs: 0,
			},
		});

		// Pending tail receives partial row "he" then in-place growth to "hello", then prompt "dev λ "
		fake.setLines(['dev λ echo $', 'he'], 1);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('he');

		fake.setLines(['dev λ echo $', 'hello'], 1);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('hello');

		fake.setLines(['dev λ echo $', 'hello', 'dev λ '], 2);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('hello');

		// Typing after settled must not leak or corrupt lastPromptText for the next command
		fake.setLines(['dev λ echo $', 'hello', 'dev λ next'], 2);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('hello');

		// Second command after pending-tail settlement still strips "dev λ " cleanly
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'next',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 8300,
				durationMs: 1,
			},
		});
		fake.setLines(['dev λ echo $', 'hello', 'dev λ next', 'ok', 'dev λ '], 4);
		tracker.onWritten();
		expect(tracker.blocks()).toHaveLength(2);
		expect(tracker.blocks()[1].output).toBe('ok');
		tracker.dispose();
	});

	it('preserves lastPromptText when user types before onShell(running) and updates trailing rows in-place', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		// User types command at prompt before Enter / onShell(running)
		fake.setLines(['admin@Mac ~ % printf hello'], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/Users/admin',
			running: {
				command: 'printf hello',
				cwd: '/Users/admin',
				startedMs: 8500,
			},
		});

		// Partial row grows in-place: "hel" -> "hello"
		fake.setLines(['admin@Mac ~ % printf hello', 'hel'], 1);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('hel');

		fake.setLines(['admin@Mac ~ % printf hello', 'hello'], 1);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('hello');

		fake.setLines(['admin@Mac ~ % printf hello', 'hello', 'admin@Mac ~ % '], 2);
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'printf hello',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 8500,
				durationMs: 10,
			},
		});

		expect(tracker.blocks()[0].output).toBe('hello');
		tracker.dispose();
	});

	it('preserves pending primary-buffer tail for command A across command B alternate-screen TUI', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'echo before-tui',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 9000,
				durationMs: 0,
			},
		});

		// Command B enters and exits alt-screen before A's primary write is observed
		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/Users/admin',
			running: {
				command: 'top',
				cwd: '/Users/admin',
				startedMs: 9010,
			},
		});
		fake.setAlt(true);
		tracker.onAltScreen(true);
		fake.setLines(['top - 12:00:00'], 0);
		tracker.onWritten();

		fake.setAlt(false);
		tracker.onAltScreen(false);
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'top',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 9010,
				durationMs: 500,
			},
		});

		fake.setLines(
			[
				'admin@Mac ~ % echo before-tui',
				'before-tui',
				'admin@Mac ~ % top',
				'admin@Mac ~ % ',
			],
			3,
		);
		tracker.onWritten();

		expect(tracker.blocks()).toHaveLength(2);
		expect(tracker.blocks()[0].output).toBe('before-tui');
		expect(tracker.blocks()[1].interactive).toBe(true);
		expect(tracker.blocks()[1].output).toBe('');

		// Third command C after A reconciled across B's alt-screen still settles cleanly
		fake.setLines(
			[
				'admin@Mac ~ % echo before-tui',
				'before-tui',
				'admin@Mac ~ % top',
				'admin@Mac ~ % echo after-tui',
			],
			3,
		);
		tracker.onWritten();
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'echo after-tui',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 9020,
				durationMs: 1,
			},
		});
		fake.setLines(
			['admin@Mac ~ % echo after-tui', 'after-tui', 'admin@Mac ~ % '],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()).toHaveLength(3);
		expect(tracker.blocks()[2].output).toBe('after-tui');
		tracker.dispose();
	});

	it('settles dynamic prompts (timestamps/git branch) and strips same-line non-newline output+prompt', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac (main) 12:00 % '], 0);
		tracker.onWritten();

		// Command 1 finishes with a dynamic prompt (timestamp changed, same cwd)
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'echo first',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 10000,
				durationMs: 1,
			},
		});
		fake.setLines(
			[
				'admin@Mac (main) 12:00 % echo first',
				'first',
				'admin@Mac (main) 12:01 % ',
			],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('first');

		// User types next command — must NOT leak into settled block 1
		fake.setLines(
			[
				'admin@Mac (main) 12:00 % echo first',
				'first',
				'admin@Mac (main) 12:01 % printf hello',
			],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('first');

		// Command 2 produces non-newline output followed directly by a DYNAMIC prompt on the same line
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'printf hello',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 10010,
				durationMs: 1,
			},
		});
		fake.setLines(
			[
				'admin@Mac (main) 12:00 % echo first',
				'first',
				'admin@Mac (main) 12:01 % printf hello',
				'helloadmin@Mac (main) 12:02 % ',
			],
			3,
		);
		tracker.onWritten();

		expect(tracker.blocks()).toHaveLength(2);
		expect(tracker.blocks()[1].output).toBe('hello');
		tracker.dispose();
	});

	it('splits same-line non-newline output + queued next command echo between pending tails', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'printf hello',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 11000,
				durationMs: 0,
			},
		});
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'echo B',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 11010,
				durationMs: 0,
			},
		});

		fake.setLines(
			[
				'admin@Mac ~ % printf hello',
				'helloadmin@Mac ~ % echo B',
				'B',
				'admin@Mac ~ % ',
			],
			3,
		);
		tracker.onWritten();

		expect(tracker.blocks()).toHaveLength(2);
		expect(tracker.blocks()[0].output).toBe('hello');
		expect(tracker.blocks()[1].output).toBe('B');

		// Subsequent typing at the prompt must NOT leak into settled block B
		fake.setLines(
			[
				'admin@Mac ~ % printf hello',
				'helloadmin@Mac ~ % echo B',
				'B',
				'admin@Mac ~ % next',
			],
			3,
		);
		tracker.onWritten();
		expect(tracker.blocks()[1].output).toBe('B');
		tracker.dispose();
	});

	it('settles leading-timestamp dynamic prompts and refreshes ANSI styling when identical text is repainted', () => {
		const fake = makeFakeTerm(10);
		let notifications = 0;
		const tracker = createBlockTracker({
			term: fake.term,
			onChange: () => {
				notifications += 1;
			},
		});

		fake.setLines(['12:00 ~/repo % '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/repo',
			running: { command: 'run-check', cwd: '/repo', startedMs: 12000 },
		});

		// First frame: unstyled "FAIL"
		fake.setLines(
			[
				'12:00 ~/repo % run-check',
				{
					text: 'FAIL',
					cells: 'FAIL'.split('').map((ch) => ({ ch })),
				},
			],
			1,
		);
		tracker.onWritten();
		expect(tracker.blocks()[0].outputLines?.[0].spans).toEqual([
			{ text: 'FAIL' },
		]);

		// Second frame: identical text "FAIL" repainted in red + bold
		const notifyBefore = notifications;
		fake.setLines(
			[
				'12:00 ~/repo % run-check',
				{
					text: 'FAIL',
					cells: 'FAIL'
						.split('')
						.map((ch) => ({ ch, fgPalette: 1, bold: true })),
				},
			],
			1,
		);
		tracker.onWritten();
		expect(notifications).toBeGreaterThan(notifyBefore);
		expect(tracker.blocks()[0].outputLines?.[0].spans).toEqual([
			{ text: 'FAIL', fg: 'var(--tm-ansi-1)', bold: true },
		]);

		// Command finishes with leading-timestamp prompt changing 12:00 -> 12:01
		fake.setLines(
			[
				'12:00 ~/repo % run-check',
				{
					text: 'FAIL',
					cells: 'FAIL'
						.split('')
						.map((ch) => ({ ch, fgPalette: 1, bold: true })),
				},
				'12:01 ~/repo % ',
			],
			2,
		);
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'run-check',
				cwd: '/repo',
				exit: 1,
				startedMs: 12000,
				durationMs: 25,
			},
		});

		expect(tracker.blocks()[0].output).toBe('FAIL');
		expect(tracker.blocks()[0].outputLines?.[0].spans).toEqual([
			{ text: 'FAIL', fg: 'var(--tm-ansi-1)', bold: true },
		]);
		tracker.dispose();
	});

	it('keeps long output blocks expanded by default and only collapses via explicit toggleCollapse', () => {
		const fake = makeFakeTerm(80);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		const manyLines = Array.from({ length: 60 }, (_, i) => `line-${i + 1}`);
		fake.setLines(
			['admin@Mac ~ % seq 1 60', ...manyLines, 'admin@Mac ~ % '],
			61,
		);
		tracker.onWritten();
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'seq 1 60',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 13000,
				durationMs: 4,
			},
		});

		const block = tracker.blocks()[0];
		expect(block.lineCount).toBe(60);
		expect(block.collapsed).toBe(false);

		tracker.toggleCollapse(block.id);
		expect(tracker.blocks()[0].collapsed).toBe(true);
		tracker.dispose();
	});

	it('claims pre-shell scrolled output when command echo scrolled out and preserves same-line output before leading-timestamp prompt', () => {
		const fake = makeFakeTerm(4);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['12:00 ~/repo % '], 0);
		tracker.onWritten();

		// Command outputs more than a full viewport and onWritten() runs before onShell(last);
		// the command echo has already scrolled out of the 4-row viewport, and row 3 has
		// same-line output "hello" directly before leading-timestamp prompt "12:01 ~/repo % ".
		fake.setLines(['out-2', 'out-3', 'out-4', 'hello12:01 ~/repo % '], 3);
		tracker.onWritten();
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'big-cmd',
				cwd: '/repo',
				exit: 0,
				startedMs: 14000,
				durationMs: 3,
			},
		});

		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.blocks()[0].output).toBe('out-2\nout-3\nout-4\nhello');
		tracker.dispose();
	});

	it('repartitions already-captured pending tail when B arrives late and handles single-char prompts like "$ "', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['$ '], 0);
		tracker.onWritten();

		// A finishes pending; onWritten() delivers BOTH A (no newline) and B before B's metadata arrives
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'printf hello',
				cwd: '/repo',
				exit: 0,
				startedMs: 15000,
				durationMs: 0,
			},
		});
		fake.setLines(['$ printf hello', 'hello$ echo B', 'B', '$ '], 3);
		tracker.onWritten();

		// Now delayed metadata for B arrives with no further viewport change
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo B',
				cwd: '/repo',
				exit: 0,
				startedMs: 15010,
				durationMs: 1,
			},
		});

		expect(tracker.blocks()).toHaveLength(2);
		expect(tracker.blocks()[0].output).toBe('hello');
		expect(tracker.blocks()[1].output).toBe('B');

		// Subsequent typing at the prompt must NOT leak into settled block B
		fake.setLines(['$ printf hello', 'hello$ echo B', 'B', '$ next'], 3);
		tracker.onWritten();
		expect(tracker.blocks()[1].output).toBe('B');
		tracker.dispose();
	});

	it('recognizes Bash attached-sigil prompts when cd changes user@host:~$ to user@host:/tmp$', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['user@host:~$ '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/tmp',
			last: {
				command: 'cd /tmp && pwd',
				cwd: '/tmp',
				exit: 0,
				startedMs: 16000,
				durationMs: 2,
			},
		});
		fake.setLines(
			['user@host:~$ cd /tmp && pwd', '/tmp', 'user@host:/tmp$ '],
			2,
		);
		tracker.onWritten();

		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.blocks()[0].output).toBe('/tmp');

		// Typing next command must not leak into settled block
		fake.setLines(
			['user@host:~$ cd /tmp && pwd', '/tmp', 'user@host:/tmp$ ls'],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('/tmp');
		tracker.dispose();
	});

	it('does not falsely strip output resembling anchor+sigil before the real prompt arrives', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % '], 0);
		tracker.onWritten();

		// Establish same cwd so cwdChanged is false on the next command
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'true',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 17000,
				durationMs: 0,
			},
		});
		fake.setLines(['admin@Mac ~ % true', 'admin@Mac ~ % '], 1);
		tracker.onWritten();

		// Now printf 'admin@Mac status %%' finishes before the prompt write arrives
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: "printf 'admin@Mac status %%'",
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 17010,
				durationMs: 0,
			},
		});

		// Chunk 1: output line "admin@Mac status %" arrives before real prompt
		fake.setLines(
			["admin@Mac ~ % printf 'admin@Mac status %%'", 'admin@Mac status %'],
			1,
		);
		tracker.onWritten();
		expect(tracker.blocks()[1].output).toBe('admin@Mac status %');

		// Chunk 2: real prompt arrives on next line and settles cleanly
		fake.setLines(
			[
				"admin@Mac ~ % printf 'admin@Mac status %%'",
				'admin@Mac status %',
				'admin@Mac ~ % ',
			],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()[1].output).toBe('admin@Mac status %');

		// Even when cwd changes (cd /tmp), output "admin@Mac status %" must NOT be misclassified as /tmp prompt
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/tmp',
			last: {
				command: "cd /tmp; printf 'admin@Mac status %%\\n'",
				cwd: '/tmp',
				exit: 0,
				startedMs: 17020,
				durationMs: 1,
			},
		});
		fake.setLines(
			[
				"admin@Mac ~ % cd /tmp; printf 'admin@Mac status %%\\n'",
				'admin@Mac status %',
			],
			1,
		);
		tracker.onWritten();
		expect(tracker.blocks()[2].output).toBe('admin@Mac status %');

		fake.setLines(
			[
				"admin@Mac ~ % cd /tmp; printf 'admin@Mac status %%\\n'",
				'admin@Mac status %',
				'admin@Mac /tmp % ',
			],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()[2].output).toBe('admin@Mac status %');

		// Changing to a directory containing spaces settles cleanly and does not leak subsequent typing
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/tmp/My Project',
			last: {
				command: 'cd "/tmp/My Project" && pwd',
				cwd: '/tmp/My Project',
				exit: 0,
				startedMs: 17030,
				durationMs: 1,
			},
		});
		fake.setLines(
			[
				'admin@Mac /tmp % cd "/tmp/My Project" && pwd',
				'/tmp/My Project',
				'admin@Mac /tmp/My Project % ',
			],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()[3].output).toBe('/tmp/My Project');

		fake.setLines(
			[
				'admin@Mac /tmp % cd "/tmp/My Project" && pwd',
				'/tmp/My Project',
				'admin@Mac /tmp/My Project % ls',
			],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()[3].output).toBe('/tmp/My Project');
		tracker.dispose();
	});

	it('retains stdout identical to prompt "$ " across fragmented onWritten() calls until real prompt arrives', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['$ '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "printf '$ '",
				cwd: '/repo',
				exit: 0,
				startedMs: 18000,
				durationMs: 0,
			},
		});

		// Fragment 1: command echo + stdout "$ " (looks like prompt, must NOT permanently settle yet)
		fake.setLines(["$ printf '$ '", '$ '], 1);
		tracker.onWritten();

		// Fragment 2: real prompt "$ " arrives on next line -> stdout "$ " is preserved!
		fake.setLines(["$ printf '$ '", '$ ', '$ '], 2);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('$');

		// Subsequent typing at the real prompt does not leak
		fake.setLines(["$ printf '$ '", '$ ', '$ ls'], 2);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('$');
		tracker.dispose();
	});

	it('preserves "$ " stdout when B metadata arrives before real prompt and splits queued commands across cwd change', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });

		// Case 1: A outputs "$ " then B's metadata arrives BEFORE the real prompt + B's output flush
		fake.setLines(['$ '], 0);
		tracker.onWritten();
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "printf '$ '",
				cwd: '/repo',
				exit: 0,
				startedMs: 19000,
				durationMs: 0,
			},
		});
		fake.setLines(["$ printf '$ '", '$ '], 1);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo B',
				cwd: '/repo',
				exit: 0,
				startedMs: 19010,
				durationMs: 0,
			},
		});
		fake.setLines(["$ printf '$ '", '$ ', '$ echo B', 'B', '$ '], 4);
		tracker.onWritten();

		expect(tracker.blocks()).toHaveLength(2);
		expect(tracker.blocks()[0].output).toBe('$');
		expect(tracker.blocks()[1].output).toBe('B');
		tracker.dispose();

		// Case 2: Queued A (cd /tmp) + B (pwd) flush together with Bash prompt changing user@host:~$ -> user@host:/tmp$
		const fake2 = makeFakeTerm(10);
		const tracker2 = createBlockTracker({ term: fake2.term });
		fake2.setLines(['user@host:~$ '], 0);
		tracker2.onWritten();

		tracker2.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/tmp',
			last: {
				command: 'cd /tmp',
				cwd: '/tmp',
				exit: 0,
				startedMs: 20000,
				durationMs: 0,
			},
		});
		tracker2.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/tmp',
			last: {
				command: 'pwd',
				cwd: '/tmp',
				exit: 0,
				startedMs: 20010,
				durationMs: 0,
			},
		});

		fake2.setLines(
			[
				'user@host:~$ cd /tmp',
				'user@host:/tmp$ pwd',
				'/tmp',
				'user@host:/tmp$ ',
			],
			3,
		);
		tracker2.onWritten();

		expect(tracker2.blocks()).toHaveLength(2);
		expect(tracker2.blocks()[0].output).toBe('');
		expect(tracker2.blocks()[1].output).toBe('/tmp');
		tracker2.dispose();

		// Case 3: A changes cwd and B's echo+output render BEFORE B's delayed metadata and BEFORE final prompt
		const fake3 = makeFakeTerm(10);
		const tracker3 = createBlockTracker({ term: fake3.term });
		fake3.setLines(['user@host:~$ '], 0);
		tracker3.onWritten();

		tracker3.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/tmp',
			last: {
				command: 'cd /tmp',
				cwd: '/tmp',
				exit: 0,
				startedMs: 21000,
				durationMs: 0,
			},
		});
		fake3.setLines(['user@host:~$ cd /tmp', 'user@host:/tmp$ pwd', '/tmp'], 2);
		tracker3.onWritten();

		// Delayed B metadata arrives with no final prompt yet
		tracker3.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/tmp',
			running: {
				command: 'pwd',
				cwd: '/tmp',
				startedMs: 21010,
			},
		});
		fake3.setLines(
			[
				'user@host:~$ cd /tmp',
				'user@host:/tmp$ pwd',
				'/tmp',
				'user@host:/tmp$ ',
			],
			3,
		);
		tracker3.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/tmp',
			last: {
				command: 'pwd',
				cwd: '/tmp',
				exit: 0,
				startedMs: 21010,
				durationMs: 2,
			},
		});

		expect(tracker3.blocks()).toHaveLength(2);
		expect(tracker3.blocks()[0].output).toBe('');
		expect(tracker3.blocks()[1].output).toBe('/tmp');
		tracker3.dispose();

		// Case 4: Pending candidate -> user types secret -> Ctrl-C with stty -echoctl (no "^C" rendered)
		// Fails closed: unexecuted typed input is discarded and never leaks into A's output.
		const fake4 = makeFakeTerm(8);
		const tracker4 = createBlockTracker({ term: fake4.term });
		fake4.setLines(['$ '], 0);
		tracker4.onWritten();

		tracker4.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo ok',
				cwd: '/repo',
				exit: 0,
				startedMs: 22000,
				durationMs: 0,
			},
		});
		fake4.setLines(['$ echo ok', 'ok', '$ '], 2);
		tracker4.onWritten();
		fake4.setLines(['$ echo ok', 'ok', '$ secret'], 2);
		tracker4.onWritten();
		// Fresh prompt arrives without literal "^C" (stty -echoctl)
		fake4.setLines(['$ echo ok', 'ok', '$ secret', '$ '], 3);
		tracker4.onWritten();

		expect(tracker4.blocks()).toHaveLength(1);
		expect(tracker4.blocks()[0].output).toBe('ok');
		tracker4.dispose();

		// Case 5: No initial bare-prompt onWritten() — first observed frame already has "$ command"
		const fake5 = makeFakeTerm(8);
		const tracker5 = createBlockTracker({ term: fake5.term });
		fake5.setLines(['$ echo first'], 0);
		tracker5.onWritten();
		tracker5.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo first',
				cwd: '/repo',
				exit: 0,
				startedMs: 23000,
				durationMs: 1,
			},
		});
		fake5.setLines(['$ echo first', 'first', '$ '], 2);
		tracker5.onWritten();

		expect(tracker5.blocks()).toHaveLength(1);
		expect(tracker5.blocks()[0].output).toBe('first');
		tracker5.dispose();

		// Case 6: Prompt-shaped stdout parsed BEFORE onShell(last), then real prompt arrives later
		const fake6 = makeFakeTerm(8);
		const tracker6 = createBlockTracker({ term: fake6.term });
		fake6.setLines(['$ '], 0);
		tracker6.onWritten();
		fake6.setLines(["$ printf '$ '", '$ '], 1);
		tracker6.onWritten();
		tracker6.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "printf '$ '",
				cwd: '/repo',
				exit: 0,
				startedMs: 24000,
				durationMs: 0,
			},
		});
		fake6.setLines(["$ printf '$ '", '$ ', '$ '], 2);
		tracker6.onWritten();

		expect(tracker6.blocks()).toHaveLength(1);
		expect(tracker6.blocks()[0].output).toBe('$');
		tracker6.dispose();

		// Case 7: Full-frame startup race — very first onWritten() already contains
		// command echo, output, and trailing prompt, followed by onShell(last) with no further write
		const fake7 = makeFakeTerm(8);
		const tracker7 = createBlockTracker({ term: fake7.term });
		fake7.setLines(['$ echo FIRST', 'FIRST', '$ '], 2);
		tracker7.onWritten();
		tracker7.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo FIRST',
				cwd: '/repo',
				exit: 0,
				startedMs: 25000,
				durationMs: 1,
			},
		});

		expect(tracker7.blocks()).toHaveLength(1);
		expect(tracker7.blocks()[0].output).toBe('FIRST');
		tracker7.dispose();

		// Case 8: Common "$ " prompt — A outputs text containing "$ echo B" before real "$ echo B"
		// Pending-tail splitting prefers column-0 prompt match over embedded suffix match.
		const fake8 = makeFakeTerm(10);
		const tracker8 = createBlockTracker({ term: fake8.term });
		fake8.setLines(['$ '], 0);
		tracker8.onWritten();

		tracker8.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo "cost $ echo B"',
				cwd: '/repo',
				exit: 0,
				startedMs: 26000,
				durationMs: 1,
			},
		});
		tracker8.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo B',
				cwd: '/repo',
				exit: 0,
				startedMs: 26010,
				durationMs: 1,
			},
		});
		fake8.setLines(
			['$ echo "cost $ echo B"', 'cost $ echo B', '$ echo B', 'B', '$ '],
			4,
		);
		tracker8.onWritten();

		expect(tracker8.blocks()).toHaveLength(2);
		expect(tracker8.blocks()[0].output).toBe('cost $ echo B');
		expect(tracker8.blocks()[1].output).toBe('B');
		tracker8.dispose();

		// Case 9: Two consecutive identical commands ("echo hi", "echo hi") complete
		// before ScreenPush flushes — A's own echo must not be treated as B's boundary.
		const fake9 = makeFakeTerm(10);
		const tracker9 = createBlockTracker({ term: fake9.term });
		fake9.setLines(['$ '], 0);
		tracker9.onWritten();

		tracker9.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo hi',
				cwd: '/repo',
				exit: 0,
				startedMs: 27000,
				durationMs: 1,
			},
		});
		tracker9.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo hi',
				cwd: '/repo',
				exit: 0,
				startedMs: 27010,
				durationMs: 1,
			},
		});
		fake9.setLines(['$ echo hi', 'hi', '$ echo hi', 'hi', '$ '], 4);
		tracker9.onWritten();

		expect(tracker9.blocks()).toHaveLength(2);
		expect(tracker9.blocks()[0].output).toBe('hi');
		expect(tracker9.blocks()[1].output).toBe('hi');
		tracker9.dispose();

		// Case 9b: Same identical-command pair when ScreenPush flushes between A and B
		// (repartitionPreviousFor path on pendingTails)
		const fake9b = makeFakeTerm(10);
		const tracker9b = createBlockTracker({ term: fake9b.term });
		fake9b.setLines(['$ '], 0);
		tracker9b.onWritten();

		tracker9b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo hi',
				cwd: '/repo',
				exit: 0,
				startedMs: 28000,
				durationMs: 1,
			},
		});
		fake9b.setLines(['$ echo hi', 'hi', '$ echo hi', 'hi'], 3);
		tracker9b.onWritten();
		tracker9b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo hi',
				cwd: '/repo',
				exit: 0,
				startedMs: 28010,
				durationMs: 1,
			},
		});
		fake9b.setLines(['$ echo hi', 'hi', '$ echo hi', 'hi', '$ '], 4);
		tracker9b.onWritten();

		expect(tracker9b.blocks()).toHaveLength(2);
		expect(tracker9b.blocks()[0].output).toBe('hi');
		expect(tracker9b.blocks()[1].output).toBe('hi');
		tracker9b.dispose();

		// Case 10: Idle canceled secret before a scrolled-off command (no command echo in unclaimedLines)
		// Must segment by verified prompt epochs and never leak the canceled secret into the block.
		const fake10 = makeFakeTerm(6);
		const tracker10 = createBlockTracker({ term: fake10.term });
		fake10.setLines(['$ '], 0);
		tracker10.onWritten();
		fake10.setLines(['$ my-secret^C'], 0);
		tracker10.onWritten();
		fake10.setLines(['$ my-secret^C', '$ '], 1);
		tracker10.onWritten();
		// Command echo scrolled off before onShell arrives
		fake10.setLines(['out-4', 'out-5', 'out-6', '$ '], 3);
		tracker10.onWritten();
		tracker10.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'seq 1 6',
				cwd: '/repo',
				exit: 0,
				startedMs: 29000,
				durationMs: 2,
			},
		});

		expect(tracker10.blocks()).toHaveLength(1);
		expect(tracker10.blocks()[0].output).not.toContain('my-secret');
		expect(tracker10.blocks()[0].output).toBe('out-4\nout-5\nout-6');
		tracker10.dispose();

		// Case 11: Fragmented prompt-shaped non-newline output (printf '$ ') where
		// real prompt is appended on the SAME row ("$ " -> "$ $ ").
		const fake11 = makeFakeTerm(8);
		const tracker11 = createBlockTracker({ term: fake11.term });
		fake11.setLines(['$ '], 0);
		tracker11.onWritten();
		tracker11.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "printf '$ '",
				cwd: '/repo',
				exit: 0,
				startedMs: 30000,
				durationMs: 0,
			},
		});
		// Frame 1: stdout "$ " arrives without trailing newline
		fake11.setLines(["$ printf '$ '", '$ '], 1);
		tracker11.onWritten();
		// Frame 2: real prompt "$ " is appended on the SAME row ("$ $ ")
		fake11.setLines(["$ printf '$ '", '$ $ '], 1);
		tracker11.onWritten();

		expect(tracker11.blocks()).toHaveLength(1);
		expect(tracker11.blocks()[0].output).toBe('$ ');
		tracker11.dispose();

		// Case 12: Candidate prompt -> typed B -> B output/prompt -> delayed onShell(last)
		// Post-tentative delta must be preserved in unclaimedLines so B recovers its output.
		const fake12 = makeFakeTerm(10);
		const tracker12 = createBlockTracker({ term: fake12.term });
		fake12.setLines(['$ '], 0);
		tracker12.onWritten();
		tracker12.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 31000,
				durationMs: 0,
			},
		});
		// A finishes and shows candidate prompt
		fake12.setLines(['$ echo A', 'A', '$ '], 2);
		tracker12.onWritten();
		// User types B on the candidate prompt row (stored as tentativeTyped)
		fake12.setLines(['$ echo A', 'A', '$ echo B'], 2);
		tracker12.onWritten();
		// B executes and renders stdout + prompt BEFORE B's onShell(last) arrives
		fake12.setLines(['$ echo A', 'A', '$ echo B', 'B', '$ '], 4);
		tracker12.onWritten();
		// Delayed ShellState for B arrives
		tracker12.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo B',
				cwd: '/repo',
				exit: 0,
				startedMs: 31010,
				durationMs: 1,
			},
		});

		expect(tracker12.blocks()).toHaveLength(2);
		expect(tracker12.blocks()[0].output).toBe('A');
		expect(tracker12.blocks()[1].output).toBe('B');
		tracker12.dispose();

		// Case 13: Delayed onShell(last) with visible command boundary after user
		// types and cancels "$ API_TOKEN=secret^C" (and stty -echoctl without ^C).
		const fake13 = makeFakeTerm(10);
		const tracker13 = createBlockTracker({ term: fake13.term });
		fake13.setLines(['$ '], 0);
		tracker13.onWritten();
		// A renders completely before its onShell(last) arrives
		fake13.setLines(['$ echo A', 'A', '$ '], 2);
		tracker13.onWritten();
		// User types a secret and cancels with Ctrl-C
		fake13.setLines(['$ echo A', 'A', '$ API_TOKEN=secret'], 2);
		tracker13.onWritten();
		fake13.setLines(['$ echo A', 'A', '$ API_TOKEN=secret^C'], 2);
		tracker13.onWritten();
		fake13.setLines(['$ echo A', 'A', '$ API_TOKEN=secret^C', '$ '], 3);
		tracker13.onWritten();
		// Now A's delayed onShell(last) arrives
		tracker13.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 32000,
				durationMs: 1,
			},
		});

		expect(tracker13.blocks()).toHaveLength(1);
		expect(tracker13.blocks()[0].output).toBe('A');
		expect(tracker13.blocks()[0].output).not.toContain('API_TOKEN');
		tracker13.dispose();

		// Case 13b: Same scenario when A is active (running) and user types + cancels
		// secret before A's onShell(last) arrives
		const fake13b = makeFakeTerm(10);
		const tracker13b = createBlockTracker({ term: fake13b.term });
		fake13b.setLines(['$ '], 0);
		tracker13b.onWritten();
		tracker13b.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/repo',
			running: { command: 'echo A', cwd: '/repo', startedMs: 33000 },
		});
		fake13b.setLines(['$ echo A', 'A', '$ '], 2);
		tracker13b.onWritten();
		fake13b.setLines(['$ echo A', 'A', '$ API_TOKEN=secret'], 2);
		tracker13b.onWritten();
		fake13b.setLines(['$ echo A', 'A', '$ API_TOKEN=secret', '$ '], 3);
		tracker13b.onWritten();
		tracker13b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 33000,
				durationMs: 2,
			},
		});

		expect(tracker13b.blocks()).toHaveLength(1);
		expect(tracker13b.blocks()[0].output).toBe('A');
		expect(tracker13b.blocks()[0].output).not.toContain('API_TOKEN');
		tracker13b.dispose();

		// Case 14: Batched single-frame active capture with stty -echoctl (no "^C")
		const fake14 = makeFakeTerm(10);
		const tracker14 = createBlockTracker({ term: fake14.term });
		fake14.setLines(['$ '], 0);
		tracker14.onWritten();
		tracker14.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/repo',
			running: { command: 'echo A', cwd: '/repo', startedMs: 34000 },
		});
		// Prompt, typed secret, Ctrl-C (stty -echoctl), and fresh prompt all coalesced
		fake14.setLines(['$ echo A', 'A', '$ API_TOKEN=secret', '$ '], 3);
		tracker14.onWritten();
		tracker14.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 34000,
				durationMs: 2,
			},
		});

		expect(tracker14.blocks()).toHaveLength(1);
		expect(tracker14.blocks()[0].output).toBe('A');
		expect(tracker14.blocks()[0].output).not.toContain('API_TOKEN');
		tracker14.dispose();

		// Case 14b: Batched single-frame pending-tail capture with stty -echoctl (no "^C")
		const fake14b = makeFakeTerm(10);
		const tracker14b = createBlockTracker({ term: fake14b.term });
		fake14b.setLines(['$ '], 0);
		tracker14b.onWritten();
		tracker14b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 35000,
				durationMs: 1,
			},
		});
		fake14b.setLines(['$ echo A', 'A', '$ API_TOKEN=secret', '$ '], 3);
		tracker14b.onWritten();

		expect(tracker14b.blocks()).toHaveLength(1);
		expect(tracker14b.blocks()[0].output).toBe('A');
		expect(tracker14b.blocks()[0].output).not.toContain('API_TOKEN');

		// Case 15: Follow-on large-output command B after Case 14b settles A's tail —
		// B's echo scrolls off before onWritten(), yet B's output must NOT bleed into A.
		fake14b.setLines(['line-4', 'line-5', 'line-6', '$ '], 3);
		tracker14b.onWritten();
		tracker14b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'seq 1 6',
				cwd: '/repo',
				exit: 0,
				startedMs: 35050,
				durationMs: 3,
			},
		});

		expect(tracker14b.blocks()).toHaveLength(2);
		expect(tracker14b.blocks()[0].output).toBe('A');
		expect(tracker14b.blocks()[1].output).toBe('line-4\nline-5\nline-6');
		tracker14b.dispose();

		// Case 16: Batched delayed metadata for A and B with literal "$ secret^C"
		// between them — A stays clean and B's output after the fresh prompt is preserved.
		const fake16 = makeFakeTerm(10);
		const tracker16 = createBlockTracker({ term: fake16.term });
		fake16.setLines(['$ '], 0);
		tracker16.onWritten();
		fake16.setLines(
			['$ echo A', 'A', '$ secret^C', '$ ', '$ echo B', 'B', '$ '],
			6,
		);
		tracker16.onWritten();
		tracker16.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 36000,
				durationMs: 1,
			},
		});
		tracker16.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo B',
				cwd: '/repo',
				exit: 0,
				startedMs: 36010,
				durationMs: 1,
			},
		});

		expect(tracker16.blocks()).toHaveLength(2);
		expect(tracker16.blocks()[0].output).toBe('A');
		expect(tracker16.blocks()[0].output).not.toContain('secret');
		expect(tracker16.blocks()[1].output).toBe('B');
		tracker16.dispose();

		// Case 17: Single batched frame contains A's echo, output, and currently typed
		// secret ("$ API_TOKEN=secret") without an intervening bare-prompt frame.
		const fake17 = makeFakeTerm(10);
		const tracker17 = createBlockTracker({ term: fake17.term });
		fake17.setLines(['$ '], 0);
		tracker17.onWritten();
		fake17.setLines(['$ echo A', 'A', '$ API_TOKEN=secret'], 2);
		tracker17.onWritten();
		tracker17.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 37000,
				durationMs: 1,
			},
		});

		expect(tracker17.blocks()).toHaveLength(1);
		expect(tracker17.blocks()[0].output).toBe('A');
		expect(tracker17.blocks()[0].output).not.toContain('API_TOKEN');
		tracker17.dispose();

		// Case 18: Attached-sigil prompt without colon ("~/repo$ " -> "~/tmp$ ") after cd
		const fake18 = makeFakeTerm(10);
		const tracker18 = createBlockTracker({ term: fake18.term });
		fake18.setLines(['~/repo$ '], 0);
		tracker18.onWritten();
		tracker18.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/repo',
		});
		tracker18.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/tmp',
			last: {
				command: 'cd ~/tmp',
				cwd: '/Users/admin/tmp',
				exit: 0,
				startedMs: 38000,
				durationMs: 1,
			},
		});
		tracker18.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/tmp',
			last: {
				command: 'pwd',
				cwd: '/Users/admin/tmp',
				exit: 0,
				startedMs: 38010,
				durationMs: 1,
			},
		});
		fake18.setLines(
			['~/repo$ cd ~/tmp', '~/tmp$ pwd', '/Users/admin/tmp', '~/tmp$ '],
			3,
		);
		tracker18.onWritten();

		expect(tracker18.blocks()).toHaveLength(2);
		expect(tracker18.blocks()[0].output).toBe('');
		expect(tracker18.blocks()[1].output).toBe('/Users/admin/tmp');
		tracker18.dispose();

		// Case 19: Prompt-changing command ("~/repo$ cd ~/tmp") coalesced with
		// currently typed secret on the new prompt ("~/tmp$ API_TOKEN=secret")
		const fake19 = makeFakeTerm(10);
		const tracker19 = createBlockTracker({ term: fake19.term });
		fake19.setLines(['~/repo$ '], 0);
		tracker19.onWritten();
		tracker19.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/repo',
		});
		fake19.setLines(['~/repo$ cd ~/tmp', '~/tmp$ API_TOKEN=secret'], 1);
		tracker19.onWritten();
		tracker19.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/tmp',
			last: {
				command: 'cd ~/tmp',
				cwd: '/Users/admin/tmp',
				exit: 0,
				startedMs: 39000,
				durationMs: 1,
			},
		});

		expect(tracker19.blocks()).toHaveLength(1);
		expect(tracker19.blocks()[0].output).toBe('');
		expect(tracker19.blocks()[0].output).not.toContain('API_TOKEN');
		tracker19.dispose();

		// Case 19b: Prompt without trailing space ("$") coalesced with "$API_TOKEN=secret"
		const fake19b = makeFakeTerm(10);
		const tracker19b = createBlockTracker({ term: fake19b.term });
		fake19b.setLines(['$'], 0);
		tracker19b.onWritten();
		fake19b.setLines(['$echo A', 'A', '$API_TOKEN=secret'], 2);
		tracker19b.onWritten();
		tracker19b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 40000,
				durationMs: 1,
			},
		});

		expect(tracker19b.blocks()).toHaveLength(1);
		expect(tracker19b.blocks()[0].output).toBe('A');
		expect(tracker19b.blocks()[0].output).not.toContain('API_TOKEN');
		tracker19b.dispose();

		// Case 20: Plain dynamic git-branch token ("~/repo main $ " -> "~/repo feature $ ")
		// coalesced with typed secret ("~/repo feature $ API_TOKEN=secret")
		const fake20 = makeFakeTerm(10);
		const tracker20 = createBlockTracker({ term: fake20.term });
		fake20.setLines(['~/repo main $ '], 0);
		tracker20.onWritten();
		fake20.setLines(
			[
				'~/repo main $ git switch feature',
				"Switched to branch 'feature'",
				'~/repo feature $ API_TOKEN=secret',
			],
			2,
		);
		tracker20.onWritten();
		tracker20.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/repo',
			last: {
				command: 'git switch feature',
				cwd: '/Users/admin/repo',
				exit: 0,
				startedMs: 41000,
				durationMs: 2,
			},
		});

		expect(tracker20.blocks()).toHaveLength(1);
		expect(tracker20.blocks()[0].output).toBe("Switched to branch 'feature'");
		expect(tracker20.blocks()[0].output).not.toContain('API_TOKEN');
		tracker20.dispose();

		// Case 21: Dynamic prompt token removal ("(venv) ~/repo $ " -> "~/repo $ API_TOKEN=secret")
		const fake21 = makeFakeTerm(10);
		const tracker21 = createBlockTracker({ term: fake21.term });
		fake21.setLines(['(venv) ~/repo $ '], 0);
		tracker21.onWritten();
		fake21.setLines(
			['(venv) ~/repo $ deactivate', '~/repo $ API_TOKEN=secret'],
			1,
		);
		tracker21.onWritten();
		tracker21.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/repo',
			last: {
				command: 'deactivate',
				cwd: '/Users/admin/repo',
				exit: 0,
				startedMs: 42000,
				durationMs: 1,
			},
		});

		expect(tracker21.blocks()).toHaveLength(1);
		expect(tracker21.blocks()[0].output).toBe('');
		expect(tracker21.blocks()[0].output).not.toContain('API_TOKEN');
		tracker21.dispose();

		// Case 21b: Dynamic prompt token insertion ("~/repo $ " -> "(venv) ~/repo $ API_TOKEN=secret")
		const fake21b = makeFakeTerm(10);
		const tracker21b = createBlockTracker({ term: fake21b.term });
		fake21b.setLines(['~/repo $ '], 0);
		tracker21b.onWritten();
		fake21b.setLines(
			[
				'~/repo $ source .venv/bin/activate',
				'(venv) ~/repo $ API_TOKEN=secret',
			],
			1,
		);
		tracker21b.onWritten();
		tracker21b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/repo',
			last: {
				command: 'source .venv/bin/activate',
				cwd: '/Users/admin/repo',
				exit: 0,
				startedMs: 43000,
				durationMs: 1,
			},
		});

		expect(tracker21b.blocks()).toHaveLength(1);
		expect(tracker21b.blocks()[0].output).toBe('');
		expect(tracker21b.blocks()[0].output).not.toContain('API_TOKEN');
		tracker21b.dispose();

		// Case 22: Token insertion + simultaneous timestamp change
		const fake22 = makeFakeTerm(10);
		const tracker22 = createBlockTracker({ term: fake22.term });
		fake22.setLines(['12:00 ~/repo $ '], 0);
		tracker22.onWritten();
		fake22.setLines(
			[
				'12:00 ~/repo $ source .venv/bin/activate',
				'(venv) 12:01 ~/repo $ API_TOKEN=secret',
			],
			1,
		);
		tracker22.onWritten();
		tracker22.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/repo',
			last: {
				command: 'source .venv/bin/activate',
				cwd: '/Users/admin/repo',
				exit: 0,
				startedMs: 44000,
				durationMs: 1,
			},
		});

		expect(tracker22.blocks()).toHaveLength(1);
		expect(tracker22.blocks()[0].output).toBe('');
		expect(tracker22.blocks()[0].output).not.toContain('API_TOKEN');
		tracker22.dispose();

		// Case 22b: Token removal + simultaneous timestamp change
		const fake22b = makeFakeTerm(10);
		const tracker22b = createBlockTracker({ term: fake22b.term });
		fake22b.setLines(['(venv) 12:00 ~/repo $ '], 0);
		tracker22b.onWritten();
		fake22b.setLines(
			['(venv) 12:00 ~/repo $ deactivate', '12:01 ~/repo $ API_TOKEN=secret'],
			1,
		);
		tracker22b.onWritten();
		tracker22b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/repo',
			last: {
				command: 'deactivate',
				cwd: '/Users/admin/repo',
				exit: 0,
				startedMs: 45000,
				durationMs: 1,
			},
		});

		expect(tracker22b.blocks()).toHaveLength(1);
		expect(tracker22b.blocks()[0].output).toBe('');
		expect(tracker22b.blocks()[0].output).not.toContain('API_TOKEN');
		tracker22b.dispose();

		// Case 23: Active-running single-batch write ["$ echo A", "A", "$ API_TOKEN=secret"]
		// without an intervening bare-prompt frame before onShell(last), then canceled.
		const fake23 = makeFakeTerm(10);
		const tracker23 = createBlockTracker({ term: fake23.term });
		fake23.setLines(['$ '], 0);
		tracker23.onWritten();
		tracker23.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/repo',
			running: { command: 'echo A', cwd: '/repo', startedMs: 46000 },
		});
		// Single batched frame contains echo, output, and currently typed secret
		fake23.setLines(['$ echo A', 'A', '$ API_TOKEN=secret'], 2);
		tracker23.onWritten();
		expect(tracker23.blocks()[0].output).toBe('A');
		expect(tracker23.blocks()[0].output).not.toContain('API_TOKEN');
		// Finalize at prompt while secret is still on cursor line
		tracker23.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 46000,
				durationMs: 2,
			},
		});
		expect(tracker23.blocks()[0].output).toBe('A');
		expect(tracker23.blocks()[0].output).not.toContain('API_TOKEN');
		// User cancels secret (no further ShellState metadata)
		fake23.setLines(['$ echo A', 'A', '$ API_TOKEN=secret', '$ '], 3);
		tracker23.onWritten();

		expect(tracker23.blocks()).toHaveLength(1);
		expect(tracker23.blocks()[0].output).toBe('A');
		expect(tracker23.blocks()[0].output).not.toContain('API_TOKEN');
		tracker23.dispose();

		// Case 24: Active-running multiline PS2 editing ["$ echo A", "A", "$ API_TOKEN=secret \\", "> still-typing"]
		const fake24 = makeFakeTerm(10);
		const tracker24 = createBlockTracker({ term: fake24.term });
		fake24.setLines(['$ '], 0);
		tracker24.onWritten();
		tracker24.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/repo',
			running: { command: 'echo A', cwd: '/repo', startedMs: 47000 },
		});
		fake24.setLines(
			['$ echo A', 'A', '$ API_TOKEN=secret \\', '> still-typing'],
			3,
		);
		tracker24.onWritten();
		expect(tracker24.blocks()[0].output).toBe('A');
		expect(tracker24.blocks()[0].output).not.toContain('API_TOKEN');
		expect(tracker24.blocks()[0].output).not.toContain('still-typing');
		tracker24.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 47000,
				durationMs: 2,
			},
		});
		expect(tracker24.blocks()[0].output).toBe('A');
		fake24.setLines(
			['$ echo A', 'A', '$ API_TOKEN=secret \\', '> still-typing', '$ '],
			4,
		);
		tracker24.onWritten();
		expect(tracker24.blocks()[0].output).toBe('A');
		expect(tracker24.blocks()[0].output).not.toContain('API_TOKEN');
		tracker24.dispose();

		// Case 24b: Pending-tail multiline PS2 editing coalesced in one batch
		const fake24b = makeFakeTerm(10);
		const tracker24b = createBlockTracker({ term: fake24b.term });
		fake24b.setLines(['$ '], 0);
		tracker24b.onWritten();
		tracker24b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 48000,
				durationMs: 1,
			},
		});
		fake24b.setLines(
			['$ echo A', 'A', '$ API_TOKEN=secret \\', '> still-typing'],
			3,
		);
		tracker24b.onWritten();
		expect(tracker24b.blocks()[0].output).toBe('A');
		expect(tracker24b.blocks()[0].output).not.toContain('API_TOKEN');
		expect(tracker24b.blocks()[0].output).not.toContain('still-typing');
		// User cancels with fresh prompt
		fake24b.setLines(
			['$ echo A', 'A', '$ API_TOKEN=secret \\', '> still-typing', '$ '],
			4,
		);
		tracker24b.onWritten();
		expect(tracker24b.blocks()[0].output).toBe('A');
		expect(tracker24b.blocks()[0].output).not.toContain('API_TOKEN');
		tracker24b.dispose();

		// Case 25: Blank right-trimmed PS2 prompt ("quote>") after unfinished secret
		const fake25 = makeFakeTerm(10);
		const tracker25 = createBlockTracker({ term: fake25.term });
		fake25.setLines(['$ '], 0);
		tracker25.onWritten();
		tracker25.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 49000,
				durationMs: 1,
			},
		});
		fake25.setLines(['$ echo A', 'A', "$ API_TOKEN='secret", 'quote> '], 3);
		tracker25.onWritten();
		expect(tracker25.blocks()[0].output).toBe('A');
		expect(tracker25.blocks()[0].output).not.toContain('API_TOKEN');
		expect(tracker25.blocks()[0].output).not.toContain('quote>');
		tracker25.dispose();

		// Case 25b: Confirmed/executed multiline command — strips PS2 continuation echo
		const fake25b = makeFakeTerm(10);
		const tracker25b = createBlockTracker({ term: fake25b.term });
		fake25b.setLines(['$ '], 0);
		tracker25b.onWritten();
		fake25b.setLines(
			["$ echo 'hello", "quote> world'", 'hello', 'world', '$ '],
			4,
		);
		tracker25b.onWritten();
		tracker25b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "echo 'hello\nworld'",
				cwd: '/repo',
				exit: 0,
				startedMs: 50000,
				durationMs: 2,
			},
		});
		expect(tracker25b.blocks()).toHaveLength(1);
		expect(tracker25b.blocks()[0].output).toBe('hello\nworld');
		tracker25b.dispose();

		// Case 26: Multi-token/long custom PS2 prompt ("more input please> ")
		const fake26 = makeFakeTerm(10);
		const tracker26 = createBlockTracker({ term: fake26.term });
		fake26.setLines(['$ '], 0);
		tracker26.onWritten();
		tracker26.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 51000,
				durationMs: 1,
			},
		});
		fake26.setLines(
			['$ echo A', 'A', "$ API_TOKEN='secret", 'more input please> ', '$ '],
			4,
		);
		tracker26.onWritten();

		expect(tracker26.blocks()).toHaveLength(1);
		expect(tracker26.blocks()[0].output).toBe('A');
		expect(tracker26.blocks()[0].output).not.toContain('API_TOKEN');
		expect(tracker26.blocks()[0].output).not.toContain('more input please');
		tracker26.dispose();

		// Case 27: Arbitrary PS2 prompt without ">" terminator ("continue: ")
		const fake27 = makeFakeTerm(10);
		const tracker27 = createBlockTracker({ term: fake27.term });
		fake27.setLines(['$ '], 0);
		tracker27.onWritten();
		tracker27.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 52000,
				durationMs: 1,
			},
		});
		fake27.setLines(
			['$ echo A', 'A', "$ API_TOKEN='secret", 'continue: ', '$ '],
			4,
		);
		tracker27.onWritten();

		expect(tracker27.blocks()).toHaveLength(1);
		expect(tracker27.blocks()[0].output).toBe('A');
		expect(tracker27.blocks()[0].output).not.toContain('API_TOKEN');
		expect(tracker27.blocks()[0].output).not.toContain('continue:');
		tracker27.dispose();

		// Case 28: Custom non-ASCII terminator ("~/repo λ " -> "~/tmp λ API_TOKEN=secret")
		const fake28 = makeFakeTerm(10);
		const tracker28 = createBlockTracker({ term: fake28.term });
		fake28.setLines(['~/repo λ '], 0);
		tracker28.onWritten();
		tracker28.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/repo',
		});
		fake28.setLines(['~/repo λ cd /tmp', '~/tmp λ API_TOKEN=secret'], 1);
		tracker28.onWritten();
		tracker28.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/tmp',
			last: {
				command: 'cd /tmp',
				cwd: '/tmp',
				exit: 0,
				startedMs: 53000,
				durationMs: 1,
			},
		});

		expect(tracker28.blocks()).toHaveLength(1);
		expect(tracker28.blocks()[0].output).toBe('');
		expect(tracker28.blocks()[0].output).not.toContain('API_TOKEN');
		tracker28.dispose();

		// Case 28b: Executed multiline command with custom PS2 ("continue: ")
		const fake28b = makeFakeTerm(10);
		const tracker28b = createBlockTracker({ term: fake28b.term });
		fake28b.setLines(['$ '], 0);
		tracker28b.onWritten();
		fake28b.setLines(
			["$ echo 'hello", "continue: world'", 'hello', 'world', '$ '],
			4,
		);
		tracker28b.onWritten();
		tracker28b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "echo 'hello\nworld'",
				cwd: '/repo',
				exit: 0,
				startedMs: 54000,
				durationMs: 2,
			},
		});

		expect(tracker28b.blocks()).toHaveLength(1);
		expect(tracker28b.blocks()[0].output).toBe('hello\nworld');
		tracker28b.dispose();

		// Case 29: Non-newline output coalesced with prompt ("hello$ "), then user
		// types secret on that same row ("hello$ API_TOKEN=secret")
		const fake29 = makeFakeTerm(10);
		const tracker29 = createBlockTracker({ term: fake29.term });
		fake29.setLines(['$ '], 0);
		tracker29.onWritten();
		tracker29.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'printf hello',
				cwd: '/repo',
				exit: 0,
				startedMs: 55000,
				durationMs: 1,
			},
		});
		fake29.setLines(['$ printf hello', 'hello$ '], 1);
		tracker29.onWritten();
		expect(tracker29.blocks()[0].output).toBe('hello');
		fake29.setLines(['$ printf hello', 'hello$ API_TOKEN=secret'], 1);
		tracker29.onWritten();
		expect(tracker29.blocks()[0].output).toBe('hello');
		expect(tracker29.blocks()[0].output).not.toContain('API_TOKEN');
		// User cancels with Ctrl-C -> fresh prompt
		fake29.setLines(['$ printf hello', 'hello$ API_TOKEN=secret', '$ '], 2);
		tracker29.onWritten();
		expect(tracker29.blocks()[0].output).toBe('hello');
		expect(tracker29.blocks()[0].output).not.toContain('API_TOKEN');
		tracker29.dispose();

		// Case 30: Same-line non-newline output + changed dynamic prompt token
		// ("~/repo main $ " -> "hello~/repo feature $ " -> "hello~/repo feature $ API_TOKEN=secret")
		const fake30 = makeFakeTerm(10);
		const tracker30 = createBlockTracker({ term: fake30.term });
		fake30.setLines(['~/repo main $ '], 0);
		tracker30.onWritten();
		tracker30.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin/repo',
			last: {
				command: 'git switch -q feature && printf hello',
				cwd: '/Users/admin/repo',
				exit: 0,
				startedMs: 56000,
				durationMs: 2,
			},
		});
		fake30.setLines(
			[
				'~/repo main $ git switch -q feature && printf hello',
				'hello~/repo feature $ ',
			],
			1,
		);
		tracker30.onWritten();
		expect(tracker30.blocks()[0].output).toBe('hello');
		fake30.setLines(
			[
				'~/repo main $ git switch -q feature && printf hello',
				'hello~/repo feature $ API_TOKEN=secret',
			],
			1,
		);
		tracker30.onWritten();
		expect(tracker30.blocks()[0].output).toBe('hello');
		expect(tracker30.blocks()[0].output).not.toContain('API_TOKEN');
		fake30.setLines(
			[
				'~/repo main $ git switch -q feature && printf hello',
				'hello~/repo feature $ API_TOKEN=secret',
				'~/repo feature $ ',
			],
			2,
		);
		tracker30.onWritten();
		expect(tracker30.blocks()[0].output).toBe('hello');
		expect(tracker30.blocks()[0].output).not.toContain('API_TOKEN');
		tracker30.dispose();

		// Case 31: Two-token dynamic prompt ("main $ " -> "feature $ API_TOKEN=secret")
		const fake31 = makeFakeTerm(10);
		const tracker31 = createBlockTracker({ term: fake31.term });
		fake31.setLines(['main $ '], 0);
		tracker31.onWritten();
		fake31.setLines(
			['main $ git switch -q feature', 'feature $ API_TOKEN=secret'],
			1,
		);
		tracker31.onWritten();
		tracker31.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'git switch -q feature',
				cwd: '/repo',
				exit: 0,
				startedMs: 57000,
				durationMs: 2,
			},
		});

		expect(tracker31.blocks()).toHaveLength(1);
		expect(tracker31.blocks()[0].output).toBe('');
		expect(tracker31.blocks()[0].output).not.toContain('API_TOKEN');
		tracker31.dispose();

		// Case 32: Single-token dynamic prompt ("main$ " -> "feature$ API_TOKEN=secret")
		const fake32 = makeFakeTerm(10);
		const tracker32 = createBlockTracker({ term: fake32.term });
		fake32.setLines(['main$ '], 0);
		tracker32.onWritten();
		fake32.setLines(
			['main$ git switch -q feature', 'feature$ API_TOKEN=secret'],
			1,
		);
		tracker32.onWritten();
		tracker32.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'git switch -q feature',
				cwd: '/repo',
				exit: 0,
				startedMs: 58000,
				durationMs: 2,
			},
		});

		expect(tracker32.blocks()).toHaveLength(1);
		expect(tracker32.blocks()[0].output).toBe('');
		expect(tracker32.blocks()[0].output).not.toContain('API_TOKEN');
		tracker32.dispose();

		// Case 33: Multi-token prompt with sigil attached to changing final token
		// ("repo main$ " -> "repo feature$ API_TOKEN=secret")
		const fake33 = makeFakeTerm(10);
		const tracker33 = createBlockTracker({ term: fake33.term });
		fake33.setLines(['repo main$ '], 0);
		tracker33.onWritten();
		fake33.setLines(
			['repo main$ git switch feature', 'repo feature$ API_TOKEN=secret'],
			1,
		);
		tracker33.onWritten();
		tracker33.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'git switch feature',
				cwd: '/repo',
				exit: 0,
				startedMs: 59000,
				durationMs: 2,
			},
		});

		expect(tracker33.blocks()).toHaveLength(1);
		expect(tracker33.blocks()[0].output).toBe('');
		expect(tracker33.blocks()[0].output).not.toContain('API_TOKEN');
		tracker33.dispose();

		// Case 34: "(venv) $ " <-> "$ " one-token prompt insertion/removal with typed secret
		const fake34 = makeFakeTerm(10);
		const tracker34 = createBlockTracker({ term: fake34.term });
		fake34.setLines(['(venv) $ '], 0);
		tracker34.onWritten();
		fake34.setLines(['(venv) $ deactivate', '$ API_TOKEN=secret'], 1);
		tracker34.onWritten();
		tracker34.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'deactivate',
				cwd: '/repo',
				exit: 0,
				startedMs: 60000,
				durationMs: 1,
			},
		});
		expect(tracker34.blocks()).toHaveLength(1);
		expect(tracker34.blocks()[0].output).toBe('');
		expect(tracker34.blocks()[0].output).not.toContain('API_TOKEN');
		tracker34.dispose();

		const fake34b = makeFakeTerm(10);
		const tracker34b = createBlockTracker({ term: fake34b.term });
		fake34b.setLines(['$ '], 0);
		tracker34b.onWritten();
		fake34b.setLines(
			['$ source .venv/bin/activate', '(venv) $ API_TOKEN=secret'],
			1,
		);
		tracker34b.onWritten();
		tracker34b.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'source .venv/bin/activate',
				cwd: '/repo',
				exit: 0,
				startedMs: 61000,
				durationMs: 1,
			},
		});
		expect(tracker34b.blocks()).toHaveLength(1);
		expect(tracker34b.blocks()[0].output).toBe('');
		expect(tracker34b.blocks()[0].output).not.toContain('API_TOKEN');
		tracker34b.dispose();

		// Case 35: Combined venv removal + attached-sigil token change
		// ("(venv) main$ " -> "feature$ API_TOKEN=secret")
		const fake35 = makeFakeTerm(10);
		const tracker35 = createBlockTracker({ term: fake35.term });
		fake35.setLines(['(venv) main$ '], 0);
		tracker35.onWritten();
		fake35.setLines(
			[
				'(venv) main$ deactivate && git switch -q feature',
				'feature$ API_TOKEN=secret',
			],
			1,
		);
		tracker35.onWritten();
		tracker35.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'deactivate && git switch -q feature',
				cwd: '/repo',
				exit: 0,
				startedMs: 62000,
				durationMs: 2,
			},
		});

		expect(tracker35.blocks()).toHaveLength(1);
		expect(tracker35.blocks()[0].output).toBe('');
		expect(tracker35.blocks()[0].output).not.toContain('API_TOKEN');
		tracker35.dispose();

		// Case 36: Fragmented consecutive prompt-shaped output ("printf '$ \\n$ \\n'")
		// arriving one row per onWritten() after onShell(last)
		const fake36 = makeFakeTerm(10);
		const tracker36 = createBlockTracker({ term: fake36.term });
		fake36.setLines(['$ '], 0);
		tracker36.onWritten();
		tracker36.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "printf '$ \\n$ \\n'",
				cwd: '/repo',
				exit: 0,
				startedMs: 63000,
				durationMs: 1,
			},
		});
		fake36.setLines(["$ printf '$ \\n$ \\n'", '$ '], 1);
		tracker36.onWritten();
		fake36.setLines(["$ printf '$ \\n$ \\n'", '$ ', '$ '], 2);
		tracker36.onWritten();
		fake36.setLines(["$ printf '$ \\n$ \\n'", '$ ', '$ ', '$ '], 3);
		tracker36.onWritten();

		expect(tracker36.blocks()).toHaveLength(1);
		expect(tracker36.blocks()[0].output).toBe('$\n$');
		tracker36.dispose();

		// Case 37: Zsh RPROMPT on cursor row ("$              12:00", cursorX = 2)
		// Delayed settlement + typed secret ("$ API_TOKEN=secret   12:00") must NOT leak.
		const fake37 = makeFakeTerm(10);
		const tracker37 = createBlockTracker({ term: fake37.term });
		fake37.setLines(['$                    12:00'], 0, 0, 2);
		tracker37.onWritten();
		tracker37.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo ok',
				cwd: '/repo',
				exit: 0,
				startedMs: 64000,
				durationMs: 1,
			},
		});
		fake37.setLines(['$ echo ok', 'ok', '$                    12:00'], 2, 0, 2);
		tracker37.onWritten();
		expect(tracker37.blocks()[0].output).toBe('ok');
		fake37.setLines(
			['$ echo ok', 'ok', '$ API_TOKEN=secret   12:00'],
			2,
			0,
			18,
		);
		tracker37.onWritten();
		expect(tracker37.blocks()[0].output).toBe('ok');
		expect(tracker37.blocks()[0].output).not.toContain('API_TOKEN');
		tracker37.dispose();

		// Case 38: Trailing-space semantics preserved after first settlement —
		// second command outputting "$100\nok" must NOT be quarantined as typed input.
		const fake38 = makeFakeTerm(10);
		const tracker38 = createBlockTracker({ term: fake38.term });
		fake38.setLines(['$ '], 0, 0, 2);
		tracker38.onWritten();
		tracker38.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo first',
				cwd: '/repo',
				exit: 0,
				startedMs: 65000,
				durationMs: 1,
			},
		});
		fake38.setLines(['$ echo first', 'first', '$ '], 2, 0, 2);
		tracker38.onWritten();
		tracker38.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'printf "$100\\nok\\n"',
				cwd: '/repo',
				exit: 0,
				startedMs: 65010,
				durationMs: 1,
			},
		});
		fake38.setLines(
			['$ echo first', 'first', '$ printf "$100\\nok\\n"', '$100', 'ok', '$ '],
			5,
			0,
			2,
		);
		tracker38.onWritten();

		expect(tracker38.blocks()).toHaveLength(2);
		expect(tracker38.blocks()[0].output).toBe('first');
		expect(tracker38.blocks()[1].output).toBe('$100\nok');
		tracker38.dispose();

		// Case 39: Consecutive commands with zsh retaining RPROMPT on accepted rows
		const fake39 = makeFakeTerm(10);
		const tracker39 = createBlockTracker({ term: fake39.term });
		fake39.setLines(['$                    12:00'], 0, 0, 2);
		tracker39.onWritten();
		tracker39.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 66000,
				durationMs: 1,
			},
		});
		tracker39.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo B',
				cwd: '/repo',
				exit: 0,
				startedMs: 66010,
				durationMs: 1,
			},
		});
		fake39.setLines(
			[
				'$ echo A             12:00',
				'A',
				'$ echo B             12:00',
				'B',
				'$                    12:00',
			],
			4,
			0,
			2,
		);
		tracker39.onWritten();

		expect(tracker39.blocks()).toHaveLength(2);
		expect(tracker39.blocks()[0].output).toBe('A');
		expect(tracker39.blocks()[1].output).toBe('B');
		tracker39.dispose();

		// Case 40: Multi-token RPROMPT ("12:00 git:main") retained on accepted rows
		const fake40 = makeFakeTerm(10);
		const tracker40 = createBlockTracker({ term: fake40.term });
		fake40.setLines(['$          12:00 git:main'], 0, 0, 2);
		tracker40.onWritten();
		tracker40.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 67000,
				durationMs: 1,
			},
		});
		tracker40.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo B',
				cwd: '/repo',
				exit: 0,
				startedMs: 67010,
				durationMs: 1,
			},
		});
		fake40.setLines(
			[
				'$ echo A    12:00 git:main',
				'A',
				'$ echo B    12:00 git:main',
				'B',
				'$           12:00 git:main',
			],
			4,
			0,
			2,
		);
		tracker40.onWritten();

		expect(tracker40.blocks()).toHaveLength(2);
		expect(tracker40.blocks()[0].output).toBe('A');
		expect(tracker40.blocks()[1].output).toBe('B');
		tracker40.dispose();

		// Case 41: Prompt spacing changes "$ " -> "$" (e.g. PS1='$') before user types "$API_TOKEN=secret"
		const fake41 = makeFakeTerm(10);
		const tracker41 = createBlockTracker({ term: fake41.term });
		fake41.setLines(['$ '], 0, 0, 2);
		tracker41.onWritten();
		fake41.setLines(["$ PS1='$'", '$API_TOKEN=secret'], 1, 0, 17);
		tracker41.onWritten();
		tracker41.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "PS1='$'",
				cwd: '/repo',
				exit: 0,
				startedMs: 68000,
				durationMs: 1,
			},
		});

		expect(tracker41.blocks()).toHaveLength(1);
		expect(tracker41.blocks()[0].output).toBe('');
		expect(tracker41.blocks()[0].output).not.toContain('API_TOKEN');
		tracker41.dispose();

		// Case 42: Command containing consecutive spaces ("printf 'a  b'") with retained RPROMPT
		const fake42 = makeFakeTerm(10);
		const tracker42 = createBlockTracker({ term: fake42.term });
		fake42.setLines(['$          12:00 git:main'], 0, 0, 2);
		tracker42.onWritten();
		tracker42.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo A',
				cwd: '/repo',
				exit: 0,
				startedMs: 69000,
				durationMs: 1,
			},
		});
		tracker42.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "printf 'a  b\\n'",
				cwd: '/repo',
				exit: 0,
				startedMs: 69010,
				durationMs: 1,
			},
		});
		fake42.setLines(
			[
				'$ echo A              12:00 git:main',
				'A',
				"$ printf 'a  b\\n'    12:00 git:main",
				'a  b',
				'$                     12:00 git:main',
			],
			4,
			0,
			2,
		);
		tracker42.onWritten();

		expect(tracker42.blocks()).toHaveLength(2);
		expect(tracker42.blocks()[0].output).toBe('A');
		expect(tracker42.blocks()[1].output).toBe('a  b');
		tracker42.dispose();

		// Case 43: Active fragmented output growing from "$" to "$100" then "ok"
		// Must NOT be marked promptTyped when prompt has trailing space ("$ ").
		const fake43 = makeFakeTerm(10);
		const tracker43 = createBlockTracker({ term: fake43.term });
		fake43.setLines(['$ '], 0, 0, 2);
		tracker43.onWritten();
		tracker43.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/repo',
			running: {
				command: 'printf "$"; printf "100\\nok\\n"',
				cwd: '/repo',
				startedMs: 70000,
			},
		});
		fake43.setLines(['$ printf "$"; printf "100\\nok\\n"', '$'], 1, 0, 1);
		tracker43.onWritten();
		fake43.setLines(['$ printf "$"; printf "100\\nok\\n"', '$100'], 1, 0, 4);
		tracker43.onWritten();
		fake43.setLines(
			['$ printf "$"; printf "100\\nok\\n"', '$100', 'ok', '$ '],
			3,
			0,
			2,
		);
		tracker43.onWritten();
		tracker43.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'printf "$"; printf "100\\nok\\n"',
				cwd: '/repo',
				exit: 0,
				startedMs: 70000,
				durationMs: 2,
			},
		});

		expect(tracker43.blocks()).toHaveLength(1);
		expect(tracker43.blocks()[0].output).toBe('$100\nok');
		tracker43.dispose();

		// Case 44: With RPROMPT enabled ("12:00 git:main"), A outputs
		// "cost $ echo B  details" before delayed B's real echo arrives.
		// Must NOT strip "  details" as RPROMPT or split A early.
		const fake44 = makeFakeTerm(10);
		const tracker44 = createBlockTracker({ term: fake44.term });
		fake44.setLines(['$          12:00 git:main'], 0, 0, 2);
		tracker44.onWritten();
		tracker44.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo "cost $ echo B  details"',
				cwd: '/repo',
				exit: 0,
				startedMs: 71000,
				durationMs: 1,
			},
		});
		tracker44.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo B',
				cwd: '/repo',
				exit: 0,
				startedMs: 71010,
				durationMs: 1,
			},
		});
		// Frame 1: A's output arrives BEFORE B's real echo
		fake44.setLines(
			[
				'$ echo "cost $ echo B  details"   12:00 git:main',
				'cost $ echo B  details',
			],
			1,
			0,
			22,
		);
		tracker44.onWritten();
		// Frame 2: B's real echo + output + prompt arrive
		fake44.setLines(
			[
				'$ echo "cost $ echo B  details"   12:00 git:main',
				'cost $ echo B  details',
				'$ echo B                          12:00 git:main',
				'B',
				'$                                 12:00 git:main',
			],
			4,
			0,
			2,
		);
		tracker44.onWritten();

		expect(tracker44.blocks()).toHaveLength(2);
		expect(tracker44.blocks()[0].output).toBe('cost $ echo B  details');
		expect(tracker44.blocks()[1].output).toBe('B');
		tracker44.dispose();

		// Case 45: Prompt terminator changes "$ " -> "READY> " before user types secret
		const fake45 = makeFakeTerm(10);
		const tracker45 = createBlockTracker({ term: fake45.term });
		fake45.setLines(['$ '], 0, 0, 2);
		tracker45.onWritten();
		fake45.setLines(["$ PS1='READY> '", 'READY> API_TOKEN=secret'], 1, 0, 23);
		tracker45.onWritten();
		tracker45.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "PS1='READY> '",
				cwd: '/repo',
				exit: 0,
				startedMs: 72000,
				durationMs: 1,
			},
		});

		expect(tracker45.blocks()).toHaveLength(1);
		expect(tracker45.blocks()[0].output).toBe('');
		expect(tracker45.blocks()[0].output).not.toContain('API_TOKEN');
		tracker45.dispose();

		// Case 46: Disabling RPROMPT clears stale lastRpromptText so later output
		// "cost $ echo B  12:01" is NOT mistaken for B's retained-RPROMPT command echo.
		const fake46 = makeFakeTerm(10);
		const tracker46 = createBlockTracker({ term: fake46.term });
		fake46.setLines(['$                    12:00'], 0, 0, 2);
		tracker46.onWritten();
		// Disable RPROMPT -> fresh plain prompt without RPROMPT
		tracker46.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'unset RPROMPT',
				cwd: '/repo',
				exit: 0,
				startedMs: 73000,
				durationMs: 1,
			},
		});
		fake46.setLines(['$ unset RPROMPT', '$ '], 1, 0, 2);
		tracker46.onWritten();
		// Now queue A (outputs "cost $ echo B  12:01") and B ("echo B")
		tracker46.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo "cost $ echo B  12:01"',
				cwd: '/repo',
				exit: 0,
				startedMs: 73010,
				durationMs: 1,
			},
		});
		tracker46.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo B',
				cwd: '/repo',
				exit: 0,
				startedMs: 73020,
				durationMs: 1,
			},
		});
		fake46.setLines(
			[
				'$ unset RPROMPT',
				'$ echo "cost $ echo B  12:01"',
				'cost $ echo B  12:01',
			],
			2,
			0,
			20,
		);
		tracker46.onWritten();
		fake46.setLines(
			[
				'$ unset RPROMPT',
				'$ echo "cost $ echo B  12:01"',
				'cost $ echo B  12:01',
				'$ echo B',
				'B',
				'$ ',
			],
			5,
			0,
			2,
		);
		tracker46.onWritten();

		expect(tracker46.blocks()).toHaveLength(3);
		expect(tracker46.blocks()[1].output).toBe('cost $ echo B  12:01');
		expect(tracker46.blocks()[2].output).toBe('B');
		tracker46.dispose();

		// Case 47: Changed prompt with spaces ("MY READY> ") + typed secret
		const fake47 = makeFakeTerm(10);
		const tracker47 = createBlockTracker({ term: fake47.term });
		fake47.setLines(['$ '], 0, 0, 2);
		tracker47.onWritten();
		fake47.setLines(
			["$ PS1='MY READY> '", 'MY READY> API_TOKEN=secret'],
			1,
			0,
			26,
		);
		tracker47.onWritten();
		tracker47.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "PS1='MY READY> '",
				cwd: '/repo',
				exit: 0,
				startedMs: 74000,
				durationMs: 1,
			},
		});

		expect(tracker47.blocks()).toHaveLength(1);
		expect(tracker47.blocks()[0].output).toBe('');
		expect(tracker47.blocks()[0].output).not.toContain('API_TOKEN');
		tracker47.dispose();

		// Case 48: Ordinary stdout beginning with prompt ("before\n$ hello\nafter")
		// followed by real prompt "$ " must NOT be truncated at "$ hello".
		const fake48 = makeFakeTerm(10);
		const tracker48 = createBlockTracker({ term: fake48.term });
		fake48.setLines(['$ '], 0, 0, 2);
		tracker48.onWritten();
		tracker48.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'printf "before\\n$ hello\\nafter\\n"',
				cwd: '/repo',
				exit: 0,
				startedMs: 75000,
				durationMs: 1,
			},
		});
		fake48.setLines(
			[
				'$ printf "before\\n$ hello\\nafter\\n"',
				'before',
				'$ hello',
				'after',
				'$ ',
			],
			4,
			0,
			2,
		);
		tracker48.onWritten();

		expect(tracker48.blocks()).toHaveLength(1);
		expect(tracker48.blocks()[0].output).toBe('before\n$ hello\nafter');
		tracker48.dispose();

		// Case 49: Prompt change ("PS1='MY READY> '") -> typed secret -> cancel ->
		// fresh new prompt -> next command: secret never leaks into next block.
		const fake49 = makeFakeTerm(10);
		const tracker49 = createBlockTracker({ term: fake49.term });
		fake49.setLines(['$ '], 0, 0, 2);
		tracker49.onWritten();
		fake49.setLines(
			["$ PS1='MY READY> '", 'MY READY> API_TOKEN=secret'],
			1,
			0,
			26,
		);
		tracker49.onWritten();
		tracker49.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "PS1='MY READY> '",
				cwd: '/repo',
				exit: 0,
				startedMs: 76000,
				durationMs: 1,
			},
		});
		// User cancels and gets fresh new prompt, then runs next command
		fake49.setLines(
			["$ PS1='MY READY> '", 'MY READY> API_TOKEN=secret', 'MY READY> '],
			2,
			0,
			10,
		);
		tracker49.onWritten();
		fake49.setLines(
			[
				"$ PS1='MY READY> '",
				'MY READY> API_TOKEN=secret',
				'MY READY> echo ok',
				'ok',
				'MY READY> ',
			],
			4,
			0,
			10,
		);
		tracker49.onWritten();
		tracker49.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo ok',
				cwd: '/repo',
				exit: 0,
				startedMs: 76010,
				durationMs: 1,
			},
		});

		expect(tracker49.blocks()).toHaveLength(2);
		expect(tracker49.blocks()[0].output).not.toContain('API_TOKEN');
		expect(tracker49.blocks()[1].output).toBe('ok');
		expect(tracker49.blocks()[1].output).not.toContain('API_TOKEN');
		tracker49.dispose();

		// Case 50: Single-line stdout starting with prompt ("printf '$ hello\\n'")
		// immediately before real prompt "$ " must be preserved.
		const fake50 = makeFakeTerm(10);
		const tracker50 = createBlockTracker({ term: fake50.term });
		fake50.setLines(['$ '], 0, 0, 2);
		tracker50.onWritten();
		tracker50.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "printf '$ hello\\n'",
				cwd: '/repo',
				exit: 0,
				startedMs: 77000,
				durationMs: 1,
			},
		});
		fake50.setLines(["$ printf '$ hello\\n'", '$ hello', '$ '], 2, 0, 2);
		tracker50.onWritten();

		expect(tracker50.blocks()).toHaveLength(1);
		expect(tracker50.blocks()[0].output).toBe('$ hello');
		tracker50.dispose();

		// Case 51: Command mentioning "PS1=" inside quotes (not an assignment) must
		// NOT trigger prompt-change quarantine on fragmented stdout.
		const fake51 = makeFakeTerm(10);
		const tracker51 = createBlockTracker({ term: fake51.term });
		fake51.setLines(['$ '], 0, 0, 2);
		tracker51.onWritten();
		tracker51.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: "printf 'PS1=value\\n'",
				cwd: '/repo',
				exit: 0,
				startedMs: 78000,
				durationMs: 1,
			},
		});
		fake51.setLines(["$ printf 'PS1=value\\n'", 'PS1=value'], 1, 0, 9);
		tracker51.onWritten();
		fake51.setLines(["$ printf 'PS1=value\\n'", 'PS1=value', '$ '], 2, 0, 2);
		tracker51.onWritten();

		expect(tracker51.blocks()).toHaveLength(1);
		expect(tracker51.blocks()[0].output).toBe('PS1=value');
		tracker51.dispose();
	});

	it('captures scrolled-off fast command output (>1 viewport) across event orderings and identical consecutive runs', () => {
		const scrolledViewport = [
			...Array.from({ length: 23 }, (_, i) => `file-${i + 38}`),
			'admin@mac ~ % ',
		];
		const expectedOutput = Array.from(
			{ length: 23 },
			(_, i) => `file-${i + 38}`,
		).join('\n');

		// 1. Fast 8ms command with 60 lines: onWritten arrives BEFORE onShell(last), then same command TWICE in a row
		const fake1 = makeFakeTerm(24);
		const tracker1 = createBlockTracker({ term: fake1.term });
		fake1.setLines(['admin@mac ~ % '], 0, 0, 14);
		tracker1.onWritten();
		tracker1.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
		});

		tracker1.onSubmittedCommand('ls -la');
		fake1.setLines(scrolledViewport, 23, 0, 14);
		tracker1.onWritten();
		tracker1.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'ls -la',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 50000,
				durationMs: 8,
			},
		});

		expect(tracker1.blocks()).toHaveLength(1);
		expect(tracker1.blocks()[0].output).toBe(expectedOutput);

		// Second identical `ls -la` run produces the exact same 24-row viewport
		tracker1.onSubmittedCommand('ls -la');
		fake1.setLines(scrolledViewport, 23, 0, 14);
		tracker1.onWritten();
		tracker1.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'ls -la',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 51000,
				durationMs: 8,
			},
		});

		expect(tracker1.blocks()).toHaveLength(2);
		expect(tracker1.blocks()[0].output).toBe(expectedOutput);
		expect(tracker1.blocks()[1].output).toBe(expectedOutput);
		tracker1.dispose();

		// 2. Identical consecutive runs via onShell(running) -> onWritten -> onShell(last)
		const fake2 = makeFakeTerm(24);
		const tracker2 = createBlockTracker({ term: fake2.term });
		fake2.setLines(['admin@mac ~ % '], 0, 0, 14);
		tracker2.onWritten();
		tracker2.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
		});

		for (const [idx, startedMs] of [
			[0, 60000],
			[1, 61000],
		] as const) {
			tracker2.onShell({
				integration: true,
				atPrompt: false,
				cwd: '/Users/admin',
				running: { command: 'seq 1 60', cwd: '/Users/admin', startedMs },
			});
			fake2.setLines(scrolledViewport, 23, 0, 14);
			tracker2.onWritten();
			tracker2.onShell({
				integration: true,
				atPrompt: true,
				cwd: '/Users/admin',
				last: {
					command: 'seq 1 60',
					cwd: '/Users/admin',
					exit: 0,
					startedMs,
					durationMs: 12,
				},
			});
			expect(tracker2.blocks()[idx].output).toBe(expectedOutput);
		}
		tracker2.dispose();

		// 3. Identical consecutive runs when onShell(last) arrives BEFORE onWritten
		const fake3 = makeFakeTerm(24);
		const tracker3 = createBlockTracker({ term: fake3.term });
		fake3.setLines(['admin@mac ~ % '], 0, 0, 14);
		tracker3.onWritten();
		tracker3.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
		});

		for (const [idx, startedMs] of [
			[0, 70000],
			[1, 71000],
		] as const) {
			tracker3.onSubmittedCommand('ls -la');
			tracker3.onShell({
				integration: true,
				atPrompt: true,
				cwd: '/Users/admin',
				last: {
					command: 'ls -la',
					cwd: '/Users/admin',
					exit: 0,
					startedMs,
					durationMs: 8,
				},
			});
			fake3.setLines(scrolledViewport, 23, 0, 14);
			tracker3.onWritten();
			expect(tracker3.blocks()[idx].output).toBe(expectedOutput);
		}
		tracker3.dispose();

		// 4. First command submitted via Warp Input with no prior baselineViewport
		const fake4 = makeFakeTerm(24);
		const tracker4 = createBlockTracker({ term: fake4.term });
		tracker4.onSubmittedCommand('ls -la');
		fake4.setLines(scrolledViewport, 23, 0, 14);
		tracker4.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'ls -la',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 80000,
				durationMs: 8,
			},
		});
		expect(tracker4.blocks()).toHaveLength(1);
		expect(tracker4.blocks()[0].output).toBe(expectedOutput);
		tracker4.dispose();

		// 5. Reattach with pre-existing scrolled viewport & NO onSubmittedCommand must NOT blindly claim
		const fake5 = makeFakeTerm(24);
		const tracker5 = createBlockTracker({ term: fake5.term });
		fake5.setLines(scrolledViewport, 23, 0, 14);
		tracker5.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'old-cmd',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 81000,
				durationMs: 8,
			},
		});
		expect(tracker5.blocks()).toHaveLength(1);
		expect(tracker5.blocks()[0].output).toBe('');
		tracker5.dispose();

		// 6. Zero-output command (`true`) after a long command must NOT inherit previous viewport on unchanged onWritten
		const fake6 = makeFakeTerm(24);
		const tracker6 = createBlockTracker({ term: fake6.term });
		fake6.setLines(['admin@mac ~ % '], 0, 0, 14);
		tracker6.onWritten();
		tracker6.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
		});
		tracker6.onSubmittedCommand('ls -la');
		fake6.setLines(scrolledViewport, 23, 0, 14);
		tracker6.onWritten();
		tracker6.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'ls -la',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 90000,
				durationMs: 8,
			},
		});
		expect(tracker6.blocks()[0].output).toBe(expectedOutput);

		// Now `true` runs and an unchanged onWritten fires before true's screen update
		tracker6.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/Users/admin',
			running: { command: 'true', cwd: '/Users/admin', startedMs: 91000 },
		});
		tracker6.onWritten();
		tracker6.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'true',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 91000,
				durationMs: 1,
			},
		});
		expect(tracker6.blocks()).toHaveLength(2);
		expect(tracker6.blocks()[1].output).toBe('');
		tracker6.dispose();

		// 7. Same command (`cat /tmp/x`) prints full viewport, file is emptied, queued unchanged
		// onWritten arrives before real ScreenPush, then real ScreenPush replaces tentative fallback with ''
		const fake7 = makeFakeTerm(24);
		const tracker7 = createBlockTracker({ term: fake7.term });
		fake7.setLines(['admin@mac ~ % '], 0, 0, 14);
		tracker7.onWritten();
		tracker7.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
		});
		tracker7.onSubmittedCommand('cat /tmp/x');
		fake7.setLines(scrolledViewport, 23, 0, 14);
		tracker7.onWritten();
		tracker7.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'cat /tmp/x',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 95000,
				durationMs: 5,
			},
		});
		expect(tracker7.blocks()[0].output).toBe(expectedOutput);

		// Now /tmp/x is emptied; cat /tmp/x runs again; queued unchanged onWritten arrives before real ScreenPush
		tracker7.onSubmittedCommand('cat /tmp/x');
		fake7.setLines(scrolledViewport, 23, 0, 14);
		tracker7.onWritten();
		tracker7.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/admin',
			last: {
				command: 'cat /tmp/x',
				cwd: '/Users/admin',
				exit: 0,
				startedMs: 96000,
				durationMs: 2,
			},
		});
		// User submits a 3rd command BEFORE the delayed real ScreenPush for emptied cat /tmp/x arrives
		tracker7.onSubmittedCommand('pwd');
		// Real ScreenPush for emptied cat /tmp/x arrives (scrolled by 1 line with echo + new prompt)
		fake7.setLines(
			[
				...Array.from({ length: 22 }, (_, i) => `file-${i + 39}`),
				'admin@mac ~ % cat /tmp/x',
				'admin@mac ~ % ',
			],
			23,
			0,
			14,
		);
		tracker7.onWritten();
		expect(tracker7.blocks()).toHaveLength(2);
		expect(tracker7.blocks()[1].output).toBe('');
		tracker7.dispose();
	});

	it('clears all previous blocks when clear or reset runs and preserves integration for subsequent commands', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['user@macbook ~ % '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/dev',
			last: {
				command: 'echo hello',
				cwd: '/Users/dev',
				exit: 0,
				startedMs: 21000,
				durationMs: 2,
			},
		});
		fake.setLines(
			['user@macbook ~ % echo hello', 'hello', 'user@macbook ~ % '],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.blocks()[0].output).toBe('hello');

		// Running `clear` via Warp Input + shell lifecycle clears all blocks and does not add a `clear` block
		tracker.onSubmittedCommand('clear');
		expect(tracker.blocks()).toHaveLength(0);
		expect(tracker.hasIntegration()).toBe(true);

		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/Users/dev',
			running: {
				command: 'clear',
				cwd: '/Users/dev',
				startedMs: 21100,
			},
		});
		expect(tracker.blocks()).toHaveLength(0);

		fake.setLines(['user@macbook ~ % '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/dev',
			last: {
				command: 'clear',
				cwd: '/Users/dev',
				exit: 0,
				startedMs: 21100,
				durationMs: 1,
			},
		});
		expect(tracker.blocks()).toHaveLength(0);

		// Subsequent command still captures cleanly with no stale lines
		tracker.onSubmittedCommand('echo after-clear');
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/dev',
			last: {
				command: 'echo after-clear',
				cwd: '/Users/dev',
				exit: 0,
				startedMs: 21200,
				durationMs: 1,
			},
		});
		fake.setLines(
			['user@macbook ~ % echo after-clear', 'after-clear', 'user@macbook ~ % '],
			2,
		);
		tracker.onWritten();
		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.blocks()[0].command).toBe('echo after-clear');
		expect(tracker.blocks()[0].output).toBe('after-clear');

		// Explicit clearBlocks() (Cmd+K / Ctrl+L) also wipes all blocks cleanly
		tracker.clearBlocks();
		expect(tracker.blocks()).toHaveLength(0);
		expect(tracker.hasIntegration()).toBe(true);
		expect(tracker.atPrompt()).toBe(true);
		tracker.dispose();
	});

	it('never leaks a bare shell prompt into output for fast zero-output commands even when lastPromptText is unseeded', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });

		// Simulate unseeded lastPromptText where viewport already has only the prompt line
		fake.setLines(['user@macbook ~ % true'], 0);
		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/Users/dev',
			running: {
				command: 'true',
				cwd: '/Users/dev',
				startedMs: 22000,
			},
		});
		fake.setLines(['user@macbook ~ % true', 'user@macbook ~ % '], 0);
		tracker.onWritten();
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/dev',
			last: {
				command: 'true',
				cwd: '/Users/dev',
				exit: 0,
				startedMs: 22000,
				durationMs: 0,
			},
		});
		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.blocks()[0].output).toBe('');

		// Also test when onSubmittedCommand seeds lastPromptText before a fast zero-output command
		fake.setLines(['user@macbook ~ % '], 0);
		tracker.onSubmittedCommand('touch /tmp/a');
		fake.setLines(['user@macbook ~ % touch /tmp/a', 'user@macbook ~ % '], 0);
		tracker.onWritten();
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/dev',
			last: {
				command: 'touch /tmp/a',
				cwd: '/Users/dev',
				exit: 0,
				startedMs: 22100,
				durationMs: 0,
			},
		});
		expect(tracker.blocks()).toHaveLength(2);
		expect(tracker.blocks()[1].output).toBe('');
		tracker.dispose();
	});

	it('does not strip legitimate stdout like "admin@Mac status %" when lastPromptText is unseeded and no prompt boundary arrived', () => {
		const fake = makeFakeTerm(10);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['admin@Mac ~ % ./status'], 0);
		tracker.onShell({
			integration: true,
			atPrompt: false,
			cwd: '/Users/dev',
			running: {
				command: './status',
				cwd: '/Users/dev',
				startedMs: 23000,
			},
		});
		// Output arrives while command is still running (atPrompt: false, lastPromptText unseeded)
		fake.setLines(['admin@Mac ~ % ./status', 'admin@Mac status %'], 1);
		tracker.onWritten();
		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.blocks()[0].output).toBe('admin@Mac status %');

		// Real prompt arrives and command finishes
		fake.setLines(
			['admin@Mac ~ % ./status', 'admin@Mac status %', 'admin@Mac ~ % '],
			2,
		);
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/Users/dev',
			last: {
				command: './status',
				cwd: '/Users/dev',
				exit: 0,
				startedMs: 23000,
				durationMs: 5,
			},
		});
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe('admin@Mac status %');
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

describe('createBlockTracker (authoritative runner-captured output)', () => {
	it('populates all 80 lines on 2 consecutive identical ls -la runs even with empty or identical xterm viewports and is never clobbered by onWritten()', () => {
		const fake = makeFakeTerm(24);
		const tracker = createBlockTracker({ term: fake.term });
		const lines80 = Array.from(
			{ length: 80 },
			(_, i) => `-rw-r--r-- file_${String(i + 1).padStart(2, '0')}.ts`,
		);
		const output80 = lines80.join('\n');
		const visibleTail = [...lines80.slice(-23), '$ '];

		// Run 1: viewport is still empty when onShell(last) arrives
		fake.setLines(['$ '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'ls -la',
				cwd: '/repo',
				exit: 0,
				startedMs: 1000,
				durationMs: 14,
				output: output80,
			},
		});

		expect(tracker.blocks()).toHaveLength(1);
		expect(tracker.blocks()[0].output).toBe(output80);
		expect(tracker.blocks()[0].lineCount).toBe(80);

		// Late xterm ScreenPush flushes only the bottom 23 lines — must NOT clobber the 80 lines
		fake.setLines(visibleTail, 23);
		tracker.onWritten();
		expect(tracker.blocks()[0].output).toBe(output80);
		expect(tracker.blocks()[0].lineCount).toBe(80);

		// Run 2: exact same ls -la produces an IDENTICAL 24-row viewport
		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'ls -la',
				cwd: '/repo',
				exit: 0,
				startedMs: 2000,
				durationMs: 12,
				output: output80,
			},
		});

		fake.setLines(visibleTail, 23);
		tracker.onWritten();

		const blocks = tracker.blocks();
		expect(blocks).toHaveLength(2);
		expect(blocks[1].output).toBe(output80);
		expect(blocks[1].lineCount).toBe(80);
		expect(tracker.getOutput(blocks[1].id)).toBe(output80);
		tracker.dispose();
	});

	it('treats authoritative empty output (silent command) as settled and does not scrape viewport', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['$ '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'true',
				cwd: '/repo',
				exit: 0,
				startedMs: 3000,
				durationMs: 1,
				output: '',
			},
		});

		fake.setLines(['$ true', 'unrelated leftover', '$ '], 2);
		tracker.onWritten();

		const blocks = tracker.blocks();
		expect(blocks).toHaveLength(1);
		expect(blocks[0].output).toBe('');
		expect(blocks[0].lineCount).toBe(0);
		expect(blocks[0].interactive).toBe(false);
		tracker.dispose();
	});

	it('marks runner-reported interactive alt-screen commands as interactive with empty output', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'my-tui-tool',
				cwd: '/repo',
				exit: 0,
				startedMs: 4000,
				durationMs: 500,
				interactive: true,
			},
		});

		const blocks = tracker.blocks();
		expect(blocks).toHaveLength(1);
		expect(blocks[0].interactive).toBe(true);
		expect(blocks[0].output).toBe('');
		expect(blocks[0].lineCount).toBe(0);
		tracker.dispose();
	});

	it('falls back to viewport diffing when state.last.output is undefined (older remote runner)', () => {
		const fake = makeFakeTerm(8);
		const tracker = createBlockTracker({ term: fake.term });

		fake.setLines(['$ '], 0);
		tracker.onWritten();

		tracker.onShell({
			integration: true,
			atPrompt: true,
			cwd: '/repo',
			last: {
				command: 'echo legacy',
				cwd: '/repo',
				exit: 0,
				startedMs: 5000,
				durationMs: 2,
			},
		});

		fake.setLines(['$ echo legacy', 'legacy', '$ '], 2);
		tracker.onWritten();

		const blocks = tracker.blocks();
		expect(blocks).toHaveLength(1);
		expect(blocks[0].output).toBe('legacy');
		expect(blocks[0].lineCount).toBe(1);
		tracker.dispose();
	});
});
