import { currentLocale, t, te } from '@/i18n';
import { humanizeGroupName, humanizeKey } from '@/utils/featureToggleCopy';
import { moduleNeedsAccount } from '@/utils/localOnly';

export interface ModuleEntry {
	key: string;
	name?: string;
	description?: string;
	pack?: string;
	clients?: string[];
	depends_on?: string[];
	scope?: 'workspace' | 'user';
	core?: boolean;
	enforced?: boolean;
	default?: boolean;
	enabled?: boolean;
	hidden?: boolean;
	value?: string | boolean;
	local?: boolean;
	requires_account?: boolean;
	[extra: string]: unknown;
}

export interface ModulePack {
	key: string;
	name: string;
}

export interface ModulePreset {
	key: string;
	name: string;
	description: string;
	modules: string[];
}

export interface ModulesPayload {
	configured: boolean;
	canManage: boolean;
	canHide: boolean;
	enforcement: string;
	packs: ModulePack[];
	presets: ModulePreset[];
	modules: ModuleEntry[];
	notices: string[];
}

export type ModulesMap = Record<string, ModuleEntry>;

const moduleMessageKey = (key: string, field: 'name' | 'description') =>
	`modules.items.${key.replace(/\./g, '_')}.${field}`;

export const moduleName = (
	entry: Pick<ModuleEntry, 'key' | 'name'>,
): string => {
	const key = moduleMessageKey(entry.key, 'name');
	return te(key) ? t(key) : entry.name || humanizeKey(entry.key);
};

export const moduleDescription = (
	entry: Pick<ModuleEntry, 'key' | 'description'>,
): string => {
	const key = moduleMessageKey(entry.key, 'description');
	return te(key) ? t(key) : entry.description || '';
};

export const parseModulesPayload = (raw: any): ModulesPayload => {
	const body =
		raw && typeof raw === 'object' && raw.data && !Array.isArray(raw.data)
			? raw.data
			: raw || {};
	const modules = Array.isArray(body.modules)
		? body.modules
		: Object.entries(body.modules || {}).map(([key, entry]) => ({
				...(entry as object),
				key,
			}));
	return {
		configured: body.configured !== false,
		canManage: body.can_manage === true,
		canHide: true,
		enforcement: body.enforcement || 'report',
		packs: Array.isArray(body.packs) ? body.packs : [],
		presets: Array.isArray(body.presets) ? body.presets : [],
		modules,
		notices: Array.isArray(body.notices) ? body.notices : [],
	};
};

export const modulesToMap = (payload: ModulesPayload): ModulesMap =>
	Object.fromEntries(payload.modules.map((entry) => [entry.key, entry]));

export const isEntryVisible = (entry?: ModuleEntry | null): boolean => {
	if (!entry) return true;
	if (entry.hidden === true) return false;
	if (entry.core) return true;
	if (entry.enabled === false) return false;
	if (entry.enabled === undefined && entry.value === false) return false;
	return true;
};

const cacheKey = (workspaceId: unknown) => `tmgr:modules:${workspaceId}`;

let lastRaw: string | null = null;
let lastParsed: ModulesMap | null = null;

export const readModulesCache = (workspaceId: unknown): ModulesMap | null => {
	if (workspaceId == null || workspaceId === '') return null;
	try {
		const raw = localStorage.getItem(cacheKey(workspaceId));
		if (raw === null) return null;
		if (raw === lastRaw) return lastParsed;
		const parsed = JSON.parse(raw);
		lastRaw = raw;
		lastParsed = parsed && typeof parsed === 'object' ? parsed : null;
		return lastParsed;
	} catch {
		return null;
	}
};

export const writeModulesCache = (
	workspaceId: unknown,
	map: ModulesMap,
): void => {
	if (workspaceId == null || workspaceId === '') return;
	try {
		localStorage.setItem(cacheKey(workspaceId), JSON.stringify(map));
	} catch {
		return;
	}
};

const pickerKey = (workspaceId: unknown) =>
	`tmgr:modules-picker:${workspaceId}`;

export const isPickerDismissed = (workspaceId: unknown): boolean => {
	try {
		return localStorage.getItem(pickerKey(workspaceId)) === '1';
	} catch {
		return false;
	}
};

export const dismissPicker = (workspaceId: unknown): void => {
	try {
		localStorage.setItem(pickerKey(workspaceId), '1');
	} catch {
		return;
	}
};

export interface ModulePackGroup {
	key: string;
	name: string;
	modules: ModuleEntry[];
	enabledCount: number;
	total: number;
}

