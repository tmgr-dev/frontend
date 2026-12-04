import { readFileSync } from 'fs';
import { join } from 'path';

const source = readFileSync(
	join(__dirname, '..', 'TerminalScreen.vue'),
	'utf8',
);

describe('TerminalScreen embedded header', () => {
	it('hides the tabs row when embedded', () => {
		expect(source).toMatch(/<div v-if="!embedded" class="ts-tabs"/);
	});

	it('maps every titlebar action', () => {
		expect(source).toContain('onTerminalHeaderAction(onHeaderAction)');
		for (const fragment of [
			"msg.action === 'select'",
			"msg.action === 'close'",
			"msg.action === 'new'",
			"msg.action === 'autocomplete'",
			"msg.action === 'polish'",
			'headerSync.resend()',
			'closeTab(msg.id',
			'toggleAutocomplete()',
			'if (llmReady.value) togglePolish()',
		])
			expect(source).toContain(fragment);
	});
});
