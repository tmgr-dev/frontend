export type SplitDir = 'row' | 'col';

export interface LeafNode {
	kind: 'leaf';
	id: string;
	session: string | null;
	machine?: string;
}

export interface SplitNode {
	kind: 'split';
	dir: SplitDir;
	a: LayoutNode;
	b: LayoutNode;
}

export type LayoutNode = LeafNode | SplitNode;

export interface Layout {
	root: LayoutNode;
	focus: string;
	seq: number;
}

const MAX_DEPTH = 8;
const MAX_LEAVES = 16;

export const leaves = (node: LayoutNode): LeafNode[] =>
	node.kind === 'leaf' ? [node] : [...leaves(node.a), ...leaves(node.b)];

const leafSession = (
	leaf: LeafNode,
	session: string | null,
	machine?: string,
): LeafNode => {
	const { machine: _drop, ...rest } = leaf;
	return machine && session
		? { ...rest, session, machine }
		: { ...rest, session };
};

export const createLayout = (
	session: string | null,
	machine?: string,
): Layout => ({
	root: leafSession(
		{ kind: 'leaf', id: 'p1', session: null },
		session,
		machine,
	),
	focus: 'p1',
	seq: 1,
});

export const focusedLeaf = (layout: Layout): LeafNode =>
	leaves(layout.root).find((leaf) => leaf.id === layout.focus) ??
	leaves(layout.root)[0];

export const sessionIds = (layout: Layout): string[] =>
	leaves(layout.root).flatMap((leaf) => (leaf.session ? [leaf.session] : []));

export const mapLeaves = (
	node: LayoutNode,
	fn: (leaf: LeafNode) => LayoutNode,
): LayoutNode =>
	node.kind === 'leaf'
		? fn(node)
		: {
				...node,
				a: mapLeaves(node.a, fn),
				b: mapLeaves(node.b, fn),
			};

export const focusLeaf = (layout: Layout, id: string): Layout =>
	leaves(layout.root).some((leaf) => leaf.id === id)
		? { ...layout, focus: id }
		: layout;

export const setSession = (
	layout: Layout,
	leafId: string,
	session: string | null,
	machine?: string,
): Layout => ({
	...layout,
	root: mapLeaves(layout.root, (leaf) =>
		leaf.id === leafId ? leafSession(leaf, session, machine) : leaf,
	),
});

export const clearSession = (layout: Layout, session: string): Layout => ({
	...layout,
	root: mapLeaves(layout.root, (leaf) =>
		leaf.session === session ? leafSession(leaf, null) : leaf,
	),
});

export const removeSession = (
	layout: Layout,
	session: string,
): Layout | null => {
	let rest: Layout | null = layout;
	for (const leaf of leaves(layout.root)) {
		if (rest && leaf.session === session) {
			rest = closeLeaf(rest, leaf.id);
		}
	}
	return rest;
};

export const retainSessions = (layout: Layout, live: Set<string>): Layout => ({
	...layout,
	root: mapLeaves(layout.root, (leaf) =>
		leaf.session && !live.has(leaf.session) ? leafSession(leaf, null) : leaf,
	),
});

export const splitFocused = (layout: Layout, dir: SplitDir): Layout => {
	if (leaves(layout.root).length >= MAX_LEAVES) return layout;
	const id = `p${layout.seq + 1}`;
	const fresh: LeafNode = { kind: 'leaf', id, session: null };
	return {
		seq: layout.seq + 1,
		focus: id,
		root: mapLeaves(layout.root, (leaf) =>
			leaf.id === layout.focus
				? { kind: 'split', dir, a: leaf, b: fresh }
				: leaf,
		),
	};
};

const removeLeaf = (
	node: LayoutNode,
	id: string,
): { node: LayoutNode | null; sibling: LayoutNode | null } => {
	if (node.kind === 'leaf') {
		return { node: node.id === id ? null : node, sibling: null };
	}
	const a = removeLeaf(node.a, id);
	if (a.node === null) return { node: node.b, sibling: node.b };
	const b = removeLeaf(node.b, id);
	if (b.node === null) return { node: node.a, sibling: node.a };
	if (a.sibling) return { node: { ...node, a: a.node }, sibling: a.sibling };
	if (b.sibling) return { node: { ...node, b: b.node }, sibling: b.sibling };
	return { node: { ...node, a: a.node, b: b.node }, sibling: null };
};

export const closeLeaf = (layout: Layout, id: string): Layout | null => {
	if (!leaves(layout.root).some((leaf) => leaf.id === id)) return layout;
	const { node, sibling } = removeLeaf(layout.root, id);
	if (node === null) return null;
	const focus =
		layout.focus === id ? leaves(sibling ?? node)[0].id : layout.focus;
	return { ...layout, root: node, focus };
};

const isRecord = (value: unknown): value is Record<string, unknown> =>
	typeof value === 'object' && value !== null && !Array.isArray(value);

const parseNode = (
	value: unknown,
	depth: number,
	ids: Set<string>,
): LayoutNode | null => {
	if (!isRecord(value) || depth > MAX_DEPTH) return null;
	if (value.kind === 'leaf') {
		const { id, session, machine } = value;
		if (typeof id !== 'string' || id.length === 0 || id.length > 16)
			return null;
		if (session !== null && typeof session !== 'string') return null;
		if (ids.has(id) || ids.size >= MAX_LEAVES) return null;
		if (
			machine !== undefined &&
			(typeof machine !== 'string' ||
				machine.length === 0 ||
				machine.length > 80)
		) {
			return null;
		}
		ids.add(id);
		return leafSession({ kind: 'leaf', id, session: null }, session, machine);
	}
	if (value.kind === 'split') {
		if (value.dir !== 'row' && value.dir !== 'col') return null;
		const a = parseNode(value.a, depth + 1, ids);
		const b = a && parseNode(value.b, depth + 1, ids);
		return a && b ? { kind: 'split', dir: value.dir, a, b } : null;
	}
	return null;
};

export const serializeLayout = (layout: Layout): Layout =>
	JSON.parse(JSON.stringify(layout)) as Layout;

export const deserializeLayout = (value: unknown): Layout | null => {
	if (!isRecord(value)) return null;
	const ids = new Set<string>();
	const root = parseNode(value.root, 0, ids);
	if (!root) return null;
	const { focus, seq } = value;
	if (typeof focus !== 'string' || !ids.has(focus)) return null;
	if (typeof seq !== 'number' || !Number.isInteger(seq) || seq < ids.size) {
		return null;
	}
	return { root, focus, seq };
};
