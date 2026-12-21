import type { Machine, MachineLimit } from '@/actions/tmgr/aiUsageMachines';
import type { UsageLimit, UsageOverview } from '@/usage/api';
import { isDesktopApp } from '@/utils/desktop';
import { reactive } from 'vue';
import type { RoomInfo } from './types';

export type QuotaLevel = 'ok' | 'warn' | 'crit';

export interface QuotaWindow {
	window: string;
	shortLabel: string;
	remainingPct: number;
	usedPct: number;
	level: QuotaLevel;
	resetsAt: string | null;
	resetsInS: number | null;
	reset: boolean;
}

export interface ProviderQuotaSummary {
	provider: string;
	windows: QuotaWindow[];
	lowestRemainingPct: number;
	level: QuotaLevel;
	limitHit: boolean;
}

export interface ProviderLimitsSnapshot {
	localLimits: UsageLimit[];
	machines: Machine[];
}

export type TranslateFn = (
	key: string,
	params?: Record<string, string | number>,
) => string;

interface RawLimit {
	provider: string;
	window: string;
	windowS: number | null;
	usedPct: number;
	resetsAt: string | null;
	resetsInS: number | null;
	observedAtMs: number;
}

export const normalizeProvider = (agent?: string): string => {
	const clean = (agent ?? '').trim().toLowerCase();
	if (!clean) return '';
	if (
		clean === 'claude' ||
		clean === 'claude-code' ||
		clean === 'claude_code' ||
		clean.startsWith('claude')
	)
		return 'claude';
	if (clean === 'codex' || clean.startsWith('codex')) return 'codex';
	if (
		clean === 'gemini' ||
		clean === 'agy' ||
		clean === 'antigravity' ||
		clean.startsWith('gemini')
	)
		return 'gemini';
	return clean;
};

const formatDurationShort = (secs: number): string => {
	if (secs >= 86_400 && secs % 86_400 === 0) return `${secs / 86_400}d`;
	if (secs >= 3_600 && secs % 3_600 === 0) return `${secs / 3_600}h`;
	return `${Math.max(1, Math.round(secs / 60))}m`;
};

export const shortWindowLabel = (
	window: string,
	windowS?: number | null,
): string => {
	if (window === 'session') {
		return windowS && windowS > 0 ? formatDurationShort(windowS) : '5h';
	}
	if (window === 'weekly') {
		return windowS && windowS > 0 ? formatDurationShort(windowS) : '7d';
	}
	if (window.startsWith('model:window:')) {
		const rest = window.slice('model:window:'.length);
		const mins = rest.endsWith('m') ? Number(rest.slice(0, -1)) : NaN;
		if (Number.isFinite(mins) && mins > 0)
			return formatDurationShort(mins * 60);
	}
	if (window.startsWith('model:')) return window.slice('model:'.length);
	if (windowS && windowS > 0) return formatDurationShort(windowS);
	return window;
};

export const quotaLevel = (remainingPct: number): QuotaLevel =>
	remainingPct <= 5 ? 'crit' : remainingPct <= 20 ? 'warn' : 'ok';

const LEVEL_RANK: Record<QuotaLevel, number> = { ok: 0, warn: 1, crit: 2 };

const windowRank = (window: string): number =>
	window === 'session' ? 0 : window === 'weekly' ? 1 : 2;

const parseTimeMs = (iso: string | null | undefined): number => {
	if (!iso) return NaN;
	const ms = Date.parse(iso);
	return Number.isFinite(ms) ? ms : NaN;
};

const fromUsageLimit = (l: UsageLimit): RawLimit => ({
	provider: normalizeProvider(l.tool),
	window: l.window,
	windowS: l.window_s ?? null,
	usedPct: Number(l.used_pct) || 0,
	resetsAt: l.resets_at ?? null,
	resetsInS: l.resets_in_s ?? null,
	observedAtMs: parseTimeMs(l.observed_at) || 0,
});

const fromMachineLimit = (l: MachineLimit): RawLimit => ({
	provider: normalizeProvider(l.agent),
	window: l.window,
	windowS: null,
	usedPct: Number(l.used_pct) || 0,
	resetsAt: l.resets_at ?? null,
	resetsInS: null,
	observedAtMs: parseTimeMs(l.observed_at) || 0,
});

