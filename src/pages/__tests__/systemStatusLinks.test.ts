import { readFileSync } from 'fs';
import { join } from 'path';

const root = join(__dirname, '../../..');
const read = (rel: string) =>
	readFileSync(join(root, rel), 'utf8').replace(/\s+/g, ' ');

describe('system status links', () => {
	it('links to https://status.tmgr.dev in public footer, docs nav, and settings about', () => {
		const footer = read('src/components/privacy/PrivacyLinks.vue');
		expect(footer).toContain(
			'href="https://status.tmgr.dev" target="_blank" rel="noopener noreferrer"',
		);
		expect(footer).toContain('data-testid="public-status-link"');
		expect(footer).toContain("$t('settingsPages.privacyLinks.status')");

		const docsNav = read('src/components/docs/DocsNav.vue');
		expect(docsNav).toContain(
			'href="https://status.tmgr.dev" target="_blank" rel="noopener noreferrer"',
		);
		expect(docsNav).toContain('data-testid="docs-status-link"');

		const settings = read('src/pages/Settings.vue');
		expect(settings).toContain(
			'href="https://status.tmgr.dev" target="_blank" rel="noopener noreferrer"',
		);
		expect(settings).toContain('data-testid="settings-status-link"');
		expect(settings).toContain("$t('settings.about.statusLink')");
	});
});
