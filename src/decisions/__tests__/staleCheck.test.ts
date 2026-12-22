/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import decisionsEn from '../../locales/en/decisions.json';
import decisionsRu from '../../locales/ru/decisions.json';
import { STILL_RELEVANT_PROMPT } from '../answer';
import {
	BULK_CHECK_CONCURRENCY,
	IDLE_BULK_CHECK,
	STALE_THRESHOLD_MS,
	hasUnansweredRecentStillRelevantCheck,
	isStaleForBulkCheck,
	lastActivityMs,
	runBulkStillRelevant,
	selectStaleCards,
	type BulkCheckProgress,
	type BulkCheckState,
} from '../staleCheck';
import { makeCard } from './fixtures';

const HOUR = 60 * 60 * 1000;
const NOW = 1_700_000_000_000;

const componentsDir = join(__dirname, '..', 'components');
const sfcCache = new Map<string, Component>();

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const run = (code: string, requireFn: (id: string) => unknown) => {
	const module = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', code)(
		module,
		module.exports,
		requireFn,
	);
	return module.exports;
};

const localRequire = (id: string): unknown => {
	if (id.startsWith('./')) return require(`../components/${id.slice(2)}`);
	if (id.startsWith('../')) return require(`../${id.slice(3)}`);
	if (id === '@/i18n') return require('../../i18n');
	return require(id);
};

const loadComponent = (name: string): Component => {
	const hit = sfcCache.get(name);
	if (hit) return hit;
	const filename = join(componentsDir, `${name}.vue`);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: name });
	const scriptExports = run(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: name,
		compilerOptions: { mode: 'module' },
	});
	comp.render = run(toCjs(tpl.code), localRequire).render;
	sfcCache.set(name, comp);
	return comp;
};

const mountQueueList = (opts: {
	staleCount?: number;
	bulkCheck?: BulkCheckState;
	clearIds?: string[];
	locale?: 'en' | 'ru';
}) => {
	const QueueList = loadComponent('QueueList');
	const emitted: number[] = [];
	const container = document.createElement('div');
	document.body.appendChild(container);
	const i18n = createI18n({
		legacy: false,
		locale: opts.locale ?? 'en',
		messages: {
			en: { decisions: decisionsEn },
			ru: { decisions: decisionsRu },
		},
	});
	const app = createApp({
		render() {
			return h(QueueList, {
				groups: [],
				selectedId: null,
				progress: { done: 0, total: 5, pending: 5, percent: 0 },
				clearIds: opts.clearIds ?? [],
				staleCount: opts.staleCount ?? 0,
				bulkCheck: opts.bulkCheck ?? IDLE_BULK_CHECK,
				onBulkStillRelevant: () => emitted.push(Date.now()),
			});
		},
	});
	app.use(i18n);
	app.mount(container);
	return {
		container,
		emitted,
		unmount: () => {
			app.unmount();
			container.remove();
		},
	};
};

