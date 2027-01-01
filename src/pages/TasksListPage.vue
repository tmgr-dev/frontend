<script setup lang="ts">
	import { isLocalWorkspaceId } from '@/local/classify';
	import { Category, getCategories } from '@/actions/tmgr/categories';
	import {
		getTasks,
		getTasksByStatus,
		PaginationMeta,
		refreshAssignedTask,
		Task,
		updateStatusOfTasks,
	} from '@/actions/tmgr/tasks';
	import { getUser } from '@/actions/tmgr/user';
	import {
		getWorkspaceMembers,
		getWorkspaceStatuses,
	} from '@/actions/tmgr/workspaces';
	import CategoriesCombobox from '@/components/CategoriesCombobox.vue';
	import Confetti from '@/components/Confetti.vue';
	import DaySummaryModal from '@/components/DaySummaryModal.vue';
	import EmptyState from '@/components/EmptyState.vue';
	import Confirm from '@/components/general/Confirm.vue';
	import WorkspaceUsers from '@/components/general/WorkspaceUsers.vue';
	import RemoveSampleTasksButton from '@/components/onboarding/RemoveSampleTasksButton.vue';
	import TasksListComponent from '@/components/tasks/TasksListComponent.vue';
	import { Button } from '@/components/ui/button';
	import {
		Dialog,
		DialogContent,
		DialogFooter,
		DialogHeader,
		DialogTitle,
		DialogTrigger,
	} from '@/components/ui/dialog';
	import { Skeleton } from '@/components/ui/skeleton';
	import { useToast } from '@/components/ui/toast/use-toast';
	import { setDocumentTitle } from '@/composable/useDocumentTitle';
	import { useFeatureToggles } from '@/composable/useFeatureToggles';
	import { usePusher } from '@/composable/usePusher';
	import { useWorkflowMode } from '@/composable/useWorkflowMode';
	import { t } from '@/i18n';
	import store from '@/store';
	import type { TaskPriority } from '@/types/dashboard';
	import {
		formatApiError,
		isAbortError,
		reportApiError,
	} from '@/utils/apiError';
	import {
		buildArchivedStatusSets,
		isArchivedTask as isArchivedTaskBySets,
	} from '@/utils/archivedTasks';
	import { isDesktopApp } from '@/utils/desktop';
	import { listTotalSeconds, sumTaskSeconds } from '@/utils/listTotals';
	import {
		totalOvertimeSeconds,
		type EstimatedTask,
		type OvertimePagination,
	} from '@/utils/overtime';
	import {
		matchesPriorityFilter,
		parsePriorityFilter,
		PRIORITIES,
		serializePriorityFilter,
		sortByPriority,
	} from '@/utils/priority';
	import { requestCache } from '@/utils/requestCache';
	import {
		createAbortableScope,
		createRequestSequence,
	} from '@/utils/requestSequence';
	import { readTaskListQuery } from '@/utils/taskListQuery';
	import { removeTaskFromList, upsertTaskInList } from '@/utils/taskPatch';
	import {
		filterTasksByState,
		paginateLocally,
		type TaskStateFilter,
	} from '@/utils/taskStateFilter';
	import {
		filterableStatuses,
		filterTasksByStatusIds,
		matchesStatusIds,
	} from '@/utils/taskStatusFilter';
	import { formatStatusName } from '@/utils/statusLabel';
	import { formatTime } from '@/utils/timeUtils.js';
	import {
		AlertTriangle,
		ArrowDownWideNarrowIcon,
		ArrowUpWideNarrowIcon,
		SlidersHorizontalIcon,
		SquareDashedMousePointerIcon,
	} from 'lucide-vue-next';
	import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
	import { useRoute, useRouter, type LocationQueryRaw } from 'vue-router';

	const route = useRoute();
	const router = useRouter();
	const selectableTasks = ref(false);
	const isDesktop = isDesktopApp();
	const showDaySummary = ref(false);
	const errorLoading = ref(false);
	const errorMessage = ref('');
	const searchText = ref<string | null>(null);
	const searchTimeout = ref<ReturnType<typeof setTimeout> | null>(null);
	const isLoading = ref(true);
	const hasLoadedTasks = ref(false);
	const requests = createRequestSequence();
	const listAbort = createAbortableScope();
	let disposed = false;
	let initialized = false;
	let initializing = false;
	const h1 = {
		CurrentTasksList: 'board.tasksList.titles.current',
		HiddenTasksList: 'board.tasksList.titles.hidden',
		ArchiveTasksList: 'board.tasksList.titles.archive',
		ArchiveTasksListWithWorkspace: 'board.tasksList.titles.archive',
		WorkspaceTasksList: 'board.tasksList.titles.tasks',
		FallbackTasksList: 'board.tasksList.titles.current',
	};
	const tasks = ref<Task[]>([]);
	const isLoadingActions = ref<Record<string, boolean>>({});
	const hasAbilityToShowConfetti = ref(false);
	const { showSurface } = useFeatureToggles();
	const { simpleMode, archiveStatusId, workspaceStatuses, isDoneTask } =
		useWorkflowMode();
	const { toast } = useToast();
	const STATE_FILTERS: { value: TaskStateFilter; labelKey: string }[] = [
		{ value: 'open', labelKey: 'board.tasksList.stateFilters.open' },
		{ value: 'done', labelKey: 'board.tasksList.stateFilters.done' },
		{ value: 'all', labelKey: 'board.tasksList.stateFilters.all' },
	];
	const ALL_TASKS_PER_PAGE = 100000;
	const stateFilter = ref<TaskStateFilter>('all');
	const selectedStatusIds = ref<number[]>([]);
	const archiveDoneIds = ref<number[] | null>(null);
	const categories = ref<Category[]>([]);
	const selectedCategory = ref(null);
	const showCategorySelect = ref(false);
	const workspaceUsers = ref<Array<{ id: number; name: string }>>([]);
	const workspaceId = ref<number>(0);
	const newCommentTaskIds = ref<Set<number>>(new Set());
	const pusherSubscriptionId = ref<string>('');
	const archivedStatusIds = ref<Set<number>>(new Set());
	const archivedStatusNames = ref<Set<string>>(new Set());

	// Date-field sorting for status lists (archive/hidden/done). Mirrors the API's
	// order[column]/order[direction] contract; default matches the backend (updated_at desc).
	const SORT_FIELDS = [
		{ value: 'updated_at', labelKey: 'board.tasksList.sortFields.updatedAt' },
		{ value: 'created_at', labelKey: 'board.tasksList.sortFields.createdAt' },
		{ value: 'expired_at', labelKey: 'board.tasksList.sortFields.expiredAt' },
		{
			value: 'scheduled_date',
			labelKey: 'board.tasksList.sortFields.scheduledDate',
		},
	] as const;
	const initialQuery = readTaskListQuery(route.query);
	const sortColumn = ref(initialQuery.sort);
	const sortDirection = ref<'asc' | 'desc'>(initialQuery.direction);

	const { subscribeToWorkspace, unsubscribeHandlerFromWorkspace } = usePusher();
	const pagination = ref<PaginationMeta>({
		current_page: initialQuery.page,
		per_page: initialQuery.perPage,
		total: 0,
		last_page: 1,
		from: 0,
		to: 0,
	});

	const activePriorities = computed(() =>
		route.meta.status ? [] : parsePriorityFilter(route.query.priority),
	);
	const prioritySort = computed(
		() => !route.meta.status && route.query.priority_sort === '1',
	);
	// TM-1142: only blocked tasks; local workspaces have no blocked flag yet.
	const showBlockedFilter = computed(
		() =>
			!store.getters.isLocalOnly &&
			!isLocalWorkspaceId(store.getters.currentWorkspaceId),
	);
	const onlyBlocked = computed(
		() => showBlockedFilter.value && route.query.blocked === '1',
	);

	// Last shown page of the unfiltered query, so a return visit renders it while the refetch
	// runs (TM-682). Filters reset on mount, so filtered pages are never saved. The
	// tasks-status- prefix lets every task mutation drop it.
	interface ListSnapshot {
		tasks: Task[];
		pagination: PaginationMeta;
	}
	const listSnapshotKey = () => {
		const query = readTaskListQuery(route.query);
		return requestCache.generateKey('tasks-status-list-snapshot', {
			workspace: store.getters.currentWorkspaceId,
			route: route.name,
			search: searchText.value || null,
			category: selectedCategory.value,
			state: stateFilter.value,
			statuses: selectedStatusIds.value,
			page: query.page,
			perPage: query.perPage,
			sort: query.sort,
			direction: query.direction,
			priority: serializePriorityFilter(activePriorities.value) || null,
			prioritySort: prioritySort.value,
			blocked: onlyBlocked.value,
		});
	};
	const saveListSnapshot = (key: string) =>
		requestCache.set<ListSnapshot>(key, {
			tasks: [...tasks.value],
			pagination: { ...pagination.value },
		});
	const filtersAtDefault = () =>
		!searchText.value &&
		selectedCategory.value === null &&
		stateFilter.value === 'all' &&
		!selectedStatusIds.value.length &&
		!activePriorities.value.length &&
		!prioritySort.value &&
		!onlyBlocked.value;
	const shownSnapshot = ref<{ key: string; saveable: boolean } | null>(null);
	const listSnapshot = requestCache.get<ListSnapshot>(listSnapshotKey());
	if (listSnapshot) {
		tasks.value = [...listSnapshot.tasks];
		pagination.value = {
			...listSnapshot.pagination,
			current_page: initialQuery.page,
			per_page: initialQuery.perPage,
		};
		hasLoadedTasks.value = true;
		setLoadingActions(tasks.value);
		shownSnapshot.value = { key: listSnapshotKey(), saveable: true };
	}
	const showsCurrentQuery = computed(
		() => shownSnapshot.value?.key === listSnapshotKey(),
	);
	// Local edits (realtime, modal, assignee toggle) clear the snapshot through the action's
	// invalidate; re-save the edited rows so the next visit still renders at once.
	watch(
		tasks,
		() => {
			if (shownSnapshot.value?.saveable)
				saveListSnapshot(shownSnapshot.value.key);
		},
		{ deep: true },
	);

	const status = computed(() => route.meta.status as string | undefined);
	const isActiveList = computed(() => !status.value);
	const statusFilterOptions = computed(() =>
		simpleMode.value || !isActiveList.value
			? []
			: filterableStatuses(workspaceStatuses.value),
	);
	const activeStatusIds = computed(() =>
		statusFilterOptions.value.length ? selectedStatusIds.value : [],
	);
	const pageTitle = computed(() =>
		t(
			(h1 as Record<string, string>)[route.name as string] ||
				'board.tasksList.titles.fallback',
		),
	);

	function isArchivedTask(task: Task) {
		return isArchivedTaskBySets(task, {
			ids: archivedStatusIds.value,
			names: archivedStatusNames.value,
		});
	}

	// Status, archived-state and selectedCategory are all fields we can
	// reliably compare client-side, so a mismatch on any of them is trusted
	// in BOTH directions: it blocks inserting a not-yet-visible task, and it
	// evicts an already-visible one whose data just changed to no longer
	// match. searchText is excluded on purpose - the server's search
	// semantics (title only? description too? fuzzy?) aren't reproducible
	// client-side, so it can't feed a reliable-in-both-directions check;
	// see canInsertTask for how it's actually used.
	function matchesKnownFilters(task: Task): boolean {
		if (status.value && task.status !== status.value) return false;
		if (isActiveList.value && isArchivedTask(task)) return false;
		if (
			simpleMode.value &&
			isActiveList.value &&
			stateFilter.value !== 'all' &&
			isDoneTask(task) !== (stateFilter.value === 'done')
		) {
			return false;
		}
		if (
			selectedCategory.value != null &&
			selectedCategory.value !== -1 &&
			task.project_category_id !== selectedCategory.value
		) {
			return false;
		}
		if (!matchesStatusIds(task, activeStatusIds.value)) return false;
		if (!matchesPriorityFilter(task, activePriorities.value)) return false;
		if (onlyBlocked.value && !task.blocked) return false;
		return true;
	}

	// Whether a realtime event can safely INSERT a not-yet-visible task (or,
	// for a delete of an off-page task, whether it was safely countable in
	// pagination.value.total to begin with). Unlike matchesKnownFilters, an
	// active search says no here - we can't verify a not-yet-visible task
	// matches the search, so the safe default is to skip rather than guess.
	// This must NOT be used to decide whether to EVICT an already-visible
	// task: an active search we can't verify means "leave it alone", not
	// "remove it" - callers with a task already in tasks.value should evict
	// only on a matchesKnownFilters mismatch, never merely because a search
	// is active.
	function canInsertTask(task: Task): boolean {
		return !searchText.value && matchesKnownFilters(task);
	}

	const loadedPageSeconds = ref(0);
	watch(
		() => pagination.value,
		() => {
			loadedPageSeconds.value = sumTaskSeconds(tasks.value);
		},
		{ flush: 'sync', immediate: true },
	);

	const totalSeconds = computed(() =>
		listTotalSeconds(
			pagination.value?.total_seconds,
			sumTaskSeconds(tasks.value),
			loadedPageSeconds.value,
		),
	);

	const summaryTime = computed(() =>
		showSurface('timer.totals') ? formatTime(totalSeconds.value) : '',
	);

	const taskCountLabel = computed(() =>
		t(
			'board.taskCount.label',
			Number(pagination.value?.total ?? tasks.value.length) || 0,
		),
	);

	const timeStats = computed(() => {
		const seconds = totalSeconds.value;
		const hours = seconds / 3600;
		const days = hours / 24;
		const workingDays = hours / 8;
		const workingMonths = hours / 160;
		const workingYears = hours / 2000;

		return {
			hours: hours.toFixed(1),
			totalDays: days.toFixed(1),
			workingDays: workingDays.toFixed(1),
			workingMonths: workingMonths.toFixed(2),
			workingYears: workingYears.toFixed(2),
		};
	});

	// Overtime over every matching task: the server sums it across all pages
	// (`meta.total_overtime_seconds`, TM-130); the page sum is only a fallback.
	const totalOvertime = computed(() =>
		totalOvertimeSeconds(
			pagination.value as OvertimePagination | null,
			tasks.value as EstimatedTask[],
		),
	);

	const formattedTotalOvertime = computed(() => {
		if (totalOvertime.value <= 0) return null;
		const hours = Math.floor(totalOvertime.value / 3600);
		const minutes = Math.floor((totalOvertime.value % 3600) / 60);
		const parts = [];
		if (hours > 0) {
			parts.push(t('tasks.duration.hoursShort', { n: hours }));
		}
		if (minutes > 0) {
			parts.push(t('tasks.duration.minutesShort', { n: minutes }));
		}
		return parts.length > 0 ? parts.join(' ') : null;
	});

	function handleKeyDown(event: KeyboardEvent) {
		if (event.key === 'Escape' && selectableTasks.value) {
			selectableTasks.value = false;
		}
	}

	onMounted(initializeList);

	async function initializeList() {
		if (disposed || initializing) return;
		initializing = true;
		isLoading.value = true;
		errorLoading.value = false;
		try {
			setDocumentTitle(pageTitle.value);

			categories.value = await getCategories();
			if (disposed) return;

			try {
				const workspaceStatuses = await getWorkspaceStatuses();
				if (disposed) return;
				const archivedSets = buildArchivedStatusSets(workspaceStatuses);
				archivedStatusIds.value = archivedSets.ids;
				archivedStatusNames.value = archivedSets.names;
			} catch (statusError) {
				console.error(statusError);
			}

			// Same as the board: the guard has the user by now, so do not ask again (TM-218).
			if (!store.state.user?.id) await getUser();
			if (disposed) return;
			const workspaceSetting = store.state.user?.settings?.find(
				(setting) => setting.key === 'current_workspace',
			);
			if (workspaceSetting) {
				workspaceId.value = +workspaceSetting.value;
				workspaceUsers.value = await getWorkspaceMembers(workspaceId.value);
				if (disposed) return;

				pusherSubscriptionId.value = subscribeToWorkspace(workspaceId.value, {
					onTaskUpdated: (task, action) => {
						if (action === 'deleted') {
							removeTaskFromList_(task);
						} else {
							updateSingleTaskInList(task);
						}
					},
					onTaskAssignmentChanged: ({ task_id }) => {
						if (tasks.value.some((t) => t.id === task_id)) {
							void refreshAssignedTask(task_id).catch(() => {});
						}
					},
					onCommentAdded: (comment) => {
						const taskExists = tasks.value.some(
							(t) => t.id === comment.task_id,
						);
						if (taskExists) {
							newCommentTaskIds.value.add(comment.task_id);
						}
					},
				});
			}

			initialized = true;
			await loadTasks();
			if (disposed) return;
			setLoadingActions(tasks.value);

			// Check if we're on the root path and have a current workspace
			if (route.path === '/app' && store.state.workspaces?.length) {
				// Get current workspace ID
				const currentWorkspaceId = store.state.user?.settings?.find(
					(setting) => setting.key === 'current_workspace',
				)?.value;

				// Find the workspace by ID
				const currentWorkspace = store.state.workspaces.find(
					(workspace) => Number(workspace.id) === Number(currentWorkspaceId),
				);

				if (currentWorkspace?.code) {
					// Set a page title that includes workspace name and task count
					const baseTitle = t('board.tasksList.workspaceTasksTitle', {
						name: currentWorkspace.name,
					});
					const titleWithCount =
						pagination.value.total !== undefined
							? `${baseTitle} (${pagination.value.total})`
							: baseTitle;
					setDocumentTitle(baseTitle);
					store.commit('setMetaTitle', titleWithCount);
				} else {
					// Update metaTitle with task count for regular routes
					const baseTitle = pageTitle.value;
					const titleWithCount =
						pagination.value.total !== undefined
							? `${baseTitle} (${pagination.value.total})`
							: baseTitle;
					store.commit('setMetaTitle', titleWithCount);
				}
			}

			window.addEventListener('keydown', handleKeyDown);
		} catch (e) {
			if (disposed || isAbortError(e)) return;
			reportApiError('TasksListPage.initializeList', e);
			errorMessage.value = formatApiError(e, t('board.tasksList.loadFailed'));
			errorLoading.value = true;
			isLoading.value = false;
		} finally {
			initializing = false;
		}
	}

	function retryList() {
		return initialized ? loadTasks() : initializeList();
	}

	onBeforeUnmount(() => {
		disposed = true;
		const shown = shownSnapshot.value;
		// A missing entry was invalidated (e.g. a delete in another window): don't resurrect it.
		if (shown?.saveable && !errorLoading.value && requestCache.has(shown.key))
			saveListSnapshot(shown.key);
		listAbort.dispose();
		requests.dispose();
		if (searchTimeout.value) clearTimeout(searchTimeout.value);
		window.removeEventListener('keydown', handleKeyDown);
		if (workspaceId.value && pusherSubscriptionId.value) {
			unsubscribeHandlerFromWorkspace(
				workspaceId.value,
				pusherSubscriptionId.value,
			);
		}
	});

	watch(searchText, () => {
		requests.begin();
		if (searchTimeout.value) clearTimeout(searchTimeout.value);
		searchTimeout.value = setTimeout(loadTasks, 500);
	});
	watch(
		() => [
			route.query.page,
			route.query.per_page,
			route.query.sort,
			route.query.direction,
			route.query.priority,
			route.query.priority_sort,
			route.query.blocked,
		],
		() => {
			const query = readTaskListQuery(route.query);
			pagination.value.current_page = query.page;
			pagination.value.per_page = query.perPage;
			sortColumn.value = query.sort;
			sortDirection.value = query.direction;
			if (initialized) loadTasks();
		},
	);

	watch(selectedCategory, loadTasks);
	watch(stateFilter, () => {
		pagination.value.current_page = 1;
		if (route.query.page && String(route.query.page) !== '1') {
			updateRouteQuery();
		} else {
			loadTasks();
		}
	});
	watch(selectedStatusIds, () => {
		pagination.value.current_page = 1;
		if (route.query.page && String(route.query.page) !== '1') {
			updateRouteQuery();
		} else {
			loadTasks();
		}
	});
	watch(statusFilterOptions, (options) => {
		const known = new Set(options.map((option) => Number(option.id)));
		const kept = selectedStatusIds.value.filter((id) => known.has(id));
		if (kept.length !== selectedStatusIds.value.length) {
			selectedStatusIds.value = kept;
		}
	});
	watch(() => store.state.reloadTasksKey, loadTasks);
	watch(
		() => store.state.updatedTaskKey,
		() => {
			const updatedTask = store.state.updatedTaskData;
			if (updatedTask) {
				updateSingleTaskInList(updatedTask);
			}
		},
	);
	watch(
		() => store.state.createdTaskKey,
		() => {
			const createdTask = store.state.createdTaskData;
			if (createdTask) {
				updateSingleTaskInList(createdTask);
			}
		},
	);
	watch(
		() => store.state.deletedTaskKey,
		() => {
			const deletedId = store.state.deletedTaskId;
			if (deletedId) {
				removeTaskFromList_(deletedId);
			}
		},
	);
	watch(
		() => route.name,
		(newName) => {
			if (newName) {
				setDocumentTitle(pageTitle.value);
			}
		},
	);
	watch(
		() => pagination.value.total,
		() => {
			if (pagination.value.total !== undefined) {
				const baseTitle = pageTitle.value;
				store.commit(
					'setMetaTitle',
					`${baseTitle} (${pagination.value.total})`,
				);
			}
		},
	);

	function setLoadingActions(tasks: Task[]) {
		tasks.forEach((task) => {
			isLoadingActions.value[`hide-${task.id}`] = false;
			isLoadingActions.value[`done-${task.id}`] = false;
			isLoadingActions.value[`start-${task.id}`] = false;
			isLoadingActions.value[`stop-${task.id}`] = false;
			isLoadingActions.value[`activate-${task.id}`] = false;
			isLoadingActions.value[`delete-${task.id}`] = false;
		});
	}

	async function reloadTasks() {
		hasAbilityToShowConfetti.value = true;
		await loadTasks();
	}

	async function loadTasks() {
		if (disposed || !initialized) return;
		const request = requests.begin();
		const signal = listAbort.nextSignal();
		const snapshotKey = listSnapshotKey();
		const saveable = filtersAtDefault();
		try {
			isLoading.value = true;
			errorLoading.value = false;
			errorMessage.value = '';
			if (searchTimeout.value) clearTimeout(searchTimeout.value);

			const params = {
				params: {
					search: searchText.value,
					project_category_id:
						selectedCategory.value === -1 ? null : selectedCategory.value,
					...(onlyBlocked.value ? { blocked: 1 } : {}),
					...(status.value
						? {
								'order[column]': sortColumn.value,
								'order[direction]': sortDirection.value,
							}
						: {}),
				},
				page: pagination.value.current_page,
				per_page: pagination.value.per_page,
				signal,
			};

			let response;
			if (status.value) {
				response = await getTasksByStatus(status.value, params);
			} else if (
				(simpleMode.value && stateFilter.value !== 'all') ||
				activeStatusIds.value.length ||
				activePriorities.value.length ||
				prioritySort.value
			) {
				const everything = await getTasks({
					params: params.params,
					page: 1,
					per_page: ALL_TASKS_PER_PAGE,
					signal,
				});
				const byStatus = simpleMode.value
					? filterTasksByState(
							everything.data,
							stateFilter.value,
							workspaceStatuses.value,
						)
					: filterTasksByStatusIds(everything.data, activeStatusIds.value);
				const byPriority = byStatus.filter((task) =>
					matchesPriorityFilter(task, activePriorities.value),
				);
				const matching = prioritySort.value
					? sortByPriority(byPriority)
					: byPriority;
				const paged = paginateLocally(
					matching,
					pagination.value.current_page,
					pagination.value.per_page,
				);
				const meta: PaginationMeta & { total_seconds?: number } = {
					...paged.meta,
					total_seconds: matching.reduce(
						(sum, task) => sum + (task.common_time || 0),
						0,
					),
				};
				response = { data: paged.data, meta };
			} else {
				response = await getTasks(params);
			}

			if (signal.aborted || !requests.isCurrent(request)) return;
			tasks.value = response.data;
			pagination.value = response.meta;
			hasLoadedTasks.value = true;
			setLoadingActions(tasks.value);
			shownSnapshot.value = { key: snapshotKey, saveable };
			if (saveable) saveListSnapshot(snapshotKey);

			const baseTitle = pageTitle.value;
			store.commit('setMetaTitle', `${baseTitle} (${pagination.value.total})`);
		} catch (e) {
			if (isAbortError(e) || signal.aborted || !requests.isCurrent(request))
				return;
			reportApiError('TasksListPage.loadTasks', e);
			errorMessage.value = formatApiError(e, t('board.tasksList.loadFailed'));
			errorLoading.value = true;
		} finally {
			if (requests.isCurrent(request)) isLoading.value = false;
		}
	}

	function handlePageChange(page: number) {
		pagination.value.current_page = page;
		updateRouteQuery();
	}

	function handlePerPageChange(perPage: number) {
		pagination.value.per_page = perPage;
		pagination.value.current_page = 1; // Reset to first page when changing items per page
		updateRouteQuery();
	}

	function updateRouteQuery() {
		router.push({
			query: {
				...route.query,
				page: pagination.value.current_page,
				per_page: pagination.value.per_page,
				...(status.value
					? { sort: sortColumn.value, direction: sortDirection.value }
					: {}),
			},
		});
	}

	function changeSort() {
		pagination.value.current_page = 1;
		updateRouteQuery();
	}

	function toggleSortDirection() {
		sortDirection.value = sortDirection.value === 'asc' ? 'desc' : 'asc';
		changeSort();
	}

	async function resetFilters() {
		if (activePriorities.value.length || onlyBlocked.value)
			await updatePriorityQuery([], prioritySort.value, false);
		selectedCategory.value = null;
		if (selectedStatusIds.value.length) selectedStatusIds.value = [];
	}

	function updatePriorityQuery(
		levels: readonly string[],
		sort: boolean,
		blocked: boolean = onlyBlocked.value,
	) {
		const query: LocationQueryRaw = { ...route.query };
		delete query.page;
		delete query.priority;
		delete query.priority_sort;
		delete query.blocked;
		const priority = serializePriorityFilter(levels);
		if (priority) query.priority = priority;
		if (sort) query.priority_sort = '1';
		if (blocked) query.blocked = '1';
		return router.push({ query });
	}

	function togglePriority(level: TaskPriority) {
		updatePriorityQuery(
			activePriorities.value.includes(level)
				? activePriorities.value.filter((value) => value !== level)
				: [...activePriorities.value, level],
			prioritySort.value,
		);
	}

	function toggleStatus(id: number) {
		selectedStatusIds.value = selectedStatusIds.value.includes(id)
			? selectedStatusIds.value.filter((x) => x !== id)
			: [...selectedStatusIds.value, id];
	}

	const hasStatusFilter = computed(() => activeStatusIds.value.length > 0);
	const showFiltersDialog = computed(
		() =>
			showSurface('categories.list-filter') ||
			statusFilterOptions.value.length > 0 ||
			isActiveList.value,
	);

	const hasActiveSearch = computed(
		() =>
			!!searchText.value ||
			hasStatusFilter.value ||
			activePriorities.value.length > 0 ||
			onlyBlocked.value ||
			(selectedCategory.value !== null && selectedCategory.value !== -1),
	);

	function clearSearch() {
		searchText.value = null;
		resetFilters();
	}

	async function askArchiveDone() {
		try {
			const everything = await getTasks({
				params: {},
				page: 1,
				per_page: ALL_TASKS_PER_PAGE,
			});
			const ids = filterTasksByState(
				everything.data,
				'done',
				workspaceStatuses.value,
			).map((task) => task.id as number);
			if (!ids.length) {
				toast({ title: t('board.tasksList.noDoneToArchive') });
				return;
			}
			archiveDoneIds.value = ids;
		} catch (e) {
			console.error(e);
			toast({
				title: t('board.tasksList.loadDoneFailed'),
				variant: 'destructive',
			});
		}
	}

	async function confirmArchiveDone() {
		const ids = archiveDoneIds.value;
		const archivedId = archiveStatusId.value;
		archiveDoneIds.value = null;
		if (!ids || archivedId === null) return;
		try {
			await updateStatusOfTasks(ids, archivedId);
			await loadTasks();
			toast({
				title: t('board.tasksList.archivedCount', { n: ids.length }),
			});
		} catch (e) {
			console.error(e);
			toast({
				title: t('board.tasksList.archiveFailed'),
				variant: 'destructive',
			});
		}
	}

	function openCreateTaskModal() {
		store.commit('setShowCreatingTaskModal');
	}

	// Ids this page already counted as deleted: an own delete arrives twice (the local
	// store event, then the realtime echo) and the echo must not lower the total again.
	const deletedHereIds = new Set<number>();

	function updateSingleTaskInList(updatedTask: Task) {
		const known = tasks.value.some((x) => x.id === updatedTask.id);
		const result = upsertTaskInList(tasks.value as any[], updatedTask as any, {
			accepts: () =>
				known ? matchesKnownFilters(updatedTask) : canInsertTask(updatedTask),
			firstPage: pagination.value.current_page === 1,
		});
		if (prioritySort.value && (result === 'updated' || result === 'inserted'))
			tasks.value = sortByPriority(tasks.value);
		if (result === 'inserted') {
			pagination.value.total++;
			deletedHereIds.delete(updatedTask.id as number);
		}
		if (result === 'removed')
			pagination.value.total = Math.max(0, pagination.value.total - 1);
	}

	// A deleted task counts against the total when it was on this page OR would have
	// been listed on another page (same rule as inserting one), so the total does not
	// drift on realtime deletes of tasks outside the current page.
	function removeTaskFromList_(deleted: Task | number) {
		const taskId = typeof deleted === 'number' ? deleted : deleted.id;
		const removed = removeTaskFromList(tasks.value as any[], taskId as number);
		const offPageMatch =
			typeof deleted !== 'number' &&
			!removed &&
			!deletedHereIds.has(taskId as number) &&
			canInsertTask(deleted);
		if (removed || offPageMatch) {
			deletedHereIds.add(taskId as number);
			pagination.value.total = Math.max(0, pagination.value.total - 1);
		}
		if (offPageMatch)
			loadedPageSeconds.value += Number((deleted as Task).common_time) || 0;
	}
