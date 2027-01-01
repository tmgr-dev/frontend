import { setLocale } from '@/i18n';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import {
	buildChoiceRequest,
	buildModulesView,
	canApplyPreset,
	dependencyLabel,
	featureDisabledMessage,
	gateCopy,
	groupModules,
	hiddenBadge,
	hideButtonLabel,
	isEntryVisible,
	moduleDescription,
	moduleName,
	modulesToMap,
	parseModulesPayload,
	payloadFromLegacy,
	payloadNotices,
	presetCard,
	presetDiff,
	presetNotes,
	presetSummary,
	readModulesCache,
	shouldShowPicker,
	workflowOffConfirm,
	writeModulesCache,
} from '../modules';

const raw = {
	configured: true,
	can_manage: true,
	enforcement: 'report',
	packs: [
		{ key: 'core', name: 'Core' },
		{ key: 'time_focus', name: 'Time & focus' },
		{ key: 'knowledge', name: 'Knowledge' },
		{ key: 'ai', name: 'AI agents' },
	],
	presets: [
		{
			key: 'personal',
			name: 'Just me — tasks and time',
			description: 'd',
			modules: ['dashboard'],
		},
	],
	modules: [
		{
			key: 'board',
			name: 'Board',
			description: 'Kanban board',
			pack: 'core',
			core: true,
			scope: 'workspace',
			enabled: true,
			clients: ['web'],
		},
		{
			key: 'task.countdown',
			name: 'Timer',
			pack: 'core',
			core: true,
			scope: 'workspace',
			enabled: true,
			clients: ['web'],
		},
		{
			key: 'dashboard',
			name: 'Dashboard',
			pack: 'time_focus',
			scope: 'workspace',
			enabled: true,
			clients: ['web', 'mobile'],
		},
		{
			key: 'pomodoro',
			name: 'Pomodoro',
			pack: 'time_focus',
			scope: 'workspace',
			enabled: false,
			clients: ['web'],
		},
		{
			key: 'pages',
			name: 'Pages',
			pack: 'knowledge',
			scope: 'workspace',
			enabled: false,
		},
		{
			key: 'graph',
			name: 'Graph',
			pack: 'knowledge',
			scope: 'workspace',
			enabled: false,
			depends_on: ['pages'],
		},
		{
			key: 'mcp',
			name: 'MCP & API tokens',
			pack: 'ai',
			scope: 'user',
			enabled: true,
		},
		{
			key: 'alerts',
			name: 'Agent alerts & alarms',
			pack: 'ai',
			scope: 'user',
			enabled: false,
		},
	],
};

describe('isEntryVisible', () => {
	it('shows a module with no entry', () => {
		expect(isEntryVisible(undefined)).toBe(true);
	});

	it('hides on explicit enabled false', () => {
		expect(isEntryVisible({ key: 'pages', enabled: false })).toBe(false);
	});

	it('hides on hidden true even when enabled', () => {
		expect(isEntryVisible({ key: 'pages', enabled: true, hidden: true })).toBe(
			false,
		);
	});

	it('shows when enabled is missing or true', () => {
		expect(isEntryVisible({ key: 'pages' })).toBe(true);
		expect(isEntryVisible({ key: 'pages', enabled: true, hidden: false })).toBe(
			true,
		);
	});

	it('keeps a core module visible unless the user hid it', () => {
		expect(isEntryVisible({ key: 'board', core: true, enabled: false })).toBe(
			true,
		);
		expect(
			isEntryVisible({ key: 'board', core: true, enabled: true, hidden: true }),
		).toBe(false);
	});

	it('treats a boolean user value of false as off', () => {
		expect(isEntryVisible({ key: 'ui.tooltips', value: false })).toBe(false);
		expect(isEntryVisible({ key: 'ui.tooltips', value: true })).toBe(true);
		expect(isEntryVisible({ key: 'default_landing_page', value: 'list' })).toBe(
			true,
		);
	});
});

