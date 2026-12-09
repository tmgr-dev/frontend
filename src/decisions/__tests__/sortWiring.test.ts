import { readFileSync } from 'fs';
import { join } from 'path';
import { parse } from 'vue/compiler-sfc';

const read = (name: string): string =>
	readFileSync(join(__dirname, '..', 'components', name), 'utf8');

const template = (name: string): string =>
	parse(read(name)).descriptor.template?.content ?? '';

describe('queue sort wiring', () => {
	it('renders a select over all keys and a direction toggle hidden for default', () => {
		const source = template('QueueList.vue');
		expect(source).toMatch(
			/<select[\s\S]*?:value="sort\.key"[\s\S]*?@change="onSortKey"[\s\S]*?v-for="key in sortKeys"/,
		);
		expect(source).toMatch(
			/v-if="sort\.key !== 'default'"[\s\S]*?@click="toggleSortDir"/,
		);
	});

	it('emits the natural direction on a key change and the flipped one on toggle', () => {
		const source = read('QueueList.vue');
		expect(source).toMatch(
			/onSortKey[\s\S]*?\$emit\('update:sort', \{ key, dir: naturalDir\(key\) \}\)/,
		);
		expect(source).toMatch(
			/toggleSortDir[\s\S]*?this\.sort\.dir === 'asc' \? 'desc' : 'asc'/,
		);
	});

	it('hides the group header and labels each card for flat groups', () => {
		const source = template('QueueList.vue');
		expect(source).toContain('v-else-if="!group.flat"');
		expect(source).toContain('v-if="group.pinned || group.flat"');
	});

	it('persists the choice and keeps the selection out of the sort path', () => {
		const app = read('App.vue');
		expect(app).toMatch(
			/setSort\(sort: QueueSort\) \{[\s\S]*?writePlace\(SORT_STORE, sort\)/,
		);
		expect(app).toMatch(/sort: readPlace\(SORT_STORE, parseSort\)/);
		expect(template('App.vue')).toContain('@update:sort="setSort"');
	});
});
