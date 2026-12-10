import { readFileSync } from 'fs';
import { join } from 'path';

const source = readFileSync(
	join(__dirname, '../SidebarPagesSection.vue'),
	'utf8',
);
const template = source.slice(0, source.indexOf('<script'));
const header = template.slice(
	template.indexOf('absolute top-3.5 right-3'),
	template.indexOf('v-if="!loaded"'),
);
const tree = template.slice(template.indexOf('pages-sidebar-tree'));

describe('SidebarPagesSection', () => {
	it('puts All pages and Archive links into the header action group', () => {
		expect(header).toContain('pages-sidebar-all-pages');
		expect(header).toContain('pages-sidebar-archive');
		expect(header).toContain('`/${workspaceCode}/pages`');
		expect(header).toContain('`/${workspaceCode}/pages/_/archive`');
		expect(header).toContain("$t('pages.nav.sidebar.allPages')");
		expect(header).toContain("$t('pages.nav.sidebar.archive')");
		expect(header.match(/:aria-label=/g)?.length).toBeGreaterThanOrEqual(4);
	});

	it('has no bottom links after the tree', () => {
		expect(tree).not.toContain('<router-link');
	});

	it('lets the tree grow without its own scroll', () => {
		expect(template).not.toMatch(/max-h-\[/);
		expect(template).not.toContain('overflow-y-auto');
	});
});
