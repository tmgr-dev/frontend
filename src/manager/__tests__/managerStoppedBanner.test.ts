/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { TextEncoder } from 'util';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import { buildManagerStartCommand, isNoManagerError } from '../delivery';
import { createManagerStore, type ManagerApi } from '../store';
import type { ManagerAgentId, ManagerAgentOption, RoomInfo } from '../types';

if (typeof globalThis.TextEncoder === 'undefined') {
	globalThis.TextEncoder = TextEncoder as typeof globalThis.TextEncoder;
}

const dir = join(__dirname, '..', 'components');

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

const loadComponent = (name: string): Component => {
	const src = readFileSync(join(dir, `${name}.vue`), 'utf8');
	const { descriptor } = parse(src, { filename: `${name}.vue` });
	const script = compileScript(descriptor, { id: name });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename: `${name}.vue`,
		id: name,
	});
	const localReq = (id: string) => {
		if (id === '../delivery') {
			return { buildManagerStartCommand, isNoManagerError };
		}
		return require(id);
	};
	const comp = run(toCjs(script.content), localReq).default as Record<
		string,
		unknown
	>;
	const tpl = run(toCjs(template.code), localReq);
	return { ...comp, render: tpl.render } as Component;
};

const ManagerStoppedBanner = loadComponent('ManagerStoppedBanner');