describe('parseModulesPayload', () => {
	it('normalizes the response', () => {
		const payload = parseModulesPayload(raw);
		expect(payload.configured).toBe(true);
		expect(payload.canManage).toBe(true);
		expect(payload.enforcement).toBe('report');
		expect(payload.modules).toHaveLength(8);
		expect(payload.presets[0].key).toBe('personal');
	});

	it('unwraps the data envelope', () => {
		expect(parseModulesPayload({ data: raw }).modules).toHaveLength(8);
	});

	it('tolerates missing fields', () => {
		const payload = parseModulesPayload({});
		expect(payload.configured).toBe(true);
		expect(payload.canManage).toBe(false);
		expect(payload.modules).toEqual([]);
		expect(payload.packs).toEqual([]);
		expect(payload.presets).toEqual([]);
	});

	it('accepts modules as a key-indexed map', () => {
		const payload = parseModulesPayload({
			modules: { pages: { enabled: false } },
		});
		expect(payload.modules).toEqual([{ key: 'pages', enabled: false }]);
	});

	it('maps entries by key', () => {
		const map = modulesToMap(parseModulesPayload(raw));
		expect(map.pages.enabled).toBe(false);
		expect(map.mcp.scope).toBe('user');
	});
});

describe('groupModules', () => {
	const grouped = groupModules(parseModulesPayload(raw));

	it('puts core modules on their own line', () => {
		expect(grouped.core.map((m) => m.key)).toEqual(['board', 'task.countdown']);
	});

	it('groups workspace modules by pack in pack order with counts', () => {
		expect(grouped.packs.map((p) => p.key)).toEqual([
			'time_focus',
			'knowledge',
		]);
		expect(grouped.packs[0]).toMatchObject({
			name: 'Time & focus',
			enabledCount: 1,
			total: 2,
		});
		expect(grouped.packs[1]).toMatchObject({ enabledCount: 0, total: 2 });
	});

	it('moves user-scoped modules to the account group', () => {
		expect(grouped.account.map((m) => m.key)).toEqual(['mcp', 'alerts']);
		expect(grouped.packs.some((p) => p.key === 'ai')).toBe(false);
	});

	it('appends modules whose pack is unknown', () => {
		const result = groupModules(
			parseModulesPayload({
				packs: [],
				modules: [{ key: 'x', name: 'X', pack: 'new_pack', enabled: true }],
			}),
		);
		expect(result.packs).toEqual([
			expect.objectContaining({ key: 'new_pack', name: 'New pack', total: 1 }),
		]);
	});
});

describe('dependencyLabel', () => {
	const map = modulesToMap(parseModulesPayload(raw));

	it('names the modules a module needs', () => {
		expect(dependencyLabel(map.graph, map)).toBe('needs: Pages');
	});

	it('is empty without dependencies', () => {
		expect(dependencyLabel(map.pages, map)).toBe('');
	});
});

describe('buildModulesView', () => {
	it('lets the owner switch workspace modules', () => {
		const view = buildModulesView(parseModulesPayload(raw), true);
		const row = view.packs[0].rows[0];
		expect(row.canToggle).toBe(true);
		expect(row.askOwner).toBe(false);
		expect(row.clients).toBe('web · mobile');
	});

	it('disables switches for members and asks them to contact the owner', () => {
		const view = buildModulesView(
			parseModulesPayload({ ...raw, can_manage: false }),
			false,
		);
		const off = view.packs[0].rows.find((r) => r.key === 'pomodoro')!;
		const on = view.packs[0].rows.find((r) => r.key === 'dashboard')!;
		expect(off.canToggle).toBe(false);
		expect(off.askOwner).toBe(true);
		expect(on.askOwner).toBe(false);
	});

	it('lets any member hide a workspace module for themselves', () => {
		const view = buildModulesView(parseModulesPayload(raw), false);
		expect(view.packs[0].rows.every((r) => r.canHide)).toBe(true);
	});

	it('offers no hide control when the server cannot store hides', () => {
		const payload = parseModulesPayload(raw);
		payload.canHide = false;
		const view = buildModulesView(payload, true);
		expect(view.packs.flatMap((p) => p.rows).some((r) => r.canHide)).toBe(
			false,
		);
	});

	it('keeps user-scoped rows switchable by everyone without a hide control', () => {
		const view = buildModulesView(parseModulesPayload(raw), false);
		expect(
			view.account.every((r) => r.canToggle && !r.canHide && !r.askOwner),
		).toBe(true);
	});

	it('exposes the hidden state of a row', () => {
		const payload = parseModulesPayload(raw);
		payload.modules.find((m) => m.key === 'dashboard')!.hidden = true;
		const view = buildModulesView(payload, true);
		expect(view.packs[0].rows[0].hidden).toBe(true);
	});
});

