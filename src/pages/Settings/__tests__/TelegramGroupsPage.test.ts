/** @jest-environment jsdom */
import { i18n } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, onMounted, onUnmounted, reactive } from 'vue';

const mockGetWorkspaceModules = jest.fn();
const mockGetTelegramChats = jest.fn();
const mockCreateTelegramChatLinkCode = jest.fn();
const mockUnlinkTelegramChat = jest.fn();

const panelLifecycle: Array<{
	event: 'mount' | 'unmount';
	workspaceId: number;
	chatId: number;
}> = [];

const mockStore = reactive({
	state: {
		user: {
			settings: [{ key: 'current_workspace', value: '1' }],
		},
	},
});

jest.mock('vuex', () => ({ useStore: () => mockStore }));
jest.mock('@/composable/useDocumentTitle', () => ({
	setDocumentTitle: jest.fn(),
}));
jest.mock('@/actions/tmgr/modules', () => ({
	getWorkspaceModules: (...args: unknown[]) => mockGetWorkspaceModules(...args),
}));
jest.mock('@/actions/tmgr/telegram', () => ({
	createTelegramChatLinkCode: (...args: unknown[]) =>
		mockCreateTelegramChatLinkCode(...args),
	getTelegramChats: (...args: unknown[]) => mockGetTelegramChats(...args),
	unlinkTelegramChat: (...args: unknown[]) => mockUnlinkTelegramChat(...args),
}));
jest.mock('@/components/layouts/PageContainer.vue', () => {
	const { h: createVNode } = jest.requireActual('vue');
	return {
		__esModule: true,
		default: {
			render(this: any) {
				return createVNode('div', null, this.$slots.default?.());
			},
		},
	};
});
jest.mock('@/components/layouts/PageHeader.vue', () => {
	const { h: createVNode } = jest.requireActual('vue');
	return {
		__esModule: true,
		default: {
			props: ['title'],
			render(this: any) {
				return createVNode('header', null, this.title);
			},
		},
	};
});
jest.mock('@/components/layouts/SettingsSection.vue', () => {
	const { h: createVNode } = jest.requireActual('vue');
	return {
		__esModule: true,
		default: {
			props: ['title', 'description'],
			render(this: any) {
				return createVNode('section', null, this.$slots.default?.());
			},
		},
	};
});
jest.mock('@/components/ui/button', () => {
	const { h: createVNode } = jest.requireActual('vue');
	return {
		Button: {
			props: ['disabled', 'variant', 'size'],
			render(this: any) {
				return createVNode(
					'button',
					{ disabled: this.disabled },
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
jest.mock('@/components/settings/TelegramChatFeedPanel.vue', () => {
	const { h: createVNode } = jest.requireActual('vue');
	return {
		__esModule: true,
		default: {
			name: 'TelegramChatFeedPanel',
			props: {
				workspaceId: { type: Number, required: true },
				chat: { type: Object, required: true },
			},
			setup(props: { workspaceId: number; chat: { id: number } }) {
				onMounted(() => {
					panelLifecycle.push({
						event: 'mount',
						workspaceId: props.workspaceId,
						chatId: props.chat.id,
					});
				});
				onUnmounted(() => {
					panelLifecycle.push({
						event: 'unmount',
						workspaceId: props.workspaceId,
						chatId: props.chat.id,
					});
				});
				return () =>
					createVNode(
						'div',
						{
							'data-testid': 'telegram-feed-panel',
							'data-workspace-id': String(props.workspaceId),
							'data-chat-id': String(props.chat.id),
						},
						`feed-${props.workspaceId}-${props.chat.id}`,
					);
			},
		},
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

const sfcFilename = join(__dirname, '..', 'TelegramGroupsPage.vue');

const loadPage = () => {
	const source = readFileSync(sfcFilename, 'utf8');
	const { descriptor } = parse(source, { filename: sfcFilename });
	const script = compileScript(descriptor, { id: 'telegram-groups-page' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename: sfcFilename,
		id: 'telegram-groups-page',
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

const TelegramGroupsPage = loadPage();

const mountPage = () => {
	const host = document.createElement('div');
	document.body.appendChild(host);
	const app = createApp({ render: () => h(TelegramGroupsPage) }).use(i18n);
	app.mount(host);
	return {
		host,
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
};

const makeChat = (id: number, title: string) => ({
	id,
	chat_id: -100000 - id,
	title,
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

const buttonWithText = (host: ParentNode, text: string) =>
	Array.from(host.querySelectorAll('button')).find(
		(b) => b.textContent?.trim() === text,
	);

const setWorkspace = (id: number) => {
	mockStore.state.user.settings = [
		{ key: 'current_workspace', value: String(id) },
	];
};

beforeEach(() => {
	mockGetWorkspaceModules.mockReset();
	mockGetTelegramChats.mockReset();
	mockCreateTelegramChatLinkCode.mockReset();
	mockUnlinkTelegramChat.mockReset();
	panelLifecycle.length = 0;
	setWorkspace(1);
	document.body.innerHTML = '';
});

test('workspace switch clears state synchronously, refetches, and remounts feed panel with new key', async () => {
	const ws2Modules = deferred<{ canManage: boolean }>();
	mockGetWorkspaceModules.mockImplementation((wsId: number) => {
		if (wsId === 1) return Promise.resolve({ canManage: true });
		return ws2Modules.promise;
	});
	mockGetTelegramChats.mockImplementation((wsId: number) => {
		if (wsId === 1) return Promise.resolve([makeChat(5, 'Workspace 1 Group')]);
		return Promise.resolve([makeChat(5, 'Workspace 2 Group')]);
	});
	mockCreateTelegramChatLinkCode.mockResolvedValue({
		code: 'WS1_CODE',
		link: 'https://t.me/tmgr_bot?startgroup=WS1_CODE',
		command: '/link@tmgr_bot WS1_CODE',
		expires_at: '2026-12-01T10:30:00Z',
	});

	const { host, unmount } = mountPage();
	await flush();

	expect(host.textContent).toContain('Workspace 1 Group');

	buttonWithText(host, 'Create a link code')!.click();
	await flush();
	expect(
		host.querySelector('[data-testid="telegram-link-command"]')?.textContent,
	).toBe('/link@tmgr_bot WS1_CODE');

	buttonWithText(host, 'Feed')!.click();
	await flush();
	expect(
		host
			.querySelector('[data-testid="telegram-feed-panel"]')
			?.getAttribute('data-workspace-id'),
	).toBe('1');
	expect(panelLifecycle).toEqual([
		{ event: 'mount', workspaceId: 1, chatId: 5 },
	]);

	setWorkspace(2);
	await nextTick();

	expect(host.textContent).toContain('Loading');
	expect(host.textContent).not.toContain('Workspace 1 Group');
	expect(
		host.querySelector('[data-testid="telegram-link-command"]'),
	).toBeNull();
	expect(host.querySelector('[data-testid="telegram-feed-panel"]')).toBeNull();
	expect(panelLifecycle).toEqual([
		{ event: 'mount', workspaceId: 1, chatId: 5 },
		{ event: 'unmount', workspaceId: 1, chatId: 5 },
	]);

	ws2Modules.resolve({ canManage: true });
	await flush();

	expect(mockGetWorkspaceModules).toHaveBeenCalledWith(2);
	expect(mockGetTelegramChats).toHaveBeenCalledWith(2);
	expect(host.textContent).toContain('Workspace 2 Group');
	expect(host.textContent).not.toContain('Workspace 1 Group');
	expect(
		host.querySelector('[data-testid="telegram-link-command"]'),
	).toBeNull();

	buttonWithText(host, 'Feed')!.click();
	await flush();
	expect(
		host
			.querySelector('[data-testid="telegram-feed-panel"]')
			?.getAttribute('data-workspace-id'),
	).toBe('2');
	expect(panelLifecycle).toEqual([
		{ event: 'mount', workspaceId: 1, chatId: 5 },
		{ event: 'unmount', workspaceId: 1, chatId: 5 },
		{ event: 'mount', workspaceId: 2, chatId: 5 },
	]);

	const sfcSource = readFileSync(sfcFilename, 'utf8');
	expect(sfcSource).toContain(':key="`${workspaceId}-${chat.id}`"');

	unmount();
});

test('stale in-flight chats and link-code responses from workspace A are discarded after switching to workspace B', async () => {
	const ws1Chats = deferred<ReturnType<typeof makeChat>[]>();
	const ws1LinkCode = deferred<{
		code: string;
		link: string;
		command: string;
		expires_at: string;
	}>();

	mockGetWorkspaceModules.mockResolvedValue({ canManage: true });
	mockGetTelegramChats.mockImplementation((wsId: number) => {
		if (wsId === 1) return ws1Chats.promise;
		return Promise.resolve([makeChat(9, 'Workspace 2 Group')]);
	});
	mockCreateTelegramChatLinkCode.mockImplementation(() => ws1LinkCode.promise);

	const { host, unmount } = mountPage();
	await flush();

	setWorkspace(2);
	await flush();
	expect(host.textContent).toContain('Workspace 2 Group');

	ws1Chats.resolve([makeChat(5, 'Stale Workspace 1 Group')]);
	await flush();
	expect(host.textContent).toContain('Workspace 2 Group');
	expect(host.textContent).not.toContain('Stale Workspace 1 Group');

	setWorkspace(1);
	mockGetTelegramChats.mockImplementation((wsId: number) => {
		if (wsId === 1) return Promise.resolve([makeChat(5, 'Workspace 1 Group')]);
		return Promise.resolve([makeChat(9, 'Workspace 2 Group')]);
	});
	await flush();

	buttonWithText(host, 'Create a link code')!.click();
	await nextTick();

	setWorkspace(2);
	await flush();

	ws1LinkCode.resolve({
		code: 'STALE_WS1_CODE',
		link: 'https://t.me/tmgr_bot?startgroup=STALE_WS1_CODE',
		command: '/link@tmgr_bot STALE_WS1_CODE',
		expires_at: '2026-12-01T10:30:00Z',
	});
	await flush();

	expect(
		host.querySelector('[data-testid="telegram-link-command"]'),
	).toBeNull();
	expect(host.textContent).not.toContain('STALE_WS1_CODE');
	expect(host.textContent).toContain('Workspace 2 Group');

	unmount();
});
