/** @jest-environment jsdom */
import type {
	TelegramChat,
	TelegramChatSubscription,
} from '@/actions/tmgr/telegram';
import { i18n } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, reactive } from 'vue';

const mockGetSubscriptions = jest.fn();
const mockCreateSubscription = jest.fn();
const mockDeleteSubscription = jest.fn();
const mockUpdateChat = jest.fn();
const mockGetCategories = jest.fn();
const mockGetStatuses = jest.fn();

jest.mock('@/actions/tmgr/telegram', () => ({
	createTelegramChatSubscription: (...args: unknown[]) =>
		mockCreateSubscription(...args),
	deleteTelegramChatSubscription: (...args: unknown[]) =>
		mockDeleteSubscription(...args),
	getTelegramChatSubscriptions: (...args: unknown[]) =>
		mockGetSubscriptions(...args),
	updateTelegramChat: (...args: unknown[]) => mockUpdateChat(...args),
}));
jest.mock('@/actions/tmgr/categories', () => ({
	getCategoriesOfWorkspace: (...args: unknown[]) => mockGetCategories(...args),
}));
jest.mock('@/actions/tmgr/statuses', () => ({
	getStatusesOfWorkspace: (...args: unknown[]) => mockGetStatuses(...args),
}));
jest.mock('@/components/ui/button', () => {
	const { h: createVNode } = jest.requireActual('vue');
	return {
		Button: {
			props: ['disabled', 'variant', 'size', 'type'],
			render(this: any) {
				return createVNode(
					'button',
					{ disabled: this.disabled, type: this.type },
					this.$slots.default?.(),
				);
			},
		},
	};
});
jest.mock('@/components/ui/alert-dialog', () => {
	const { h: createVNode } = jest.requireActual('vue');
	const passthrough = {
		render(this: any) {
			return createVNode('div', null, this.$slots.default?.());
		},
	};
	return {
		AlertDialog: passthrough,
		AlertDialogAction: passthrough,
		AlertDialogCancel: passthrough,
		AlertDialogContent: passthrough,
		AlertDialogDescription: passthrough,
		AlertDialogFooter: passthrough,
		AlertDialogHeader: passthrough,
		AlertDialogTitle: passthrough,
		AlertDialogTrigger: passthrough,
	};
});

interface Deferred<T> {
	promise: Promise<T>;
	resolve: (value: T) => void;
	reject: (reason?: unknown) => void;
}

const deferred = <T>(): Deferred<T> => {
	let resolve!: (value: T) => void;
	let reject!: (reason?: unknown) => void;
	const promise = new Promise<T>((res, rej) => {
		resolve = res;
		reject = rej;
	});
	return { promise, resolve, reject };
};

const flush = async () => {
	for (let i = 0; i < 10; i++) {
		await Promise.resolve();
		await nextTick();
	}
};