describe('staleCheck', () => {
	it('uses an 8-hour threshold', () => {
		expect(STALE_THRESHOLD_MS).toBe(8 * HOUR);
		expect(BULK_CHECK_CONCURRENCY).toBe(3);
	});

	it('excludes cards younger than 8h and includes cards >= 8h', () => {
		const fresh = makeCard({
			id: 'fresh',
			created_ms: NOW - (STALE_THRESHOLD_MS - 1),
		});
		const exactBoundary = makeCard({
			id: 'exact',
			created_ms: NOW - STALE_THRESHOLD_MS,
		});
		const older = makeCard({
			id: 'older',
			created_ms: NOW - 12 * HOUR,
		});

		expect(isStaleForBulkCheck(fresh, NOW)).toBe(false);
		expect(isStaleForBulkCheck(exactBoundary, NOW)).toBe(true);
		expect(isStaleForBulkCheck(older, NOW)).toBe(true);
	});

	it('considers updated_ms and latest message timestamp for last activity', () => {
		const recentlyUpdated = makeCard({
			id: 'upd',
			created_ms: NOW - 24 * HOUR,
			updated_ms: NOW - 2 * HOUR,
		});
		const recentlyMessaged = makeCard({
			id: 'msg',
			created_ms: NOW - 24 * HOUR,
			messages: [
				{
					seq: 1,
					author: 'agent',
					text: 'working',
					created_ms: NOW - 3 * HOUR,
				},
			],
		});
		const oldEverything = makeCard({
			id: 'old',
			created_ms: NOW - 24 * HOUR,
			updated_ms: NOW - 10 * HOUR,
			messages: [
				{ seq: 1, author: 'agent', text: 'old', created_ms: NOW - 9 * HOUR },
			],
		});

		expect(lastActivityMs(recentlyUpdated)).toBe(NOW - 2 * HOUR);
		expect(lastActivityMs(recentlyMessaged)).toBe(NOW - 3 * HOUR);
		expect(lastActivityMs(oldEverything)).toBe(NOW - 9 * HOUR);

		expect(isStaleForBulkCheck(recentlyUpdated, NOW)).toBe(false);
		expect(isStaleForBulkCheck(recentlyMessaged, NOW)).toBe(false);
		expect(isStaleForBulkCheck(oldEverything, NOW)).toBe(true);
	});

	it('includes open and deferred cards and excludes answered, closed, dismissed', () => {
		const base = { created_ms: NOW - 10 * HOUR };
		expect(isStaleForBulkCheck(makeCard({ ...base, state: 'open' }), NOW)).toBe(
			true,
		);
		expect(
			isStaleForBulkCheck(makeCard({ ...base, state: 'deferred' }), NOW),
		).toBe(true);
		expect(
			isStaleForBulkCheck(makeCard({ ...base, state: 'answered' }), NOW),
		).toBe(false);
		expect(
			isStaleForBulkCheck(makeCard({ ...base, state: 'closed' }), NOW),
		).toBe(false);
		expect(
			isStaleForBulkCheck(makeCard({ ...base, state: 'dismissed' }), NOW),
		).toBe(false);
	});

	it('excludes cards that cannot be checked (session_gone, can_reply=false, dismiss-only)', () => {
		const base = { created_ms: NOW - 10 * HOUR };
		expect(
			isStaleForBulkCheck(makeCard({ ...base, session_gone: true }), NOW),
		).toBe(false);
		expect(
			isStaleForBulkCheck(makeCard({ ...base, can_reply: false }), NOW),
		).toBe(false);
		expect(
			isStaleForBulkCheck(
				makeCard({
					...base,
					reply_via: 'hook',
					source: { agent: 'claude-code' },
					push: false,
				}),
				NOW,
			),
		).toBe(false);
	});

	it('excludes cards that already have an unanswered Still relevant? check within 8h', () => {
		const recentCheck = makeCard({
			id: 'checked-recent',
			created_ms: NOW - 24 * HOUR,
			messages: [
				{
					seq: 1,
					author: 'owner',
					text: STILL_RELEVANT_PROMPT,
					created_ms: NOW - 2 * HOUR,
				},
			],
		});
		const oldCheck = makeCard({
			id: 'checked-old',
			created_ms: NOW - 24 * HOUR,
			messages: [
				{
					seq: 1,
					author: 'owner',
					text: STILL_RELEVANT_PROMPT,
					created_ms: NOW - 9 * HOUR,
				},
			],
		});

		expect(hasUnansweredRecentStillRelevantCheck(recentCheck, NOW)).toBe(true);
		expect(isStaleForBulkCheck(recentCheck, NOW)).toBe(false);

		expect(hasUnansweredRecentStillRelevantCheck(oldCheck, NOW)).toBe(false);
		expect(isStaleForBulkCheck(oldCheck, NOW)).toBe(true);
	});

	it('excludes cards currently in pending-send', () => {
		const card = makeCard({ id: 'c_pending', created_ms: NOW - 12 * HOUR });
		expect(
			isStaleForBulkCheck(card, NOW, { pendingIds: new Set(['c_pending']) }),
		).toBe(false);
		expect(
			isStaleForBulkCheck(card, NOW, { pendingIds: { c_pending: {} } }),
		).toBe(false);
		expect(
			isStaleForBulkCheck(card, NOW, { pendingIds: new Set(['other']) }),
		).toBe(true);
	});

	it('selectStaleCards filters only eligible stale cards', () => {
		const cards = [
			makeCard({ id: 'stale-1', created_ms: NOW - 10 * HOUR }),
			makeCard({ id: 'fresh-1', created_ms: NOW - 1 * HOUR }),
			makeCard({
				id: 'stale-2',
				state: 'deferred',
				created_ms: NOW - 9 * HOUR,
			}),
			makeCard({ id: 'pending-1', created_ms: NOW - 10 * HOUR }),
			makeCard({
				id: 'closed-1',
				state: 'closed',
				created_ms: NOW - 10 * HOUR,
			}),
		];
		const selected = selectStaleCards(cards, NOW, {
			pendingIds: new Set(['pending-1']),
		});
		expect(selected.map((c) => c.id)).toEqual(['stale-1', 'stale-2']);
	});
});

