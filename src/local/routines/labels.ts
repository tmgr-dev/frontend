import {
	LocalHttpError,
	type BatchStatement,
	type LocalContext,
} from '../types';
import type { RoutineCategoryJson } from './recurrence';

export const MAX_LABELS = 50;
export const MAX_PER_ROUTINE = 10;
export const MAX_NAME = 32;

const COLOR = /^#[0-9a-fA-F]{6}$/;
const CATEGORIES = ['none', 'work', 'health', 'learn', 'home', 'social'];

export interface RoutineLabelView {
	id: number;
	name: string;
	color: string;
	builtin_key: string | null;
}

export interface RoutineLabelJson extends RoutineLabelView {
	position: number;
}

const unprocessable = (message: string) => new LocalHttpError(422, message);

const notFoundLabel = () => new LocalHttpError(404, 'Routine label not found');

const view = (row: any): RoutineLabelView => ({
	id: Number(row.id),
	name: row.name,
	color: row.color,
	builtin_key: row.builtin_key ?? null,
});

const json = (row: any): RoutineLabelJson => ({
	...view(row),
	position: Number(row.position ?? 0),
});

export const normalizeName = (raw: unknown): string => {
	const name = typeof raw === 'string' ? raw.trim() : '';
	if (!name || name.length > MAX_NAME)
		throw unprocessable(`name must be 1-${MAX_NAME} characters`);
	return name;
};

export const normalizeColor = (raw: unknown): string => {
	if (typeof raw !== 'string' || !COLOR.test(raw))
		throw unprocessable('color must look like #rrggbb');
	return raw.toLowerCase();
};

const duplicateName = () =>
	unprocessable('A label with this name already exists');

const allLabels = (ctx: LocalContext): Promise<any[]> =>
	ctx.db.select<any>(
		`SELECT id, name, color, builtin_key, position FROM routine_labels ORDER BY position, id`,
	);

export const listLabels = async (ctx: LocalContext) =>
	(await allLabels(ctx)).map(json);

export const createLabel = async (ctx: LocalContext, body: any) => {
	const name = normalizeName(body?.name);
	const color = normalizeColor(body?.color);
	const existing = await allLabels(ctx);
	if (existing.length >= MAX_LABELS)
		throw unprocessable(`At most ${MAX_LABELS} labels`);
	if (existing.some((l) => l.name.toLowerCase() === name.toLowerCase()))
		throw duplicateName();
	const position = existing.reduce((m, l) => Math.max(m, l.position), -1) + 1;
	const now = ctx.now().toISOString();
	const result = await ctx.db.execute(
		`INSERT INTO routine_labels (name, color, builtin_key, position, created_at, updated_at)
		 VALUES (?, ?, NULL, ?, ?, ?)`,
		[name, color, position, now, now],
	);
	return {
		id: Number(result.lastInsertId),
		name,
		color,
		builtin_key: null,
		position,
	};
};

export const updateLabel = async (ctx: LocalContext, id: number, body: any) => {
	const [current] = await ctx.db.select<any>(
		`SELECT id, name, color, builtin_key, position FROM routine_labels WHERE id = ?`,
		[id],
	);
	if (!current) throw notFoundLabel();
	const name = body?.name == null ? current.name : normalizeName(body.name);
	const color =
		body?.color == null ? current.color : normalizeColor(body.color);
	if (body?.position != null && !(Number(body.position) >= 0))
		throw unprocessable('position must not be negative');
	const position =
		body?.position == null ? Number(current.position) : Number(body.position);
	const others = await ctx.db.select<any>(
		`SELECT name FROM routine_labels WHERE id <> ?`,
		[id],
	);
	if (others.some((l) => l.name.toLowerCase() === name.toLowerCase()))
		throw duplicateName();
	await ctx.db.execute(
		`UPDATE routine_labels SET name = ?, color = ?, position = ?, updated_at = ? WHERE id = ?`,
		[name, color, position, ctx.now().toISOString(), id],
	);
	return json({ ...current, name, color, position });
};

export const recomputeCategories = (ids: number[]): BatchStatement[] =>
	ids.length
		? [
				{
					sql: `UPDATE routines SET routine_category = COALESCE((
							SELECT l.builtin_key FROM routine_label_links k JOIN routine_labels l ON l.id = k.label_id
							WHERE k.routine_id = routines.id ORDER BY k.position, k.label_id LIMIT 1), 'none')
						WHERE id IN (${ids.map(() => '?').join(', ')})`,
					params: ids,
				},
			]
		: [];

export const deleteLabel = async (ctx: LocalContext, id: number) => {
	const [current] = await ctx.db.select<any>(
		`SELECT id FROM routine_labels WHERE id = ?`,
		[id],
	);
	if (!current) throw notFoundLabel();
	const carried = await ctx.db.select<{ routine_id: number }>(
		`SELECT routine_id FROM routine_label_links WHERE label_id = ?`,
		[id],
	);
	await ctx.db.batch([
		{ sql: `DELETE FROM routine_label_links WHERE label_id = ?`, params: [id] },
		{ sql: `DELETE FROM routine_labels WHERE id = ?`, params: [id] },
		...recomputeCategories(carried.map((r) => Number(r.routine_id))),
	]);
};

