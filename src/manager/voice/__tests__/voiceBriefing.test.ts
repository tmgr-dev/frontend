/**
 * @jest-environment jsdom
 */
import { TOKEN_STORAGE_KEY } from '@/utils/tokenSync';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import type { CardView } from '../../../decisions/types';
import managerEn from '../../../locales/en/manager.json';
import type { RoutineEntry } from '../../../types/dailyRoutine';
import type { RoomInfo } from '../../types';
import {
	buildVoiceBriefing,
	fetchTodayRoutines,
	sanitizeForSpeech,
	VOICE_BRIEFING_MAX_ITEMS,
	type VoiceBriefingResult,
} from '../voiceBriefing';

const sfcCache = new Map<string, Component>();

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const runCjs = (code: string, requireFn: (id: string) => unknown) => {
	const mod = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', code)(
		mod,
		mod.exports,
		requireFn,
	);
	return mod.exports;
};

const loadSfc = (absPath: string): Component => {
	const hit = sfcCache.get(absPath);
	if (hit) return hit;
	const { descriptor } = parse(readFileSync(absPath, 'utf8'), {
		filename: absPath,
	});
	const id = absPath.replace(/[^a-z0-9]/gi, '_');
	const localRequire = (reqId: string): unknown => {
		if (reqId.endsWith('.vue')) {
			const base = reqId.replace(/^.*\//, '');
			return loadSfc(join(__dirname, '..', '..', 'components', base));
		}
		if (reqId === './viewHelpers') {
			return require('../../components/viewHelpers');
		}
		return require(reqId);
	};
	const script = compileScript(descriptor, { id });
	const scriptExports = runCjs(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename: absPath,
		id,
		compilerOptions: { mode: 'module' },
	});
	const tplExports = runCjs(toCjs(tpl.code), localRequire);
	comp.render = tplExports.render;
	sfcCache.set(absPath, comp);
	return comp;
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager: managerEn } },
});

const makeDecision = (overrides: Partial<CardView> = {}): CardView => ({
	id: 'card_1',
	created_ms: 1_700_000_000_000,
	state: 'open',
	session_gone: false,
	can_reply: true,
	listening: true,
	unpicked: false,
	messages: [],
	source: { agent: 'claude' },
	kind: 'decision',
	blocking: false,
	title: 'Approve deployment',
	facts: [],
	options: [
		{ id: 'yes', label: 'Ship now', recommended: true },
		{ id: 'no', label: 'Wait', recommended: false },
	],
	diffs: [],
	patches: [],
	checks: [],
	links: {},
	reply_via: 'mcp',
	priority: 'medium',
	withdrawn: null,
	...overrides,
});

const makeRoutine = (overrides: Partial<RoutineEntry> = {}): RoutineEntry => ({
	task_id: 1,
	title: 'Morning standup',
	description: null,
	routine_category: { id: 'work', name: 'Work', color: '#3b82f6' },
	date: '2026-04-20',
	time: '09:30',
	duration_min: 15,
	reminder_min: 5,
	completed: false,
	status: 'PENDING',
	instance_id: 10,
	virtual: false,
	frequency: 'DAILY',
	scheduled_for: null,
	...overrides,
});

const makeRoom = (overrides: Partial<RoomInfo> = {}): RoomInfo => ({
	room: { kind: 'session', machine: 'mac-1', session: 'sess_backend' },
	title: 'Backend API',
	agent: 'claude',
	state: 'idle',
	...overrides,
});

describe('sanitizeForSpeech', () => {
	it('strips markdown formatting, URLs, and raw technical IDs', () => {
		const raw =
			'## **Deploy** `api-v2` [see PR](https://github.com/org/repo/pull/42) card_ab12cd34 550e8400-e29b-41d4-a716-446655440000 [id:999] ```const x = 1;```';
		const cleaned = sanitizeForSpeech(raw, 200);
		expect(cleaned).not.toContain('**');
		expect(cleaned).not.toContain('`');
		expect(cleaned).not.toContain('https://');
		expect(cleaned).not.toContain('card_ab12cd34');
		expect(cleaned).not.toContain('550e8400-e29b-41d4-a716-446655440000');
		expect(cleaned).not.toContain('[id:999]');
		expect(cleaned).not.toContain('const x = 1');
		expect(cleaned).toContain('Deploy api-v2 see PR');
	});
});

