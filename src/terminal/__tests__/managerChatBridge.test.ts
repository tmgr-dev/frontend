import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const read = (rel: string) => readFileSync(join(process.cwd(), rel), 'utf8');

describe('Terminal -> Manager Chat bridge wiring', () => {
	it('wires staged draft commands in Rust and Manager App.vue', () => {
		const lib = read('src-tauri/src/lib.rs');
		expect(lib).toContain('manager::manager_stage_draft');
		expect(lib).toContain('manager::manager_take_staged_draft');

		const api = read('src/manager/api.ts');
		expect(api).toContain(
			"invoke<void>('manager_stage_draft', { room, text })",
		);
		expect(api).toContain(
			"invoke<StagedDraft | null>('manager_take_staged_draft')",
		);
		expect(api).toContain("listen('manager://stage-draft'");

		const app = read('src/manager/App.vue');
		expect(app).toContain('managerTakeStagedDraft()');
		expect(app).toContain('onManagerStageDraft(');
		expect(app).toContain('applyStagedDraft()');
		expect(app).toContain('await this.store.select(key)');
	});

	it('wires CommandBlocksBar and ManagerChatPicker into TerminalPane.vue', () => {
		const pane = read('src/terminal/TerminalPane.vue');
		expect(pane).toContain('CommandBlocksBar');
		expect(pane).toContain('ManagerChatPicker');
		expect(pane).toContain('createBlockTracker');
		expect(pane).toContain('isBlockNavKey');
	});
});
