/** @jest-environment jsdom */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import {
	createApp,
	createSSRApp,
	nextTick,
	reactive,
	type Component,
} from 'vue';
import { createI18n } from 'vue-i18n';
import { renderToString } from 'vue/server-renderer';
import manager from '../../locales/en/manager.json';
import type {
	ChatMessage,
	RoomInfo,
	SpawnRequest,
	TrustDevice,
} from '../types';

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
	if (id === './trust/trustHelpers')
		return require('../components/trust/trustHelpers');
	if (id === '../types') return require('../types');
	if (id === '../sessionTitle') return require('../sessionTitle');
	if (id === '../alarmHistory') return require('../alarmHistory');
	return require(id);
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
});

const render = (name: string, props: Record<string, unknown>) =>
	renderToString(
		createSSRApp({
			render: () => require('vue').h(load(name), props),
		}).use(i18n),
	);

const T0 = new Date(2026, 10, 21, 9, 15).getTime();
const mgrRoom = { kind: 'manager' as const, machine: 'mac' };
const sess = (session: string, machine = 'mac') => ({
	kind: 'session' as const,
	machine,
	session,
});

const msg = (id: string, body: string): ChatMessage => ({
	v: 1,
	id,
	room: sess('s1'),
	author: { kind: 'session', id: 's1', agent: 'claude' },
	ts_ms: T0,
	kind: 'text',
	body_md: body,
});

const rooms: RoomInfo[] = [
	{
		room: sess('s1'),
		title: 'claude · TM-1021',
		agent: 'claude',
		state: 'working',
		context_pct: 71,
		context_tokens: 142_000,
	},
	{ room: sess('s2', 'studio'), title: 'codex · TM-9', agent: 'codex' },
	{ room: mgrRoom, title: 'Manager' },
];

const devices: TrustDevice[] = [
	{
		id: 'a',
		kind: 'desktop',
		label: 'Mac',
		fp: 'ab12cd34ef56ab12ff',
		state: 'trusted',
		is_self: true,
	},
	{
		id: 'b',
		kind: 'mobile',
		label: 'Old phone',
		fp: '1111222233334444',
		state: 'revoked',
		is_self: false,
	},
];