describe('runBulkStillRelevant', () => {
	it('runs with bounded concurrency and reports progress', async () => {
		let active = 0;
		let maxActive = 0;
		const seen: string[] = [];
		const progressUpdates: BulkCheckProgress[] = [];

		const result = await runBulkStillRelevant(
			['c1', 'c2', 'c3', 'c4', 'c5', 'c6', 'c7', 'c2'],
			async (id) => {
				active += 1;
				if (active > maxActive) maxActive = active;
				seen.push(id);
				await new Promise((resolve) => setTimeout(resolve, 10));
				active -= 1;
			},
			{
				concurrency: 3,
				onProgress: (progress) => progressUpdates.push(progress),
			},
		);

		expect(maxActive).toBeLessThanOrEqual(3);
		expect(maxActive).toBeGreaterThan(1);
		expect(seen).toHaveLength(7);
		expect(result).toEqual({
			total: 7,
			succeeded: 7,
			failed: 0,
			failedIds: [],
		});
		expect(progressUpdates).toHaveLength(7);
		expect(progressUpdates[progressUpdates.length - 1]).toEqual({
			completed: 7,
			total: 7,
			succeeded: 7,
			failed: 0,
		});
	});

	it('continues on errors and reports partial failures', async () => {
		const result = await runBulkStillRelevant(
			['ok1', 'fail1', 'ok2', 'fail2', 'ok3'],
			async (id) => {
				if (id.startsWith('fail')) throw new Error(`boom:${id}`);
			},
			{ concurrency: 2 },
		);

		expect(result.total).toBe(5);
		expect(result.succeeded).toBe(3);
		expect(result.failed).toBe(2);
		expect(result.failedIds.sort()).toEqual(['fail1', 'fail2']);
	});

	it('handles empty list cleanly', async () => {
		const send = jest.fn();
		const result = await runBulkStillRelevant([], send);
		expect(send).not.toHaveBeenCalled();
		expect(result).toEqual({
			total: 0,
			succeeded: 0,
			failed: 0,
			failedIds: [],
		});
	});
});