const matchMachine = (
	machines: Machine[],
	roomMachine: string,
): Machine | undefined => {
	const needle = roomMachine.trim();
	if (!needle) return undefined;
	const exact = machines.find(
		(m) => m.machine_id === needle || m.label === needle,
	);
	if (exact) return exact;
	const lower = needle.toLowerCase();
	return machines.find(
		(m) =>
			m.machine_id.toLowerCase() === lower || m.label.toLowerCase() === lower,
	);
};

const pickRawLimits = (
	info: RoomInfo,
	provider: string,
	snapshot: ProviderLimitsSnapshot,
): RawLimit[] => {
	const local = snapshot.localLimits
		.map(fromUsageLimit)
		.filter((l) => l.provider === provider);
	if (info.local === true && local.length > 0) return local;

	const matched = matchMachine(snapshot.machines, info.room.machine);
	if (matched) {
		const fromMatched = matched.limits
			.map(fromMachineLimit)
			.filter((l) => l.provider === provider);
		if (fromMatched.length > 0) return fromMatched;
	}

	if (local.length > 0) return local;

	const fromAnyMachine = snapshot.machines
		.flatMap((m) => m.limits)
		.map(fromMachineLimit)
		.filter((l) => l.provider === provider);
	return fromAnyMachine;
};

const toQuotaWindow = (raw: RawLimit, nowMs: number): QuotaWindow => {
	const resetsAtMs = parseTimeMs(raw.resetsAt);
	const reset = Number.isFinite(resetsAtMs) && resetsAtMs <= nowMs;
	const usedPct = reset ? 0 : Math.min(100, Math.max(0, raw.usedPct));
	const remainingPct = reset
		? 100
		: Math.max(0, Math.min(100, Math.round(100 - usedPct)));
	const resetsInS = reset
		? null
		: Number.isFinite(resetsAtMs)
			? Math.max(0, Math.floor((resetsAtMs - nowMs) / 1000))
			: raw.resetsInS != null && raw.resetsInS > 0
				? Math.floor(raw.resetsInS)
				: null;
	return {
		window: raw.window,
		shortLabel: shortWindowLabel(raw.window, raw.windowS),
		remainingPct,
		usedPct,
		level: reset ? 'ok' : quotaLevel(remainingPct),
		resetsAt: raw.resetsAt,
		resetsInS,
		reset,
	};
};

export const resolveRoomQuota = (
	info: RoomInfo | undefined,
	snapshot: ProviderLimitsSnapshot,
	nowMs = Date.now(),
): ProviderQuotaSummary | null => {
	if (!info || info.room.kind !== 'session') return null;
	const provider = normalizeProvider(info.agent);
	if (!provider) return null;

	const raw = pickRawLimits(info, provider, snapshot);
	const byWindow = new Map<string, RawLimit>();
	for (const item of raw) {
		const prev = byWindow.get(item.window);
		if (!prev || item.observedAtMs >= prev.observedAtMs) {
			byWindow.set(item.window, item);
		}
	}

	const windows = [...byWindow.values()]
		.sort(
			(a, b) =>
				windowRank(a.window) - windowRank(b.window) ||
				a.window.localeCompare(b.window),
		)
		.slice(0, 2)
		.map((item) => toQuotaWindow(item, nowMs));

	const limitHit = Boolean(info.limit_hit);
	if (windows.length === 0) {
		if (!limitHit) return null;
		return {
			provider,
			windows: [],
			lowestRemainingPct: 0,
			level: 'crit',
			limitHit: true,
		};
	}

	const lowestRemainingPct = limitHit
		? 0
		: Math.min(...windows.map((w) => w.remainingPct));
	let level: QuotaLevel = limitHit ? 'crit' : 'ok';
	if (!limitHit) {
		for (const w of windows) {
			if (LEVEL_RANK[w.level] > LEVEL_RANK[level]) level = w.level;
		}
	}

	return {
		provider,
		windows,
		lowestRemainingPct,
		level,
		limitHit,
	};
};

