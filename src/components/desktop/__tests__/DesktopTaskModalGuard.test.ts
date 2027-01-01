import { readFileSync } from 'fs';
import { join } from 'path';

describe('App.vue TaskSidePanel docked-screen guard', () => {
	const appSource = readFileSync(join(__dirname, '../../../App.vue'), 'utf8');

	it('gates TaskSidePanel rendering on !activeScreen', () => {
		expect(appSource).toMatch(
			/<TaskSidePanel[\s\S]*?v-if="showTaskFormModalWindow && !activeScreen"/,
		);
	});

	it('returns false from showTaskFormModalWindow when activeScreen is set', () => {
		expect(appSource).toMatch(
			/showTaskFormModalWindow\(\)\s*\{\s*if \(this\.activeScreen\)\s*\{\s*return false;\s*\}/,
		);
	});

	it('imports and exposes activeScreen in setup', () => {
		expect(appSource).toMatch(
			/import\s*\{[^}]*\bactiveScreen\b[^}]*\}\s*from\s*'@\/components\/desktop\/rail\/activeScreen';/,
		);
	});
});

describe('DesktopHotkeys.vue task link routing', () => {
	const hotkeysSource = readFileSync(
		join(__dirname, '../DesktopHotkeys.vue'),
		'utf8',
	);

	it('passes openTaskWindow and preferTaskWindow using isOnTaskListOrBoard + activeScreen', () => {
		expect(hotkeysSource).toContain(
			"import { activeScreen } from '@/components/desktop/rail/activeScreen';",
		);
		expect(hotkeysSource).toContain(
			"import { isOnTaskListOrBoard } from '@/utils/openTaskInWorkspace';",
		);
		expect(hotkeysSource).toContain('openTaskWindow: guard(openTaskWindow)');
		expect(hotkeysSource).toMatch(
			/preferTaskWindow:\s*\(\)\s*=>\s*!isOnTaskListOrBoard\(\s*router\.currentRoute\?\.value,\s*activeScreen\.value,?\s*\)/,
		);
	});
});
