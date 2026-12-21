/** @jest-environment jsdom */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, ref, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import managerEn from '../../locales/en/manager.json';
import {
	clearAllAlarms,
	deleteAlarm,
	loadAlarmHistory,
	normalizeAlarmStatus,
	resolveAlarmRoomKey,
	saveLocalAlarms,
	sortAlarmsNewestFirst,
	type AlarmHistoryBackend,
	type AlarmHistoryEntry,
} from '../alarmHistory';
import type { RoomInfo } from '../types';

const dir = join(__dirname, '..', 'components');
const cache = new Map<string, Component>();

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

const load = (name: string): Component => {
	const hit = cache.get(name);
	if (hit) return hit;
	const filename = join(dir, `${name}.vue`);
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
	const tplExports = run(toCjs(tpl.code), localRequire);
	comp.render = tplExports.render;
	cache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue'))
		return load(id.replace(/^.*\//, '').replace('.vue', ''));
	if (id === './viewHelpers') return require('../components/viewHelpers');
	if (id === '../alarmHistory') return require('../alarmHistory');
	if (id === '../types') return require('../types');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager: managerEn } },
});

const rooms: RoomInfo[] = [
	{
		room: { kind: 'session', machine: 'mac', session: 's_prod' },
		title: 'claude · prod-deploy',
		agent: 'claude',
		state: 'working',
	},
	{
		room: { kind: 'session', machine: 'mac', session: 's_db' },
		title: 'codex · db-migration',
		agent: 'codex',
		state: 'waiting',
	},
];

const LONG_TITLE =
	'Production deployment alert: canary pod crash loop detected across eu-central-1 ingress pool (untruncated title check)';
const LONG_DESCRIPTION =
	'Full untruncated description line 1: checkout-api returned 502 for 3 consecutive health probes.\n' +
	'Line 2: rollback candidate v2.14.3 is ready and waiting for owner confirmation.\n' +
	'Line 3: exact tail marker UNTRUNCATED_TAIL_987654321.';

const sampleAlarms = (): AlarmHistoryEntry[] => [
	{
		id: 'a-old',
		title: 'Older backup warning',
		description: 'Nightly backup took 14m longer than expected.',
		created_at_ms: 1_700_000_100_000,
		session_id: 's_db',
		session_title: 'codex · db-migration',
		status: 'accepted',
	},
	{
		id: 'a-new',
		title: LONG_TITLE,
		description: LONG_DESCRIPTION,
		created_at_ms: 1_700_000_500_000,
		session_id: 's_prod',
		status: 'active',
	},
	{
		id: 'a-mid',
		title: 'Missed staging alarm',
		description: 'Staging webhook check timed out.',
		created_at_ms: 1_700_000_300_000,
		session_id: 's_gone',
		session_title: 'old-session',
		status: 'missed',
	},
];

describe('alarmHistory data layer', () => {
	beforeEach(() => {
		window.localStorage.clear();
	});

	it('normalizes statuses and sorts newest-first', () => {
		expect(normalizeAlarmStatus('acknowledged')).toBe('accepted');
		expect(normalizeAlarmStatus('no_answer')).toBe('missed');
		expect(normalizeAlarmStatus('cancelled')).toBe('declined');
		expect(normalizeAlarmStatus('calling')).toBe('active');

		const sorted = sortAlarmsNewestFirst(sampleAlarms());
		expect(sorted.map((a) => a.id)).toEqual(['a-new', 'a-mid', 'a-old']);
	});

	it('persists load, single delete, and clear all in local storage fallback', async () => {
		saveLocalAlarms(sampleAlarms());

		const loaded = await loadAlarmHistory({ useBackend: false });
		expect(loaded.map((a) => a.id)).toEqual(['a-new', 'a-mid', 'a-old']);

		const afterDelete = await deleteAlarm('a-mid', { useBackend: false });
		expect(afterDelete.map((a) => a.id)).toEqual(['a-new', 'a-old']);

		const reloadedAfterDelete = await loadAlarmHistory({ useBackend: false });
		expect(reloadedAfterDelete.map((a) => a.id)).toEqual(['a-new', 'a-old']);

		await clearAllAlarms({ useBackend: false });
		const reloadedAfterClear = await loadAlarmHistory({ useBackend: false });
		expect(reloadedAfterClear).toEqual([]);
	});

	it('persists delete and clear all via Tauri backend when enabled', async () => {
		let store = sampleAlarms();
		const backend: AlarmHistoryBackend = {
			list: async () => [...store],
			delete: async (id) => {
				const before = store.length;
				store = store.filter((item) => item.id !== id);
				return store.length < before;
			},
			clear: async () => {
				const n = store.length;
				store = [];
				return n;
			},
		};

		const loaded = await loadAlarmHistory({ backend, useBackend: true });
		expect(loaded.map((a) => a.id)).toEqual(['a-new', 'a-mid', 'a-old']);

		const afterDelete = await deleteAlarm('a-old', {
			backend,
			useBackend: true,
		});
		expect(afterDelete.map((a) => a.id)).toEqual(['a-new', 'a-mid']);

		await clearAllAlarms({ backend, useBackend: true });
		expect(await loadAlarmHistory({ backend, useBackend: true })).toEqual([]);
	});

	it('resolves session room key when session exists in rooms', () => {
		expect(resolveAlarmRoomKey({ session_id: 's_prod' }, rooms)).toBe(
			'session:mac:s_prod',
		);
		expect(resolveAlarmRoomKey({ session_id: 's_missing' }, rooms)).toBeNull();
	});
});

