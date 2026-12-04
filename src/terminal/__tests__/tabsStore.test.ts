import { createLayout, sessionIds, setSession, splitFocused } from '../layout';
import {
	applyRestore,
	droppedUnsettledRemotes,
	emptyTabs,
	loadTabs,
	newTab,
	restoreTabs,
	saveTabs,
	storedRemoteSessions,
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

	it('flags stored remote panes that a failed list would drop', () => {
		const storage = memory();
		let state = newTab(emptyTabs(), 's1');
		state = newTab(state, 'r1', 'link:box');
		saveTabs(state, storage);
		const none = () => false;
		const all = () => true;
		expect(droppedUnsettledRemotes(['s1'], none, storage)).toBe(true);
		expect(droppedUnsettledRemotes(['s1'], all, storage)).toBe(false);
		expect(droppedUnsettledRemotes(['s1', 'r1'], none, storage)).toBe(false);
		expect(droppedUnsettledRemotes([], none, memory())).toBe(false);
	});

	it('a retry keeps tabs opened while the restore was pending', () => {
		let stored = newTab(emptyTabs(), 's1');
		stored = newTab(stored, 'r1', 'link:box');
		const storage = memory();
		saveTabs(stored, storage);
		const mount = loadTabs(['s1'], storage);
		expect(mount.tabs).toHaveLength(1);
		const opened = newTab(mount, 'n1');
		const retry = applyRestore(opened, loadTabs(['s1', 'r1'], storage), false);
		const sessions = retry.tabs.map((t) => sessionIds(t.layout));
		expect(sessions).toContainEqual(['n1']);
		expect(sessions).toContainEqual(['r1']);
		expect(retry.active).toBe(opened.active);
		expect(retry.seq).toBe(opened.seq);
	});

	it('a retry refills a restored tab pane and an untouched state is replaced', () => {
		let stored = newTab(emptyTabs(), 's1');
		stored = {
			...stored,
			tabs: [
				{
					...stored.tabs[0],
					layout: setSession(
						splitFocused(stored.tabs[0].layout, 'row'),
						'p2',
						'r1',
						'link:box',
					),
				},
			],
		};
		const storage = memory();
		saveTabs(stored, storage);
		const mount = loadTabs(['s1'], storage);
		const loaded = loadTabs(['s1', 'r1'], storage);
		const merged = applyRestore(mount, loaded, false);
		expect(sessionIds(merged.tabs[0].layout)).toEqual(['s1', 'r1']);
		expect(applyRestore(mount, loaded, true)).toBe(loaded);
	});

	it('lists stored panes of held machines only', () => {
		const storage = memory();
		let state = newTab(emptyTabs(), 's1');
		state = newTab(state, 'r1', 'link:box');
		state = newTab(state, 'r2', 'link:other');
		saveTabs(state, storage);
		expect(storedRemoteSessions((m) => m === 'link:box', storage)).toEqual([
			'r1',
		]);
		expect(storedRemoteSessions(() => false, storage)).toEqual([]);
		const kept = loadTabs(['s1', 'r1'], storage);
		expect(kept.tabs).toHaveLength(2);
	});
});