/** Labels per routine in order, for every routine or just the given ones. */
export const loadLinks = async (
	ctx: LocalContext,
	routineIds?: number[],
): Promise<Map<number, RoutineLabelView[]>> => {
	const out = new Map<number, RoutineLabelView[]>();
	if (routineIds && !routineIds.length) return out;
	const rows = await ctx.db.select<any>(
		`SELECT k.routine_id, l.id, l.name, l.color, l.builtin_key
		 FROM routine_label_links k JOIN routine_labels l ON l.id = k.label_id
		 ${routineIds ? `WHERE k.routine_id IN (${routineIds.map(() => '?').join(', ')})` : ''}
		 ORDER BY k.routine_id, k.position, l.id`,
		routineIds ?? [],
	);
	for (const row of rows) {
		const list = out.get(Number(row.routine_id)) ?? [];
		list.push(view(row));
		out.set(Number(row.routine_id), list);
	}
	return out;
};

export const attachLabels = async <T extends { id?: any }>(
	ctx: LocalContext,
	rows: (T | null | undefined)[],
): Promise<void> => {
	const present = rows.filter((r): r is T => !!r);
	const links = await loadLinks(
		ctx,
		present.map((r) => Number(r.id)),
	);
	for (const row of present)
		(row as any).routine_labels = links.get(Number(row.id)) ?? [];
};

export const derivedCategory = (labels: RoutineLabelView[]): string =>
	labels[0]?.builtin_key ?? 'none';

/** The `{id,name,color}` an entry shows: the first label when it is a built-in, else General. */
export const categoryOf = (labels: RoutineLabelView[]): RoutineCategoryJson =>
	labels[0]?.builtin_key
		? {
				id: labels[0].builtin_key,
				name: labels[0].name,
				color: labels[0].color,
			}
		: { id: 'none', name: 'General', color: '#888888' };

export const labelEntries = <
	E extends {
		task_id: number;
		routine_category: RoutineCategoryJson;
		routine_labels?: RoutineLabelView[];
	},
>(
	entries: E[],
	links: Map<number, RoutineLabelView[]>,
): void => {
	for (const entry of entries) {
		const own = links.get(entry.task_id) ?? [];
		if (own.length) entry.routine_category = categoryOf(own);
		entry.routine_labels = own;
	}
};

const resolveIds = async (
	ctx: LocalContext,
	raw: unknown,
): Promise<number[]> => {
	if (!Array.isArray(raw))
		throw unprocessable('routine_label_ids must be a list of label ids');
	const ids: number[] = [];
	for (const value of raw) {
		if (value == null)
			throw unprocessable('routine_label_ids must not contain null');
		const id = Number(value);
		if (!Number.isInteger(id))
			throw unprocessable('routine_label_ids contains an unknown label');
		if (!ids.includes(id)) ids.push(id);
	}
	if (ids.length > MAX_PER_ROUTINE)
		throw unprocessable(`At most ${MAX_PER_ROUTINE} labels per routine`);
	if (ids.length) {
		const known = await ctx.db.select<{ id: number }>(
			`SELECT id FROM routine_labels WHERE id IN (${ids.map(() => '?').join(', ')})`,
			ids,
		);
		if (known.length !== ids.length)
			throw unprocessable('routine_label_ids contains an unknown label');
	}
	return ids;
};

const legacyIds = async (
	ctx: LocalContext,
	category: string,
	routineId: number | null,
): Promise<number[] | null> => {
	if (!CATEGORIES.includes(category))
		throw unprocessable(
			'routine_category must be one of none, work, health, learn, home, social',
		);
	const current =
		routineId == null
			? []
			: ((await loadLinks(ctx, [routineId])).get(routineId) ?? []);
	if (category === derivedCategory(current)) return null;
	const ids: number[] = [];
	if (category !== 'none') {
		const [builtin] = await ctx.db.select<{ id: number }>(
			`SELECT id FROM routine_labels WHERE builtin_key = ?`,
			[category],
		);
		if (builtin) ids.push(Number(builtin.id));
	}
	for (const label of current) if (!label.builtin_key) ids.push(label.id);
	return ids;
};

/**
 * The label ids a routine write asks for, or null for "leave the labels alone". `routine_label_ids`
 * wins over the legacy `routine_category`. Validates before anything is written.
 */
export const planLabels = async (
	ctx: LocalContext,
	body: any,
	routineId: number | null,
): Promise<number[] | null> => {
	if (body?.routine_label_ids != null)
		return resolveIds(ctx, body.routine_label_ids);
	if (body?.routine_category != null)
		return legacyIds(ctx, body.routine_category, routineId);
	return null;
};

export const labelStatements = async (
	ctx: LocalContext,
	routineId: number,
	ids: number[] | null,
): Promise<BatchStatement[]> => {
	if (ids == null) return [];
	const rows = ids.length
		? await ctx.db.select<any>(
				`SELECT id, builtin_key FROM routine_labels WHERE id = ?`,
				[ids[0]],
			)
		: [];
	return [
		{
			sql: `DELETE FROM routine_label_links WHERE routine_id = ?`,
			params: [routineId],
		},
		...ids.map((id, position) => ({
			sql: `INSERT INTO routine_label_links (routine_id, label_id, position) VALUES (?, ?, ?)`,
			params: [routineId, id, position],
		})),
		{
			sql: `UPDATE routines SET routine_category = ? WHERE id = ?`,
			params: [rows[0]?.builtin_key ?? 'none', routineId],
		},
	];
};

export const applyLabels = async (
	ctx: LocalContext,
	routineId: number,
	ids: number[] | null,
): Promise<void> => {
	const statements = await labelStatements(ctx, routineId, ids);
	if (statements.length) await ctx.db.batch(statements);
};
