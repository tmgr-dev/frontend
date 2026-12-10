import { readFileSync } from 'fs';
import { join } from 'path';

const source = readFileSync(
	join(__dirname, '../SidebarPagesSection.vue'),
	'utf8',
);
const template = source.slice(0, source.indexOf('<script'));
const headerStart = template.indexOf('absolute top-3.5 right-3');
const headerEnd = template.indexOf('v-if="!loaded"');
const treeStart = template.indexOf('pages-sidebar-tree');
const header = template.slice(headerStart, headerEnd);
const tree = template.slice(treeStart);

describe('SidebarPagesSection', () => {
	it('finds the markers the other tests slice on', () => {
		expect(headerStart).toBeGreaterThan(-1);
		expect(headerEnd).toBeGreaterThan(headerStart);
		expect(treeStart).toBeGreaterThan(-1);
	});

	it('puts All pages and Archive links into the header action group', () => {
		expect(header).toContain('pages-sidebar-all-pages');
		expect(header).toContain('pages-sidebar-archive');
		expect(header).toContain('`/${workspaceCode}/pages`');
		expect(header).toContain('`/${workspaceCode}/pages/_/archive`');
		expect(header).toContain("$t('pages.nav.sidebar.allPages')");
		expect(header).toContain("$t('pages.nav.sidebar.archive')");
		expect(header).toMatch(
			/pages\.nav\.sidebar\.allPages'\)"\s+data-testid="pages-sidebar-all-pages"/,
		);
		expect(header).toMatch(
			/:aria-label="\$t\('pages\.nav\.sidebar\.archive'\)"\s+data-testid="pages-sidebar-archive"/,
		);
	});

	it('has no bottom links after the tree', () => {
		expect(tree).not.toContain('<router-link');
	});

	it('lets the tree grow without its own scroll', () => {
		expect(tree.slice(0, 200)).not.toMatch(/max-h-|overflow-/);
	});
});