</script>

<template>
	<BaseLayout :title="pageTitle">
		<template v-if="isDesktop" #header-actions>
			<Button variant="outline" size="sm" @click="showDaySummary = true">
				{{ $t('board.tasksList.daySummary') }}
			</Button>
			<DaySummaryModal v-if="showDaySummary" @close="showDaySummary = false" />
		</template>
		<template #action>
			<div class="flex flex-col gap-2">
				<div class="flex w-full flex-wrap items-center gap-3 py-2">
					<WorkspaceUsers :users="workspaceUsers" :workspace-id="workspaceId" />
					<RemoveSampleTasksButton :tasks="tasks" @removed="loadTasks" />
				</div>
				<div class="flex flex-col gap-3">
					<transition name="fade">
						<div
							v-if="summaryTime && status === 'done'"
							class="grid w-full grid-cols-2 gap-3 rounded-card border border-line bg-surface px-4 py-3 sm:grid-cols-4"
						>
							<div
								class="flex flex-col items-center justify-center text-center"
							>
								<div
									class="text-2xs font-bold tracking-wide text-ink-subtle uppercase"
								>
									{{ $t('board.tasksList.totalTime') }}
								</div>
								<div class="text-xl font-semibold text-ink tabular-nums">
									{{ summaryTime }}
								</div>
							</div>
							<div
								class="flex flex-col items-center justify-center text-center"
							>
								<div
									class="text-2xs font-bold tracking-wide text-ink-subtle uppercase"
								>
									{{ $t('board.tasksList.workingDays') }}
								</div>
								<div class="text-xl font-semibold text-status-done-fg">
									{{ timeStats.workingDays }}
								</div>
								<div class="text-2xs text-ink-subtle">
									{{ $t('board.tasksList.perDay') }}
								</div>
							</div>
							<div
								class="flex flex-col items-center justify-center text-center"
							>
								<div
									class="text-2xs font-bold tracking-wide text-ink-subtle uppercase"
								>
									{{ $t('board.tasksList.workingMonths') }}
								</div>
								<div class="text-xl font-semibold text-status-testing-fg">
									{{ timeStats.workingMonths }}
								</div>
								<div class="text-2xs text-ink-subtle">
									{{ $t('board.tasksList.perMonth') }}
								</div>
							</div>
							<div
								class="flex flex-col items-center justify-center text-center"
							>
								<div
									class="text-2xs font-bold tracking-wide text-ink-subtle uppercase"
								>
									{{ $t('board.tasksList.workingYears') }}
								</div>
								<div class="text-xl font-semibold text-status-progress-fg">
									{{ timeStats.workingYears }}
								</div>
								<div class="text-2xs text-ink-subtle">
									{{ $t('board.tasksList.perYear') }}
								</div>
							</div>
							<div
								v-if="formattedTotalOvertime"
								class="col-span-2 flex flex-col items-center justify-center text-center sm:col-span-4"
							>
								<div
									class="text-2xs font-bold tracking-wide text-ink-subtle uppercase"
								>
									{{ $t('board.tasksList.overtime') }}
								</div>
								<div class="text-xl font-semibold text-status-fix-fg">
									+{{ formattedTotalOvertime }}
								</div>
							</div>
						</div>
						<div
							v-else-if="summaryTime"
							class="w-full shrink-0 text-center text-2xl font-semibold text-ink tabular-nums sm:text-3xl"
						>
							<span
								v-if="hasLoadedTasks"
								class="whitespace-nowrap text-ink-subtle"
								>{{ taskCountLabel }} ·</span
							>
							{{ summaryTime }}
							<span
								v-if="formattedTotalOvertime"
								class="ml-2 text-status-fix-fg"
								:title="$t('board.tasksList.totalOvertime')"
							>
								+{{ formattedTotalOvertime }}
							</span>
						</div>
					</transition>

					<div
						v-if="simpleMode && isActiveList"
						class="flex w-full items-center justify-between gap-2"
					>
						<div
							class="flex shrink-0 overflow-hidden rounded-pill border border-line bg-surface"
							role="group"
							:aria-label="$t('board.tasksList.showTasks')"
						>
							<button
								v-for="option in STATE_FILTERS"
								:key="option.value"
								type="button"
								class="h-9 px-3 text-sm transition-colors"
								:class="
									stateFilter === option.value
										? 'bg-surface-sunken font-medium text-ink'
										: 'text-ink-subtle hover:text-ink'
								"
								:aria-pressed="stateFilter === option.value"
								@click="stateFilter = option.value"
							>
								{{ $t(option.labelKey) }}
							</button>
						</div>
						<button
							v-if="archiveStatusId !== null"
							type="button"
							class="h-9 shrink-0 rounded-pill border border-line bg-surface px-3 text-sm text-ink-subtle transition-colors hover:text-ink"
							@click="askArchiveDone"
						>
							{{ $t('board.tasksList.archiveDone') }}
						</button>
					</div>

					<div class="flex w-full items-center justify-end gap-2">
						<div class="relative flex-1">
							<input
								v-model="searchText"
								:placeholder="$t('board.tasksList.searchPlaceholder')"
								:aria-label="$t('board.tasksList.searchLabel')"
								type="search"
								class="h-9 w-full rounded-pill border border-line bg-surface pr-3 pl-4 text-sm text-ink outline-hidden placeholder:text-ink-subtle focus:border-line-strong"
							/>
						</div>

						<div v-if="status" class="flex shrink-0 items-center gap-2">
							<select
								v-model="sortColumn"
								@change="changeSort"
								:title="$t('board.tasksList.sortByDate')"
								class="h-9 rounded-pill border border-line bg-surface pr-7 pl-3 text-sm text-ink outline-hidden"
							>
								<option
									v-for="field in SORT_FIELDS"
									:key="field.value"
									:value="field.value"
								>
									{{ $t(field.labelKey) }}
								</option>
							</select>
							<button
								@click="toggleSortDirection"
								type="button"
								:title="
									sortDirection === 'desc'
										? $t('board.tasksList.newestFirst')
										: $t('board.tasksList.oldestFirst')
								"
								class="flex h-9 w-9 shrink-0 items-center justify-center rounded-pill border border-line bg-surface text-ink-subtle transition-colors hover:text-ink"
							>
								<ArrowDownWideNarrowIcon
									v-if="sortDirection === 'desc'"
									class="h-4 w-4"
								/>
								<ArrowUpWideNarrowIcon v-else class="h-4 w-4" />
							</button>
						</div>

						<Dialog v-if="showFiltersDialog">
							<DialogTrigger as-child>
								<button
									@click="showCategorySelect = !showCategorySelect"
									type="button"
									:title="$t('board.tasksList.filtersTitle')"
									class="flex h-9 w-9 shrink-0 items-center justify-center rounded-pill border bg-surface text-ink-subtle transition-colors hover:text-ink"
									:class="[
										(selectedCategory && selectedCategory !== -1) ||
										hasStatusFilter ||
										activePriorities.length ||
										prioritySort
											? 'border-brand text-brand'
											: 'border-line',
									]"
								>
									<SlidersHorizontalIcon class="h-4 w-4" />
								</button>
							</DialogTrigger>

							<DialogContent
								class="rounded-card border border-line bg-surface text-ink sm:max-w-[425px]"
							>
								<DialogHeader>
									<DialogTitle>{{
										$t('board.tasksList.filtersDialogTitle')
									}}</DialogTitle>
								</DialogHeader>

								<CategoriesCombobox
									v-if="showSurface('categories.list-filter')"
									:categories="categories"
									v-model="selectedCategory"
									class="!w-full"
								/>
								<div
									v-if="statusFilterOptions.length"
									class="flex flex-col gap-2"
								>
									<span class="text-sm font-medium text-ink">{{
										$t('board.tasksList.status')
									}}</span>
									<div
										class="flex flex-wrap gap-2"
										role="group"
										:aria-label="$t('board.tasksList.status')"
									>
										<button
											v-for="option in statusFilterOptions"
											:key="option.id"
											type="button"
											class="h-8 rounded-pill border px-3 text-sm transition-colors"
											:class="
												selectedStatusIds.includes(Number(option.id))
													? 'border-brand bg-surface-sunken font-medium text-brand'
													: 'border-line text-ink-subtle hover:text-ink'
											"
											:aria-pressed="
												selectedStatusIds.includes(Number(option.id))
											"
											@click="toggleStatus(Number(option.id))"
										>
											{{ formatStatusName(option.name) }}
										</button>
									</div>
								</div>
								<div v-if="isActiveList" class="flex flex-col gap-2">
									<span class="text-sm font-medium text-ink">{{
										$t('board.tasksList.priority')
									}}</span>
									<div
										class="flex flex-wrap gap-2"
										role="group"
										:aria-label="$t('board.tasksList.priority')"
									>
										<button
											v-for="option in PRIORITIES"
											:key="option.value"
											type="button"
											class="h-8 rounded-pill border px-3 text-sm transition-colors"
											:class="
												activePriorities.includes(option.value)
													? 'border-brand bg-surface-sunken font-medium text-brand'
													: 'border-line text-ink-subtle hover:text-ink'
											"
											:aria-pressed="activePriorities.includes(option.value)"
											@click="togglePriority(option.value)"
										>
											{{ $t(option.labelKey) }}
										</button>
									</div>
									<label
										class="flex cursor-pointer items-center gap-2 text-sm text-ink"
									>
										<input
											type="checkbox"
											class="h-4 w-4 cursor-pointer rounded"
											:checked="prioritySort"
											@change="
												updatePriorityQuery(activePriorities, !prioritySort)
											"
										/>
										{{ $t('board.tasksList.sortByPriority') }}
									</label>
									<label
										v-if="showBlockedFilter"
										class="flex cursor-pointer items-center gap-2 text-sm text-ink"
									>
										<input
											type="checkbox"
											name="only_blocked"
											class="h-4 w-4 cursor-pointer rounded"
											:checked="onlyBlocked"
											@change="
												updatePriorityQuery(
													activePriorities,
													prioritySort,
													!onlyBlocked,
												)
											"
										/>
										{{ $t('general.filtersBoard.onlyBlocked') }}
									</label>
								</div>
								<DialogFooter>
									<Button variant="outline" @click="resetFilters">
										{{ $t('board.tasksList.reset') }}
									</Button>
								</DialogFooter>
							</DialogContent>
						</Dialog>

						<button
							@click="selectableTasks = !selectableTasks"
							type="button"
							:title="$t('board.tasksList.selectionMode')"
							data-tour="list.select"
							class="flex h-9 w-9 shrink-0 items-center justify-center rounded-pill border bg-surface text-ink-subtle transition-colors hover:text-ink"
							:class="[
								selectableTasks ? 'border-brand text-brand' : 'border-line',
							]"
						>
							<SquareDashedMousePointerIcon class="h-4 w-4" />
						</button>
					</div>
				</div>
			</div>
		</template>

		<template #body>
			<div class="min-h-96" :aria-busy="isLoading">
				<div
					v-if="isLoading && hasLoadedTasks && !errorLoading"
					class="flex min-h-6 items-center text-sm text-ink-muted"
					role="status"
				>
					<span>{{ $t('board.tasksList.updating') }}</span>
				</div>
				<div
					v-if="errorLoading"
					role="alert"
					class="my-3 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-destructive/30 bg-destructive/5 px-4 py-3 text-sm text-ink dark:border-destructive/40 dark:bg-destructive/10"
				>
					<div class="flex items-center gap-2.5">
						<AlertTriangle
							class="h-4 w-4 shrink-0 text-destructive"
							aria-hidden="true"
						/>
						<span>{{ errorMessage || $t('board.tasksList.loadFailed') }}</span>
					</div>
					<Button
						variant="outline"
						size="sm"
						@click="retryList"
						:disabled="isLoading"
						>{{ $t('common.actions.retry') }}</Button
					>
				</div>
				<tasks-list-component
					v-if="tasks && tasks.length > 0"
					:tasks="tasks"
					:status="status"
					:is-loading-actions="isLoadingActions"
					:has-selectable="selectableTasks"
					:pagination="pagination"
					@reload-tasks="reloadTasks"
					@page-change="handlePageChange"
					@per-page-change="handlePerPageChange"
					ref="tasksListComponent"
				/>

				<div
					v-else-if="(!isLoading || showsCurrentQuery) && !errorLoading"
					class=""
				>
					<EmptyState
						v-if="hasActiveSearch"
						:title="$t('board.tasksList.noMatches')"
						:action="{
							label: $t('board.tasksList.clearFilters'),
							onClick: clearSearch,
						}"
					/>
					<EmptyState
						v-else
						:description="$t('board.tasksList.createFirst')"
						:action="{
							label: $t('board.tasksList.createTask'),
							onClick: openCreateTaskModal,
						}"
					/>

					<confetti v-if="hasAbilityToShowConfetti" />
				</div>

				<div
					v-if="isLoading && !hasLoadedTasks && !errorLoading"
					class="space-y-2 mt-6 px-2"
					aria-hidden="true"
				>
					<Skeleton class="h-28 w-full" />
					<Skeleton class="h-28 w-full" />
					<Skeleton class="h-28 w-full" />
				</div>
			</div>
		</template>
	</BaseLayout>

	<Confirm
		v-if="archiveDoneIds"
		:title="$t('board.tasksList.archiveDialogTitle')"
		:body="$t('board.tasksList.archiveDialogBody', archiveDoneIds.length)"
		@onCancel="archiveDoneIds = null"
		@onOk="confirmArchiveDone"
	/>
</template>
