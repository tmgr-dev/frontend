import {
	defaultSystemVoiceSettings,
	sanitizeSystemVoiceSettings,
	systemVoice,
	type AppModeOverride,
	type ReplacementRule,
	type SystemVoiceSettings,
	type VoiceSnippet,
	type WritingMode,
} from './systemVoice';

export const PORTABLE_SYSTEM_VOICE_KEYS = [
	'dictionaryTerms',
	'replacements',
	'snippets',
	'autoModesEnabled',
	'appModeOverrides',
	'customModePrompts',
	'fillerCleanupEnabled',
	'selfCorrectionEnabled',
	'translateTargetLang',
	'aliases',
] as const;

export type PortableSystemVoiceKey =
	(typeof PORTABLE_SYSTEM_VOICE_KEYS)[number];

export type PortableSystemVoicePayload = Pick<
	SystemVoiceSettings,
	PortableSystemVoiceKey
>;

export interface SystemVoiceSyncEnvelope {
	version: 1;
	updatedAt: number;
	data: PortableSystemVoicePayload;
}

export interface SystemVoiceSyncMeta {
	updatedAt: number;
	lastSyncedAt: number;
}

export type SyncDirection = 'noop' | 'pull' | 'push' | 'merge';

export interface MergeResult {
	direction: SyncDirection;
	merged: PortableSystemVoicePayload;
	updatedAt: number;
}

export interface CloudSyncResult {
	status: 'synced' | 'pushed' | 'pulled' | 'merged' | 'offline';
	updatedAt: number;
}

export const SYSTEM_VOICE_SYNC_STORAGE_KEY = 'tmgr.systemVoice.syncMeta.v1';
export const SYSTEM_VOICE_CLOUD_KEY = 'systemVoiceSync';

const isRecord = (v: unknown): v is Record<string, unknown> =>
	Boolean(v) && typeof v === 'object' && !Array.isArray(v);

export const extractPortableSystemVoiceSettings = (
	settings: SystemVoiceSettings = systemVoice.settings,
): PortableSystemVoicePayload => {
	const clean = sanitizeSystemVoiceSettings(settings);
	return {
		dictionaryTerms: [...clean.dictionaryTerms],
		replacements: clean.replacements.map((r) => ({ ...r })),
		snippets: clean.snippets.map((s) => ({ ...s })),
		autoModesEnabled: clean.autoModesEnabled,
		appModeOverrides: clean.appModeOverrides.map((o) => ({ ...o })),
		customModePrompts: { ...clean.customModePrompts },
		fillerCleanupEnabled: clean.fillerCleanupEnabled,
		selfCorrectionEnabled: clean.selfCorrectionEnabled,
		translateTargetLang: clean.translateTargetLang,
		aliases: clean.aliases,
	};
};

export const sanitizePortablePayload = (
	raw: unknown,
): PortableSystemVoicePayload => {
	if (!isRecord(raw)) {
		return extractPortableSystemVoiceSettings(defaultSystemVoiceSettings());
	}
	const filtered: Record<string, unknown> = {};
	for (const key of PORTABLE_SYSTEM_VOICE_KEYS) {
		if (key in raw) filtered[key] = raw[key];
	}
	return extractPortableSystemVoiceSettings(
		sanitizeSystemVoiceSettings(filtered),
	);
};

export const parseSyncEnvelope = (
	raw: unknown,
): SystemVoiceSyncEnvelope | null => {
	if (!isRecord(raw)) return null;
	if (raw.version !== 1) return null;
	const updatedAt =
		typeof raw.updatedAt === 'number' &&
		Number.isFinite(raw.updatedAt) &&
		raw.updatedAt >= 0
			? Math.floor(raw.updatedAt)
			: 0;
	if (!isRecord(raw.data)) return null;
	return {
		version: 1,
		updatedAt,
		data: sanitizePortablePayload(raw.data),
	};
};

export const readSyncMeta = (): SystemVoiceSyncMeta => {
	try {
		const raw = globalThis.localStorage?.getItem(SYSTEM_VOICE_SYNC_STORAGE_KEY);
		if (!raw) return { updatedAt: 0, lastSyncedAt: 0 };
		const parsed = JSON.parse(raw);
		return {
			updatedAt:
				typeof parsed?.updatedAt === 'number' &&
				Number.isFinite(parsed.updatedAt) &&
				parsed.updatedAt >= 0
					? Math.floor(parsed.updatedAt)
					: 0,
			lastSyncedAt:
				typeof parsed?.lastSyncedAt === 'number' &&
				Number.isFinite(parsed.lastSyncedAt) &&
				parsed.lastSyncedAt >= 0
					? Math.floor(parsed.lastSyncedAt)
					: 0,
		};
	} catch {
		return { updatedAt: 0, lastSyncedAt: 0 };
	}
};

export const writeSyncMeta = (meta: SystemVoiceSyncMeta): void => {
	try {
		globalThis.localStorage?.setItem(
			SYSTEM_VOICE_SYNC_STORAGE_KEY,
			JSON.stringify(meta),
		);
	} catch {
		return;
	}
};

