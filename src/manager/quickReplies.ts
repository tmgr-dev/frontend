import { reactive } from 'vue';

export const MAX_QUICK_REPLIES = 5;
export const MAX_QUICK_REPLY_LENGTH = 80;
export const QUICK_REPLIES_STORAGE_KEY = 'tmgr.manager.quickReplies.v1';
export const QUICK_REPLIES_CLOUD_KEY = 'managerQuickReplies';

export interface QuickRepliesEnvelope {
	version: 1;
	updatedAt: number;
	items: string[];
}

export type QuickReplyAddError = 'empty' | 'duplicate' | 'limit';

export interface QuickReplyAddResult {
	ok: boolean;
	reason?: QuickReplyAddError;
	value?: string;
}

export interface QuickRepliesSyncResult {
	status: 'synced' | 'pushed' | 'pulled' | 'offline';
	updatedAt: number;
}

export interface QuickRepliesCloudDeps {
	getUserSettings: () => Promise<unknown>;
	patchUserSettings: (settings: Record<string, any>) => Promise<unknown>;
	store: {
		state: Record<string, any>;
		getters: Record<string, any>;
		commit: (mutation: string, payload?: unknown) => void;
	};
}

const isRecord = (v: unknown): v is Record<string, unknown> =>
	Boolean(v) && typeof v === 'object' && !Array.isArray(v);

export const normalizeQuickReplyText = (raw: unknown): string => {
	if (typeof raw !== 'string') return '';
	return raw.replace(/\s+/g, ' ').trim().slice(0, MAX_QUICK_REPLY_LENGTH);
};

export const sanitizeQuickReplies = (raw: unknown): string[] => {
	if (!Array.isArray(raw)) return [];
	const seen = new Set<string>();
	const out: string[] = [];
	for (const entry of raw) {
		const cleaned = normalizeQuickReplyText(entry);
		if (!cleaned) continue;
		const key = cleaned.toLowerCase();
		if (seen.has(key)) continue;
		seen.add(key);
		out.push(cleaned);
		if (out.length >= MAX_QUICK_REPLIES) break;
	}
	return out;
};

export const parseQuickRepliesEnvelope = (
	raw: unknown,
): QuickRepliesEnvelope | null => {
	if (Array.isArray(raw)) {
		return {
			version: 1,
			updatedAt: 0,
			items: sanitizeQuickReplies(raw),
		};
	}
	if (!isRecord(raw) || raw.version !== 1 || !Array.isArray(raw.items)) {
		return null;
	}
	const updatedAt =
		typeof raw.updatedAt === 'number' &&
		Number.isFinite(raw.updatedAt) &&
		raw.updatedAt >= 0
			? Math.floor(raw.updatedAt)
			: 0;
	return {
		version: 1,
		updatedAt,
		items: sanitizeQuickReplies(raw.items),
	};
};

const readLocalEnvelope = (): QuickRepliesEnvelope => {
	try {
		const raw = globalThis.localStorage?.getItem(QUICK_REPLIES_STORAGE_KEY);
		if (!raw) return { version: 1, updatedAt: 0, items: [] };
		const parsed = parseQuickRepliesEnvelope(JSON.parse(raw));
		return parsed ?? { version: 1, updatedAt: 0, items: [] };
	} catch {
		return { version: 1, updatedAt: 0, items: [] };
	}
};

const writeLocalEnvelope = (envelope: QuickRepliesEnvelope): void => {
	try {
		globalThis.localStorage?.setItem(
			QUICK_REPLIES_STORAGE_KEY,
			JSON.stringify(envelope),
		);
	} catch {
		return;
	}
};

const defaultLoadCloudDeps = async (): Promise<QuickRepliesCloudDeps> => {
	const [{ getUserSettings, patchUserSettings }, storeMod] = await Promise.all([
		import('@/actions/tmgr/user'),
		import('@/store'),
	]);
	return {
		getUserSettings,
		patchUserSettings,
		store: storeMod.default as QuickRepliesCloudDeps['store'],
	};
};

export interface QuickRepliesStore {
	items: string[];
	updatedAt: number;
	add: (text: string) => QuickReplyAddResult;
	remove: (index: number) => boolean;
	move: (fromIndex: number, toIndex: number) => boolean;
	replaceAll: (next: string[]) => void;
	reloadFromStorage: () => void;
	pushToCloud: () => Promise<QuickRepliesSyncResult>;
	syncFromCloud: () => Promise<QuickRepliesSyncResult>;
}

