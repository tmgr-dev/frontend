import { readFileSync } from 'fs';
import { join } from 'path';

const source = readFileSync(
	join(__dirname, '..', 'TerminalScreen.vue'),
	'utf8',
);

describe('TerminalScreen embedded header', () => {
	it('hides the standalone tabs row when embedded', () => {
		expect(source).toMatch(/<div v-if="!embedded" class="ts-tabs"/);
	});

	it('teleports tabs and actions directly into shell topbar slots when active', () => {
		expect(source).toContain('to="#shell-topbar-left"');
		expect(source).toContain('to="#shell-topbar-right"');
		expect(source).toContain('data-testid="embedded-terminal-tabs"');
		expect(source).toContain('data-testid="embedded-screen-pop-out"');
		expect(source).not.toContain('onTerminalHeaderAction');
		expect(source).not.toContain('terminal_header_state');
	});
});