export const formatResetIn = (
	resetsInS: number | null,
	t: TranslateFn,
): string => {
	if (resetsInS === null || resetsInS <= 0) return '';
	if (resetsInS < 60) return t('manager.limits.resetSoon');
	const minutes = Math.floor(resetsInS / 60);
	const d = Math.floor(minutes / 1440);
	const h = Math.floor((minutes % 1440) / 60);
	const m = minutes % 60;
	if (d > 0) return t('manager.limits.resetDh', { d, h });
	if (h > 0) return t('manager.limits.resetHm', { h, m });
	return t('manager.limits.resetM', { m });
};

export const formatQuotaSummaryText = (
	quota: ProviderQuotaSummary,
	t: TranslateFn,
): string => {
	if (quota.windows.length === 0) {
		return quota.limitHit ? t('manager.limits.hit') : '';
	}
	return quota.windows
		.map(
			(w) =>
				`${w.shortLabel} ${t('manager.limits.leftPct', { pct: w.remainingPct })}`,
		)
		.join(' · ');
};

export const formatQuotaResetLine = (
	quota: ProviderQuotaSummary,
	t: TranslateFn,
): string => {
	const primary = quota.windows.find(
		(w) => !w.reset && w.resetsInS !== null && w.resetsInS > 0,
	);
	if (!primary) return '';
	const time = formatResetIn(primary.resetsInS, t);
	if (!time) return '';
	return t('manager.limits.resetsIn', { window: primary.shortLabel, time });
};

export const formatQuotaTooltip = (
	quota: ProviderQuotaSummary,
	t: TranslateFn,
): string => {
	if (quota.windows.length === 0) {
		return quota.limitHit ? t('manager.limits.hit') : '';
	}
	const parts = quota.windows.map((w) => {
		const resetStr = !w.reset ? formatResetIn(w.resetsInS, t) : '';
		return resetStr
			? t('manager.limits.windowWithReset', {
					window: w.shortLabel,
					pct: w.remainingPct,
					time: resetStr,
				})
			: `${w.shortLabel} ${w.remainingPct}%`;
	});
	const body = parts.join(' · ');
	return quota.limitHit
		? `${t('manager.limits.hit')} · ${body}`
		: t('manager.limits.tooltipPrefix', { summary: body });
};

export interface ProviderLimitsDeps {
	fetchLocalOverview: () => Promise<UsageOverview | null>;
	fetchCloudMachines: () => Promise<Machine[] | null>;
	now?: () => number;
}

export const createProviderLimitsStore = (deps: ProviderLimitsDeps) => {
	let gen = 0;
	const nowFn = deps.now ?? Date.now;
	const store = reactive({
		localLimits: [] as UsageLimit[],
		machines: [] as Machine[],
		nowMs: nowFn(),

		async refresh(): Promise<void> {
			const cur = ++gen;
			const [localRes, cloudRes] = await Promise.allSettled([
				deps.fetchLocalOverview(),
				deps.fetchCloudMachines(),
			]);
			if (cur !== gen) return;
			store.nowMs = nowFn();
			if (localRes.status === 'fulfilled' && localRes.value) {
				store.localLimits = Array.isArray(localRes.value.limits)
					? localRes.value.limits
					: [];
			}
			if (cloudRes.status === 'fulfilled' && Array.isArray(cloudRes.value)) {
				store.machines = cloudRes.value;
			}
		},

		watch(intervalMs = 60_000): () => void {
			const timer = setInterval(() => void store.refresh(), intervalMs);
			return () => clearInterval(timer);
		},
	});
	return store;
};

export type ProviderLimitsStore = ReturnType<typeof createProviderLimitsStore>;

let singleton: ProviderLimitsStore | null = null;

export const useProviderLimitsStore = (): ProviderLimitsStore => {
	singleton ??= createProviderLimitsStore({
		fetchLocalOverview: async () => {
			if (!isDesktopApp()) return null;
			try {
				const { usageOverview } = await import('@/usage/api');
				return await usageOverview();
			} catch {
				return null;
			}
		},
		fetchCloudMachines: async () => {
			try {
				const { fetchMachines } =
					await import('@/actions/tmgr/aiUsageMachines');
				return await fetchMachines();
			} catch {
				return null;
			}
		},
	});
	return singleton;
};
