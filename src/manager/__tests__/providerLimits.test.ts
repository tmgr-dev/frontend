/** @jest-environment jsdom */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, createSSRApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import { renderToString } from 'vue/server-renderer';
import type { Machine } from '../../actions/tmgr/aiUsageMachines';
import managerEn from '../../locales/en/manager.json';
import managerRu from '../../locales/ru/manager.json';
import type { UsageLimit } from '../../usage/api';
import {
	createProviderLimitsStore,
	formatQuotaResetLine,
	formatQuotaSummaryText,
	formatQuotaTooltip,
	normalizeProvider,
	resolveRoomQuota,
	shortWindowLabel,
	type ProviderQuotaSummary,
} from '../providerLimits';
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
	if (id === '../types') return require('../types');
	if (id === '../providerLimits') return require('../providerLimits');
	if (id === '../hierarchy') return require('../hierarchy');
	if (id === '../chatWindow') return require('../chatWindow');
	return require(id);
};

const makeI18n = (locale: 'en' | 'ru' = 'en') =>
	createI18n({
		legacy: true,
		locale,
		messages: {
			en: { manager: managerEn },
			ru: { manager: managerRu },
		},
	});

const render = (
	name: string,
	props: Record<string, unknown>,
	locale: 'en' | 'ru' = 'en',
) =>
	renderToString(
		createSSRApp({
			render: () => h(load(name), props),
		}).use(makeI18n(locale)),
	);

const NOW = Date.parse('2026-12-21T10:00:00Z');

const makeLocalLimit = (over: Partial<UsageLimit> = {}): UsageLimit => ({
	tool: 'claude',
	account: 'default',
	window: 'session',
	window_label: 'Session',
	window_s: 18_000,
	used_pct: 42,
	resets_at: '2026-12-21T12:14:00Z',
	resets_in_s: 8_040,
	plan: 'max',
	source: 'statusline',
	observed_at: '2026-12-21T09:58:00Z',
	age_s: 120,
	...over,
});

const makeMachine = (over: Partial<Machine> = {}): Machine => ({
	machine_id: 'studio',
	label: 'Mac Studio',
	platform: 'darwin',
	cli_version: '1.0.0',
	timezone: 'UTC',
	last_seen_at: '2026-12-21T09:59:00Z',
	limits: [
		{
			agent: 'codex',
			account: 'work',
			window: 'session',
			used_pct: 85,
			resets_at: '2026-12-21T11:30:00Z',
			plan: 'pro',
			observed_at: '2026-12-21T09:59:00Z',
			source: 'rollout',
		},
		{
			agent: 'codex',
			account: 'work',
			window: 'weekly',
			used_pct: 18,
			resets_at: '2026-12-25T10:00:00Z',
			plan: 'pro',
			observed_at: '2026-12-21T09:59:00Z',
			source: 'rollout',
		},
	],
	...over,
});

const sessionRoom = (over: Partial<RoomInfo> = {}): RoomInfo => ({
	room: { kind: 'session', machine: 'mac', session: 's1' },
	title: 'claude · TM-11759',
	agent: 'claude-code',
	state: 'working',
	context_tokens: 120_000,
	context_pct: 60,
	local: true,
	...over,
});