describe('manager detail panel components', () => {
	it('SessionTab shows agent, state, context, machine and last messages', async () => {
		const html = await render('SessionTab', {
			info: rooms[0],
			messages: [msg('a', 'Running **tests**'), msg('b', 'All green')],
		});
		expect(html).toContain('claude · TM-1021');
		expect(html).toContain('Working');
		expect(html).toContain('142k / 200k · 71%');
		expect(html).toContain('>mac<');
		expect(html).toContain('Running tests');
		expect(html).toContain('All green');
		expect(html).not.toContain('Stop');
		expect(html).not.toContain('Hand off');
	});

	it('SessionTab suggests a handoff above 180k context', async () => {
		const html = await render('SessionTab', {
			info: { ...rooms[0], context_tokens: 190_000, context_pct: 95 },
		});
		expect(html).toContain('Hand off to a fresh session');
	});

	it('SessionTab asks to pick a session for the Manager room', async () => {
		const html = await render('SessionTab', { info: rooms[2] });
		expect(html).toContain('Select a session');
	});

	it('HierarchyTab focuses on the active session chain by default without unrelated machines', async () => {
		const html = await render('HierarchyTab', {
			rooms,
			machines: [
				{ machine: 'mac', role: 'top' },
				{ machine: 'studio', role: 'sub' },
			],
			activeKey: 'session:mac:s1',
		});
		expect(html.indexOf('Manager')).toBeLessThan(html.indexOf('claude'));
		expect(html).toContain('This session');
		expect(html).toContain('All machines');
		expect(html).toContain('Main · mac · asks you to approve risky actions');
		expect(html).toContain('<b>claude · TM-1021</b>');
		expect(html).toContain('<em>(s1)</em>');
		expect(html).toContain('hs st-working on');
		expect(html).not.toContain('>studio<');
	});

	it('HierarchyTab falls back to the agent when the title is the raw id or empty', async () => {
		const html = await render('HierarchyTab', {
			rooms: [
				{ room: sess('s_d4s5kpu3ix'), title: 's_d4s5kpu3ix', agent: 'codex' },
				{ room: sess('s_abc123xyz9'), title: 'Refactor auth', agent: 'codex' },
				{ room: sess('s_zzz999aaa1'), title: 's_zzz999aaa1' },
				{ room: sess('s_blank00001'), title: '  ' },
			],
			machines: [],
			activeKey: null,
		});
		expect(html).toContain('<b>codex</b><em>(s_d4s5kpu3ix)</em>');
		expect(html).toContain('<b>Refactor auth</b><em>(s_abc123xyz9)</em>');
		expect(html).toContain('title="Refactor auth (s_abc123xyz9)"');
		expect(html).not.toContain('s_d4s5kpu3ix (s_d4s5kpu3ix)');
		expect(html).toContain('<b>s_zzz999aaa1</b>');
		expect(html).not.toContain('<em>(s_zzz999aaa1)</em>');
		expect(html).toContain('<b>s_blank00001</b>');
		expect(html).not.toContain('<em>(s_blank00001)</em>');
	});

	it('HierarchyTab shows a sub-manager with its local scope banner and task ids', async () => {
		const html = await render('HierarchyTab', {
			rooms: [
				...rooms,
				{
					room: { kind: 'manager', machine: 'studio' },
					title: 'Studio manager',
				},
				{ ...rooms[1], task: 'TM-1014' },
			],
			machines: [
				{ machine: 'mac', role: 'top' },
				{ machine: 'studio', role: 'sub', label: 'Studio' },
			],
			activeKey: null,
		});
		expect(html).toContain('Studio manager');
		expect(html).toContain(
			'Sub-manager · Studio · takes orders from the main Manager',
		);
		expect(html).toContain('Local scope: acts only on Studio.');
		expect(html).toContain('TM-1014');
	});

	it('AuditTab shows the empty state and entries', async () => {
		expect(await render('AuditTab', { entries: [] })).toContain(
			'Nothing recorded yet',
		);
		const html = await render('AuditTab', {
			entries: [
				{
					ts_ms: T0,
					action: 'spawn',
					detail: 'claude on mac',
					needs_approval: true,
				},
			],
		});
		expect(html).toContain('09:15');
		expect(html).toContain('claude on mac');
		expect(html).toContain('needs approval');
	});

	it('AuditTab surfaces a load error', async () => {
		const html = await render('AuditTab', { entries: [], error: 'boom' });
		expect(html).toContain('role="alert"');
		expect(html).toContain('boom');
		expect(html).not.toContain('Nothing recorded yet');
	});

	it('EncryptionTab shows grouped fingerprint, device states and explanation', async () => {
		const html = await render('EncryptionTab', {
			selfFp: 'ab12cd34ef56ab12ff',
			devices,
		});
		expect(html).toContain('End-to-end encrypted');
		expect(html).toContain('ab12 cd34 ef56 ab12');
		expect(html).toContain('this device');
		expect(html).toContain('Trusted');
		expect(html).toContain('Revoked');
		expect(html).toContain('Manage devices');
		expect(html).toContain('What the AI provider sees');
	});

	it('DetailPanel renders six tabs including Artifacts and the selected one', async () => {
		const html = await render('DetailPanel', {
			tab: 'hierarchy',
			rooms,
			activeKey: null,
		});
		for (const t of [
			'Session',
			'Artifacts',
			'Hierarchy',
			'Audit log',
			'Encryption',
			'Voice',
		])
			expect(html).toContain(t);
		expect(html).toContain('aria-selected="true"');
		expect(html).toContain('class="hier"');
	});
});

