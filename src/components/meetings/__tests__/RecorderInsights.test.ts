import { i18n } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { renderToString } from '@vue/server-renderer';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createSSRApp, reactive } from 'vue';

const mockLlmStatus = jest.fn();
const mockProcess = jest.fn();
const mockGetWorkspaces = jest.fn();
const mockLoadPagesForWorkspace = jest.fn();
const mockSaveOrUpdateMeetingPage = jest.fn();
const mockCreateTaskFromActionItem = jest.fn();
const mockCreatePromiseFromActionItem = jest.fn();
const mockSendMeetingDigestToDecisions = jest.fn();
const mockSendOpenQuestionsToDecisions = jest.fn();
const mockListManagerChatRooms = jest.fn();
const mockSendMeetingToManagerChat = jest.fn();

let mockMounted: (() => void) | undefined;
let mockProgress: ((payload: any) => void) | undefined;

jest.mock('vue', () => ({
	...jest.requireActual('vue'),
	onMounted: (fn: () => void) => {
		mockMounted = fn;
	},
	onUnmounted: jest.fn(),
}));
jest.mock('@/components/ui/button', () => {
	const { h } = jest.requireActual('vue');
	return {
		Button: {
			render(this: any) {
				return h('button', this.$attrs, this.$slots.default?.());
			},
		},
	};
});
jest.mock('@/actions/tmgr/workspaces', () => ({
	getWorkspaces: (...args: unknown[]) => mockGetWorkspaces(...args),
}));
jest.mock('@/utils/meetings/postMeetingBridge', () => {
	const actual = jest.requireActual('@/utils/meetings/postMeetingBridge');
	return {
		...actual,
		loadPagesForWorkspace: (...args: unknown[]) =>
			mockLoadPagesForWorkspace(...args),
		saveOrUpdateMeetingPage: (...args: unknown[]) =>
			mockSaveOrUpdateMeetingPage(...args),
		createTaskFromActionItem: (...args: unknown[]) =>
			mockCreateTaskFromActionItem(...args),
		createPromiseFromActionItem: (...args: unknown[]) =>
			mockCreatePromiseFromActionItem(...args),
		sendMeetingDigestToDecisions: (...args: unknown[]) =>
			mockSendMeetingDigestToDecisions(...args),
		sendOpenQuestionsToDecisions: (...args: unknown[]) =>
			mockSendOpenQuestionsToDecisions(...args),
		listManagerChatRooms: (...args: unknown[]) =>
			mockListManagerChatRooms(...args),
		sendMeetingToManagerChat: (...args: unknown[]) =>
			mockSendMeetingToManagerChat(...args),
	};
});
jest.mock('@/utils/meetings/recorderApi', () => ({
	recorderLlmStatus: (...args: unknown[]) => mockLlmStatus(...args),
	recorderProcess: (...args: unknown[]) => mockProcess(...args),
	recorderProcessCancel: jest.fn(),
	listenProcess: async (callback: (payload: any) => void) => {
		mockProgress = callback;
		return () => undefined;
	},
}));

