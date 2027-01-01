<template>
	<div
		v-if="isDesktop && rightDrawer.open"
		data-testid="right-context-drawer-host"
		class="sticky top-[var(--titlebar-h,0px)] z-20 flex h-[calc(100vh-var(--titlebar-h,0px)-var(--statusbar-h,0px))] shrink-0"
		@keydown.esc.stop="closeRightDrawer"
	>
		<div
			role="separator"
			aria-orientation="vertical"
			:aria-label="$t('desktop.rightDrawer.resize')"
			:aria-valuemin="RIGHT_DRAWER_MIN_WIDTH"
			:aria-valuemax="RIGHT_DRAWER_MAX_WIDTH"
			:aria-valuenow="rightDrawer.width"
			tabindex="0"
			data-testid="right-drawer-resize-handle"
			class="group relative z-10 -mx-1 w-2 shrink-0 cursor-col-resize select-none focus-visible:outline-hidden"
			:class="dragging && 'bg-brand/20'"
			@pointerdown="onPointerDown"
			@dblclick="resetRightDrawerWidth"
			@keydown="onHandleKeydown"
		>
			<span
				aria-hidden="true"
				class="pointer-events-none absolute inset-y-0 left-1/2 w-px -translate-x-1/2 transition-colors group-hover:bg-brand/60 group-focus-visible:bg-brand"
				:class="dragging ? 'bg-brand' : 'bg-transparent'"
			/>
		</div>

		<aside
			data-testid="right-context-drawer"
			:aria-label="$t('desktop.rightDrawer.title')"
			class="flex h-full min-h-0 shrink-0 flex-col overflow-hidden border-l border-border bg-sidebar text-sidebar-foreground"
			:style="{ width: `${rightDrawer.width}px` }"
		>
			<header
				class="flex shrink-0 items-center justify-between gap-2 border-b border-border px-2.5 py-2"
			>
				<div
					role="tablist"
					:aria-label="$t('desktop.rightDrawer.title')"
					class="flex min-w-0 flex-1 items-center gap-1"
				>
					<button
						v-for="tab in tabs"
						:key="tab.key"
						type="button"
						role="tab"
						:data-testid="`right-drawer-tab-${tab.key}`"
						:aria-selected="
							rightDrawer.activeTab === tab.key ? 'true' : 'false'
						"
						class="inline-flex min-w-0 items-center gap-1.5 rounded-md px-2 py-1 text-xs font-medium transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
						:class="
							rightDrawer.activeTab === tab.key
								? 'bg-sidebar-accent text-ink'
								: 'text-ink-muted'
						"
						@click="setRightDrawerTab(tab.key)"
					>
						<component
							:is="tab.icon"
							class="h-3.5 w-3.5 shrink-0"
							aria-hidden="true"
						/>
						<span class="truncate">{{ tab.label }}</span>
						<span
							v-if="tab.badge > 0"
							class="inline-flex h-4 min-w-4 items-center justify-center rounded-full bg-red-500 px-1 text-[10px] leading-none font-bold text-white tabular-nums"
						>
							{{ tab.badge }}
						</span>
					</button>
				</div>
				<button
					type="button"
					data-testid="right-drawer-close"
					:aria-label="$t('desktop.rightDrawer.close')"
					:title="$t('desktop.rightDrawer.close')"
					class="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
					@click="closeRightDrawer"
				>
					<X class="h-4 w-4" aria-hidden="true" />
				</button>
			</header>

			<div class="flex min-h-0 flex-1 flex-col overflow-y-auto p-3">
				<section
					v-if="rightDrawer.activeTab === 'decisions'"
					data-testid="right-drawer-panel-decisions"
					class="flex min-h-0 flex-1 flex-col gap-2"
				>
					<div
						v-if="!decisionsSupported"
						data-testid="right-drawer-decisions-unavailable"
						class="rounded-lg border border-border bg-background/50 p-3 text-xs text-ink-muted"
					>
						{{ $t('desktop.rightDrawer.decisions.unavailable') }}
					</div>
					<template v-else>
						<div class="flex items-center justify-between gap-2">
							<span class="text-xs font-medium text-ink-muted">
								{{ $t('desktop.rightDrawer.tabs.decisions') }}
							</span>
							<button
								type="button"
								data-testid="right-drawer-open-decisions"
								class="inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink"
								@click="openFullDecisions()"
							>
								<span>{{ $t('desktop.rightDrawer.decisions.openFull') }}</span>
								<ExternalLink class="h-3 w-3" aria-hidden="true" />
							</button>
						</div>

						<p
							v-if="decisionsLoading"
							data-testid="right-drawer-decisions-loading"
							class="py-6 text-center text-xs text-ink-muted"
						>
							{{ $t('desktop.rightDrawer.decisions.loading') }}
						</p>
						<div
							v-else-if="decisionsError"
							data-testid="right-drawer-decisions-error"
							class="flex flex-col items-center gap-2 rounded-lg border border-border bg-background/50 p-4 text-center text-xs text-ink-muted"
						>
							<span>{{ $t('desktop.rightDrawer.decisions.error') }}</span>
							<button
								type="button"
								class="rounded-md border border-border px-2.5 py-1 text-xs font-medium text-ink hover:bg-sidebar-accent"
								@click="loadDecisions"
							>
								{{ $t('desktop.rightDrawer.decisions.retry') }}
							</button>
						</div>
						<p
							v-else-if="!openDecisionCards.length"
							data-testid="right-drawer-decisions-empty"
							class="py-6 text-center text-xs text-ink-muted"
						>
							{{ $t('desktop.rightDrawer.decisions.empty') }}
						</p>
						<ul v-else class="flex flex-col gap-2">
							<li
								v-for="card in openDecisionCards"
								:key="card.id"
								data-testid="right-drawer-decision-card"
							>
								<button
									type="button"
									class="flex w-full flex-col gap-1 rounded-lg border border-border bg-background/70 p-2.5 text-left transition-colors hover:border-brand/50 hover:bg-sidebar-accent/60 focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
									@click="openFullDecisions(card.id)"
								>
									<div class="flex items-center justify-between gap-2">
										<span class="truncate text-xs font-semibold text-ink">
											{{ card.title }}
										</span>
										<span
											class="shrink-0 rounded bg-muted px-1.5 py-0.5 text-[10px] font-medium text-ink-muted uppercase"
										>
											{{ card.priority }}
										</span>
									</div>
									<p
										v-if="card.question"
										class="line-clamp-2 text-xs text-ink-muted"
									>
										{{ card.question }}
									</p>
									<span
										v-if="card.source?.agent"
										class="truncate text-[11px] text-ink-subtle"
									>
										{{ card.source.agent }}
									</span>
								</button>
							</li>
						</ul>
					</template>
				</section>

				<section
					v-else-if="rightDrawer.activeTab === 'task'"
					data-testid="right-drawer-panel-task"
					class="flex min-h-0 flex-1 flex-col gap-3"
				>
					<template v-if="activeTasks.length">
						<div class="text-xs font-medium text-ink-muted">
							{{ $t('desktop.rightDrawer.task.activeTimers') }}
						</div>
						<ul class="flex flex-col gap-2">
							<li
								v-for="task in activeTasks"
								:key="`${task.workspace_id}:${task.id}`"
								data-testid="right-drawer-active-task"
								class="flex flex-col gap-2 rounded-lg border border-border bg-background/70 p-2.5"
							>
								<div class="flex items-start justify-between gap-2">
									<span class="min-w-0 flex-1 text-xs font-semibold text-ink">
										{{ task.title || `#${task.id}` }}
									</span>
									<span
										class="shrink-0 font-mono text-xs font-semibold text-emerald-500 tabular-nums"
									>
										{{ formatElapsed(taskElapsed(task, now)) }}
									</span>
								</div>
								<div class="flex items-center gap-1.5">
									<button
										type="button"
										data-testid="right-drawer-open-task"
										class="inline-flex flex-1 items-center justify-center gap-1 rounded-md border border-border px-2 py-1 text-xs font-medium text-ink transition-colors hover:bg-sidebar-accent"
										@click="openTask(task)"
									>
										<ExternalLink class="h-3 w-3" aria-hidden="true" />
										<span>{{ $t('desktop.rightDrawer.task.openTask') }}</span>
									</button>
									<button
										type="button"
										data-testid="right-drawer-stop-task"
										class="inline-flex items-center justify-center gap-1 rounded-md border border-border px-2 py-1 text-xs font-medium text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink"
										:title="$t('desktop.rightDrawer.task.stopTimer')"
										:aria-label="$t('desktop.rightDrawer.task.stopTimer')"
										@click="stopTask(task)"
									>
										<Square class="h-3 w-3" aria-hidden="true" />
									</button>
								</div>
							</li>
						</ul>
					</template>
					<div
						v-else
						data-testid="right-drawer-task-empty"
						class="flex flex-col items-center gap-2 rounded-lg border border-dashed border-border p-4 text-center"
					>
						<ClipboardList class="h-5 w-5 text-ink-muted" aria-hidden="true" />
						<p class="text-xs font-medium text-ink">
							{{ $t('desktop.rightDrawer.task.empty') }}
						</p>
						<p class="text-xs text-ink-muted">
							{{ $t('desktop.rightDrawer.task.emptyHint') }}
						</p>
						<button
							type="button"
							data-testid="right-drawer-go-to-tasks"
							class="mt-1 rounded-md border border-border px-2.5 py-1 text-xs font-medium text-ink transition-colors hover:bg-sidebar-accent"
							@click="goToTasks"
						>
							{{ $t('desktop.rightDrawer.task.goToTasks') }}
						</button>
					</div>
				</section>

				<section
					v-else
					data-testid="right-drawer-panel-notes"
					class="flex min-h-0 flex-1 flex-col gap-2"
				>
					<div
						class="flex items-center justify-between gap-2 text-xs text-ink-muted"
					>
						<span class="truncate">
							{{
								workspaceName
									? $t('desktop.rightDrawer.notes.savedLocally', {
											workspace: workspaceName,
										})
									: $t('desktop.rightDrawer.notes.savedLocallyDefault')
							}}
						</span>
						<button
							v-if="notes.length"
							type="button"
							data-testid="right-drawer-notes-clear"
							class="shrink-0 rounded px-1.5 py-0.5 text-xs text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink"
							@click="clearNotes"
						>
							{{ $t('desktop.rightDrawer.notes.clear') }}
						</button>
					</div>
					<textarea
						v-model="notes"
						data-selectable
						data-testid="right-drawer-notes-input"
						:placeholder="$t('desktop.rightDrawer.notes.placeholder')"
						class="min-h-[220px] flex-1 resize-none rounded-lg border border-border bg-background/70 p-2.5 text-xs leading-relaxed text-ink outline-hidden focus:border-brand/60"
					/>
					<div class="text-right text-[11px] text-ink-subtle tabular-nums">
						{{ $t('desktop.rightDrawer.notes.chars', { count: notes.length }) }}
					</div>
				</section>
			</div>
		</aside>
	</div>
