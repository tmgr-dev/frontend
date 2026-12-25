/**
 * @jest-environment jsdom
 */
import { buildPendingReply, serializeRepliesAndBody } from '../pendingReplies';
import {
	createQuickRepliesStore,
	MAX_QUICK_REPLIES,
	MAX_QUICK_REPLY_LENGTH,
	parseQuickRepliesEnvelope,
	QUICK_REPLIES_CLOUD_KEY,
	QUICK_REPLIES_STORAGE_KEY,
	sanitizeQuickReplies,
	type QuickRepliesCloudDeps,
} from '../quickReplies';

const makeCloudDeps = (opts?: {
	loggedIn?: boolean;
	remoteEnvelope?: unknown;
	failGet?: boolean;
	failPatch?: boolean;
}) => {
	const userSettings: Record<string, unknown> = {};
	const commit = jest.fn((mutation: string, payload: unknown) => {
		if (
			mutation === 'setUserSettings' &&
			payload &&
			typeof payload === 'object'
		) {
			Object.assign(userSettings, payload);
		}
	});
	const getUserSettings = jest.fn(async () => {
		if (opts?.failGet) throw new Error('network down');
		if (opts?.remoteEnvelope !== undefined) {
			userSettings[QUICK_REPLIES_CLOUD_KEY] = opts.remoteEnvelope;
		}
	});
	const patchUserSettings = jest.fn(async (patch: Record<string, unknown>) => {
		if (opts?.failPatch) throw new Error('patch failed');
		Object.assign(userSettings, patch);
	});
	const deps: QuickRepliesCloudDeps = {
		getUserSettings,
		patchUserSettings,
		store: {
			state: { userSettings },
			getters: { isLoggedIn: opts?.loggedIn ?? true },
			commit,
		},
	};
	return { deps, getUserSettings, patchUserSettings, commit, userSettings };
};