describe('gateCopy', () => {
	it('links the owner to the Modules screen', () => {
		expect(gateCopy(true)).toEqual({
			kind: 'link',
			text: 'Enable this feature',
			to: '/settings/modules',
		});
	});

	it('lets anyone un-hide a module they hid', () => {
		expect(gateCopy(false, true)).toEqual({
			kind: 'link',
			text: 'Show this module',
			to: '/settings/modules',
		});
	});

	it('tells a member to ask the owner', () => {
		expect(gateCopy(false)).toEqual({
			kind: 'ask',
			text: 'Ask the owner to turn this on',
		});
	});
});

describe('shouldShowPicker', () => {
	const base = {
		configured: false,
		canManage: true,
		isOwner: true,
		isLocal: false,
		notFound: false,
	};

	it('shows for an owner when the workspace is not configured', () => {
		expect(shouldShowPicker(base)).toBe(true);
	});

	it('hides when configured', () => {
		expect(shouldShowPicker({ ...base, configured: true })).toBe(false);
	});

	it('hides for non-owners', () => {
		expect(
			shouldShowPicker({ ...base, isOwner: false, canManage: false }),
		).toBe(false);
	});

	it('hides in local workspaces', () => {
		expect(shouldShowPicker({ ...base, isLocal: true })).toBe(false);
	});

	it('hides when modules are not served', () => {
		expect(shouldShowPicker({ ...base, notFound: true })).toBe(false);
	});
});

describe('featureDisabledMessage', () => {
	it('returns the server message for feature_disabled', () => {
		const error = {
			response: {
				status: 403,
				data: {
					error: 'feature_disabled',
					message: 'Module `pomodoro` is off',
				},
			},
		};
		expect(featureDisabledMessage(error)).toBe('Module `pomodoro` is off');
	});

	it('ignores other errors', () => {
		expect(
			featureDisabledMessage({
				response: { status: 403, data: { message: 'no' } },
			}),
		).toBeNull();
		expect(
			featureDisabledMessage({
				response: { status: 500, data: { error: 'feature_disabled' } },
			}),
		).toBeNull();
		expect(featureDisabledMessage(null)).toBeNull();
	});
});

describe('modules cache', () => {
	const storage = new Map<string, string>();
	beforeEach(() => {
		storage.clear();
		(global as any).localStorage = {
			getItem: (k: string) => storage.get(k) ?? null,
			setItem: (k: string, v: string) => void storage.set(k, v),
		};
	});
	afterEach(() => {
		delete (global as any).localStorage;
	});

	it('round-trips per workspace', () => {
		writeModulesCache(5, { pages: { key: 'pages', enabled: false } });
		expect(readModulesCache(5)).toEqual({
			pages: { key: 'pages', enabled: false },
		});
		expect(readModulesCache(6)).toBeNull();
	});

	it('returns null on corrupt data', () => {
		storage.set('tmgr:modules:5', '{nope');
		expect(readModulesCache(5)).toBeNull();
	});

	it('does not throw when storage throws', () => {
		(global as any).localStorage = {
			getItem: () => {
				throw new Error('blocked');
			},
			setItem: () => {
				throw new Error('blocked');
			},
		};
		expect(() => writeModulesCache(5, {})).not.toThrow();
		expect(readModulesCache(5)).toBeNull();
	});

	it('returns null without a workspace id', () => {
		expect(readModulesCache(null)).toBeNull();
	});
});

describe('buildChoiceRequest', () => {
	it('sends a preset by key', () => {
		expect(buildChoiceRequest('developer', {})).toEqual({
			preset: 'developer',
		});
	});

	it('sends the explicit map for a custom pick', () => {
		expect(buildChoiceRequest('custom', { pages: true })).toEqual({
			modules: { pages: true },
		});
	});
});

