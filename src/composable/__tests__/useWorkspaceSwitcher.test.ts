import { renderToString } from '@vue/server-renderer';
import { createSSRApp, defineComponent, h } from 'vue';

jest.mock('@/store', () => ({
	__esModule: true,
	default: {
		state: {
			user: { id: 1, settings: [] },
			workspaces: [{ id: 7, code: 'abc', name: 'Alpha' }],
			workspacesById: {},
			appRerenderKey: 0,
		},
		getters: { canUseApp: false },
		commit: jest.fn(),
		dispatch: jest.fn(),
	},
}));
jest.mock('@/actions/tmgr/featureToggles', () => ({
	getUserFeatureToggles: jest.fn(),
}));
jest.mock('@/actions/tmgr/user.ts', () => ({
	getUser: jest.fn(),
	getUserSettings: jest.fn(),
	updateUserSettingsV2: jest.fn(),
}));
jest.mock('@/actions/tmgr/workspaces.ts', () => ({
	exitWorkspace: jest.fn(),
	getWorkspaces: jest.fn(),
}));
jest.mock('@/local/moveToCloud/ui', () => ({ openMoveDialog: jest.fn() }));
jest.mock('@/utils/localWorkspaceSync', () => ({
	syncActiveLocalWorkspace: jest.fn(),
}));
jest.mock('@/utils/requestCache', () => ({ requestCache: {} }));
jest.mock('vue-router', () => ({
	useRoute: () => ({ params: {}, query: {}, meta: {} }),
	useRouter: () => ({ isReady: jest.fn(), replace: jest.fn() }),
}));

import {
	injectWorkspaceSwitcher,
	useWorkspaceSwitcher,
} from '../useWorkspaceSwitcher';

test('injectWorkspaceSwitcher fails outside a provider', async () => {
	const Child = defineComponent({
		setup() {
			injectWorkspaceSwitcher();
			return () => h('div');
		},
	});
	const warn = jest.spyOn(console, 'warn').mockImplementation(() => {});
	await expect(renderToString(createSSRApp(Child))).rejects.toThrow(
		'useWorkspaceSwitcher() was not called',
	);
	warn.mockRestore();
});

test('descendants share the switcher state created by the provider', async () => {
	const Child = defineComponent({
		setup() {
			const { activeWorkspace, workspaces } = injectWorkspaceSwitcher();
			return () =>
				h('span', `${activeWorkspace.value?.name}:${workspaces.value.length}`);
		},
	});
	const Parent = defineComponent({
		setup() {
			const switcher = useWorkspaceSwitcher();
			expect(switcher.activeWorkspace.value?.code).toBe('abc');
			return () => h(Child);
		},
	});
	expect(await renderToString(createSSRApp(Parent))).toBe(
		'<span>Alpha:1</span>',
	);
});