describe('providerLimits resolver', () => {
	it('normalizes agent/provider identifiers', () => {
		expect(normalizeProvider('claude')).toBe('claude');
		expect(normalizeProvider('claude-code')).toBe('claude');
		expect(normalizeProvider('Codex')).toBe('codex');
		expect(normalizeProvider('agy')).toBe('gemini');
		expect(normalizeProvider('gemini-2.5')).toBe('gemini');
		expect(normalizeProvider('')).toBe('');
		expect(normalizeProvider(undefined)).toBe('');
	});

	it('formats short window labels', () => {
		expect(shortWindowLabel('session', 18_000)).toBe('5h');
		expect(shortWindowLabel('weekly', 604_800)).toBe('7d');
		expect(shortWindowLabel('model:window:300m')).toBe('5h');
		expect(shortWindowLabel('model:sonnet')).toBe('sonnet');
	});

	it('resolves local limits with remaining % and up to 2 sorted windows', () => {
		const quota = resolveRoomQuota(
			sessionRoom(),
			{
				localLimits: [
					makeLocalLimit({
						window: 'weekly',
						window_s: 604_800,
						used_pct: 18,
						resets_at: '2026-12-25T13:00:00Z',
					}),
					makeLocalLimit({
						window: 'session',
						window_s: 18_000,
						used_pct: 42,
						resets_at: '2026-12-21T12:14:00Z',
					}),
					makeLocalLimit({
						window: 'model:sonnet',
						window_s: 604_800,
						used_pct: 10,
					}),
				],
				machines: [],
			},
			NOW,
		);

		expect(quota).not.toBeNull();
		expect(quota!.provider).toBe('claude');
		expect(quota!.windows.map((w) => [w.shortLabel, w.remainingPct])).toEqual([
			['5h', 58],
			['7d', 82],
		]);
		expect(quota!.lowestRemainingPct).toBe(58);
		expect(quota!.level).toBe('ok');
		expect(quota!.limitHit).toBe(false);
	});

	it('matches remote machine limits first and falls back to any matching machine', () => {
		const studio = makeMachine();
		const remoteRoom = sessionRoom({
			room: { kind: 'session', machine: 'studio', session: 's2' },
			agent: 'codex',
			local: false,
		});
		const matched = resolveRoomQuota(
			remoteRoom,
			{ localLimits: [], machines: [studio] },
			NOW,
		);
		expect(matched!.windows[0].remainingPct).toBe(15);
		expect(matched!.level).toBe('warn');

		const otherMachineRoom = sessionRoom({
			room: { kind: 'session', machine: 'hetzner', session: 's3' },
			agent: 'codex',
			local: false,
		});
		const fallback = resolveRoomQuota(
			otherMachineRoom,
			{ localLimits: [], machines: [studio] },
			NOW,
		);
		expect(fallback!.windows[0].remainingPct).toBe(15);
	});

	it('treats past resets_at as 100% remaining and ok', () => {
		const quota = resolveRoomQuota(
			sessionRoom(),
			{
				localLimits: [
					makeLocalLimit({
						used_pct: 99,
						resets_at: '2026-12-21T09:00:00Z',
					}),
				],
				machines: [],
			},
			NOW,
		);
		expect(quota!.windows[0].remainingPct).toBe(100);
		expect(quota!.windows[0].reset).toBe(true);
		expect(quota!.level).toBe('ok');
	});

	it('marks critical when limit_hit is set even without usage windows', () => {
		const quota = resolveRoomQuota(
			sessionRoom({
				limit_hit: { line: 'Rate limit exceeded', at_ms: NOW },
			}),
			{ localLimits: [], machines: [] },
			NOW,
		);
		expect(quota).toEqual({
			provider: 'claude',
			windows: [],
			lowestRemainingPct: 0,
			level: 'crit',
			limitHit: true,
		});
	});

	it('returns null for non-session rooms or unmatched providers', () => {
		expect(
			resolveRoomQuota(
				{ room: { kind: 'manager', machine: 'mac' }, title: 'Manager' },
				{ localLimits: [makeLocalLimit()], machines: [] },
				NOW,
			),
		).toBeNull();
		expect(
			resolveRoomQuota(
				sessionRoom({ agent: 'opencode' }),
				{ localLimits: [makeLocalLimit()], machines: [] },
				NOW,
			),
		).toBeNull();
	});

	it('formats summary, reset line, and tooltip in EN and RU', () => {
		const quota = resolveRoomQuota(
			sessionRoom(),
			{
				localLimits: [
					makeLocalLimit({ used_pct: 42, resets_at: '2026-12-21T12:14:00Z' }),
					makeLocalLimit({
						window: 'weekly',
						window_s: 604_800,
						used_pct: 18,
						resets_at: '2026-12-25T13:00:00Z',
					}),
				],
				machines: [],
			},
			NOW,
		)!;

		const en = makeI18n('en').global;
		const tEn = (k: string, p?: Record<string, string | number>) =>
			en.t(k, p ?? {});
		expect(formatQuotaSummaryText(quota, tEn)).toBe(
			'5h 58% left · 7d 82% left',
		);
		expect(formatQuotaResetLine(quota, tEn)).toBe('5h resets in 2h 14m');
		expect(formatQuotaTooltip(quota, tEn)).toBe(
			'Limits left: 5h 58% (resets in 2h 14m) · 7d 82% (resets in 4d 3h)',
		);

		const ru = makeI18n('ru').global;
		const tRu = (k: string, p?: Record<string, string | number>) =>
			ru.t(k, p ?? {});
		expect(formatQuotaSummaryText(quota, tRu)).toBe(
			'5h 58% ост. · 7d 82% ост.',
		);
		expect(formatQuotaResetLine(quota, tRu)).toBe('5h сброс через 2ч 14м');
	});

	it('store refreshes local + cloud and preserves last good data on transient failure', async () => {
		let failCloud = false;
		const store = createProviderLimitsStore({
			fetchLocalOverview: async () => ({
				supported: true,
				unsupported_reason: null,
				has_data: true,
				history_floor: null,
				accounts: [],
				windows: [],
				days: [],
				limits: [makeLocalLimit()],
			}),
			fetchCloudMachines: async () => {
				if (failCloud) throw new Error('offline');
				return [makeMachine()];
			},
			now: () => NOW,
		});

		await store.refresh();
		expect(store.localLimits).toHaveLength(1);
		expect(store.machines).toHaveLength(1);

		failCloud = true;
		await store.refresh();
		expect(store.machines).toHaveLength(1);
	});
});