describe('buildVoiceBriefing', () => {
	it('builds an English morning briefing sorted by priority/time/waiting with callContext', async () => {
		const decisions: CardView[] = [
			makeDecision({
				id: 'card_low',
				title: 'Low priority cleanup',
				priority: 'low',
				options: [],
			}),
			makeDecision({
				id: 'card_urgent',
				title: 'Merge hotfix PR',
				priority: 'urgent',
				blocking: true,
				options: [{ id: 'approve', label: 'Merge', recommended: true }],
			}),
			makeDecision({
				id: 'card_closed',
				title: 'Already answered',
				state: 'answered',
				priority: 'urgent',
			}),
		];
		const routines: RoutineEntry[] = [
			makeRoutine({ task_id: 2, title: 'Evening review', time: '18:00' }),
			makeRoutine({ task_id: 1, title: 'Gym', time: '08:00' }),
			makeRoutine({
				task_id: 3,
				title: 'Already done',
				time: '07:00',
				completed: true,
				status: 'COMPLETED',
			}),
		];
		const rooms: RoomInfo[] = [
			makeRoom({
				room: { kind: 'session', machine: 'mac-1', session: 'sess_unread' },
				title: 'Frontend UI',
				state: 'idle',
				last: {
					v: 1,
					id: 'm1',
					room: { kind: 'session', machine: 'mac-1', session: 'sess_unread' },
					author: { kind: 'session', id: 'claude' },
					ts_ms: 2000,
					kind: 'text',
					body_md: 'Build passed on CI.',
				},
			}),
			makeRoom({
				room: { kind: 'session', machine: 'mac-1', session: 'sess_wait' },
				title: 'Backend API',
				state: 'needs_answer',
				questions: [{ id: 'q1', text: 'Run DB migration now?', asked_s: 30 }],
			}),
		];

		const result = await buildVoiceBriefing({
			locale: 'en-US',
			now: new Date(2026, 3, 20, 9, 15),
			listDecisions: async () => decisions,
			listTodayRoutines: async () => routines,
			listRooms: async () => rooms,
			unreadByRoom: { 'session:mac-1:sess_unread': 2 },
		});

		expect(result.locale).toBe('en');
		expect(result.timeOfDay).toBe('morning');
		expect(result.isEmpty).toBe(false);
		expect(result.partialFailures).toEqual([]);
		expect(result.decisions.map((d) => d.id)).toEqual([
			'card_urgent',
			'card_low',
		]);
		expect(result.routines.map((r) => r.title)).toEqual([
			'Gym',
			'Evening review',
		]);
		expect(result.routines[0].overdue).toBe(true);
		expect(result.routines[1].overdue).toBe(false);
		expect(result.agentReplies.map((a) => a.title)).toEqual([
			'Backend API',
			'Frontend UI',
		]);

		expect(result.spokenScript).toContain('Good morning.');
		expect(result.spokenScript).toContain('Merge hotfix PR');
		expect(result.spokenScript).toContain('Recommended: Merge');
		expect(result.spokenScript).toContain('Gym at 08:00');
		expect(result.spokenScript).toContain('Backend API is waiting on you');
		expect(result.spokenScript).not.toContain('card_urgent');
		expect(result.spokenScript).not.toContain('sess_wait');

		expect(result.callContext.room_name).toBe('Voice Briefing');
		expect(result.callContext.room_kind).toBe('briefing');
		expect(result.callContext.recent_messages?.[0].text).toContain(
			'#1 [urgent, blocking] Merge hotfix PR | recommended: Merge',
		);
		expect(result.callContext.sessions).toHaveLength(2);
	});

	it('builds a natural Russian evening briefing', async () => {
		const result = await buildVoiceBriefing({
			locale: 'ru-RU',
			now: new Date(2026, 3, 20, 20, 30),
			listDecisions: async () => [
				makeDecision({
					id: 'card_ru1',
					title: 'Опубликовать релиз',
					options: [{ id: 'ok', label: 'Выкатить', recommended: true }],
				}),
			],
			listTodayRoutines: async () => [
				makeRoutine({ task_id: 9, title: 'Итоги дня', time: '21:00' }),
			],
			listRooms: async () => [
				makeRoom({
					title: 'Бэкенд агент',
					state: 'needs_answer',
					questions: [{ id: 'q1', text: 'Запустить тесты?', asked_s: 10 }],
				}),
			],
		});

		expect(result.locale).toBe('ru');
		expect(result.timeOfDay).toBe('evening');
		expect(result.spokenScript).toContain('Добрый вечер.');
		expect(result.spokenScript).toContain('Открытых решений: 1.');
		expect(result.spokenScript).toContain('Рекомендуется: Выкатить.');
		expect(result.spokenScript).toContain('Итоги дня в 21:00.');
		expect(result.spokenScript).toContain(
			'Бэкенд агент ждёт ответа: Запустить тесты',
		);
		expect(result.spokenScript).toContain('На этом дайджест завершён.');
		expect(result.callContext.room_name).toBe('Голосовой дайджест');
	});

	it('caps each section at 5 items while preserving total counts', async () => {
		const decisions = Array.from({ length: 8 }, (_, i) =>
			makeDecision({ id: `card_${i}`, title: `Decision ${i + 1}` }),
		);
		const routines = Array.from({ length: 7 }, (_, i) =>
			makeRoutine({
				task_id: i + 1,
				title: `Routine ${i + 1}`,
				time: `0${i + 1}:00`,
			}),
		);
		const rooms = Array.from({ length: 6 }, (_, i) =>
			makeRoom({
				room: { kind: 'session', machine: 'mac-1', session: `sess_${i}` },
				title: `Agent ${i + 1}`,
				state: 'needs_answer',
			}),
		);

		const result = await buildVoiceBriefing({
			locale: 'en',
			now: new Date(2026, 3, 20, 10, 0),
			listDecisions: async () => decisions,
			listTodayRoutines: async () => routines,
			listRooms: async () => rooms,
		});

		expect(result.decisions).toHaveLength(VOICE_BRIEFING_MAX_ITEMS);
		expect(result.routines).toHaveLength(VOICE_BRIEFING_MAX_ITEMS);
		expect(result.agentReplies).toHaveLength(VOICE_BRIEFING_MAX_ITEMS);
		expect(result.totalDecisions).toBe(8);
		expect(result.totalRoutines).toBe(7);
		expect(result.totalAgentReplies).toBe(6);
		expect(result.spokenScript).toContain('8 open decisions. Top 5:');
	});

	it('handles partial source failures gracefully without failing the briefing', async () => {
		const result = await buildVoiceBriefing({
			locale: 'en',
			now: new Date(2026, 3, 20, 14, 0),
			listDecisions: async () => {
				throw new Error('IPC offline');
			},
			listTodayRoutines: async () => [
				makeRoutine({ task_id: 1, title: 'Call designer', time: '15:00' }),
			],
			listRooms: async () => {
				throw new Error('Daemon stopped');
			},
		});

		expect(result.isEmpty).toBe(false);
		expect(result.partialFailures).toEqual(['decisions', 'agentReplies']);
		expect(result.decisions).toEqual([]);
		expect(result.agentReplies).toEqual([]);
		expect(result.routines).toHaveLength(1);
		expect(result.spokenScript).toContain('Good afternoon.');
		expect(result.spokenScript).toContain('Call designer at 15:00');
	});

	it('returns clean empty state script in EN and RU', async () => {
		const en = await buildVoiceBriefing({
			locale: 'en',
			now: new Date(2026, 3, 20, 8, 0),
			listDecisions: async () => [],
			listTodayRoutines: async () => [],
			listRooms: async () => [],
		});
		expect(en.isEmpty).toBe(true);
		expect(en.spokenScript).toContain('All clear.');

		const ru = await buildVoiceBriefing({
			locale: 'ru',
			now: new Date(2026, 3, 20, 8, 0),
			listDecisions: async () => [],
			listTodayRoutines: async () => [],
			listRooms: async () => [],
		});
		expect(ru.isEmpty).toBe(true);
		expect(ru.spokenScript).toContain('Всё чисто');
	});

	it('does not report false all-clear when all sources fail or time out', async () => {
		const result = await buildVoiceBriefing({
			locale: 'en',
			now: new Date(2026, 3, 20, 8, 0),
			sourceTimeoutMs: 100,
			listDecisions: () => new Promise(() => undefined),
			listTodayRoutines: async () => {
				throw new Error('500');
			},
			listRooms: async () => {
				throw new Error('offline');
			},
		});

		expect(result.isEmpty).toBe(false);
		expect(result.partialFailures).toEqual([
			'decisions',
			'routines',
			'agentReplies',
		]);
		expect(result.spokenScript).not.toContain('All clear');
		expect(result.spokenScript).toContain('could not be loaded');
	});

	it('prioritizes sessions from agentReplies in callContext.sessions', async () => {
		const rooms: RoomInfo[] = Array.from({ length: 15 }, (_, i) =>
			makeRoom({
				room: { kind: 'session', machine: 'mac-1', session: `sess_${i}` },
				title: `Session ${i}`,
				state: i === 14 ? 'needs_answer' : 'idle',
			}),
		);

		const result = await buildVoiceBriefing({
			locale: 'en',
			now: new Date(2026, 3, 20, 9, 0),
			listDecisions: async () => [],
			listTodayRoutines: async () => [],
			listRooms: async () => rooms,
		});

		expect(result.callContext.sessions).toHaveLength(12);
		expect(result.callContext.sessions?.[0].id).toBe('sess_14');
	});

	it('splits briefing sections into <=600-char recent_messages entries preserving all sections', async () => {
		const decisions = Array.from({ length: 5 }, (_, i) =>
			makeDecision({
				id: `card_${i}`,
				title: `Approve deployment step ${i + 1} with detailed rollout verification`,
				priority: 'high',
				blocking: true,
				options: [{ id: 'ok', label: 'Ship now', recommended: true }],
			}),
		);
		const routines = Array.from({ length: 5 }, (_, i) =>
			makeRoutine({
				task_id: i + 1,
				title: `Daily routine item ${i + 1} with schedule notes`,
				time: `0${i + 8}:00`,
			}),
		);
		const rooms = Array.from({ length: 5 }, (_, i) =>
			makeRoom({
				room: { kind: 'session', machine: 'mac-1', session: `sess_${i}` },
				title: `Worker ${i + 1}`,
				state: 'needs_answer',
				questions: [
					{
						id: `q_${i}`,
						text: `Question ${i + 1}: should we proceed with staging rollout?`,
						asked_s: 20,
					},
				],
			}),
		);

		const result = await buildVoiceBriefing({
			locale: 'en',
			now: new Date(2026, 3, 20, 9, 0),
			listDecisions: async () => decisions,
			listTodayRoutines: async () => routines,
			listRooms: async () => rooms,
		});

		const msgs = result.callContext.recent_messages ?? [];
		expect(msgs.length).toBeGreaterThanOrEqual(3);
		for (const m of msgs) {
			expect(m.text.length).toBeLessThanOrEqual(600);
		}
		const combined = msgs.map((m) => m.text).join('\n');
		expect(combined).toContain('Decisions (5/5):');
		expect(combined).toContain("Today's Routines (5/5):");
		expect(combined).toContain('Agent Replies (5/5):');
	});
});