export const markLocalPortableChange = (now: number = Date.now()): number => {
	const meta = readSyncMeta();
	const updatedAt = Math.max(Math.floor(now), meta.updatedAt + 1);
	writeSyncMeta({ ...meta, updatedAt });
	return updatedAt;
};

export const hasPortablePatch = (
	patch: Partial<SystemVoiceSettings>,
): boolean => PORTABLE_SYSTEM_VOICE_KEYS.some((key) => key in patch);

const mergeTerms = (primary: string[], secondary: string[]): string[] => {
	const seen = new Set<string>();
	const out: string[] = [];
	for (const term of [...primary, ...secondary]) {
		const key = term.trim().toLowerCase();
		if (!key || seen.has(key)) continue;
		seen.add(key);
		out.push(term);
	}
	return out;
};

const mergeReplacements = (
	primary: ReplacementRule[],
	secondary: ReplacementRule[],
): ReplacementRule[] => {
	const seen = new Set<string>();
	const out: ReplacementRule[] = [];
	for (const rule of [...primary, ...secondary]) {
		const key = rule.from.trim().toLowerCase();
		if (!key || seen.has(key)) continue;
		seen.add(key);
		out.push({ ...rule });
	}
	return out;
};

const mergeSnippets = (
	primary: VoiceSnippet[],
	secondary: VoiceSnippet[],
): VoiceSnippet[] => {
	const seen = new Set<string>();
	const out: VoiceSnippet[] = [];
	for (const snippet of [...primary, ...secondary]) {
		const key = snippet.trigger.trim().toLowerCase();
		if (!key || seen.has(key)) continue;
		seen.add(key);
		out.push({ ...snippet });
	}
	return out;
};

const mergeAppModeOverrides = (
	primary: AppModeOverride[],
	secondary: AppModeOverride[],
): AppModeOverride[] => {
	const seen = new Set<string>();
	const out: AppModeOverride[] = [];
	for (const ov of [...primary, ...secondary]) {
		const key = ov.app.trim().toLowerCase();
		if (!key || seen.has(key)) continue;
		seen.add(key);
		out.push({ ...ov });
	}
	return out;
};

const mergeCustomPrompts = (
	primary: Partial<Record<WritingMode, string>>,
	secondary: Partial<Record<WritingMode, string>>,
): Partial<Record<WritingMode, string>> => ({
	...secondary,
	...primary,
});

export const mergePortableSettings = (
	local: { data: PortableSystemVoicePayload; updatedAt: number },
	remote: SystemVoiceSyncEnvelope | null,
	lastSyncedAt: number = 0,
): MergeResult => {
	if (!remote) {
		return {
			direction: local.updatedAt > 0 ? 'push' : 'noop',
			merged: extractPortableSystemVoiceSettings({
				...defaultSystemVoiceSettings(),
				...local.data,
			}),
			updatedAt: local.updatedAt,
		};
	}

	if (local.updatedAt === remote.updatedAt) {
		return {
			direction: 'noop',
			merged: local.data,
			updatedAt: local.updatedAt,
		};
	}

	const localDirty = local.updatedAt > lastSyncedAt;
	const remoteDirty = remote.updatedAt > lastSyncedAt;

	if (!localDirty && remote.updatedAt > local.updatedAt) {
		return {
			direction: 'pull',
			merged: remote.data,
			updatedAt: remote.updatedAt,
		};
	}

	if (!remoteDirty && local.updatedAt > remote.updatedAt) {
		return {
			direction: 'push',
			merged: local.data,
			updatedAt: local.updatedAt,
		};
	}

	if (local.updatedAt === 0 && remote.updatedAt > 0) {
		return {
			direction: 'pull',
			merged: remote.data,
			updatedAt: remote.updatedAt,
		};
	}

	const primary =
		remote.updatedAt >= local.updatedAt ? remote.data : local.data;
	const secondary =
		remote.updatedAt >= local.updatedAt ? local.data : remote.data;
	const merged = sanitizePortablePayload({
		dictionaryTerms: mergeTerms(
			primary.dictionaryTerms,
			secondary.dictionaryTerms,
		),
		replacements: mergeReplacements(
			primary.replacements,
			secondary.replacements,
		),
		snippets: mergeSnippets(primary.snippets, secondary.snippets),
		autoModesEnabled: primary.autoModesEnabled,
		appModeOverrides: mergeAppModeOverrides(
			primary.appModeOverrides,
			secondary.appModeOverrides,
		),
		customModePrompts: mergeCustomPrompts(
			primary.customModePrompts,
			secondary.customModePrompts,
		),
		fillerCleanupEnabled: primary.fillerCleanupEnabled,
		selfCorrectionEnabled: primary.selfCorrectionEnabled,
		translateTargetLang: primary.translateTargetLang,
		aliases: primary.aliases || secondary.aliases,
	});

	return {
		direction: 'merge',
		merged,
		updatedAt: Math.max(local.updatedAt, remote.updatedAt),
	};
};

export const exportSystemVoiceJson = (
	settings: SystemVoiceSettings = systemVoice.settings,
	updatedAt: number = readSyncMeta().updatedAt || Date.now(),
): string => {
	const envelope: SystemVoiceSyncEnvelope = {
		version: 1,
		updatedAt: Math.floor(updatedAt),
		data: extractPortableSystemVoiceSettings(settings),
	};
	return JSON.stringify(envelope, null, 2);
};