</template>

<script setup lang="ts">
	import { stopTaskTimeCounter } from '@/actions/tmgr/tasks';
	import {
		activeScreen,
		pendingDecisionFocusId,
		pendingDecisions,
	} from '@/components/desktop/rail/activeScreen';
	import {
		railRoute,
		writeLastScreen,
	} from '@/components/desktop/rail/railState';
	import { showScreen } from '@/components/desktop/rail/screenCommands';
	import {
		closeRightDrawer,
		readQuickNotes,
		resetRightDrawerWidth,
		RIGHT_DRAWER_MAX_WIDTH,
		RIGHT_DRAWER_MIN_WIDTH,
		rightDrawer,
		setRightDrawerTab,
		setRightDrawerWidth,
		writeQuickNotes,
		type RightDrawerTab,
	} from '@/components/desktop/rightDrawerState';
	import type { CardView } from '@/decisions/types';
	import { t } from '@/i18n';
	import router from '@/router';
	import store from '@/store';
	import {
		formatElapsed,
		taskElapsed,
		type TimerTask,
	} from '@/utils/activeTimers';
	import { desktopPlatform, isDesktopApp } from '@/utils/desktop';
	import { openTimerTask } from '@/utils/openTaskInWorkspace';
	import {
		ClipboardCheck,
		ClipboardList,
		ExternalLink,
		Square,
		StickyNote,
		X,
	} from 'lucide-vue-next';
	import { computed, onBeforeUnmount, ref, watch, type Component } from 'vue';

	const KEYBOARD_STEP = 16;

	const props = withDefaults(
		defineProps<{
			activeTasks?: TimerTask[];
			workspaceId?: string | number | null;
			workspaceCode?: string | null;
			workspaceName?: string | null;
		}>(),
		{
			activeTasks: () => [],
			workspaceId: null,
			workspaceCode: null,
			workspaceName: null,
		},
	);

	const isDesktop = isDesktopApp();
	const decisionsSupported = computed(() => desktopPlatform() !== 'windows');

	const tabs = computed<
		Array<{
			key: RightDrawerTab;
			label: string;
			icon: Component;
			badge: number;
		}>
	>(() => [
		{
			key: 'decisions',
			label: t('desktop.rightDrawer.tabs.decisions'),
			icon: ClipboardCheck,
			badge: decisionsSupported.value ? pendingDecisions.value : 0,
		},
		{
			key: 'task',
			label: t('desktop.rightDrawer.tabs.task'),
			icon: ClipboardList,
			badge: props.activeTasks.length,
		},
		{
			key: 'notes',
			label: t('desktop.rightDrawer.tabs.notes'),
			icon: StickyNote,
			badge: 0,
		},
	]);

	// Resize handle (left edge: dragging left increases width)
	const dragging = ref(false);
	let startX = 0;
	let startWidth = RIGHT_DRAWER_MIN_WIDTH;

	const stopDrag = () => {
		if (!dragging.value) return;
		dragging.value = false;
		window.removeEventListener('pointermove', onPointerMove);
		window.removeEventListener('pointerup', onPointerUp);
		window.removeEventListener('pointercancel', onPointerUp);
		setRightDrawerWidth(rightDrawer.width, true);
	};

	const onPointerMove = (event: PointerEvent) => {
		if (!dragging.value) return;
		setRightDrawerWidth(startWidth + (startX - event.clientX), false);
	};

	const onPointerUp = () => {
		stopDrag();
	};

	const onPointerDown = (event: PointerEvent) => {
		if (event.button !== 0) return;
		event.preventDefault();
		startX = event.clientX;
		startWidth = rightDrawer.width;
		dragging.value = true;
		window.addEventListener('pointermove', onPointerMove);
		window.addEventListener('pointerup', onPointerUp);
		window.addEventListener('pointercancel', onPointerUp);
	};

	const onHandleKeydown = (event: KeyboardEvent) => {
		if (event.key === 'ArrowLeft') {
			event.preventDefault();
			setRightDrawerWidth(rightDrawer.width + KEYBOARD_STEP, true);
		} else if (event.key === 'ArrowRight') {
			event.preventDefault();
			setRightDrawerWidth(rightDrawer.width - KEYBOARD_STEP, true);
		} else if (event.key === 'Home') {
			event.preventDefault();
			setRightDrawerWidth(RIGHT_DRAWER_MIN_WIDTH, true);
		} else if (event.key === 'End') {
			event.preventDefault();
			setRightDrawerWidth(RIGHT_DRAWER_MAX_WIDTH, true);
		} else if (event.key === 'Enter') {
			event.preventDefault();
			resetRightDrawerWidth();
		}
	};

	// Decisions tab (lazy-loaded only when open & on Decisions tab)
	const decisionCards = ref<CardView[]>([]);
	const decisionsLoading = ref(false);
	const decisionsError = ref(false);
	let stopDecisionsListener: (() => void) | null = null;
	let decisionsRequest = 0;

	const openDecisionCards = computed(() =>
		decisionCards.value.filter(
			(card) => card.state === 'open' || card.state === 'deferred',
		),
	);

	const loadDecisions = async () => {
		if (!isDesktop || !decisionsSupported.value) return;
		const req = ++decisionsRequest;
		decisionsLoading.value = true;
		decisionsError.value = false;
		try {
			const { decisionsList } = await import('@/decisions/api');
			const list = await decisionsList();
			if (req === decisionsRequest) {
				decisionCards.value = Array.isArray(list) ? list : [];
			}
		} catch {
			if (req === decisionsRequest) decisionsError.value = true;
		} finally {
			if (req === decisionsRequest) decisionsLoading.value = false;
		}
	};

	let unmounted = false;

	const detachDecisionsListener = () => {
		if (stopDecisionsListener) {
			stopDecisionsListener();
			stopDecisionsListener = null;
		}
	};

	watch(
		() =>
			isDesktop &&
			rightDrawer.open &&
			rightDrawer.activeTab === 'decisions' &&
			decisionsSupported.value,
		(active) => {
			if (!active) {
				detachDecisionsListener();
				return;
			}
			void loadDecisions();
			void (async () => {
				try {
					const { onDecisionsChanged } = await import('@/decisions/api');
					const unlisten = await onDecisionsChanged(() => {
						void loadDecisions();
					});
					if (
						!unmounted &&
						rightDrawer.open &&
						rightDrawer.activeTab === 'decisions' &&
						decisionsSupported.value
					) {
						detachDecisionsListener();
						stopDecisionsListener = unlisten;
					} else {
						unlisten();
					}
				} catch {
					return;
				}
			})();
		},
		{ immediate: true },
	);

	const openFullDecisions = (cardId?: string) => {
		if (cardId) pendingDecisionFocusId.value = cardId;
		writeLastScreen('decisions');
		void showScreen('decisions');
	};

	// Task tab live timer ticker (only runs while open on Task tab with active tasks)
	const now = ref(Math.floor(Date.now() / 1000));
	let ticker: ReturnType<typeof setInterval> | null = null;

	const stopTicker = () => {
		if (ticker !== null) {
			clearInterval(ticker);
			ticker = null;
		}
	};

	watch(
		() =>
			isDesktop &&
			rightDrawer.open &&
			rightDrawer.activeTab === 'task' &&
			props.activeTasks.length > 0,
		(active) => {
			stopTicker();
			if (!active) return;
			now.value = Math.floor(Date.now() / 1000);
			ticker = setInterval(() => {
				now.value = Math.floor(Date.now() / 1000);
			}, 1000);
		},
		{ immediate: true },
	);

	const openTask = (task: TimerTask) =>
		openTimerTask(
			task,
			store,
			router,
			router.currentRoute?.value,
			activeScreen.value,
		);

	const stopTask = async (task: TimerTask) => {
		await stopTaskTimeCounter(
			Number(task.id),
			task.workspace_id != null ? Number(task.workspace_id) : null,
		);
		store.commit('incrementReloadActiveTasksKey');
	};

	const goToTasks = async () => {
		const path = railRoute('tasks', props.workspaceCode);
		if (path) {
			await router.push(path).catch(() => {});
		}
		writeLastScreen('tasks');
		await showScreen('tasks');
	};

	// Quick Notes (persisted per workspace in localStorage)
	const notes = ref(readQuickNotes(props.workspaceId));

	watch(
		() => props.workspaceId,
		(nextId) => {
			notes.value = readQuickNotes(nextId);
		},
	);

	watch(notes, (value) => {
		writeQuickNotes(props.workspaceId, value);
	});

	const clearNotes = () => {
		notes.value = '';
	};

	onBeforeUnmount(() => {
		unmounted = true;
		stopDrag();
		stopTicker();
		detachDecisionsListener();
	});
</script>