const mountBanner = (
	props: {
		machineLabel: string;
		local: boolean;
		agents?: ManagerAgentOption[];
		agentsLoaded?: boolean;
		agent?: ManagerAgentId;
		top?: boolean;
		busy?: boolean;
		error?: string;
		copied?: boolean;
	},
	listeners: Record<string, (...args: unknown[]) => void> = {},
) => {
	const host = document.createElement('div');
	document.body.appendChild(host);
	const i18n = createI18n({
		legacy: true,
		locale: 'en',
		messages: { en: { manager } },
	});
	const app = createApp({
		render: () => h(ManagerStoppedBanner, { ...props, ...listeners }),
	});
	app.use(i18n);
	app.mount(host);
	return {
		host,
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
};

describe('delivery helpers for stopped manager', () => {
	it('detects no-manager failure reasons', () => {
		expect(isNoManagerError('no manager is running.')).toBe(true);
		expect(isNoManagerError('No manager is running')).toBe(true);
		expect(isNoManagerError('session is busy')).toBe(false);
		expect(isNoManagerError(undefined)).toBe(false);
	});

	it('builds safe tmgr manager start commands', () => {
		expect(buildManagerStartCommand('claude-code')).toBe(
			'tmgr manager start --agent claude-code',
		);
		expect(buildManagerStartCommand('codex', true)).toBe(
			'tmgr manager start --agent codex --top',
		);
		expect(buildManagerStartCommand('agy', false)).toBe(
			'tmgr manager start --agent agy',
		);
		expect(buildManagerStartCommand('bad;rm -rf /')).toBe(
			'tmgr manager start --agent claude-code',
		);
	});
});

describe('ManagerStoppedBanner', () => {
	it('filters agent picker to installed agents on local machine and emits start', async () => {
		const onStart = jest.fn();
		const { host, unmount } = mountBanner(
			{
				machineLabel: 'MacBook Pro',
				local: true,
				agents: [
					{ id: 'claude-code', label: 'Claude Code', installed: false },
					{ id: 'codex', label: 'Codex', installed: true },
					{ id: 'agy', label: 'Antigravity', installed: true },
				],
				agent: 'codex',
				top: true,
			},
			{ onStart },
		);

		expect(host.textContent).toContain("Manager isn't running on MacBook Pro");
		const chips = Array.from(host.querySelectorAll('.mgr-stopped-chip')).map(
			(el) => el.textContent?.trim(),
		);
		expect(chips).toEqual(['Codex', 'Antigravity']);

		const startBtn = host.querySelector(
			'.mgr-stopped-actions button',
		) as HTMLButtonElement;
		expect(startBtn.textContent?.trim()).toBe('Start Manager');
		startBtn.click();
		await nextTick();
		expect(onStart).toHaveBeenCalledWith({ agent: 'codex', top: true });
		unmount();
	});

	it('renders command and copy button on remote machine', async () => {
		const onCopyCommand = jest.fn();
		const { host, unmount } = mountBanner(
			{
				machineLabel: 'Hetzner Box',
				local: false,
				agent: 'agy',
				top: true,
			},
			{ onCopyCommand },
		);

		expect(host.textContent).toContain("Manager isn't running on Hetzner Box");
		expect(host.querySelector('.mgr-stopped-cmd')?.textContent?.trim()).toBe(
			'tmgr manager start --agent agy --top',
		);
		const copyBtn = host.querySelector(
			'.mgr-stopped-actions button',
		) as HTMLButtonElement;
		copyBtn.click();
		await nextTick();
		expect(onCopyCommand).toHaveBeenCalledWith(
			'tmgr manager start --agent agy --top',
		);
		unmount();
	});

	it('disables start button when no agents are installed locally or still loading', () => {
		const loading = mountBanner({
			machineLabel: 'Mac',
			local: true,
			agents: [],
			agentsLoaded: false,
		});
		expect(loading.host.textContent).toContain('Checking installed agents');
		expect(
			(
				loading.host.querySelector(
					'.mgr-stopped-actions button',
				) as HTMLButtonElement
			).disabled,
		).toBe(true);
		loading.unmount();

		const { host, unmount } = mountBanner({
			machineLabel: 'Mac',
			local: true,
			agents: [],
			agentsLoaded: true,
		});

		expect(host.querySelector('.mgr-stopped-empty')).not.toBeNull();
		const startBtn = host.querySelector(
			'.mgr-stopped-actions button',
		) as HTMLButtonElement;
		expect(startBtn.disabled).toBe(true);
		unmount();
	});
});

describe('store.startManager and startManagerAndResend', () => {
	const makeRoom = (running: boolean): RoomInfo => ({
		room: { kind: 'manager', machine: 'mx_local' },
		title: 'Manager',
		local: true,
		manager_running: running,
	});

	const makeApi = (overrides: Partial<ManagerApi> = {}): ManagerApi => ({
		rooms: jest.fn().mockResolvedValue([makeRoom(false)]),
		history: jest.fn().mockResolvedValue([]),
		send: jest.fn().mockResolvedValue({
			v: 1,
			id: 'm_1',
			room: { kind: 'manager', machine: 'mx_local' },
			author: { kind: 'owner', id: 'owner' },
			ts_ms: 1000,
			kind: 'text',
			body_md: 'hello',
		}),
		commands: jest.fn().mockResolvedValue([]),
		search: jest.fn().mockResolvedValue([]),
		queued: jest.fn().mockResolvedValue([]),
		cancel: jest.fn().mockResolvedValue(false),
		agentModels: jest.fn().mockResolvedValue([]),
		onMessage: jest.fn().mockResolvedValue(() => {}),
		onActivity: jest.fn().mockResolvedValue(() => {}),
		audit: jest.fn().mockResolvedValue([]),
		spawn: jest.fn().mockResolvedValue(undefined),
		switchAgent: jest.fn().mockResolvedValue(undefined),
		stop: jest.fn().mockResolvedValue({ exited: true }),
		remove: jest.fn().mockResolvedValue(undefined),
		availableAgents: jest.fn().mockResolvedValue([
			{ id: 'claude-code', label: 'Claude Code', installed: false },
			{ id: 'codex', label: 'Codex', installed: true },
			{ id: 'agy', label: 'Antigravity', installed: false },
		]),
		startManager: jest.fn().mockResolvedValue({
			session_id: 'mgr_1',
			name: 'manager',
			agent: 'codex',
		}),
		...overrides,
	});

	it('loads installed agents, starts manager, and resends failed message', async () => {
		const api = makeApi();
		const store = createManagerStore(api);
		await store.loadManagerAgents();
		expect(store.managerStart.agent).toBe('codex');

		await store.loadRooms();
		await store.select('manager:mx_local');
		store.draft.text = 'status please';
		await store.send();
		const sentId = store.messagesByRoom['manager:mx_local'][0].id;
		store.ingestReceipt({
			id: sentId,
			state: 'failed',
			reason: 'no manager is running.',
		});
		expect(store.delivery[sentId].state).toBe('failed');

		(api.rooms as jest.Mock).mockResolvedValue([makeRoom(true)]);
		const ok = await store.startManagerAndResend(sentId);
		expect(ok).toBe(true);
		expect(api.startManager).toHaveBeenCalledWith('codex', false);
		expect(api.send).toHaveBeenCalledTimes(2);
		expect(store.rooms[0].manager_running).toBe(true);
	});

	it('retries directly without calling startManager when manager is already running', async () => {
		const api = makeApi({
			rooms: jest.fn().mockResolvedValue([makeRoom(true)]),
		});
		const store = createManagerStore(api);
		await store.loadRooms();
		await store.select('manager:mx_local');
		store.draft.text = 'retry me';
		await store.send();
		const sentId = store.messagesByRoom['manager:mx_local'][0].id;
		store.ingestReceipt({
			id: sentId,
			state: 'failed',
			reason: 'no manager is running.',
		});

		const ok = await store.startManagerAndResend(sentId);
		expect(ok).toBe(true);
		expect(api.startManager).not.toHaveBeenCalled();
		expect(api.send).toHaveBeenCalledTimes(2);
	});
});
