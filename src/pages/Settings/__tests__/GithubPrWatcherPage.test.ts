import { readFileSync } from 'fs';
import { join } from 'path';

const read = (...parts: string[]) =>
	readFileSync(join(__dirname, '..', '..', '..', ...parts), 'utf8');

describe('github pr watcher route', () => {
	const routes = read('router', 'routes.js');

	it('is gated by the github module and uses the settings layout', () => {
		const block = routes.slice(
			routes.indexOf('/settings/integrations/github-pr-watcher'),
		);
		const route = block.slice(0, block.indexOf('name:'));
		expect(route).toContain("gatedPage(\n\t\t\t'github'");
		expect(route).toContain('returnAfterLogin: true');
		expect(route).toContain('settingsLayout: true');
	});
});

describe('GithubPrWatcherPage', () => {
	const source = read('pages', 'Settings', 'GithubPrWatcherPage.vue');

	it('loads, saves and polls via the githubPrWatcher API client', () => {
		expect(source).toContain('getGithubPrWatcherConfig');
		expect(source).toContain('updateGithubPrWatcherConfig');
		expect(source).toContain('pollGithubPrWatcherNow');
	});

	it('limits mutations and manual poll to workspace owners', () => {
		expect(source).toContain('canManage');
		expect(source).toContain('v-if="canManage"');
		expect(source).toContain('settings.githubPrWatcher.ownerOnly');
	});

	it('guards form and save against initial load failure', () => {
		expect(source).toContain('v-else-if="!loaded"');
		expect(source).toContain('if (!loaded.value || !canManage.value) return;');
	});
});