const loadComponent = () => {
	const filename = join(__dirname, '../RecorderInsights.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'recorder-insights' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'recorder-insights',
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const run = (code: string) => {
		const module = { exports: {} as Record<string, any> };
		const out = ts.transpileModule(code, {
			compilerOptions: {
				module: ts.ModuleKind.CommonJS,
				target: ts.ScriptTarget.ES2020,
			},
		}).outputText;
		new Function('require', 'module', 'exports', out)(
			require,
			module,
			module.exports,
		);
		return module.exports;
	};
	return {
		...run(script.content).default,
		render: run(template.code).render,
	};
};

const detail = (over: Record<string, unknown> = {}) => ({
	meta: { id: 'r1', title: 'Standup', startedAt: 0, durationMs: 60_000 },
	segments: [],
	notes: [],
	insights: null,
	insightsStale: false,
	...over,
});

const mountPanel = async (
	llm: Record<string, unknown>,
	props: Record<string, unknown> = {},
) => {
	mockLlmStatus.mockResolvedValue({ label: '', remoteHost: null, ...llm });
	const component = loadComponent();
	const emitted: [string, unknown][] = [];
	const reactiveProps = reactive({
		detail: detail(),
		blocked: false,
		...props,
	});
	const state = component.setup(reactiveProps, {
		emit: (name: string, payload: unknown) => emitted.push([name, payload]),
	});
	mockMounted!();
	await new Promise((resolve) => setTimeout(resolve, 0));
	const render = () =>
		renderToString(
			createSSRApp(
				{
					...component,
					props: ['detail', 'blocked'],
					setup: () => state,
				},
				{ detail: reactiveProps.detail as any, blocked: reactiveProps.blocked },
			).use(i18n),
		);
	return { state, emitted, render, props: reactiveProps };
};

const createMemoryStorage = () => {
	const data = new Map<string, string>();
	return {
		getItem: (key: string) => data.get(key) ?? null,
		setItem: (key: string, value: string) => {
			data.set(key, String(value));
		},
		removeItem: (key: string) => {
			data.delete(key);
		},
		clear: () => {
			data.clear();
		},
	};
};

beforeEach(() => {
	Object.defineProperty(globalThis, 'localStorage', {
		value: createMemoryStorage(),
		configurable: true,
		writable: true,
	});
	mockLlmStatus.mockReset();
	mockProcess.mockReset();
	mockProcess.mockResolvedValue(undefined);
	mockGetWorkspaces.mockReset();
	mockLoadPagesForWorkspace.mockReset();
	mockSaveOrUpdateMeetingPage.mockReset();
	mockCreateTaskFromActionItem.mockReset();
	mockCreatePromiseFromActionItem.mockReset();
	mockSendMeetingDigestToDecisions.mockReset();
	mockSendOpenQuestionsToDecisions.mockReset();
	mockListManagerChatRooms.mockReset();
	mockSendMeetingToManagerChat.mockReset();
});

describe('RecorderInsights', () => {
	it('allows processing when the local model is ready', async () => {
		const { state } = await mountPanel({ state: 'ready', label: 'Qwen' });

		expect(state.canProcess.value).toBe(true);
		expect(state.needsConfirm.value).toBe(false);
	});

	it.each(['notConfigured', 'notInstalled'])(
		'blocks processing and points to Manager > Voice when %s',
		async (kind) => {
			const { state } = await mountPanel({ state: kind });

			expect(state.canProcess.value).toBe(false);
			expect(state.llmMessage.value).toContain('Manager > Voice');
		},
	);

	it('requires the host confirmation for a remote model and sends it', async () => {
		const { state } = await mountPanel({
			state: 'remote',
			remoteHost: 'llm.example.com',
		});

		expect(state.needsConfirm.value).toBe(true);
		expect(state.canProcess.value).toBe(false);

		state.confirmed.value = true;
		expect(state.canProcess.value).toBe(true);
		await state.start();
		expect(mockProcess).toHaveBeenCalledWith('r1', 'llm.example.com');
	});

	it('does not send a host for a local model', async () => {
		const { state } = await mountPanel({ state: 'ready' });

		await state.start();

		expect(mockProcess).toHaveBeenCalledWith('r1', null);
	});

	it('is blocked while transcribing or recording', async () => {
		const { state } = await mountPanel({ state: 'ready' }, { blocked: true });

		expect(state.canProcess.value).toBe(false);
	});

	it('tracks progress and reports done without auto-sending digest when toggle is off', async () => {
		const { state, emitted, props } = await mountPanel({ state: 'ready' });
		expect(state.autoDigest.value).toBe(false);

		await state.start();

		mockProgress!({
			id: 'r1',
			phase: 'mapping',
			done: 1,
			total: 4,
			error: null,
		});
		expect(state.processing.value).toBe(true);
		expect(state.percent.value).toBe(25);

		mockProgress!({ id: 'r1', phase: 'done', done: 0, total: 0, error: null });
		expect(state.processing.value).toBe(false);
		expect(emitted).toContainEqual(['processed', undefined]);

		props.detail = detail({
			insights: {
				generatedAt: 1234,
				summary: 'Done',
				decisions: [],
				actionItems: [],
				openQuestions: [],
				noteSections: [],
			},
		});
		await new Promise((resolve) => setTimeout(resolve, 0));
		expect(mockSendMeetingDigestToDecisions).not.toHaveBeenCalled();
	});

	it('sends one digest card after processing when auto-digest toggle is enabled', async () => {
		mockSendMeetingDigestToDecisions.mockResolvedValue({
			id: 'c_digest',
			fresh: true,
			outcome: 'created',
		});
		const { state, props } = await mountPanel({ state: 'ready' });
		state.autoDigest.value = true;

		await state.start();
		mockProgress!({ id: 'r1', phase: 'done', done: 0, total: 0, error: null });

		props.detail = detail({
			insights: {
				generatedAt: 9999,
				summary: 'Shipped',
				decisions: ['Go live'],
				actionItems: [],
				openQuestions: [],
				noteSections: [],
			},
		});
		await new Promise((resolve) => setTimeout(resolve, 0));

		expect(mockSendMeetingDigestToDecisions).toHaveBeenCalledTimes(1);
		expect(mockSaveOrUpdateMeetingPage).not.toHaveBeenCalled();
		expect(mockCreateTaskFromActionItem).not.toHaveBeenCalled();
	});

	it('renders results as plain text, flags stale insights, and renders Post-Meeting Autopilot actions', async () => {
		const insights = {
			generatedAt: 1000,
			summary: '<b>Bold</b> summary',
			decisions: ['Ship'],
			actionItems: [{ text: 'Send deck', owner: 'Ana', startMs: 65_000 }],
			openQuestions: ['Who pays?'],
			noteSections: [{ tMs: 1_000, tag: 'task', text: 'Check budget' }],
		};
		const { render } = await mountPanel(
			{ state: 'ready' },
			{ detail: detail({ insights, insightsStale: true }) },
		);

		const html = await render();

		expect(html).toContain('&lt;b&gt;Bold&lt;/b&gt; summary');
		expect(html).not.toContain('<b>Bold</b>');
		expect(html).toContain('[01:05]');
		expect(html).toContain('Ana');
		expect(html).toContain('Who pays?');
		expect(html).toContain('Check budget');
		expect(html).toContain('changed after these insights');
		expect(html).toContain('Save to Page');
		expect(html).toContain('+ Task');
		expect(html).toContain('+ Promise');
		expect(html).toContain('Discuss with agent');
		expect(html).toContain('Auto-send digest to Decisions');
	});

	it('opens Workspace + Parent Page picker and saves explicitly on confirm', async () => {
		mockGetWorkspaces.mockResolvedValue([
			{ id: 7, name: 'Core', is_default: true },
			{ id: 8, name: 'Personal', is_default: false },
		]);
		mockLoadPagesForWorkspace.mockResolvedValue([
			{ id: 12, title: 'Meetings', depth: 0 },
		]);
		mockSaveOrUpdateMeetingPage.mockResolvedValue({
			page: { id: 501, title: 'Standup' },
			updated: false,
			ref: { pageId: 501, workspaceId: 7, parentId: 12, updatedAt: 1 },
		});

		const insights = {
			generatedAt: 1000,
			summary: 'Sync',
			decisions: [],
			actionItems: [],
			openQuestions: [],
			noteSections: [],
		};
		const { state } = await mountPanel(
			{ state: 'ready' },
			{ detail: detail({ insights }) },
		);

		expect(mockSaveOrUpdateMeetingPage).not.toHaveBeenCalled();
		await state.togglePagePicker();
		expect(state.pagePickerOpen.value).toBe(true);
		expect(state.selectedWorkspaceId.value).toBe(7);

		state.selectedParentId.value = 12;
		await state.confirmSavePage();

		expect(mockSaveOrUpdateMeetingPage).toHaveBeenCalledWith(
			expect.objectContaining({ meta: expect.objectContaining({ id: 'r1' }) }),
			{ workspaceId: 7, parentId: 12 },
		);
		expect(state.pagePickerOpen.value).toBe(false);
		expect(state.bridgeNotice.value).toContain('#501');
	});

	it('creates Task and Promise on explicit button clicks and sends Questions & Manager Chat handoff', async () => {
		mockCreateTaskFromActionItem.mockResolvedValue({
			taskId: 777,
			duplicate: false,
		});
		mockCreatePromiseFromActionItem.mockResolvedValue({
			title: 'Send deck',
			dueAtIso: '2026-04-16T10:00:00',
			scheduled: true,
			duplicate: false,
		});
		mockSendOpenQuestionsToDecisions.mockResolvedValue({
			id: 'c_q1',
			fresh: true,
			outcome: 'created',
		});
		mockListManagerChatRooms.mockResolvedValue([
			{
				room: { kind: 'session', machine: 'mac', session: 's1' },
				title: 'Agent Main',
				agent: 'claude',
				local: true,
				unread: 0,
			},
		]);
		mockSendMeetingToManagerChat.mockResolvedValue({});

		const insights = {
			generatedAt: 1000,
			summary: 'Sync',
			decisions: ['Ship'],
			actionItems: [{ text: 'Send deck', owner: 'Ana', startMs: 65_000 }],
			openQuestions: ['Who pays?'],
			noteSections: [],
		};
		const { state } = await mountPanel(
			{ state: 'ready' },
			{ detail: detail({ insights }) },
		);

		await state.addTaskForItem(insights.actionItems[0]);
		expect(mockCreateTaskFromActionItem).toHaveBeenCalledTimes(1);
		expect(state.bridgeNotice.value).toContain('#777');

		await state.addPromiseForItem(insights.actionItems[0]);
		expect(mockCreatePromiseFromActionItem).toHaveBeenCalledTimes(1);

		await state.sendQuestions();
		expect(mockSendOpenQuestionsToDecisions).toHaveBeenCalledTimes(1);

		await state.toggleChatPicker();
		expect(state.chatPickerOpen.value).toBe(true);
		expect(state.pickedChatRoom.value?.title).toBe('Agent Main');

		await state.confirmSendChat();
		expect(mockSendMeetingToManagerChat).toHaveBeenCalledTimes(1);
		expect(state.chatPickerOpen.value).toBe(false);
		expect(state.bridgeNotice.value).toContain('Agent Main');
	});

	it('renders made and received promises with explicit user-triggered buttons', async () => {
		const insights = {
			summary: 'Sync',
			decisions: [],
			actionItems: [],
			openQuestions: [],
			noteSections: [],
			promises: [
				{
					direction: 'made',
					counterparty: 'Pete',
					text: 'Send the logs',
					dueHint: 'tomorrow',
					startMs: 12_000,
				},
				{
					direction: 'received',
					counterparty: 'Anna',
					text: 'Review the MR',
					dueHint: 'by Friday',
					startMs: 45_000,
				},
			],
		};
		const { state, emitted, render } = await mountPanel(
			{ state: 'ready' },
			{ detail: detail({ insights }) },
		);

		const html = await render();

		expect(html).toContain('Promises');
		expect(html).toContain('You promised');
		expect(html).toContain('Promised to you');
		expect(html).toContain('Pete');
		expect(html).toContain('Send the logs');
		expect(html).toContain('Due: tomorrow');
		expect(html).toContain('[00:12]');
		expect(html).toContain('+ Promise');
		expect(html).toContain('Anna');
		expect(html).toContain('Review the MR');
		expect(html).toContain('Due: by Friday');
		expect(html).toContain('[00:45]');
		expect(html).toContain('+ Waiting');
		expect(emitted).toHaveLength(0);

		await state.createPromiseTask(insights.promises[0], 'made:0:Send the logs');
		expect(emitted).toHaveLength(1);
		expect(emitted[0][0]).toBe('import');
		expect((emitted[0][1] as { text: string }).text).toContain(
			'[Promise] Send the logs (Pete)',
		);
	});
});
