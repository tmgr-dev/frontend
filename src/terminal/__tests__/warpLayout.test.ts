import {
	isAlternateScreen,
	watchAlternateScreen,
	type AltScreenTermLike,
} from '@/runner-terminal/altScreen';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const read = (rel: string) => readFileSync(join(process.cwd(), rel), 'utf8');

describe('xterm alternate-screen detection helpers', () => {
	it('detects alternate screen from active buffer type or modes.alternateScreen', () => {
		expect(
			isAlternateScreen({
				buffer: { active: { type: 'normal' } },
			}),
		).toBe(false);

		expect(
			isAlternateScreen({
				buffer: { active: { type: 'alternate' } },
			}),
		).toBe(true);

		expect(
			isAlternateScreen({
				buffer: { active: { type: 'normal' } },
				modes: { alternateScreen: true },
			}),
		).toBe(true);
	});

	it('subscribes to buffer.onBufferChange, emits initial state, and disposes cleanly', () => {
		const listeners: Array<(buf: { type?: string }) => void> = [];
		let disposed = false;
		const term: AltScreenTermLike = {
			buffer: {
				active: { type: 'normal' },
				onBufferChange(listener) {
					listeners.push(listener);
					return {
						dispose() {
							disposed = true;
							listeners.length = 0;
						},
					};
				},
			},
		};

		const events: boolean[] = [];
		const sub = watchAlternateScreen(term, (active) => events.push(active));
		listeners.forEach((fn) => fn({ type: 'alternate' }));
		listeners.forEach((fn) => fn({ type: 'normal' }));
		sub.dispose();
		listeners.forEach((fn) => fn({ type: 'alternate' }));

		expect(events).toEqual([false, true, false]);
		expect(disposed).toBe(true);
	});

	it('immediately reports true when already in alternate screen on subscribe', () => {
		const term: AltScreenTermLike = {
			buffer: {
				active: { type: 'alternate' },
				onBufferChange: () => ({ dispose: () => undefined }),
			},
		};
		const events: boolean[] = [];
		const sub = watchAlternateScreen(term, (active) => events.push(active));
		sub.dispose();
		expect(events).toEqual([true]);
	});
});