export const groupModules = (payload: ModulesPayload) => {
	const core: ModuleEntry[] = [];
	const account: ModuleEntry[] = [];
	const byPack = new Map<string, ModuleEntry[]>();
	for (const entry of payload.modules) {
		if (entry.scope === 'user') account.push(entry);
		else if (entry.core) core.push(entry);
		else {
			const pack = entry.pack || 'other';
			byPack.set(pack, [...(byPack.get(pack) || []), entry]);
		}
	}
	const names = new Map(payload.packs.map((p) => [p.key, p.name]));
	const order = [
		...payload.packs.map((p) => p.key).filter((k) => byPack.has(k)),
		...[...byPack.keys()].filter((k) => !names.has(k)),
	].filter((key) => key !== 'core');
	const packs: ModulePackGroup[] = order.map((key) => {
		const modules = byPack.get(key) || [];
		return {
			key,
			name: names.get(key) || humanizeKey(key),
			modules,
			enabledCount: modules.filter((m) => m.enabled === true).length,
			total: modules.length,
		};
	});
	return { core, packs, account };
};

export const dependencyLabel = (
	entry: ModuleEntry,
	map: ModulesMap,
): string => {
	if (!entry.depends_on?.length) return '';
	return t('general.helpers.modules.needsColon', {
		list: entry.depends_on
			.map((key) => (map[key] ? moduleName(map[key]) : humanizeKey(key)))
			.join(', '),
	});
};

export interface ModuleRow {
	key: string;
	name: string;
	description: string;
	clients: string;
	needs: string;
	enabled: boolean;
	hidden: boolean;
	scope: 'workspace' | 'user';
	canToggle: boolean;
	canHide: boolean;
	askOwner: boolean;
	needsAccount: boolean;
}

export const buildModulesView = (payload: ModulesPayload, isOwner: boolean) => {
	const map = modulesToMap(payload);
	const grouped = groupModules(payload);
	const row = (entry: ModuleEntry): ModuleRow => {
		const user = entry.scope === 'user';
		const enabled = entry.enabled === true;
		return {
			key: entry.key,
			name: moduleName(entry),
			description: moduleDescription(entry),
			clients: (entry.clients || []).join(' · '),
			needs: dependencyLabel(entry, map),
			enabled,
			hidden: entry.hidden === true,
			scope: user ? 'user' : 'workspace',
			canToggle: user || isOwner,
			canHide: !user && payload.canHide,
			askOwner: !user && !isOwner && !enabled,
			needsAccount: moduleNeedsAccount(entry),
		};
	};
	const coreItems = grouped.core.map((entry) => {
		const name = moduleName(entry);
		const blocking = (entry.depends_on || [])
			.map((key) => map[key])
			.filter((dep) => dep && !dep.core && dep.enabled === false);
		return {
			name,
			needs: blocking.length
				? t('general.helpers.modules.needs', {
						list: blocking.map((dep) => moduleName(dep)).join(', '),
					})
				: '',
			off: blocking.length > 0,
		};
	});
	return {
		core: coreItems.map((item) => item.name),
		coreItems,
		packs: grouped.packs.map((pack) => ({
			key: pack.key,
			name: pack.name,
			enabledCount: pack.enabledCount,
			total: pack.total,
			rows: pack.modules.map(row),
		})),
		account: grouped.account.map(row),
	};
};

export const gateCopy = (isOwner: boolean, hiddenByMe = false) => {
	if (hiddenByMe) {
		return {
			kind: 'link',
			text: t('general.helpers.modules.showModule'),
			to: '/settings/modules',
		} as const;
	}
	return isOwner
		? ({
				kind: 'link',
				text: t('general.helpers.modules.enableFeature'),
				to: '/settings/modules',
			} as const)
		: ({ kind: 'ask', text: t('general.helpers.modules.askOwner') } as const);
};

export const shouldShowPicker = (input: {
	configured: boolean;
	canManage: boolean;
	isOwner: boolean;
	isLocal: boolean;
	notFound: boolean;
}): boolean =>
	!input.configured &&
	!input.notFound &&
	!input.isLocal &&
	input.isOwner &&
	input.canManage;

export const featureDisabledMessage = (error: any): string | null => {
	const response = error?.response;
	if (response?.status !== 403 || response?.data?.error !== 'feature_disabled')
		return null;
	return typeof response.data.message === 'string'
		? response.data.message
		: null;
};

export const CUSTOM_CHOICE = 'custom';

