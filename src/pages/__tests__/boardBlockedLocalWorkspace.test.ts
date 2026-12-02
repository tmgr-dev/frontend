import { isLocalWorkspaceId } from '@/local/classify';
import filterModule from '@/store/modules/boardFilters';
import { filterBoardTasks } from '@/utils/boardLoading';
import {
	boardViewQuery,
	isBlockedFilterAllowed,
	resolveOnlyBlockedQuery,
	withBoardView,
} from '@/utils/boardViewQuery';
import { readFileSync } from 'fs';
import { resolve } from 'path';
import { reactive } from 'vue';
import type { LocationQuery } from 'vue-router';

const boardSource = readFileSync(resolve(__dirname, '../Board.vue'), 'utf8');

function createBoardFilterHarness(initial: {
	isLocalOnly: boolean;
	currentWorkspaceId: number;
	workspaceId: number;
	workspaceCode?: string;
	query: LocationQuery;
}) {
	const filter = reactive(filterModule.state());
	const route = reactive({
		path: '/board',
		params: { workspace_code: initial.workspaceCode ?? '' },
		query: { ...initial.query } as LocationQuery,
		hash: '',
	});
	const replace = jest.fn(
		({ query }: { path: string; query: LocationQuery }) => {
			route.query = { ...query };
		},
	);
	const state = reactive({
		isLocalOnly: initial.isLocalOnly,
		currentWorkspaceId: initial.currentWorkspaceId,
		workspaceId: initial.workspaceId,
	});

	const blockedFilterAllowed = () => {
		if (state.isLocalOnly) return false;
		if (state.workspaceId) {
			return isBlockedFilterAllowed(false, state.workspaceId);
		}
		if (!route.params.workspace_code) {
			return isBlockedFilterAllowed(false, state.currentWorkspaceId);
		}
		return true;
	};

	const commit = (mutation: string, value: unknown) => {
		const fn = (
			filterModule.mutations as Record<
				string,
				(s: typeof filter, v: unknown) => void
			>
		)[mutation];
		if (fn) fn(filter, value);
	};

	const syncBoardQuery = () => {
		const query = withBoardView(
			route.query,
			boardViewQuery(filter, { allowBlocked: blockedFilterAllowed() }),
		);
		if (JSON.stringify(query) !== JSON.stringify(route.query)) {
			replace({ path: route.path, query });
		}
	};

	const syncBoardFilters = (query: LocationQuery = route.query) => {
		commit(
			'updateSearchText',
			typeof query.search === 'string' ? query.search : '',
		);
		commit(
			'updateOnlyBlocked',
			resolveOnlyBlockedQuery(query, blockedFilterAllowed()),
		);
		if (!blockedFilterAllowed() && route.query.blocked !== undefined) {
			syncBoardQuery();
		}
	};

	const resolveWorkspace = (id: number) => {
		state.workspaceId = id;
		if (!blockedFilterAllowed()) {
			if (filter.onlyBlocked) {
				commit('updateOnlyBlocked', false);
			}
			if (route.query.blocked !== undefined) {
				syncBoardQuery();
			}
		}
	};

	const switchCurrentWorkspace = (nextId: number) => {
		state.currentWorkspaceId = nextId;
		if (isLocalWorkspaceId(nextId) && filter.onlyBlocked) {
			commit('updateOnlyBlocked', false);
		}
		if (!blockedFilterAllowed() && route.query.blocked !== undefined) {
			syncBoardQuery();
		}
	};

	const effectiveFilter = () => ({
		...filter,
		onlyBlocked: blockedFilterAllowed() && !!filter.onlyBlocked,
	});

	return {
		filter,
		route,
		replace,
		blockedFilterAllowed,
		syncBoardFilters,
		syncBoardQuery,
		resolveWorkspace,
		switchCurrentWorkspace,
		effectiveFilter,
	};
}

describe('Board blocked filter on local workspaces (TM-1142)', () => {
	const localTasks: Array<{ id: number; title: string; blocked?: boolean }> = [
		{ id: 1, title: 'Local A' },
		{ id: 2, title: 'Local B' },
	];

	it('wires blockedFilterAllowed into Board.vue query sync, watcher and task filtering', () => {
		expect(boardSource).toContain('blockedFilterAllowed()');
		expect(boardSource).toContain('blockedFilterAllowed(allowed)');
		expect(boardSource).toContain("'$store.getters.currentWorkspaceId'(next)");
		expect(boardSource).toContain(
			'resolveOnlyBlockedQuery(query, this.blockedFilterAllowed)',
		);
		expect(boardSource).toContain('allowBlocked: this.blockedFilterAllowed');
	});

	it('ignores and strips blocked=1 on a local-only workspace so local tasks stay visible', () => {
		const h = createBoardFilterHarness({
			isLocalOnly: true,
			currentWorkspaceId: -1,
			workspaceId: -1,
			query: { blocked: '1', search: 'abc' },
		});

		h.syncBoardFilters();

		expect(h.filter.onlyBlocked).toBe(false);
		expect(h.route.query).toEqual({ search: 'abc' });
		expect(h.replace).toHaveBeenCalledTimes(1);
		expect(filterBoardTasks(localTasks, h.effectiveFilter())).toEqual(
			localTasks,
		);
	});

	it('resets onlyBlocked and strips blocked=1 once a named local workspace resolves', () => {
		const h = createBoardFilterHarness({
			isLocalOnly: false,
			currentWorkspaceId: 42,
			workspaceId: 0,
			workspaceCode: 'local-ws',
			query: { blocked: '1' },
		});

		h.syncBoardFilters();
		h.resolveWorkspace(-5);

		expect(h.filter.onlyBlocked).toBe(false);
		expect(h.route.query).toEqual({});
		expect(filterBoardTasks(localTasks, h.effectiveFilter())).toEqual(
			localTasks,
		);
	});

	it('resets onlyBlocked when switching from a cloud workspace to a local workspace', () => {
		const h = createBoardFilterHarness({
			isLocalOnly: false,
			currentWorkspaceId: 42,
			workspaceId: 42,
			query: { blocked: '1' },
		});

		h.syncBoardFilters();
		expect(h.filter.onlyBlocked).toBe(true);
		expect(h.route.query).toEqual({ blocked: '1' });

		h.switchCurrentWorkspace(-5);
		h.resolveWorkspace(-5);

		expect(h.filter.onlyBlocked).toBe(false);
		expect(h.route.query).toEqual({});
		expect(filterBoardTasks(localTasks, h.effectiveFilter())).toEqual(
			localTasks,
		);
	});

	it('preserves blocked=1 during local-to-cloud navigation before currentWorkspaceId updates', () => {
		const h = createBoardFilterHarness({
			isLocalOnly: false,
			currentWorkspaceId: -5,
			workspaceId: 0,
			workspaceCode: 'cloud-ws',
			query: { blocked: '1' },
		});

		h.syncBoardFilters();
		expect(h.filter.onlyBlocked).toBe(true);
		expect(h.route.query).toEqual({ blocked: '1' });
		expect(h.replace).not.toHaveBeenCalled();

		h.resolveWorkspace(42);
		h.switchCurrentWorkspace(42);
		expect(h.filter.onlyBlocked).toBe(true);
		expect(h.route.query).toEqual({ blocked: '1' });
	});
});