describe('manager dialogs', () => {
	const form: SpawnRequest = {
		agent: 'claude',
		machine: 'mac',
		folder: '',
		name: '',
		task: '',
		prompt: '',
	};

	it('NewSessionDialog offers machines, agents, safety toggles and templates', async () => {
		const html = await render('NewSessionDialog', {
			form,
			machines: ['mac', 'studio'],
			machineInfo: [
				{ machine: 'mac', local: true, label: 'Mac' },
				{ machine: 'studio', label: 'Studio' },
			],
		});
		for (const a of [
			'Claude Code',
			'Codex',
			'opencode',
			'Antigravity CLI',
			'Cursor CLI',
			'Aider',
		])
			expect(html).toContain(`>${a}<`);
		expect(html).toContain('Approvals');
		expect(html).toContain('Rewind');
		expect(html).toContain('This Mac');
		expect(html).toContain('Studio');
		expect(html).toContain('linked');
		expect(html).toContain('First prompt');
		for (const t of ['No sandbox', 'Bypass permissions'])
			expect(html).toContain(t);
		for (const t of [
			'Blank',
			'Fix a bug',
			'Feature from task',
			'Review a PR',
			'Release notes',
		])
			expect(html).toContain(t);
		expect(html).toContain('disabled');
		expect(html).toContain('aria-labelledby="mgr-new-machine"');
		expect(html).toContain('aria-labelledby="mgr-new-agent"');
		expect(html).toContain('id="mgr-new-machine"');
		expect(html).toContain('id="mgr-new-agent"');
	});

	it('NewSessionDialog enables start with a folder and shows the error', async () => {
		const html = await render('NewSessionDialog', {
			form: { ...form, folder: '~/app' },
			machines: ['mac'],
			error: 'not available yet',
		});
		expect(html).toContain(
			'<button type="submit" class="btn primary">Start session</button>',
		);
		expect(html).toContain('Copy command');
		expect(html).toContain('not available yet');
	});

	it('NewSessionDialog clears stale privileged flags when mounted on a local machine', async () => {
		const stale = {
			...form,
			folder: '~/app',
			permissionCards: true,
			noSandbox: true,
			bypass: true,
			checkpoints: true,
		};
		const html = await render('NewSessionDialog', {
			form: stale,
			machines: ['mac'],
			machineInfo: [{ machine: 'mac', local: true, label: 'Mac' }],
		});
		expect(stale.noSandbox).toBe(false);
		expect(stale.bypass).toBe(false);
		expect(stale.checkpoints).toBe(true);
		expect(html).not.toContain('elevated privileges');
	});

	it('NewSessionDialog offers Antigravity CLI on a remote machine with bypass enabled and approvals disabled', async () => {
		const remoteForm = {
			...form,
			agent: 'agy',
			machine: 'studio',
			folder: '/srv/repo',
			permissionCards: true,
			bypass: false,
		};
		const html = await render('NewSessionDialog', {
			form: remoteForm,
			machines: ['mac', 'studio'],
			machineInfo: [
				{ machine: 'mac', local: true, label: 'Mac' },
				{ machine: 'studio', label: 'Studio' },
			],
		});
		expect(html).toContain('>Antigravity CLI<');
		expect(remoteForm.agent).toBe('agy');
		expect(remoteForm.permissionCards).toBe(false);
		expect(html).toContain(
			'<button type="submit" class="btn primary">Start session</button>',
		);
	});

	it('NewSessionDialog enables approvals and safety switches on remote machines', async () => {
		const html = await render('NewSessionDialog', {
			form: { ...form, machine: 'studio', folder: '/srv/app' },
			machines: ['mac', 'studio'],
			machineInfo: [
				{ machine: 'mac', local: true, label: 'Mac' },
				{ machine: 'studio', label: 'Studio' },
			],
		});
		expect(html).not.toContain('Copy command');
		expect(html).toContain('Send tool approval cards to TMGR');
		expect(html).not.toContain('Only for sessions on this Mac');
		expect(html).toContain('signed approval card');
	});

	describe('NewSessionDialog approvals default', () => {
		const info = [
			{ machine: 'mac', local: true, label: 'Mac' },
			{ machine: 'studio', label: 'Studio' },
		];
		const mount = async (
			over: Partial<SpawnRequest>,
			desktopPolicy?: string,
		) => {
			const f = reactive<SpawnRequest>({
				...form,
				agent: 'claude-code',
				machine: 'studio',
				folder: '/srv/app',
				...over,
			});
			let vm: any;
			const app = createApp({
				render: () =>
					require('vue').h(load('NewSessionDialog'), {
						form: f,
						machines: ['mac', 'studio'],
						machineInfo: info,
						desktopPolicy,
					}),
			}).use(i18n);
			app.mixin({
				created(this: any) {
					if (this.toggleCards) vm = this;
				},
			});
			const el = document.createElement('div');
			document.body.appendChild(el);
			app.mount(el);
			await nextTick();
			const html = el.innerHTML;
			return { f, vm, html };
		};

		it('is on by default for a remote machine with Claude Code', async () => {
			const { f, vm, html } = await mount({});
			expect(f.permissionCards).toBe(true);
			expect(html).toContain('aria-checked="true"');
			expect(html).toContain('Send tool approval cards to TMGR');
			vm.onSubmit();
			expect(f.permissionCards).toBe(true);
		});

		it('is on by default for Codex and off for other agents', async () => {
			expect((await mount({ agent: 'codex' })).f.permissionCards).toBe(true);
			expect(
				(await mount({ agent: 'codex', machine: 'mac' })).f.permissionCards,
			).toBe(true);
			const other = await mount({ agent: 'opencode' });
			expect(other.f.permissionCards).toBe(false);
			expect(other.html).toContain('Claude Code and Codex only');
		});

		it('is on by default on a local machine too', async () => {
			const { f, vm } = await mount({ machine: 'mac' });
			vm.onSubmit();
			expect(f.permissionCards).toBe(true);
		});

		it('is not sent in bypass mode', async () => {
			const remote = await mount({ bypass: true });
			remote.vm.onSubmit();
			expect(remote.f.permissionCards).toBe(false);
			const local = await mount({ bypass: true, machine: 'mac' }, 'all');
			local.vm.onSubmit();
			expect(local.f.permissionCards).toBe(false);
		});

		it('keeps an explicit off across machine and agent switches', async () => {
			const { f, vm } = await mount({});
			vm.toggleCards();
			expect(f.permissionCards).toBe(false);
			vm.pickMachine('mac');
			await nextTick();
			vm.pickMachine('studio');
			await nextTick();
			expect(f.permissionCards).toBe(false);
			vm.toggleCards();
			expect(f.permissionCards).toBe(true);
		});

		it('stays on when switching between local and remote machines', async () => {
			const { f, vm } = await mount({ machine: 'mac' });
			expect(f.permissionCards).toBe(true);
			vm.pickMachine('studio');
			await nextTick();
			expect(f.permissionCards).toBe(true);
			vm.pickMachine('mac');
			await nextTick();
			expect(f.permissionCards).toBe(true);
		});
	});

	describe('NewSessionDialog on this Mac', () => {
		const info = [
			{ machine: 'mac', local: true, label: 'Mac' },
			{ machine: 'studio', label: 'Studio' },
		];
		const mount = async (
			policy: string | undefined,
			over: Partial<SpawnRequest> = {},
			machine = 'mac',
		) => {
			const f = reactive<SpawnRequest>({
				...form,
				agent: 'claude-code',
				machine,
				folder: '~/app',
				...over,
			});
			const submit = jest.fn();
			let vm: any;
			const app = createApp({
				render: () =>
					require('vue').h(load('NewSessionDialog'), {
						form: f,
						machines: ['mac', 'studio'],
						machineInfo: info,
						...(policy ? { desktopPolicy: policy } : {}),
						onSubmit: submit,
					}),
			}).use(i18n);
			app.mixin({
				created(this: any) {
					if (this.toggleCards) vm = this;
				},
			});
			const el = document.createElement('div');
			document.body.appendChild(el);
			app.mount(el);
			await nextTick();
			return { f, vm, el, submit };
		};
		const switches = (el: HTMLElement) =>
			Array.from(
				el.querySelectorAll('button[role=switch]'),
			) as HTMLButtonElement[];
		const find = (el: HTMLElement, label: string) =>
			switches(el).find((b) => b.textContent?.includes(label))!;
		const copyBtn = (el: HTMLElement) =>
			Array.from(el.querySelectorAll('button')).find((b) =>
				/Copy command|Copied/.test(b.textContent ?? ''),
			);

		it('enables approvals locally', async () => {
			const { f, el } = await mount('presence');
			expect(find(el, 'Approvals').disabled).toBe(false);
			expect(f.permissionCards).toBe(true);
		});

		it.each(['none', 'safe', 'presence', undefined])(
			'locks No sandbox and Bypass with a hint and a copy button under %s',
			async (policy) => {
				const { f, el } = await mount(policy, {
					noSandbox: true,
					bypass: true,
				});
				expect(find(el, 'No sandbox').disabled).toBe(true);
				expect(find(el, 'Bypass permissions').disabled).toBe(true);
				expect(el.textContent).toContain(
					"Set 'Desktop may answer' to All in Manager chat settings, or start from a terminal",
				);
				expect(copyBtn(el)).toBeTruthy();
				expect(f.noSandbox).toBe(false);
				expect(f.bypass).toBe(false);
				expect(el.textContent).not.toContain('elevated privileges');
			},
		);

		it('copies the exact tmgr run command', async () => {
			const writeText = jest.fn().mockResolvedValue(undefined);
			Object.assign(navigator, { clipboard: { writeText } });
			const { el } = await mount('presence', {
				folder: "/work/it's here",
				model: 'opus',
				name: 'Fix bug',
			});
			copyBtn(el)!.click();
			await nextTick();
			expect(writeText).toHaveBeenCalledWith(
				"tmgr run --agent claude-code --cwd '/work/it'\\''s here' --model opus --name 'Fix bug' --mode bypass --no-sandbox",
			);
		});

		it('omits the bypass flag for an agent without bypass', async () => {
			const writeText = jest.fn().mockResolvedValue(undefined);
			Object.assign(navigator, { clipboard: { writeText } });
			const { el } = await mount('safe', { agent: 'aider' });
			copyBtn(el)!.click();
			await nextTick();
			expect(writeText).toHaveBeenCalledWith(
				'tmgr run --agent aider --cwd ~/app --no-sandbox',
			);
		});

		it('unlocks the switches under All, hides the copy button and asks to confirm', async () => {
			const { f, el, vm, submit } = await mount('all');
			expect(find(el, 'No sandbox').disabled).toBe(false);
			expect(find(el, 'Bypass permissions').disabled).toBe(false);
			expect(copyBtn(el)).toBeUndefined();
			find(el, 'No sandbox').click();
			find(el, 'Bypass permissions').click();
			await nextTick();
			expect(f.noSandbox).toBe(true);
			expect(f.bypass).toBe(true);
			expect(el.textContent).toContain('elevated privileges');
			vm.onSubmit();
			expect(submit).not.toHaveBeenCalled();
			(el.querySelector('input[type=checkbox]') as HTMLInputElement).click();
			await nextTick();
			vm.onSubmit();
			expect(submit).toHaveBeenCalledTimes(1);
			expect(f.noSandbox).toBe(true);
			expect(f.bypass).toBe(true);
		});

		it('drops the switches when the policy leaves All', async () => {
			const f = reactive<SpawnRequest>({
				...form,
				agent: 'claude-code',
				folder: '~/app',
				noSandbox: true,
				bypass: true,
			});
			const props = reactive({ desktopPolicy: 'all' });
			const app = createApp({
				render: () =>
					require('vue').h(load('NewSessionDialog'), {
						form: f,
						machines: ['mac'],
						machineInfo: info,
						desktopPolicy: props.desktopPolicy,
					}),
			}).use(i18n);
			app.mount(document.createElement('div'));
			await nextTick();
			expect(f.noSandbox).toBe(true);
			props.desktopPolicy = 'safe';
			await nextTick();
			expect(f.noSandbox).toBe(false);
			expect(f.bypass).toBe(false);
		});

		it('keeps remote machines unaffected by the policy', async () => {
			const { el } = await mount('none', {}, 'studio');
			expect(find(el, 'No sandbox').disabled).toBe(false);
			expect(copyBtn(el)).toBeUndefined();
		});
	});

	describe('NewSessionDialog pairing', () => {
		const LOCAL = 'mx_00000000000000aa';
		const REMOTE = 'mx_00000000000000bb';
		const line = `{"id":"${LOCAL}","device_id":"d","fp":"f"}`;
		const base = {
			form: { ...form, machine: REMOTE, folder: '/srv/app' },
			machines: [LOCAL, REMOTE],
			machineInfo: [
				{ machine: LOCAL, local: true, label: 'Laptop' },
				{ machine: REMOTE, label: 'Studio' },
			],
		};
		const startDisabled = (html: string) =>
			/<button type="submit" class="btn primary" disabled>/.test(html);

		it('shows the unpaired panel with the real ids and disables start', async () => {
			const html = await render('NewSessionDialog', {
				...base,
				targets: { machine: LOCAL, relay_ready: true, machines: [] },
				localLine: line,
				lineState: 'ready',
			});
			expect(html).toContain(
				'Studio is not paired with this computer&#39;s runner',
			);
			expect(html).toContain('machine add');
			expect(html).toContain('--label=&#39;Laptop&#39;');
			expect(html).toContain('Check again');
			expect(html).toContain(`&quot;id&quot;:&quot;${LOCAL}&quot;`);
			expect(html).toContain(`accept_from = [&quot;${LOCAL}&quot;]`);
			expect(html).toContain('spawn_challenge');
			expect(startDisabled(html)).toBe(true);
		});

		it('enables start when paired and the relay is ready', async () => {
			const html = await render('NewSessionDialog', {
				...base,
				targets: {
					machine: LOCAL,
					relay_ready: true,
					machines: [{ id: REMOTE, label: 'Studio' }],
				},
			});
			expect(html).not.toContain('is not paired');
			expect(html).not.toContain('relay is not connected');
			expect(startDisabled(html)).toBe(false);
		});

		it('blocks start with a reason while the relay is down', async () => {
			const html = await render('NewSessionDialog', {
				...base,
				targets: {
					machine: LOCAL,
					relay_ready: false,
					machines: [{ id: REMOTE, label: 'Studio' }],
				},
			});
			expect(html).toContain('The runner&#39;s relay is not connected yet.');
			expect(html).toContain('Check again');
			expect(startDisabled(html)).toBe(true);
		});

		it('keeps the allow snippet after pairing in this dialog', async () => {
			const html = await render('NewSessionDialog', {
				...base,
				paired: true,
				targets: {
					machine: LOCAL,
					relay_ready: true,
					machines: [{ id: REMOTE, label: 'Studio' }],
				},
			});
			expect(html).toContain(`accept_from = [&quot;${LOCAL}&quot;]`);
			expect(html).not.toContain('Check again');
		});

		it('takes the caller id from the local machine when targets are unknown', async () => {
			const html = await render('NewSessionDialog', {
				...base,
				targets: null,
				error: `machine ${REMOTE} refused spawn_challenge: allow "spawn_challenge" in manager-remote.toml on that machine`,
			});
			expect(html).toContain(`accept_from = [&quot;${LOCAL}&quot;]`);
			expect(html).not.toContain('accept_from = [&quot;&quot;]');
		});

		it('shows the allow snippet when the paired machine refused the spawn', async () => {
			const paired = {
				...base,
				targets: {
					machine: LOCAL,
					relay_ready: true,
					machines: [{ id: REMOTE, label: 'Studio' }],
				},
			};
			const quiet = await render('NewSessionDialog', paired);
			expect(quiet).not.toContain('accept_from');
			const html = await render('NewSessionDialog', {
				...paired,
				error: `machine ${REMOTE} refused spawn_challenge: allow "spawn_challenge" in manager-remote.toml on that machine`,
			});
			expect(html).not.toContain('is not paired');
			expect(html).toContain(`accept_from = [&quot;${LOCAL}&quot;]`);
			expect(startDisabled(html)).toBe(false);
		});

		it('does not block when targets are unknown', async () => {
			const html = await render('NewSessionDialog', { ...base, targets: null });
			expect(html).not.toContain('is not paired');
			expect(startDisabled(html)).toBe(false);
		});
	});

	it('SwitchAgentDialog shows targets, models, and an error', async () => {
		const html = await render('SwitchAgentDialog', {
			agent: 'agy',
			model: 'default',
			models: ['default'],
			current: 'claude',
			error: 'Target unavailable.',
		});
		for (const a of [
			'claude',
			'codex',
			'opencode',
			'agy',
			'cursor-agent',
			'aider',
		])
			expect(html).toContain(`<b>${a}</b>`);
		expect(html).toContain('Running now');
		expect(html).not.toContain('managed from the tmgr CLI by design');
		expect(html).toContain('Switch to agy · default');
		expect(html).toContain('Target unavailable.');
	});

	it('SwitchAgentDialog shows list labels and keeps the slug in the submit text', async () => {
		const html = await render('SwitchAgentDialog', {
			agent: 'agy',
			model: 'gemini-3.8-flash-medium',
			models: ['default', 'gemini-3.8-flash-medium'],
			labels: { 'gemini-3.8-flash-medium': 'Gemini 3.8 Flash (Medium)' },
			current: 'claude',
		});
		expect(html).toContain('Gemini 3.8 Flash (Medium)');
		expect(html).toContain('Switch to agy · gemini-3.8-flash-medium');
	});

	it('SwitchAgentDialog shows claude model labels and keeps the alias in the submit text', async () => {
		const html = await render('SwitchAgentDialog', {
			agent: 'claude',
			model: 'fable',
			models: ['opus', 'sonnet', 'haiku', 'fable'],
			current: 'claude',
			currentModel: 'opus',
		});
		for (const label of ['Opus 5.5', 'Sonnet 5.5', 'Haiku 5.5', 'Fable 5.2'])
			expect(html).toContain(label);
		expect(html).toContain('Switch to claude · fable');
	});

	it('SwitchAgentDialog warns when sourceBypass is active and shows keep-bypass checkbox', async () => {
		const html = await render('SwitchAgentDialog', {
			agent: 'codex',
			model: 'default',
			models: ['default'],
			current: 'claude',
			sourceBypass: true,
			keepBypass: true,
		});
		expect(html).toContain('Bypass / unrestricted mode active');
		expect(html).toContain(
			'Preserve bypass / unrestricted mode on the new session',
		);
	});

	it('RateLimitBanner renders limit text and Switch agent CTA when switchable', async () => {
		const html = await render('RateLimitBanner', {
			limit: {
				line: '5-hour limit reached · resets 3pm',
				at_ms: 1700000000000,
			},
			canSwitch: true,
		});
		expect(html).toContain('Usage limit reached');
		expect(html).toContain('5-hour limit reached · resets 3pm');
		expect(html).toContain('Switch agent');
	});
});