describe('QueueList bulk Still relevant? button', () => {
	it('hides the button when staleCount is 0 and idle', () => {
		const { container, unmount } = mountQueueList({ staleCount: 0 });
		expect(container.querySelector('[data-bulk-still-relevant]')).toBeNull();
		expect(
			container.querySelector('[data-bulk-still-relevant-status]'),
		).toBeNull();
		unmount();
	});

	it('shows the button with count and tooltip when staleCount > 0 and emits on click', async () => {
		const { container, emitted, unmount } = mountQueueList({ staleCount: 4 });
		const btn = container.querySelector<HTMLButtonElement>(
			'[data-bulk-still-relevant]',
		);
		expect(btn).not.toBeNull();
		expect(btn!.textContent?.trim()).toBe('Still relevant? (4)');
		expect(btn!.title).toBe('Check open cards older than 8h');
		expect(btn!.disabled).toBe(false);

		btn!.click();
		await nextTick();
		expect(emitted).toHaveLength(1);
		unmount();
	});

	it('shows disabled progress label while running', () => {
		const { container, emitted, unmount } = mountQueueList({
			staleCount: 0,
			bulkCheck: {
				status: 'running',
				completed: 3,
				total: 12,
				succeeded: 3,
				failed: 0,
			},
		});
		const btn = container.querySelector<HTMLButtonElement>(
			'[data-bulk-still-relevant]',
		);
		expect(btn).not.toBeNull();
		expect(btn!.disabled).toBe(true);
		expect(btn!.textContent?.trim()).toBe('Checking 3/12…');
		btn!.click();
		expect(emitted).toHaveLength(0);
		unmount();
	});

	it('shows completion status for all-ok and partial-failure runs', () => {
		const ok = mountQueueList({
			staleCount: 0,
			bulkCheck: {
				status: 'done',
				completed: 12,
				total: 12,
				succeeded: 12,
				failed: 0,
			},
		});
		const okStatus = ok.container.querySelector(
			'[data-bulk-still-relevant-status]',
		);
		expect(okStatus?.textContent?.trim()).toBe('Checked 12');
		expect(okStatus?.classList.contains('error')).toBe(false);
		ok.unmount();

		const partial = mountQueueList({
			staleCount: 2,
			bulkCheck: {
				status: 'done',
				completed: 12,
				total: 12,
				succeeded: 10,
				failed: 2,
			},
		});
		const partialStatus = partial.container.querySelector(
			'[data-bulk-still-relevant-status]',
		);
		expect(partialStatus?.textContent?.trim()).toBe('Checked 10, failed 2');
		expect(partialStatus?.classList.contains('error')).toBe(true);
		partial.unmount();
	});

	it('renders Russian copy when locale is ru', () => {
		const idle = mountQueueList({ staleCount: 4, locale: 'ru' });
		const btn = idle.container.querySelector<HTMLButtonElement>(
			'[data-bulk-still-relevant]',
		);
		expect(btn?.textContent?.trim()).toBe('Ещё актуально? (4)');
		expect(btn?.title).toBe('Проверить открытые карточки старше 8ч');
		idle.unmount();

		const running = mountQueueList({
			locale: 'ru',
			bulkCheck: {
				status: 'running',
				completed: 3,
				total: 12,
				succeeded: 3,
				failed: 0,
			},
		});
		expect(
			running.container
				.querySelector('[data-bulk-still-relevant]')
				?.textContent?.trim(),
		).toBe('Проверяю 3/12…');
		running.unmount();

		const done = mountQueueList({
			locale: 'ru',
			bulkCheck: {
				status: 'done',
				completed: 12,
				total: 12,
				succeeded: 10,
				failed: 2,
			},
		});
		expect(
			done.container
				.querySelector('[data-bulk-still-relevant-status]')
				?.textContent?.trim(),
		).toBe('Проверено 10, ошибок: 2');
		done.unmount();
	});

	it('wires App.vue to reuse STILL_RELEVANT_PROMPT via decisionsMessage without auto-closing', () => {
		const appSource = readFileSync(join(componentsDir, 'App.vue'), 'utf8');
		expect(appSource).toContain(':stale-count="staleCards.length"');
		expect(appSource).toContain(':bulk-check="bulkCheck"');
		expect(appSource).toContain(
			'@bulk-still-relevant="bulkCheckStillRelevant"',
		);
		expect(appSource).toContain('text: STILL_RELEVANT_PROMPT');
		expect(appSource).toContain('runBulkStillRelevant(');
	});
});