describe('payloadFromLegacy', () => {
	const map = {
		pages: { key: 'pages', name: 'Pages', group: 'pages', enabled: true },
		'task.files': {
			key: 'task.files',
			name: 'Files',
			group: 'task',
			enabled: false,
		},
		exports: { key: 'exports', group: 'task', enabled: true },
	};

	it('groups by the legacy group and skips hidden keys', () => {
		const payload = payloadFromLegacy(map, true, ['exports']);
		expect(payload.modules.map((m) => m.key)).toEqual(['pages', 'task.files']);
		expect(payload.packs.map((p) => p.name)).toEqual(['Pages', 'Tasks']);
		expect(payload.canManage).toBe(true);
		expect(payload.canHide).toBe(false);
		const grouped = groupModules(payload);
		expect(grouped.packs[1]).toMatchObject({
			key: 'task',
			enabledCount: 0,
			total: 1,
		});
	});
});

describe('hidden state copy', () => {
	it('shows a badge only when the user hid the module', () => {
		expect(hiddenBadge(true)).toBe('Hidden for you');
		expect(hiddenBadge(false)).toBeNull();
	});
	it('keeps the button text as the action', () => {
		expect(hideButtonLabel(true)).toBe('Show for me');
		expect(hideButtonLabel(false)).toBe('Hide for me');
	});
});

describe('presetSummary', () => {
	const modules = [
		{ key: 'dashboard', name: 'Dashboard' },
		{ key: 'task.checkpoints', name: 'Checkpoints' },
		{ key: 'notifications.push', name: 'Push notifications' },
		{ key: 'exports', name: 'Reports & export' },
	];
	it('lists module names in API order and skips notifications', () => {
		expect(
			presetSummary(
				{
					key: 'personal',
					name: 'Personal',
					description: '',
					modules: [
						'dashboard',
						'task.checkpoints',
						'notifications.push',
						'exports',
					],
				},
				modules,
			),
		).toBe('Dashboard, Checkpoints, Reports & export');
	});
	it('says core only for a preset without modules', () => {
		expect(
			presetSummary(
				{ key: 'minimal', name: 'Minimal', description: '', modules: [] },
				modules,
			),
		).toBe('No modules, core only');
	});
	it('falls back to a readable key for unknown modules', () => {
		expect(
			presetSummary(
				{ key: 'x', name: 'X', description: '', modules: ['task.files'] },
				[],
			),
		).toBe('Task files');
	});
	it('says all modules for the everything preset', () => {
		expect(
			presetSummary(
				{
					key: 'everything',
					name: 'E',
					description: '',
					modules: ['dashboard'],
				},
				modules,
			),
		).toBe('All modules');
	});
});

describe('presetDiff', () => {
	const modules: any[] = [
		{ key: 'board', name: 'Board', core: true, enabled: true },
		{ key: 'dashboard', name: 'Dashboard', enabled: true },
		{ key: 'pomodoro', name: 'Pomodoro', enabled: false },
		{ key: 'pages', name: 'Pages', enabled: true },
		{ key: 'notifications.push', name: 'Push notifications', enabled: true },
		{ key: 'mcp', name: 'MCP', scope: 'user', enabled: false },
	];
	const preset = (keys: string[], key = 'p') => ({
		key,
		name: key,
		description: '',
		modules: keys,
	});

	it('lists what turns on and what turns off, by name', () => {
		expect(presetDiff(preset(['dashboard', 'pomodoro']), modules)).toEqual({
			on: ['Pomodoro'],
			off: ['Pages', 'Push notifications'],
		});
	});
	it('ignores core and user-scoped modules', () => {
		const diff = presetDiff(preset(['board', 'mcp']), modules);
		expect([...diff.on, ...diff.off]).not.toContain('Board');
		expect([...diff.on, ...diff.off]).not.toContain('MCP');
	});
	it('is empty when nothing changes', () => {
		expect(
			presetDiff(preset(['dashboard', 'pages', 'notifications.push']), modules),
		).toEqual({ on: [], off: [] });
	});
	it('turns every workspace module on for everything', () => {
		expect(presetDiff(preset([], 'everything'), modules)).toEqual({
			on: ['Pomodoro'],
			off: [],
		});
	});
});