describe('fetchTodayRoutines', () => {
	afterEach(() => {
		window.localStorage.removeItem(TOKEN_STORAGE_KEY);
	});

	it('uses default API base when baseUrl is empty and refreshes token once on HTTP 401', async () => {
		window.localStorage.setItem(
			TOKEN_STORAGE_KEY,
			JSON.stringify({ token: 'stale-tok', refresh_token: 'ref-1' }),
		);
		const fetchImpl = jest
			.fn()
			.mockResolvedValueOnce({ ok: false, status: 401 })
			.mockResolvedValueOnce({
				ok: true,
				status: 200,
				json: async () => ({
					data: [makeRoutine({ task_id: 77, title: 'Standup' })],
				}),
			}) as unknown as typeof fetch;
		const refreshToken = jest.fn().mockResolvedValue('fresh-tok');

		const rows = await fetchTodayRoutines(
			'2026-04-20',
			{ baseUrl: '', token: '' },
			fetchImpl,
			undefined,
			refreshToken,
		);

		expect(rows).toHaveLength(1);
		expect(rows[0].title).toBe('Standup');
		expect(refreshToken).toHaveBeenCalledWith(
			'https://api.tmgr.dev/api/',
			'stale-tok',
			{ forceRefresh: true },
		);
		expect(fetchImpl).toHaveBeenCalledTimes(2);
		expect(String((fetchImpl as jest.Mock).mock.calls[0][0])).toContain(
			'https://api.tmgr.dev/api/daily-routines/expand?from=2026-04-20&to=2026-04-20',
		);
		expect(
			(fetchImpl as jest.Mock).mock.calls[1][1].headers.Authorization,
		).toBe('Bearer fresh-tok');
	});
});