export function createQuickRepliesStore(options?: {
	loadCloudDeps?: () => Promise<QuickRepliesCloudDeps>;
	now?: () => number;
}): QuickRepliesStore {
	const loadDeps = options?.loadCloudDeps ?? defaultLoadCloudDeps;
	const nowFn = options?.now ?? Date.now;
	const initial = readLocalEnvelope();

	const state = reactive({
		items: initial.items,
		updatedAt: initial.updatedAt,
	});

	const nextTimestamp = (): number =>
		Math.max(Math.floor(nowFn()), state.updatedAt + 1);

	const persistLocal = (updatedAt: number) => {
		state.updatedAt = updatedAt;
		writeLocalEnvelope({
			version: 1,
			updatedAt,
			items: [...state.items],
		});
	};

	let pushSeq = 0;
	let pushChain: Promise<void> = Promise.resolve();

	const writeCloudEnvelope = async (
		deps: QuickRepliesCloudDeps,
		envelope: QuickRepliesEnvelope,
	): Promise<void> => {
		await deps.patchUserSettings({ [QUICK_REPLIES_CLOUD_KEY]: envelope });
		if (envelope.updatedAt >= state.updatedAt) {
			const current = deps.store.state?.userSettings ?? {};
			deps.store.commit('setUserSettings', {
				...current,
				[QUICK_REPLIES_CLOUD_KEY]: envelope,
			});
		}
	};

	const pushToCloud = async (): Promise<QuickRepliesSyncResult> => {
		const seq = ++pushSeq;
		let result: QuickRepliesSyncResult = {
			status: 'synced',
			updatedAt: state.updatedAt,
		};
		const run = async () => {
			if (seq !== pushSeq) {
				result = { status: 'synced', updatedAt: state.updatedAt };
				return;
			}
			const envelope: QuickRepliesEnvelope = {
				version: 1,
				updatedAt: state.updatedAt,
				items: [...state.items],
			};
			try {
				const deps = await loadDeps();
				if (seq !== pushSeq) {
					result = { status: 'synced', updatedAt: state.updatedAt };
					return;
				}
				if (!deps.store.getters?.isLoggedIn) {
					result = { status: 'offline', updatedAt: envelope.updatedAt };
					return;
				}
				await writeCloudEnvelope(deps, envelope);
				result = { status: 'pushed', updatedAt: envelope.updatedAt };
			} catch {
				result = { status: 'offline', updatedAt: envelope.updatedAt };
			}
		};
		pushChain = pushChain.then(run, run);
		await pushChain;
		return result;
	};

	const syncFromCloud = async (): Promise<QuickRepliesSyncResult> => {
		try {
			const deps = await loadDeps();
			if (!deps.store.getters?.isLoggedIn) {
				return { status: 'offline', updatedAt: state.updatedAt };
			}
			await deps.getUserSettings();
			const remote = parseQuickRepliesEnvelope(
				deps.store.state?.userSettings?.[QUICK_REPLIES_CLOUD_KEY],
			);
			const shouldPullLegacy =
				Boolean(remote) &&
				state.updatedAt === 0 &&
				state.items.length === 0 &&
				(remote?.items.length ?? 0) > 0;
			if (remote && (remote.updatedAt > state.updatedAt || shouldPullLegacy)) {
				const nextUpdatedAt = remote.updatedAt || nextTimestamp();
				state.items = [...remote.items];
				persistLocal(nextUpdatedAt);
				return { status: 'pulled', updatedAt: nextUpdatedAt };
			}
			if (
				state.updatedAt > 0 &&
				(!remote || state.updatedAt > remote.updatedAt)
			) {
				const envelope: QuickRepliesEnvelope = {
					version: 1,
					updatedAt: state.updatedAt,
					items: [...state.items],
				};
				await writeCloudEnvelope(deps, envelope);
				return { status: 'pushed', updatedAt: state.updatedAt };
			}
			return { status: 'synced', updatedAt: state.updatedAt };
		} catch {
			return { status: 'offline', updatedAt: state.updatedAt };
		}
	};

	const commitChange = () => {
		persistLocal(nextTimestamp());
		void pushToCloud();
	};

	const add = (text: string): QuickReplyAddResult => {
		const cleaned = normalizeQuickReplyText(text);
		if (!cleaned) return { ok: false, reason: 'empty' };
		const key = cleaned.toLowerCase();
		if (state.items.some((item) => item.toLowerCase() === key)) {
			return { ok: false, reason: 'duplicate' };
		}
		if (state.items.length >= MAX_QUICK_REPLIES) {
			return { ok: false, reason: 'limit' };
		}
		state.items = [...state.items, cleaned];
		commitChange();
		return { ok: true, value: cleaned };
	};

	const remove = (index: number): boolean => {
		if (index < 0 || index >= state.items.length) return false;
		const next = [...state.items];
		next.splice(index, 1);
		state.items = next;
		commitChange();
		return true;
	};

	const move = (fromIndex: number, toIndex: number): boolean => {
		if (
			fromIndex < 0 ||
			fromIndex >= state.items.length ||
			toIndex < 0 ||
			toIndex >= state.items.length ||
			fromIndex === toIndex
		) {
			return false;
		}
		const next = [...state.items];
		const [moved] = next.splice(fromIndex, 1);
		next.splice(toIndex, 0, moved);
		state.items = next;
		commitChange();
		return true;
	};

	const replaceAll = (next: string[]) => {
		state.items = sanitizeQuickReplies(next);
		commitChange();
	};

	const reloadFromStorage = () => {
		const loaded = readLocalEnvelope();
		state.items = loaded.items;
		state.updatedAt = loaded.updatedAt;
	};

	return {
		get items() {
			return state.items;
		},
		get updatedAt() {
			return state.updatedAt;
		},
		add,
		remove,
		move,
		replaceAll,
		reloadFromStorage,
		pushToCloud,
		syncFromCloud,
	};
}

export const quickRepliesStore = createQuickRepliesStore();

if (
	typeof window !== 'undefined' &&
	typeof window.addEventListener === 'function'
) {
	window.addEventListener('storage', (event: StorageEvent) => {
		if (event.key === QUICK_REPLIES_STORAGE_KEY) {
			quickRepliesStore.reloadFromStorage();
		}
	});
}
