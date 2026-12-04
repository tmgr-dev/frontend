import { readFileSync } from 'fs';
import { join } from 'path';
import { parse } from 'vue/compiler-sfc';

const read = (name: string): string =>
	readFileSync(join(__dirname, '..', 'components', name), 'utf8');
const template = (name: string): string =>
	parse(read(name)).descriptor.template?.content ?? '';

describe('DecisionTabs', () => {
	const source = template('DecisionTabs.vue');

	it('has a single root and three tab buttons without drag regions', () => {
		const { ast } = parse(read('DecisionTabs.vue')).descriptor.template!;
		expect(ast!.children.filter((n) => n.type === 1)).toHaveLength(1);
		expect(source.match(/<button/g)).toHaveLength(3);
		expect(source).not.toContain('data-tauri-drag-region');
	});

	it('reuses the decisions.tabs i18n keys and emits select', () => {
		for (const key of ['changes', 'checks', 'chat'])
			expect(source).toContain(`decisions.tabs.${key}`);
		expect(source).toContain("$emit('select', 'diff')");
		expect(source).toContain("$emit('select', 'checks')");
		expect(source).toContain("$emit('select', 'chat')");
		expect(source).toContain('v-if="showKbd"');
	});
});

describe('Decisions App header', () => {
	const app = template('App.vue');

	it('renders tabs only outside embedded mode, inside the titlebar', () => {
		expect(app).toMatch(
			/class="titlebar"[\s\S]*?<DecisionTabs\s+v-if="!embedded && current"[\s\S]*?class="balance"/,
		);
	});

	it('drops the sidebar brand row', () => {
		expect(template('QueueList.vue')).not.toMatch(/class="ws"|class="badge"/);
		expect(app).not.toContain(':subtitle=');
		expect(app).toMatch(/<footer class="statusbar">[\s\S]*?doom-sub/);
	});

	it('publishes tab state and listens for tab actions when embedded', () => {
		const script = read('App.vue');
		expect(script).toContain('tabsSync.push(next, next.tab !== prev.tab)');
		expect(script).toContain('onDecisionsTabSelect');
		expect(script).toContain('parseDecisionsTabAction');
		expect(script).toContain('this.unlistenTabSelect?.()');
	});
});