export const buildChoiceRequest = (
	choice: string,
	custom: Record<string, boolean>,
): { preset: string } | { modules: Record<string, boolean> } =>
	choice === CUSTOM_CHOICE ? { modules: custom } : { preset: choice };

export const payloadFromLegacy = (
	map: ModulesMap,
	canManage: boolean,
	hiddenKeys: string[] = [],
): ModulesPayload => {
	const modules = Object.entries(map)
		.filter(
			([key, entry]) =>
				!hiddenKeys.includes(key) && entry.enabled !== undefined,
		)
		.map(([key, entry]) => ({
			...entry,
			key,
			scope: 'workspace' as const,
			pack: entry.group ? String(entry.group) : 'other',
		}));
	const packKeys = [...new Set(modules.map((m) => m.pack))];
	return {
		configured: true,
		canManage,
		canHide: false,
		enforcement: 'report',
		packs: packKeys.map((key) => ({ key, name: humanizeGroupName(key) })),
		presets: [],
		modules,
		notices: [],
	};
};

export const hiddenBadge = (hidden: boolean): string | null =>
	hidden ? t('general.helpers.modules.hiddenForYou') : null;

export const hideButtonLabel = (hidden: boolean): string =>
	hidden
		? t('general.helpers.modules.showForMe')
		: t('general.helpers.modules.hideForMe');

export const presetSummary = (
	preset: ModulePreset,
	modules: Pick<ModuleEntry, 'key' | 'name'>[],
): string => {
	if (preset.key === 'everything')
		return t('general.helpers.modules.allModules');
	if (preset.modules.length === 0) return t('general.helpers.modules.coreOnly');
	const names = new Map(modules.map((m) => [m.key, moduleName(m)]));
	return preset.modules
		.filter((key) => !key.startsWith('notifications.'))
		.map((key) => names.get(key) || humanizeKey(key))
		.join(', ');
};

export const canApplyPreset = (canManage: boolean): boolean => canManage;

export const presetDiff = (
	preset: ModulePreset,
	modules: Pick<ModuleEntry, 'key' | 'name' | 'enabled' | 'core' | 'scope'>[],
): { on: string[]; off: string[] } => {
	const on: string[] = [];
	const off: string[] = [];
	for (const m of modules) {
		if (m.core || m.scope === 'user') continue;
		const target =
			preset.key === 'everything' || preset.modules.includes(m.key);
		const name = moduleName(m);
		if (target && m.enabled !== true) on.push(name);
		if (!target && m.enabled === true) off.push(name);
	}
	return { on, off };
};

export const payloadNotices = (payload: ModulesPayload): string[] =>
	payload.notices.filter(
		(notice): notice is string => typeof notice === 'string' && !!notice,
	);

export const workflowOffConfirm = (
	key: string,
	enabled: boolean,
): string | null =>
	key === 'workflow' && !enabled
		? t('general.helpers.modules.workflowOffConfirm')
		: null;

export const presetNotes = (
	preset: ModulePreset,
	modules: Pick<ModuleEntry, 'key' | 'enabled'>[],
): string[] => {
	const workflow = modules.find((m) => m.key === 'workflow');
	if (!workflow) return [];
	const target =
		preset.key === 'everything' || preset.modules.includes('workflow');
	const was = workflow.enabled === true;
	if (target === was) return [];
	return [
		target
			? t('general.helpers.modules.workflowOn')
			: t('general.helpers.modules.workflowOff'),
	];
};

const PRESET_SUMMARY_KEYS = [
	'personal',
	'business',
	'team',
	'developer',
	'everything',
	'minimal',
];

const PRESET_TITLE_KEYS = [
	'personal',
	'business',
	'team',
	'developer',
	'everything',
	'minimal',
];

export const presetCard = (
	preset: Pick<ModulePreset, 'key' | 'name' | 'description'>,
): { title: string; summary: string } => {
	const hasTitle = PRESET_TITLE_KEYS.includes(preset.key);
	const title =
		hasTitle && currentLocale() !== 'en'
			? t(`general.helpers.modules.presetTitle.${preset.key}`)
			: preset.name ||
				(hasTitle
					? t(`general.helpers.modules.presetTitle.${preset.key}`)
					: humanizeKey(preset.key));
	const description = preset.description || '';
	const summary = PRESET_SUMMARY_KEYS.includes(preset.key)
		? t(`general.helpers.modules.presetSummary.${preset.key}`)
		: description.toLowerCase() === title.toLowerCase()
			? ''
			: description;
	return { title, summary };
};
