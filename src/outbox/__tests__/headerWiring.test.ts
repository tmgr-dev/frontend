import { readFileSync } from 'fs';
import { join } from 'path';
import { parse } from 'vue/compiler-sfc';

const read = (path: string): string =>
	readFileSync(join(__dirname, '..', path), 'utf8');

describe('Outbox titlebar in embedded mode', () => {
	const app =
		parse(read('components/App.vue')).descriptor.template?.content ?? '';

	it('does not render the standalone header row when embedded', () => {
		expect(app).toMatch(/<header\s+v-if="!embedded"\s+class="ob-titlebar"/);
	});

	it('teleports progress, focus toggle, and pop-out into the unified shell topbar when embedded', () => {
		expect(app).toContain('to="#shell-topbar-left"');
		expect(app).toContain('to="#shell-topbar-right"');
		expect(app).toContain('data-testid="outbox-focus-toggle"');
		expect(app).toContain('data-testid="embedded-screen-pop-out"');
	});

	it('drops the embedded-only titlebar CSS', () => {
		expect(read('outbox.css')).not.toContain('html.embedded .ob-titlebar');
	});
});