describe('canApplyPreset', () => {
	it('is for owners only', () => {
		expect(canApplyPreset(true)).toBe(true);
		expect(canApplyPreset(false)).toBe(false);
	});
});

describe('workflow copy', () => {
	const modules: any[] = [
		{ key: 'workflow', name: 'Workflow', enabled: true },
		{ key: 'board', name: 'Board', core: true, enabled: true },
	];
	const preset = (keys: string[], key = 'p') => ({
		key,
		name: key,
		description: '',
		modules: keys,
	});

	it('notes the status change when a preset turns workflow off', () => {
		expect(presetNotes(preset([]), modules)).toEqual([
			'Workflow: statuses → Done checkbox',
		]);
	});
	it('notes the reverse when a preset turns workflow on', () => {
		const off = modules.map((m) =>
			m.key === 'workflow' ? { ...m, enabled: false } : m,
		);
		expect(presetNotes(preset(['workflow']), off)).toEqual([
			'Workflow: Done checkbox → statuses',
		]);
		expect(presetNotes(preset([], 'everything'), off)).toEqual([
			'Workflow: Done checkbox → statuses',
		]);
	});
	it('has no notes without a change or without a workflow module', () => {
		expect(presetNotes(preset(['workflow']), modules)).toEqual([]);
		expect(presetNotes(preset([]), [modules[1]])).toEqual([]);
	});
	it('asks for confirmation only when workflow is turned off', () => {
		expect(workflowOffConfirm('workflow', false)).toBe(
			'Tasks get a Done checkbox instead of statuses; the Board is hidden. Statuses and their tasks stay and come back when you turn it on.',
		);
		expect(workflowOffConfirm('workflow', true)).toBeNull();
		expect(workflowOffConfirm('pages', false)).toBeNull();
	});
	it('reads notices from the payload', () => {
		expect(
			parseModulesPayload({ ...raw, notices: ['Added a Done status'] }).notices,
		).toEqual(['Added a Done status']);
		expect(parseModulesPayload(raw).notices).toEqual([]);
		expect(
			payloadNotices(parseModulesPayload({ ...raw, notices: ['a', 7] })),
		).toEqual(['a']);
	});
	it('greys Board in the core line when workflow is off', () => {
		const payload = parseModulesPayload({
			modules: [
				{
					key: 'board',
					name: 'Board',
					core: true,
					enabled: false,
					depends_on: ['workflow'],
				},
				{ key: 'categories', name: 'Projects', core: true, enabled: true },
				{ key: 'workflow', name: 'Workflow', pack: 'planning', enabled: false },
			],
			packs: [{ key: 'planning', name: 'Planning' }],
		});
		const view = buildModulesView(payload, true);
		expect(view.coreItems).toEqual([
			{ name: 'Board', needs: 'needs Workflow', off: true },
			{ name: 'Projects', needs: '', off: false },
		]);
		expect(view.core).toEqual(['Board', 'Projects']);
		expect(view.packs[0].rows[0].key).toBe('workflow');
	});
	it('does not grey Board when workflow is on', () => {
		const payload = parseModulesPayload({
			modules: [
				{
					key: 'board',
					name: 'Board',
					core: true,
					enabled: true,
					depends_on: ['workflow'],
				},
				{ key: 'workflow', name: 'Workflow', pack: 'planning', enabled: true },
			],
		});
		expect(buildModulesView(payload, true).coreItems).toEqual([
			{ name: 'Board', needs: '', off: false },
		]);
	});
});

