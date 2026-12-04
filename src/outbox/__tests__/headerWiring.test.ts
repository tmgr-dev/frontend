import { readFileSync } from 'fs';
import { join } from 'path';
import { parse } from 'vue/compiler-sfc';

const read = (path: string): string =>
	readFileSync(join(__dirname, '..', path), 'utf8');

describe('Outbox titlebar in embedded mode', () => {
	const app =
		parse(read('components/App.vue')).descriptor.template?.content ?? '';

	it('does not render the header row when embedded', () => {
		expect(app).toMatch(/<header\s+v-if="!embedded"\s+class="ob-titlebar"/);
	});

	it('publishes the header state and answers header actions', () => {
		const script = read('components/App.vue');
		expect(script).toContain('headerSync.push(this.headerState, true)');
		expect(script).toContain('onOutboxHeaderAction(');
		expect(script).toContain(
			"if (action === 'focus') this.focusMode = !this.focusMode;",
		);
		expect(script).toContain('headerSync.dispose()');
	});

	it('drops the embedded-only titlebar CSS', () => {
		expect(read('outbox.css')).not.toContain('html.embedded .ob-titlebar');
	});
});