describe('quickReplies store and sync', () => {
	beforeEach(() => {
		localStorage.clear();
	});

	it('starts empty by default with no pre-populated chips', () => {
		const store = createQuickRepliesStore();
		expect(store.items).toEqual([]);
		expect(store.updatedAt).toBe(0);
	});

	it('recovers cleanly from corrupt localStorage JSON', () => {
		localStorage.setItem(QUICK_REPLIES_STORAGE_KEY, '{not-json');
		const store = createQuickRepliesStore();
		expect(store.items).toEqual([]);
	});

	it('adds, trims, deduplicates case-insensitively, and enforces max 5 items', () => {
		let tick = 1000;
		const { deps } = makeCloudDeps({ loggedIn: false });
		const store = createQuickRepliesStore({
			loadCloudDeps: async () => deps,
			now: () => ++tick,
		});

		expect(store.add('   ')).toEqual({ ok: false, reason: 'empty' });
		expect(store.add('  Да  ')).toEqual({ ok: true, value: 'Да' });
		expect(store.add('да')).toEqual({ ok: false, reason: 'duplicate' });
		expect(store.add('Делай\n  сейчас')).toEqual({
			ok: true,
			value: 'Делай сейчас',
		});
		expect(store.add('Нет')).toEqual({ ok: true, value: 'Нет' });
		expect(store.add('Потом')).toEqual({ ok: true, value: 'Потом' });
		expect(store.add('Ок')).toEqual({ ok: true, value: 'Ок' });
		expect(store.items).toHaveLength(MAX_QUICK_REPLIES);
		expect(store.add('Шестой')).toEqual({ ok: false, reason: 'limit' });

		const persisted = JSON.parse(
			localStorage.getItem(QUICK_REPLIES_STORAGE_KEY) || '{}',
		);
		expect(persisted.items).toEqual([
			'Да',
			'Делай сейчас',
			'Нет',
			'Потом',
			'Ок',
		]);
	});

	it('supports removing and reordering items', () => {
		const { deps } = makeCloudDeps({ loggedIn: false });
		const store = createQuickRepliesStore({
			loadCloudDeps: async () => deps,
		});

		store.add('Да');
		store.add('Нет');
		store.add('Потом');

		expect(store.move(2, 0)).toBe(true);
		expect(store.items).toEqual(['Потом', 'Да', 'Нет']);
		expect(store.move(0, 0)).toBe(false);
		expect(store.move(-1, 1)).toBe(false);

		expect(store.remove(1)).toBe(true);
		expect(store.items).toEqual(['Потом', 'Нет']);
		expect(store.remove(99)).toBe(false);
	});

	it('sanitizes and truncates long strings cleanly', () => {
		const longText = 'a'.repeat(MAX_QUICK_REPLY_LENGTH + 20);
		expect(sanitizeQuickReplies([longText, '  ', 123, 'ok', 'OK'])).toEqual([
			'a'.repeat(MAX_QUICK_REPLY_LENGTH),
			'ok',
		]);
		expect(parseQuickRepliesEnvelope(['Yes', 'No'])?.items).toEqual([
			'Yes',
			'No',
		]);
		expect(
			parseQuickRepliesEnvelope({ version: 2, items: ['Yes'] }),
		).toBeNull();
	});

	it('pulls newer quick replies from TMGR user/settings and caches locally', async () => {
		const { deps, getUserSettings } = makeCloudDeps({
			loggedIn: true,
			remoteEnvelope: {
				version: 1,
				updatedAt: 5000,
				items: ['Да', 'Делай'],
			},
		});
		const store = createQuickRepliesStore({
			loadCloudDeps: async () => deps,
		});

		const res = await store.syncFromCloud();
		expect(getUserSettings).toHaveBeenCalledTimes(1);
		expect(res).toEqual({ status: 'pulled', updatedAt: 5000 });
		expect(store.items).toEqual(['Да', 'Делай']);

		const cached = JSON.parse(
			localStorage.getItem(QUICK_REPLIES_STORAGE_KEY) || '{}',
		);
		expect(cached).toEqual({
			version: 1,
			updatedAt: 5000,
			items: ['Да', 'Делай'],
		});
	});

	it('pushes newer local quick replies to TMGR user/settings on sync', async () => {
		localStorage.setItem(
			QUICK_REPLIES_STORAGE_KEY,
			JSON.stringify({
				version: 1,
				updatedAt: 2000,
				items: ['Делай'],
			}),
		);
		const { deps, patchUserSettings, commit } = makeCloudDeps({
			loggedIn: true,
			remoteEnvelope: {
				version: 1,
				updatedAt: 100,
				items: ['Old'],
			},
		});
		const store = createQuickRepliesStore({
			loadCloudDeps: async () => deps,
			now: () => 2000,
		});

		const res = await store.syncFromCloud();
		expect(res).toEqual({ status: 'pushed', updatedAt: 2000 });
		expect(patchUserSettings).toHaveBeenCalledWith({
			[QUICK_REPLIES_CLOUD_KEY]: {
				version: 1,
				updatedAt: 2000,
				items: ['Делай'],
			},
		});
		expect(commit).toHaveBeenCalledWith(
			'setUserSettings',
			expect.objectContaining({
				[QUICK_REPLIES_CLOUD_KEY]: {
					version: 1,
					updatedAt: 2000,
					items: ['Делай'],
				},
			}),
		);
	});

	it('falls back gracefully when offline or user/settings request fails', async () => {
		const offline = makeCloudDeps({ loggedIn: false });
		const storeOffline = createQuickRepliesStore({
			loadCloudDeps: async () => offline.deps,
		});
		expect(await storeOffline.syncFromCloud()).toEqual({
			status: 'offline',
			updatedAt: 0,
		});

		const failing = makeCloudDeps({
			loggedIn: true,
			failGet: true,
			failPatch: true,
		});
		const storeFailing = createQuickRepliesStore({
			loadCloudDeps: async () => failing.deps,
			now: () => 3000,
		});
		expect(storeFailing.add('Потом')).toEqual({ ok: true, value: 'Потом' });
		expect(await storeFailing.syncFromCloud()).toEqual({
			status: 'offline',
			updatedAt: 3000,
		});
		expect(storeFailing.items).toEqual(['Потом']);
	});

	it('stacks multiple quoted quick replies cleanly into one outgoing message', () => {
		const mid = 'm_0123456789abcdef0123456789abcdef';
		const first = buildPendingReply('pr_1', {
			kind: 'message',
			roomKey: 'r1',
			messageId: mid,
			excerpt: 'Run database migration?',
			comment: 'Да',
		});
		const second = buildPendingReply('pr_2', {
			kind: 'message',
			roomKey: 'r1',
			messageId: mid,
			excerpt: 'Deploy to staging too?',
			comment: 'Потом',
		});

		const serialized = serializeRepliesAndBody([first, second], '');
		expect(serialized).toBe(
			`[msg:${mid}]\n> Run database migration?\n\nДа\n\n[msg:${mid}]\n> Deploy to staging too?\n\nПотом`,
		);
	});

	it('pulls legacy bare-array cloud settings on a fresh client', async () => {
		const { deps } = makeCloudDeps({
			loggedIn: true,
			remoteEnvelope: ['Да', 'Нет'],
		});
		const store = createQuickRepliesStore({
			loadCloudDeps: async () => deps,
			now: () => 4000,
		});

		const res = await store.syncFromCloud();
		expect(res).toEqual({ status: 'pulled', updatedAt: 4000 });
		expect(store.items).toEqual(['Да', 'Нет']);
	});

	it('serializes rapid edits so older cloud pushes never overwrite newer state', async () => {
		let tick = 1000;
		const patches: unknown[] = [];
		const deps: QuickRepliesCloudDeps = {
			getUserSettings: jest.fn(async () => undefined),
			patchUserSettings: jest.fn(async (patch) => {
				patches.push(patch);
			}),
			store: {
				state: { userSettings: {} },
				getters: { isLoggedIn: true },
				commit: jest.fn(),
			},
		};
		const store = createQuickRepliesStore({
			loadCloudDeps: async () => deps,
			now: () => ++tick,
		});

		store.add('Да');
		store.add('Делай');
		store.add('Нет');
		await store.pushToCloud();

		expect(patches.length).toBe(1);
		expect(patches[0]).toEqual({
			[QUICK_REPLIES_CLOUD_KEY]: {
				version: 1,
				updatedAt: store.updatedAt,
				items: ['Да', 'Делай', 'Нет'],
			},
		});
	});
});