describe('VoiceBriefingButton.vue', () => {
	const VoiceBriefingButton = loadSfc(
		join(__dirname, '..', '..', 'components', 'VoiceBriefingButton.vue'),
	);

	const sampleBriefing: VoiceBriefingResult = {
		generatedAtMs: 1_700_000_000_000,
		locale: 'en',
		timeOfDay: 'morning',
		decisions: [
			{
				id: 'd1',
				title: 'Approve PR',
				priority: 'high',
				blocking: true,
				recommendedOption: 'Merge',
			},
		],
		routines: [{ id: 'r1', title: 'Standup', time: '09:30', overdue: false }],
		agentReplies: [
			{
				roomKey: 'session:mac:s1',
				title: 'Backend',
				waiting: true,
				unreadCount: 1,
				preview: 'Tests green',
			},
		],
		totalDecisions: 1,
		totalRoutines: 1,
		totalAgentReplies: 1,
		isEmpty: false,
		spokenScript: 'Good morning. Approve PR.',
		callContext: { room_name: 'Voice Briefing', room_kind: 'briefing' },
		partialFailures: [],
	};

	const mountButton = (props: Record<string, unknown>) => {
		const events: string[] = [];
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(VoiceBriefingButton, {
					...props,
					onOpen: () => events.push('open'),
					onRefresh: () => events.push('refresh'),
					onStartCall: () => events.push('start-call'),
					onReadAloud: () => events.push('read-aloud'),
					onStopReadAloud: () => events.push('stop-read-aloud'),
				}),
		});
		app.use(i18n);
		app.mount(el);
		return {
			el,
			events,
			unmount: () => {
				app.unmount();
				el.remove();
			},
		};
	};

	it('opens popover on click, displays counts, expands details, and triggers call/speak actions', async () => {
		const { el, events, unmount } = mountButton({
			briefing: sampleBriefing,
			loading: false,
			speaking: false,
			speakerAvailable: true,
			voiceCallActive: false,
		});
		try {
			el.querySelector<HTMLButtonElement>(
				'[data-act="voice-briefing-toggle"]',
			)!.click();
			await nextTick();
			expect(events).toEqual(['open']);
			expect(
				el.querySelector('[data-test="vb-counts"]')?.textContent,
			).toContain('1 Decisions · 1 Routines · 1 Agent replies');

			expect(el.querySelector('.vb-preview')).toBeNull();
			el.querySelector<HTMLButtonElement>(
				'[data-act="voice-briefing-details-toggle"]',
			)!.click();
			await nextTick();
			const previewText = el.querySelector('.vb-preview')?.textContent ?? '';
			expect(previewText).toContain('Approve PR');
			expect(previewText).toContain('Standup');
			expect(previewText).toContain('Backend');

			el.querySelector<HTMLButtonElement>(
				'[data-act="voice-briefing-speak"]',
			)!.click();
			await nextTick();
			expect(events).toEqual(['open', 'read-aloud']);

			el.querySelector<HTMLButtonElement>(
				'[data-act="voice-briefing-call"]',
			)!.click();
			await nextTick();
			expect(events).toEqual(['open', 'read-aloud', 'start-call']);
			expect(el.querySelector('.vb-pop')).toBeNull();
		} finally {
			unmount();
		}
	});

	it('shows empty state and disables TTS/call actions while voice call is active', async () => {
		const { el, unmount } = mountButton({
			briefing: {
				...sampleBriefing,
				decisions: [],
				routines: [],
				agentReplies: [],
				totalDecisions: 0,
				totalRoutines: 0,
				totalAgentReplies: 0,
				isEmpty: true,
			},
			loading: false,
			speaking: false,
			speakerAvailable: true,
			voiceCallActive: true,
		});
		try {
			el.querySelector<HTMLButtonElement>(
				'[data-act="voice-briefing-toggle"]',
			)!.click();
			await nextTick();
			expect(el.querySelector('.vb-empty')?.textContent).toContain(
				'All clear!',
			);
			expect(
				el.querySelector<HTMLButtonElement>('[data-act="voice-briefing-call"]')
					?.disabled,
			).toBe(true);
			expect(
				el.querySelector<HTMLButtonElement>('[data-act="voice-briefing-speak"]')
					?.disabled,
			).toBe(true);
		} finally {
			unmount();
		}
	});

	it('emits stop-read-aloud when currently speaking', async () => {
		const { el, events, unmount } = mountButton({
			briefing: sampleBriefing,
			loading: false,
			speaking: true,
			speakerAvailable: true,
			voiceCallActive: false,
		});
		try {
			el.querySelector<HTMLButtonElement>(
				'[data-act="voice-briefing-toggle"]',
			)!.click();
			await nextTick();
			el.querySelector<HTMLButtonElement>(
				'[data-act="voice-briefing-stop"]',
			)!.click();
			await nextTick();
			expect(events).toEqual(['open', 'stop-read-aloud']);
		} finally {
			unmount();
		}
	});
});