describe('presetCard', () => {
	const preset = (key: string, name: string, description: string) => ({
		key,
		name,
		description,
		modules: [],
	});

	it('titles every card with the preset name and a short summary', () => {
		expect(
			presetCard(
				preset(
					'minimal',
					'Minimal',
					'Just tasks: List, Timer, Comments. Turn on more any time.',
				),
			),
		).toEqual({
			title: 'Minimal',
			summary: 'Just tasks: List, Timer and Comments',
		});
		expect(presetCard(preset('team', 'Team', 'A team'))).toEqual({
			title: 'Team',
			summary: 'Work together with statuses and a board',
		});
	});

	it('falls back to the server description for a preset it does not know', () => {
		expect(presetCard(preset('focus', 'Focus', 'Deep work only'))).toEqual({
			title: 'Focus',
			summary: 'Deep work only',
		});
	});

	it('drops a description that only repeats the name', () => {
		expect(presetCard(preset('focus', 'Focus', 'focus'))).toEqual({
			title: 'Focus',
			summary: '',
		});
	});

	it('localizes Personal and Business preset copy in Russian', async () => {
		expect(presetCard(preset('business', 'Business', ''))).toEqual({
			title: 'Business',
			summary:
				'For teams and companies: projects, statuses, board and collaboration',
		});
		await setLocale('ru', { persist: false });
		try {
			expect(presetCard(preset('personal', 'Personal', ''))).toEqual({
				title: 'Личное',
				summary: 'Только я: задачи и время, с флажком «Выполнено»',
			});
			expect(presetCard(preset('business', 'Business', ''))).toEqual({
				title: 'Бизнес',
				summary:
					'Для бизнеса и команды: проекты, статусы, доска и совместная работа',
			});
		} finally {
			await setLocale('en', { persist: false });
		}
	});
});

describe('module names and descriptions by key', () => {
	afterEach(async () => {
		await setLocale('en', { persist: false });
	});

	it('shows the Russian copy for a known key, dotted keys included', async () => {
		await setLocale('ru', { persist: false });
		expect(
			moduleName({ key: 'session_time', name: 'Session time → task' }),
		).toBe('Время сессий → задача');
		expect(moduleName({ key: 'task.files', name: 'Attachments & files' })).toBe(
			'Вложения и файлы',
		);
		expect(moduleDescription({ key: 'exports', description: 'x' })).toBe(
			'Отчёты по времени и CSV',
		);
	});

	it('shows English in English', () => {
		expect(moduleName({ key: 'session_time', name: 'whatever' })).toBe(
			'Session time → task',
		);
	});

	it('falls back to the server name, then the humanized key, for an unknown module', async () => {
		await setLocale('ru', { persist: false });
		expect(moduleName({ key: 'brand_new', name: 'Brand new' })).toBe(
			'Brand new',
		);
		expect(moduleName({ key: 'brand_new' })).toBe('Brand new');
		expect(
			moduleDescription({ key: 'brand_new', description: 'From server' }),
		).toBe('From server');
		expect(moduleDescription({ key: 'brand_new' })).toBe('');
	});

	it('keeps the server copy in a language without a catalog entry', async () => {
		await setLocale('de', { persist: false });
		expect(
			moduleName({ key: 'session_time', name: 'Session time → task' }),
		).toBe('Session time → task');
	});

	it('translates module names in the rows, dependency hints and preset diff', async () => {
		await setLocale('ru', { persist: false });
		const payload = parseModulesPayload(raw);
		const view = buildModulesView(payload, true);
		const rows = [...view.packs.flatMap((p) => p.rows), ...view.account];
		for (const row of rows) {
			const entry = payload.modules.find((m) => m.key === row.key)!;
			expect(row.name).toBe(moduleName(entry));
		}
		const diff = presetDiff(
			{ key: 'p', name: 'p', description: '', modules: ['dashboard'] },
			[{ key: 'dashboard', name: 'Dashboard', enabled: false }],
		);
		expect(diff.on).toEqual(['Дашборд']);
	});

	it('has the same module keys with non-empty copy in the English and Russian catalogs', () => {
		const read = (locale: string) =>
			JSON.parse(
				readFileSync(
					join(__dirname, '..', '..', 'locales', locale, 'modules.json'),
					'utf8',
				),
			).items as Record<string, { name: string; description: string }>;
		const en = read('en');
		const ru = read('ru');
		expect(Object.keys(ru).sort()).toEqual(Object.keys(en).sort());
		for (const copy of [...Object.values(en), ...Object.values(ru)]) {
			expect(copy.name.trim()).not.toBe('');
			expect(copy.description.trim()).not.toBe('');
		}
	});
});