const loadPanel = () => {
	const filename = join(__dirname, '..', 'TelegramChatFeedPanel.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'telegram-chat-feed-panel' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'telegram-chat-feed-panel',
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const run = (code: string) => {
		const transpiled = ts.transpileModule(code, {
			compilerOptions: {
				module: ts.ModuleKind.CommonJS,
				target: ts.ScriptTarget.ES2020,
			},
		}).outputText;
		const mod = { exports: {} as Record<string, any> };
		new Function('require', 'module', 'exports', transpiled)(
			require,
			mod,
			mod.exports,
		);
		return mod.exports;
	};
	return {
		...run(script.content).default,
		render: run(template.code).render,
	};
};

const TelegramChatFeedPanel = loadPanel();

const makeChat = (id: number): TelegramChat => ({
	id,
	chat_id: -100000 - id,
	title: `Group ${id}`,
	type: 'supergroup',
	is_forum: false,
	language: 'en',
	active: true,
	linked_at: '2026-12-01T10:00:00Z',
	linked_by_user_id: 1,
	feed_enabled: false,
	feed_enabled_at: null,
	topics: [],
});

const makeRule = (
	id: number,
	events: TelegramChatSubscription['events'] = ['task_created'],
): TelegramChatSubscription => ({
	id,
	message_thread_id: null,
	project_category_id: null,
	events,
	min_priority: null,
	status_ids: [],
});

const mountPanel = (initial: { workspaceId: number; chat: TelegramChat }) => {
	const propsState = reactive({
		workspaceId: initial.workspaceId,
		chat: initial.chat,
	});
	let exposedSetup: any;
	const WrappedPanel = {
		...TelegramChatFeedPanel,
		setup(props: any, ctx: any) {
			exposedSetup = TelegramChatFeedPanel.setup(props, ctx);
			return exposedSetup;
		},
	};
	const host = document.createElement('div');
	document.body.appendChild(host);
	const app = createApp({
		render: () =>
			h(WrappedPanel, {
				workspaceId: propsState.workspaceId,
				chat: propsState.chat,
			}),
	}).use(i18n);
	app.mount(host);
	return {
		host,
		propsState,
		getSetup: () => exposedSetup,
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
};

beforeEach(() => {
	mockGetSubscriptions.mockReset();
	mockCreateSubscription.mockReset();
	mockDeleteSubscription.mockReset();
	mockUpdateChat.mockReset();
	mockGetCategories.mockReset();
	mockGetStatuses.mockReset();
	mockGetCategories.mockResolvedValue([]);
	mockGetStatuses.mockResolvedValue([]);
	document.body.innerHTML = '';
});

test('gates empty state and add-rule form until initial load completes', async () => {
	const initialGet = deferred<TelegramChatSubscription[]>();
	mockGetSubscriptions.mockReturnValue(initialGet.promise);

	const { host, unmount } = mountPanel({ workspaceId: 1, chat: makeChat(5) });
	await nextTick();

	expect(
		host.querySelector('[data-testid="telegram-feed-loading"]'),
	).not.toBeNull();
	expect(host.textContent).not.toContain('No rules yet');
	expect(host.querySelector('form')).toBeNull();

	initialGet.resolve([]);
	await flush();

	expect(
		host.querySelector('[data-testid="telegram-feed-loading"]'),
	).toBeNull();
	expect(host.textContent).toContain('No rules yet');
	expect(host.querySelector('form')).not.toBeNull();

	unmount();
});

test('stale initial GET response cannot overwrite a rule added before GET resolves', async () => {
	const initialGet = deferred<TelegramChatSubscription[]>();
	mockGetSubscriptions.mockReturnValue(initialGet.promise);
	mockCreateSubscription.mockResolvedValue(makeRule(99, ['task_assigned']));

	const { host, getSetup, unmount } = mountPanel({
		workspaceId: 1,
		chat: makeChat(5),
	});
	await nextTick();

	const setupState = getSetup();
	setupState.draft.events = ['task_assigned'];
	await setupState.addRule();
	expect(
		setupState.rules.value.map((r: TelegramChatSubscription) => r.id),
	).toEqual([99]);

	initialGet.resolve([makeRule(1, ['task_created'])]);
	await flush();

	expect(
		setupState.rules.value.map((r: TelegramChatSubscription) => r.id),
	).toEqual([99]);
	const renderedRules = host.querySelectorAll(
		'[data-testid="telegram-feed-rule"]',
	);
	expect(renderedRules).toHaveLength(1);
	expect(renderedRules[0].textContent).toContain('Assigned');
	expect(renderedRules[0].textContent).not.toContain('Task created');

	unmount();
});

test('initial GET settling while a rule mutation is still in flight is discarded without duplicates or stale errors', async () => {
	const initialGet = deferred<TelegramChatSubscription[]>();
	const createRule = deferred<TelegramChatSubscription>();
	mockGetSubscriptions.mockReturnValue(initialGet.promise);
	mockCreateSubscription.mockReturnValue(createRule.promise);

	const { host, getSetup, unmount } = mountPanel({
		workspaceId: 1,
		chat: makeChat(5),
	});
	await nextTick();

	const setupState = getSetup();
	setupState.draft.events = ['task_assigned'];
	const addPromise = setupState.addRule();

	initialGet.resolve([makeRule(99, ['task_assigned'])]);
	await flush();
	expect(setupState.rules.value).toEqual([]);

	createRule.resolve(makeRule(99, ['task_assigned']));
	await addPromise;
	await flush();

	expect(
		setupState.rules.value.map((r: TelegramChatSubscription) => r.id),
	).toEqual([99]);
	expect(
		host.querySelectorAll('[data-testid="telegram-feed-rule"]'),
	).toHaveLength(1);
	unmount();

	const failingGet = deferred<TelegramChatSubscription[]>();
	const secondCreate = deferred<TelegramChatSubscription>();
	mockGetSubscriptions.mockReturnValue(failingGet.promise);
	mockCreateSubscription.mockReturnValue(secondCreate.promise);

	const secondMount = mountPanel({
		workspaceId: 1,
		chat: makeChat(6),
	});
	await nextTick();

	const secondSetup = secondMount.getSetup();
	secondSetup.draft.events = ['comment_created'];
	const secondAdd = secondSetup.addRule();

	failingGet.reject(new Error('network error'));
	await flush();

	secondCreate.resolve(makeRule(101, ['comment_created']));
	await secondAdd;
	await flush();

	expect(
		secondMount.host.querySelector('[data-testid="telegram-feed-error"]'),
	).toBeNull();
	expect(
		secondSetup.rules.value.map((r: TelegramChatSubscription) => r.id),
	).toEqual([101]);
	secondMount.unmount();
});

test('changing workspaceId or chat prop resets state, refetches, and discards stale GET response', async () => {
	const firstGet = deferred<TelegramChatSubscription[]>();
	const secondGet = deferred<TelegramChatSubscription[]>();
	mockGetSubscriptions.mockImplementation((wsId: number, chatId: number) => {
		if (wsId === 1 && chatId === 5) return firstGet.promise;
		if (wsId === 2 && chatId === 9) return secondGet.promise;
		return Promise.resolve([]);
	});

	const { host, propsState, unmount } = mountPanel({
		workspaceId: 1,
		chat: makeChat(5),
	});
	await nextTick();

	propsState.workspaceId = 2;
	propsState.chat = makeChat(9);
	await nextTick();

	expect(
		host.querySelector('[data-testid="telegram-feed-loading"]'),
	).not.toBeNull();
	expect(mockGetSubscriptions).toHaveBeenCalledWith(2, 9);

	secondGet.resolve([makeRule(200, ['comment_created'])]);
	await flush();

	firstGet.resolve([makeRule(100, ['task_created'])]);
	await flush();

	const renderedRules = host.querySelectorAll(
		'[data-testid="telegram-feed-rule"]',
	);
	expect(renderedRules).toHaveLength(1);
	expect(renderedRules[0].textContent).toContain('Comment');
	expect(renderedRules[0].textContent).not.toContain('Task created');

	unmount();
});
