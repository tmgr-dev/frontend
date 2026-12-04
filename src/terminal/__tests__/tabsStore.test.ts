import { createLayout, sessionIds, setSession, splitFocused } from '../layout';
import {
	emptyTabs,
	loadTabs,
	newTab,
	restoreTabs,
	saveTabs,
	TABS_KEY,
	type StorageLike,
} from '../tabsStore';

const memory = (): StorageLike & { data: Map<string, string> } => {
	const data = new Map<string, string>();
	return {
		data,
		getItem: (key) => data.get(key) ?? null,
		setItem: (key, value) => void data.set(key, value),
	};
};

describe('terminal tabs store', () => {
	it('persists and restores tabs', () => {
		const storage = memory();
		let state = newTab(emptyTabs(), 's1');
		state = newTab(state, 's2');
		saveTabs(state, storage);
		expect(loadTabs(['s1', 's2'], storage)).toEqual(state);
	});

	it('restores the active tab and keeps ids unique afterwards', () => {
		const storage = memory();
		let state = newTab(emptyTabs(), 's1');
		state = newTab(state, 's2');
		saveTabs({ ...state, active: 't1' }, storage);
		const loaded = loadTabs(['s1', 's2'], storage);
		expect(loaded.active).toBe('t1');
		expect(newTab(loaded, 's3').tabs.map((t) => t.id)).toEqual([
			't1',
			't2',
			't3',
		]);
	});

	it('drops session ids that are not in the list and tabs left empty', () => {
		const storage = memory();
		let state = newTab(emptyTabs(), 's1');
		state = newTab(state, 's2');
		const split = splitFocused(state.tabs[1].layout, 'row');
		state.tabs[1].layout = setSession(split, split.focus, 's3');
		saveTabs(state, storage);
		const loaded = loadTabs(['s3'], storage);
		expect(loaded.tabs.map((t) => t.id)).toEqual(['t2']);
		expect(JSON.stringify(loaded.tabs[0].layout.root).includes('"s2"')).toBe(
			false,
		);
		expect(loaded.active).toBe('t2');
	});

	it('tolerates invalid stored data', () => {
		const storage = memory();
		for (const bad of ['not json', '42', '{"tabs":5}', '{"tabs":[{"id":1}]}']) {
			storage.data.set(TABS_KEY, bad);
			expect(loadTabs(['s1'], storage)).toEqual(emptyTabs());
		}
		expect(
			restoreTabs({ tabs: [{ id: 't1', layout: { root: 1 } }] }, ['s1']).tabs,
		).toEqual([]);
	});

	it('tolerates storage that throws', () => {
		const broken: StorageLike = {
			getItem: () => {
				throw new Error('denied');
			},
			setItem: () => {
				throw new Error('denied');
			},
		};
		expect(loadTabs(['s1'], broken)).toEqual(emptyTabs());
		expect(() => saveTabs(newTab(emptyTabs(), 's1'), broken)).not.toThrow();
		expect(loadTabs(['s1'], null)).toEqual(emptyTabs());
	});

	it('creates a tab layout around the given session', () => {
		expect(newTab(emptyTabs(), 's1').tabs[0].layout).toEqual(
			createLayout('s1'),
		);
	});

	it('never saves remote panes and drops tabs left empty', () => {
		const storage = memory();
		let state = newTab(emptyTabs(), 's1');
		state = newTab(state, 'r1', 'link:box');
		const split = splitFocused(createLayout('s2'), 'row');
		state = {
			...state,
			tabs: [
				...state.tabs,
				{
					id: 't9',
					layout: setSession(split, split.focus, 'r2', 'link:box'),
				},
			],
			active: 't2',
		};
		saveTabs(state, storage);
		const raw = JSON.parse(storage.data.get(TABS_KEY) as string);
		expect(JSON.stringify(raw)).not.toContain('link:box');
		expect(raw.tabs.map((t: { id: string }) => t.id)).toEqual(['t1', 't9']);
		expect(raw.active).toBe('t1');
		expect(sessionIds(raw.tabs[1].layout)).toEqual(['s2']);
		expect(loadTabs(['s1', 's2', 'r1', 'r2'], storage).tabs).toHaveLength(2);
	});

	it('loading stored data drops remote panes', () => {
		const storage = memory();
		const split = splitFocused(createLayout('s1'), 'row');
		const layout = setSession(split, split.focus, 'r1', 'link:box');
		storage.setItem(
			TABS_KEY,
			JSON.stringify({
				tabs: [
					{ id: 't1', layout },
					{ id: 't2', layout: createLayout('r2', 'link:box') },
				],
				active: 't2',
				seq: 2,
			}),
		);
		const loaded = loadTabs(['s1', 'r1', 'r2'], storage);
		expect(loaded.tabs).toHaveLength(1);
		expect(sessionIds(loaded.tabs[0].layout)).toEqual(['s1']);
		expect(loaded.active).toBe('t1');
	});
});
