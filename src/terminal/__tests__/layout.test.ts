import {
	clearSession,
	closeLeaf,
	createLayout,
	deserializeLayout,
	focusLeaf,
	focusedLeaf,
	leaves,
	removeSession,
	retainSessions,
	serializeLayout,
	sessionIds,
	setSession,
	splitFocused,
} from '../layout';

describe('terminal layout', () => {
	it('starts as one focused pane', () => {
		const layout = createLayout('s1');
		expect(leaves(layout.root)).toHaveLength(1);
		expect(focusedLeaf(layout).session).toBe('s1');
	});

	it('splits right and focuses the new empty pane', () => {
		const layout = splitFocused(createLayout('s1'), 'row');
		expect(layout.root).toMatchObject({ kind: 'split', dir: 'row' });
		expect(leaves(layout.root).map((l) => l.session)).toEqual(['s1', null]);
		expect(focusedLeaf(layout).session).toBeNull();
	});

	it('splits down inside an existing split', () => {
		let layout = splitFocused(createLayout('s1'), 'row');
		layout = setSession(layout, layout.focus, 's2');
		layout = splitFocused(layout, 'col');
		expect(leaves(layout.root)).toHaveLength(3);
		expect(layout.root).toMatchObject({
			kind: 'split',
			dir: 'row',
			b: { kind: 'split', dir: 'col' },
		});
	});

	it('collapses the parent when a pane closes and focuses the sibling', () => {
		let layout = splitFocused(createLayout('s1'), 'row');
		layout = setSession(layout, layout.focus, 's2');
		const closed = closeLeaf(layout, layout.focus);
		expect(closed?.root).toEqual({ kind: 'leaf', id: 'p1', session: 's1' });
		expect(closed?.focus).toBe('p1');
	});

	it('keeps focus when an unfocused pane closes', () => {
		let layout = splitFocused(createLayout('s1'), 'row');
		layout = focusLeaf(layout, 'p1');
		const closed = closeLeaf(layout, 'p2');
		expect(closed?.focus).toBe('p1');
	});

	it('collapses a nested split to its sibling subtree', () => {
		let layout = splitFocused(createLayout('s1'), 'row');
		layout = splitFocused(layout, 'col');
		const closed = closeLeaf(layout, 'p3');
		expect(leaves(closed!.root).map((l) => l.id)).toEqual(['p1', 'p2']);
		expect(closed?.focus).toBe('p2');
	});

	it('returns null when the last pane closes', () => {
		expect(closeLeaf(createLayout('s1'), 'p1')).toBeNull();
	});

	it('ignores closing an unknown pane', () => {
		const layout = createLayout('s1');
		expect(closeLeaf(layout, 'nope')).toBe(layout);
	});

	it('lists, clears and prunes sessions', () => {
		let layout = splitFocused(createLayout('s1'), 'row');
		layout = setSession(layout, layout.focus, 's2');
		expect(sessionIds(layout)).toEqual(['s1', 's2']);
		expect(sessionIds(clearSession(layout, 's1'))).toEqual(['s2']);
		expect(sessionIds(retainSessions(layout, new Set(['s2'])))).toEqual(['s2']);
	});

	it('removes leaves for a killed session and closes the tab when none remain', () => {
		expect(removeSession(createLayout('s1'), 's1')).toBeNull();
		let split = splitFocused(createLayout('s1'), 'row');
		split = setSession(split, split.focus, 's2');
		const afterKill = removeSession(split, 's2');
		expect(afterKill?.root).toEqual({ kind: 'leaf', id: 'p1', session: 's1' });
		expect(afterKill?.focus).toBe('p1');
		expect(removeSession(split, 'other')).toBe(split);
	});

	it('round-trips through JSON', () => {
		let layout = splitFocused(createLayout('s1'), 'row');
		layout = setSession(layout, layout.focus, 's2');
		layout = splitFocused(layout, 'col');
		const copy = deserializeLayout(
			JSON.parse(JSON.stringify(serializeLayout(layout))),
		);
		expect(copy).toEqual(layout);
	});

	it('rejects malformed layouts', () => {
		const good = serializeLayout(createLayout('s1'));
		expect(deserializeLayout(null)).toBeNull();
		expect(deserializeLayout({ ...good, focus: 'zz' })).toBeNull();
		expect(deserializeLayout({ ...good, seq: 'x' })).toBeNull();
		expect(
			deserializeLayout({
				...good,
				root: { kind: 'leaf', id: 'p1', session: 5 },
			}),
		).toBeNull();
		expect(
			deserializeLayout({
				...good,
				root: { kind: 'split', dir: 'diag', a: good.root, b: good.root },
			}),
		).toBeNull();
	});
});