describe('remaining provider limits UI components', () => {
	const sampleQuota: ProviderQuotaSummary = {
		provider: 'claude',
		windows: [
			{
				window: 'session',
				shortLabel: '5h',
				remainingPct: 58,
				usedPct: 42,
				level: 'ok',
				resetsAt: '2026-12-21T12:14:00Z',
				resetsInS: 8_040,
				reset: false,
			},
			{
				window: 'weekly',
				shortLabel: '7d',
				remainingPct: 82,
				usedPct: 18,
				level: 'ok',
				resetsAt: '2026-12-25T13:00:00Z',
				resetsInS: 356_400,
				reset: false,
			},
		],
		lowestRemainingPct: 58,
		level: 'ok',
		limitHit: false,
	};

	const warnQuota: ProviderQuotaSummary = {
		...sampleQuota,
		windows: [
			{
				...sampleQuota.windows[0],
				remainingPct: 14,
				usedPct: 86,
				level: 'warn',
			},
		],
		lowestRemainingPct: 14,
		level: 'warn',
	};

	it('SessionTab renders remaining limits row under Context when quota is provided', async () => {
		const html = await render('SessionTab', {
			info: sessionRoom(),
			quota: sampleQuota,
		});
		expect(html).toContain('Limits');
		expect(html).toContain('5h 58% left · 7d 82% left');
		expect(html).toContain('5h resets in 2h 14m');
		expect(html).toContain('width:58%');
		expect(html.indexOf('Context')).toBeLessThan(html.indexOf('Limits'));

		const withoutQuota = await render('SessionTab', {
			info: sessionRoom(),
		});
		expect(withoutQuota).not.toContain('data-provider-limits');
	});

	it('ChatHeaderPopover renders remaining limits block under context when open', async () => {
		const mountPopover = async (quota?: ProviderQuotaSummary | null) => {
			const host = document.createElement('div');
			document.body.appendChild(host);
			const app = createApp({
				render: () =>
					h(load('ChatHeaderPopover'), {
						info: sessionRoom(),
						title: 'claude · TM-11759',
						hideTrigger: true,
						controlledOpen: true,
						quota: quota ?? null,
					}),
			}).use(makeI18n('en'));
			app.mount(host);
			await nextTick();
			const html = document.body.innerHTML;
			app.unmount();
			host.remove();
			return html;
		};

		const html = await mountPopover(warnQuota);
		expect(html).toContain('mh2-pop-lim warn');
		expect(html).toContain('5h 14% left');
		expect(html).toContain('5h resets in 2h 14m');
		expect(html).toContain('width: 14%');
		expect(html.indexOf('mh2-pop-ctx')).toBeLessThan(
			html.indexOf('mh2-pop-lim'),
		);

		const withoutQuota = await mountPopover(null);
		expect(withoutQuota).not.toContain('data-provider-limits');
	});

	it('ChatListRow renders compact remaining-limit pill alongside context bar', async () => {
		const html = await render('ChatListRow', {
			info: sessionRoom(),
			roomKeyStr: 'session:mac:s1',
			title: 'claude · TM-11759',
			preview: 'Running tests',
			time: '10:00',
			quota: sampleQuota,
		});
		expect(html).toContain('data-limit-pill');
		expect(html).toContain('qlim-pill ok');
		expect(html).toContain('>58%<');
		expect(html).toContain(
			'title="Limits left: 5h 58% (resets in 2h 14m) · 7d 82% (resets in 4d 3h)"',
		);
		expect(html).toContain('cbar');

		const withUnread = await render('ChatListRow', {
			info: sessionRoom(),
			roomKeyStr: 'session:mac:s1',
			title: 'claude · TM-11759',
			preview: 'Running tests',
			time: '10:00',
			unreadCount: 3,
			quota: sampleQuota,
		});
		expect(withUnread).not.toContain('data-limit-pill');
		expect(withUnread).toContain('>3<');
	});
});