describe('Single-surface Warp layout & hover-only block chrome invariants', () => {
	const bar = read('src/terminal/CommandBlocksBar.vue');
	const editor = read('src/terminal/WarpInputEditor.vue');
	const pane = read('src/terminal/TerminalPane.vue');
	const settingsComp = read(
		'src/components/desktop/DesktopTerminalSettings.vue',
	);
	const settingsPage = read('src/pages/Settings.vue');
	const css = read('src/terminal/terminal.css');

	it('implements Warp Classic x TMGR Agentic blocks chrome in CommandBlocksBar.vue', () => {
		expect(bar).not.toContain('data-testid="command-blocks-tray"');
		expect(bar).not.toContain('data-testid="blocks-toggle"');
		expect(bar).not.toContain('class="tb-bar"');
		expect(bar).toContain('data-testid="warp-blocks-surface"');
		expect(bar).toContain('class="tb-spacer"');
		expect(bar).toContain('class="tb-gutter"');
		expect(bar).toContain('data-testid="block-hover-actions"');
		expect(bar).toContain('data-testid="block-ask-wrong-cta"');
		expect(bar).toContain("✦ Ask agent what's wrong →");
		expect(bar).toContain('data-testid="blocks-selection-bar"');
		expect(bar).toContain('class="tb-sel-bar"');
		expect(bar).toContain('data-testid="running-raw-pty"');
		expect(bar).toMatch(
			/v-if="block\.status !== 'running'"[\s\S]*?data-testid="block-hover-actions"/,
		);
		expect(bar).toContain("$emit('focus-terminal')");
	});

	it('implements seamless Warp Classic bottom dock with $ Shell | # AI toggle and no red focus border', () => {
		expect(editor).toContain('data-testid="warp-input-mode-seg"');
		expect(editor).toContain('data-testid="warp-mode-shell"');
		expect(editor).toContain('data-testid="warp-mode-ai"');
		expect(editor).toContain('$ Shell');
		expect(editor).toContain('# AI');
		expect(editor).toContain("emit('submit-ai'");
		expect(css).toMatch(/\.wi-row\s*\{[\s\S]*?border:\s*0;/);
		expect(css).toMatch(
			/\.wi-wrap:focus-within\s*\{[\s\S]*?border-top-color:\s*var\(--tm-warp-accent-border\);/,
		);
		expect(css).not.toMatch(/\.wi-row:focus-within/);
	});

	it('wires Settings toggle and Cmd+Shift+I through the same shared Warp Mode preference', () => {
		expect(settingsPage).toContain('DesktopTerminalSettings');
		expect(settingsComp).toContain(
			'data-testid="desktop-warp-terminal-switch"',
		);
		expect(settingsComp).toContain('loadWarpInputFlag');
		expect(settingsComp).toContain('saveWarpInputFlag');
		expect(settingsComp).toContain('subscribeWarpInputFlag');
		expect(pane).toContain('saveWarpInputFlag(nextEnabled)');
		expect(pane).toContain('subscribeWarpInputFlag');
	});

	it('wires single-surface Warp mode and fullscreen alt-screen fit/resize in TerminalPane.vue', () => {
		expect(pane).toContain('evaluateTerminalSurface');
		expect(pane).toContain('v-if="showBlocksSurface"');
		expect(pane).toContain("'tp-host-bg': showBlocksSurface");
		expect(pane).toContain('tabindex="-1"');
		expect(pane).toContain(':inert="showBlocksSurface"');
		expect(pane).toContain(
			':aria-hidden="showBlocksSurface ? \'true\' : undefined"',
		);
		expect(pane).toContain(':running="!warpInputActive"');
		expect(pane).toContain(
			'xterm.term.options.disableStdin = nextBlocksSurface;',
		);
		expect(pane).toContain(
			'xterm.term.options.disableStdin = showBlocksSurface.value;',
		);
		expect(pane).toContain('paneEl.value?.focus({ preventScroll: true })');
		expect(pane).toContain('@focus-terminal="focusActiveInput"');
		expect(pane).toContain('@switch-raw-pty="onToggleWarpMode"');
		expect(pane).toContain('watchAlternateScreen(xterm.term, handleAltScreen)');
		expect(pane).toContain('isAlternateScreen(xterm.term)');
		expect(pane).toContain('blockTracker?.onAltScreen(active)');
		expect(pane).toContain('scheduleFitAndResize()');
		expect(pane).toContain('isWarpClearKey(event, mac)');
		expect(pane).toContain('isWarpClearLineKey(event)');
		expect(pane).toContain('blockTracker?.clearBlocks()');
		expect(pane).toContain('if (!warpInputActive.value) return;');
		expect(editor).toContain('if (props.running) return;');
		expect(editor).toMatch(
			/key:\s*'Ctrl-c'[\s\S]*?if\s*\(props\.running\)\s*\{[\s\S]*?emit\('interrupt'\);[\s\S]*?const sel = ed\.state\.selection\.main;/,
		);
		expect(pane).toContain(
			'if (!showBlocksSurface.value || blocks.value.length === 0) return;',
		);
		expect(bar).not.toContain('v-if="blocks.length > 0"');
		expect(pane).toContain('if (props.focused) focusActiveInput();');
		expect(pane).toContain('watch(warpEditorRef');
		expect(pane).toContain('blockTracker?.onSubmittedCommand(command)');
		const screen = read('src/terminal/TerminalScreen.vue');
		expect(screen).toContain('removeSession(l, target.id)');
		expect(screen).not.toContain('clearSession(l, target.id)');
		expect(screen).toContain('@click="selectTab(tab.id)"');
		expect(screen).toContain('clearTerminalInPane');
	});

	it('styles blocks surface as full-height flex-1 and hides block actions until hover/selection', () => {
		expect(css).not.toContain('.tb-tray {');
		expect(css).toContain('.tb-surface {');
		expect(css).toContain('.tp-host.tp-host-bg {');
		expect(css).toMatch(
			/\.tb-actions\s*\{[\s\S]*?opacity:\s*0;[\s\S]*?pointer-events:\s*none;/,
		);
		expect(css).toMatch(
			/\.tb-card:hover\s+\.tb-actions[\s\S]*?opacity:\s*1;[\s\S]*?pointer-events:\s*auto;/,
		);
	});
});
