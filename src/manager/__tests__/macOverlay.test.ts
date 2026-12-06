/**
 * @jest-environment jsdom
 */
import { readFileSync } from 'fs';
import { join } from 'path';
import { applyMacOverlayClass, MAC_OVERLAY_CLASS } from '../macOverlay';

describe('applyMacOverlayClass', () => {
	beforeEach(() => {
		document.documentElement.classList.remove(MAC_OVERLAY_CLASS);
	});

	it('adds mac-overlay on macOS desktop', () => {
		expect(applyMacOverlayClass({ desktop: true, platform: 'macos' })).toBe(
			true,
		);
		expect(document.documentElement.classList.contains(MAC_OVERLAY_CLASS)).toBe(
			true,
		);
	});

	it('does not add mac-overlay on Windows, Linux, or browser', () => {
		for (const env of [
			{ desktop: true, platform: 'windows' as const },
			{ desktop: true, platform: 'linux' as const },
			{ desktop: false, platform: 'macos' as const },
			{ desktop: true, platform: null },
		]) {
			document.documentElement.classList.add(MAC_OVERLAY_CLASS);
			expect(applyMacOverlayClass(env)).toBe(false);
			expect(
				document.documentElement.classList.contains(MAC_OVERLAY_CLASS),
			).toBe(false);
		}
	});
});

describe('macOS overlay titlebar wiring and CSS order', () => {
	const root = join(__dirname, '..');
	const mainTs = readFileSync(join(root, 'main.ts'), 'utf8');
	const appVue = readFileSync(join(root, 'App.vue'), 'utf8');
	const css = readFileSync(join(root, 'manager.css'), 'utf8');

	it('applies mac-overlay in main.ts before mount', () => {
		expect(mainTs).toMatch(/applyMacOverlayClass\s*\(\s*\)/);
	});

	it('places a draggable .side-titlebar above .top inside aside.side', () => {
		const sideStart = appVue.indexOf('<aside class="side">');
		const titlebarIdx = appVue.indexOf('class="side-titlebar"', sideStart);
		const topIdx = appVue.indexOf('class="top"', sideStart);
		const actionsIdx = appVue.indexOf('class="top-actions"', topIdx);
		expect(sideStart).toBeGreaterThan(-1);
		expect(titlebarIdx).toBeGreaterThan(sideStart);
		expect(topIdx).toBeGreaterThan(titlebarIdx);
		expect(actionsIdx).toBeGreaterThan(topIdx);
		expect(appVue.slice(titlebarIdx, topIdx)).toContain(
			'data-tauri-drag-region',
		);
	});

	it('keeps mac-overlay titlebar rules after base rules with sufficient clearance', () => {
		const baseBar = css.indexOf('.manager .side .side-titlebar {');
		const macBar = css.indexOf(
			'html.mac-overlay .manager .side .side-titlebar {',
		);
		expect(baseBar).toBeGreaterThan(-1);
		expect(macBar).toBeGreaterThan(baseBar);

		const macBarBlock = css.slice(macBar, css.indexOf('}', macBar) + 1);
		expect(macBarBlock).toContain('display: block;');
		const heightMatch = macBarBlock.match(/height:\s*(\d+)px;/);
		expect(heightMatch).not.toBeNull();
		expect(Number(heightMatch![1])).toBeGreaterThanOrEqual(36);
		expect(macBarBlock).toContain('position: fixed;');
	});

	it('pads the app shell below the full-width mac titlebar except in embedded mode', () => {
		const shellRule = css.match(
			/html\.mac-overlay:not\(\.embedded\) \.manager\.app-shell \{[^}]+\}/,
		);
		expect(shellRule?.[0]).toContain('padding-top: 38px;');
	});

	it('aligns sidebar header button heights and prevents label wrap', () => {
		const btnRule = css.match(/\.manager \.side \.top \.btn\.sm\s*\{[^}]+\}/);
		const ibdRule = css.match(/\.manager \.side \.top \.ibd\s*\{[^}]+\}/);
		const labelRule = css.match(/\.manager \.side \.top b\s*\{[^}]+\}/);

		expect(btnRule?.[0]).toContain('height: 28px;');
		expect(btnRule?.[0]).toContain('white-space: nowrap;');
		expect(ibdRule?.[0]).toContain('height: 28px;');
		expect(ibdRule?.[0]).toContain('width: 28px;');
		expect(labelRule?.[0]).toContain('text-overflow: ellipsis;');
		expect(labelRule?.[0]).toContain('white-space: nowrap;');
	});
});