export const parseSystemVoiceJson = (raw: string): SystemVoiceSyncEnvelope => {
	let parsed: unknown;
	try {
		parsed = JSON.parse(raw);
	} catch {
		throw new Error('Invalid JSON file');
	}
	const envelope = parseSyncEnvelope(parsed);
	if (!envelope) {
		throw new Error('Unsupported or invalid TMGR voice settings backup');
	}
	return envelope;
};

export const importSystemVoiceJson = (
	raw: string,
	now: number = Date.now(),
): PortableSystemVoicePayload => {
	const envelope = parseSystemVoiceJson(raw);
	systemVoice.update(envelope.data);
	markLocalPortableChange(Math.max(now, envelope.updatedAt));
	return envelope.data;
};

interface CloudSyncDeps {
	getUserSettings: () => Promise<unknown>;
	patchUserSettings: (settings: Record<string, any>) => Promise<unknown>;
	store: {
		state: Record<string, any>;
		getters: Record<string, any>;
		commit: (mutation: string, payload?: unknown) => void;
	};
}

const loadCloudDeps = async (): Promise<CloudSyncDeps> => {
	const [{ getUserSettings, patchUserSettings }, storeMod] = await Promise.all([
		import('@/actions/tmgr/user'),
		import('@/store'),
	]);
	return {
		getUserSettings,
		patchUserSettings,
		store: storeMod.default as CloudSyncDeps['store'],
	};
};

const readCloudEnvelope = (
	store: CloudSyncDeps['store'],
): SystemVoiceSyncEnvelope | null => {
	const raw = store.state?.userSettings?.[SYSTEM_VOICE_CLOUD_KEY];
	return parseSyncEnvelope(raw);
};

const writeCloudEnvelope = async (
	deps: CloudSyncDeps,
	envelope: SystemVoiceSyncEnvelope,
): Promise<void> => {
	await deps.patchUserSettings({ [SYSTEM_VOICE_CLOUD_KEY]: envelope });
	const current = deps.store.state?.userSettings ?? {};
	deps.store.commit('setUserSettings', {
		...current,
		[SYSTEM_VOICE_CLOUD_KEY]: envelope,
	});
};

export const pushSystemVoiceCloudSync = async (
	now: number = Date.now(),
): Promise<CloudSyncResult> => {
	const meta = readSyncMeta();
	const updatedAt = meta.updatedAt || Math.floor(now);
	const deps = await loadCloudDeps();
	if (!deps.store.getters?.isLoggedIn) {
		return { status: 'offline', updatedAt };
	}
	const envelope: SystemVoiceSyncEnvelope = {
		version: 1,
		updatedAt,
		data: extractPortableSystemVoiceSettings(systemVoice.settings),
	};
	await writeCloudEnvelope(deps, envelope);
	writeSyncMeta({ updatedAt, lastSyncedAt: updatedAt });
	return { status: 'pushed', updatedAt };
};

export const pullAndMergeSystemVoiceSettings = async (
	now: number = Date.now(),
): Promise<CloudSyncResult> => {
	const meta = readSyncMeta();
	const deps = await loadCloudDeps();
	if (!deps.store.getters?.isLoggedIn) {
		return { status: 'offline', updatedAt: meta.updatedAt };
	}
	await deps.getUserSettings();
	const remote = readCloudEnvelope(deps.store);
	const localData = extractPortableSystemVoiceSettings(systemVoice.settings);
	const result = mergePortableSettings(
		{ data: localData, updatedAt: meta.updatedAt },
		remote,
		meta.lastSyncedAt,
	);

	if (result.direction === 'pull') {
		systemVoice.update(result.merged);
		writeSyncMeta({
			updatedAt: result.updatedAt,
			lastSyncedAt: result.updatedAt,
		});
		return { status: 'pulled', updatedAt: result.updatedAt };
	}

	if (result.direction === 'push') {
		const updatedAt = result.updatedAt || Math.floor(now);
		const envelope: SystemVoiceSyncEnvelope = {
			version: 1,
			updatedAt,
			data: result.merged,
		};
		await writeCloudEnvelope(deps, envelope);
		writeSyncMeta({ updatedAt, lastSyncedAt: updatedAt });
		return { status: 'pushed', updatedAt };
	}

	if (result.direction === 'merge') {
		const updatedAt = Math.max(result.updatedAt, Math.floor(now));
		systemVoice.update(result.merged);
		const envelope: SystemVoiceSyncEnvelope = {
			version: 1,
			updatedAt,
			data: result.merged,
		};
		await writeCloudEnvelope(deps, envelope);
		writeSyncMeta({ updatedAt, lastSyncedAt: updatedAt });
		return { status: 'merged', updatedAt };
	}

	writeSyncMeta({
		updatedAt: result.updatedAt,
		lastSyncedAt: Math.max(meta.lastSyncedAt, result.updatedAt),
	});
	return { status: 'synced', updatedAt: result.updatedAt };
};