describe('AlarmsTab.vue', () => {
	const mountAlarmsTab = (initialAlarms: AlarmHistoryEntry[]) => {
		const host = document.createElement('div');
		document.body.appendChild(host);
		const alarmsRef = ref<AlarmHistoryEntry[]>(initialAlarms);
		const selectedRooms: string[] = [];
		const deletedIds: string[] = [];
		let clearCalls = 0;

		const app = createApp({
			setup() {
				return () =>
					h(load('AlarmsTab'), {
						alarms: alarmsRef.value,
						rooms,
						onSelect: (key: string) => selectedRooms.push(key),
						onDelete: (id: string) => {
							deletedIds.push(id);
							alarmsRef.value = alarmsRef.value.filter((a) => a.id !== id);
						},
						onClearAll: () => {
							clearCalls += 1;
							alarmsRef.value = [];
						},
					});
			},
		});
		app.use(i18n);
		app.mount(host);
		return {
			host,
			alarmsRef,
			selectedRooms,
			deletedIds,
			getClearCalls: () => clearCalls,
			unmount: () => {
				app.unmount();
				host.remove();
			},
		};
	};

	it('renders newest-first list, opens full untruncated detail view, and jumps to session', async () => {
		const ctx = mountAlarmsTab(sampleAlarms());
		try {
			const rows = Array.from(
				ctx.host.querySelectorAll<HTMLElement>('[data-testid^="alarm-row-"]'),
			);
			expect(rows.map((r) => r.getAttribute('data-testid'))).toEqual([
				'alarm-row-a-new',
				'alarm-row-a-mid',
				'alarm-row-a-old',
			]);

			// Click session chip on list row to jump to session without opening detail
			const chip = ctx.host.querySelector<HTMLButtonElement>(
				'[data-testid="alarm-session-a-old"]',
			);
			expect(chip).not.toBeNull();
			chip!.click();
			await nextTick();
			expect(ctx.selectedRooms).toEqual(['session:mac:s_db']);
			expect(ctx.host.querySelector('[data-testid="alarm-detail"]')).toBeNull();

			// Open full detail view for the newest alarm
			rows[0].click();
			await nextTick();

			const detailTitle = ctx.host.querySelector(
				'[data-testid="alarm-detail-title"]',
			)?.textContent;
			const detailDesc = ctx.host.querySelector(
				'[data-testid="alarm-detail-description"]',
			)?.textContent;
			expect(detailTitle?.trim()).toBe(LONG_TITLE);
			expect(detailDesc?.trim()).toBe(LONG_DESCRIPTION);

			// Click Open chat button inside detail view
			const openChatBtn = ctx.host.querySelector<HTMLButtonElement>(
				'[data-testid="alarm-open-chat"]',
			);
			expect(openChatBtn?.disabled).toBe(false);
			openChatBtn!.click();
			await nextTick();
			expect(ctx.selectedRooms).toEqual([
				'session:mac:s_db',
				'session:mac:s_prod',
			]);
		} finally {
			ctx.unmount();
		}
	});

	it('supports deleting a single item and clearing all with confirmation', async () => {
		const ctx = mountAlarmsTab(sampleAlarms());
		try {
			const delBtn = ctx.host.querySelector<HTMLButtonElement>(
				'[data-testid="alarm-delete-a-mid"]',
			);
			expect(delBtn).not.toBeNull();
			delBtn!.click();
			await nextTick();
			expect(ctx.deletedIds).toEqual(['a-mid']);
			expect(
				ctx.host.querySelectorAll('[data-testid^="alarm-row-"]').length,
			).toBe(2);

			// Click Clear all -> shows confirmation -> confirm clears everything
			const clearBtn = ctx.host.querySelector<HTMLButtonElement>(
				'[data-testid="alarms-clear-all"]',
			);
			clearBtn!.click();
			await nextTick();
			expect(
				ctx.host.querySelector('[data-testid="alarms-clear-confirm"]'),
			).not.toBeNull();

			const confirmBtn = ctx.host.querySelector<HTMLButtonElement>(
				'[data-testid="alarms-clear-confirm-btn"]',
			);
			confirmBtn!.click();
			await nextTick();
			expect(ctx.getClearCalls()).toBe(1);
			expect(
				ctx.host.querySelectorAll('[data-testid^="alarm-row-"]').length,
			).toBe(0);
		} finally {
			ctx.unmount();
		}
	});
});
