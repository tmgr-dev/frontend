<template>
	<div
		ref="listRoot"
		class="relative w-full items-center justify-center outline-hidden"
		tabindex="-1"
	>
		<TasksMultipleActionsModal
			v-if="isShowSelectedTasksCommonTime"
			:is-loading-actions="loadingActionsForMultipleTasks"
			:status="status"
			:statuses="statuses"
			:simple-mode="simpleMode"
			@close="closeTimeInModal"
			@export="exportSelectedTasks"
			@remove="deleteSelectedTasks"
			@updateStatus="updateStatusForSelectedTasks"
			@confirm-agent-runs="openBulkAgentConfirm"
		>
			<p class="text-center text-ink">
				<b>{{ $t('tasks.list.selectedTasks') + ' ' }}</b
				>{{ selected.filter(Boolean).length }}<br />
				{{ timeForModal }}
			</p>
		</TasksMultipleActionsModal>

		<BulkAgentConfirmDialog
			v-if="bulkConfirmIds.length"
			:task-ids="bulkConfirmIds"
			@close="closeBulkAgentConfirm"
		/>

		<div v-if="hasSelectable" class="flex items-center gap-2 px-2 pb-2">
			<button
				@click="selectAll"
				type="button"
				class="h-9 rounded-pill border border-line bg-surface px-4 text-sm font-medium text-ink hover:bg-surface-hover"
			>
				{{
					allSelected
						? $t('tasks.list.deselectAll')
						: $t('tasks.list.selectAll')
				}}
			</button>
			<button
				v-if="selected.filter(Boolean).length > 0"
				@click="showProcessModal"
				type="button"
				data-tour="list.process"
				class="h-9 rounded-pill bg-status-done px-4 text-sm font-medium text-white shadow-tmgr-xs hover:opacity-90"
			>
				{{ $t('tasks.list.process', { n: selected.filter(Boolean).length }) }}
			</button>
			<span
				v-if="selected.filter(Boolean).length > 0"
				class="text-sm text-ink-subtle"
			>
				{{ selectedSummary }}
			</span>
		</div>

		<div
			v-selectable="
				hasSelectable ? { selectedGetter, selectedSetter, selectingSetter } : {}
			"
			class="relative border pb-2"
			:class="[
				hasSelectable
					? 'rounded-card border-dashed border-brand/40 px-2'
					: 'border-transparent',
			]"
		>
			<div class="border-ink" :class="[hasSelectable ? 'selection' : '']" />

			<div
				v-for="(task, i) in tasks"
				:key="task.id"
				:class="{
					selected: !!selected[i],
					selecting: !!selecting[i],
					'opacity-50 hover:opacity-100': task.deleted_at,
				}"
				:data-task-id="task.id"
				data-tour="list.row"
				:draggable="false"
				tabindex="-1"
				class="selectable relative mt-3 w-full outline-hidden"
			>
				<BounceLoader
					v-if="loadingActionTasksIds.includes(task.id)"
					class="l-0 t-0 absolute z-10"
				/>

				<div
					:class="{
						'border-l-[3px] border-l-status-done': task.start_time,
						'border-status-fix hover:border-status-fix':
							taskTimeExceeded[String(task.id)],
						'focus-ring': focusedIndex === i,
					}"
					class="group/list-item relative w-full cursor-pointer overflow-hidden rounded-card border border-line bg-surface text-left shadow-tmgr-xs transition-all duration-150 hover:border-line-strong hover:shadow-tmgr-md md:flex"
					@click="$store.commit('setCurrentTaskIdForModal', task.id)"
					@mouseenter="hoveredTaskId = task.id"
					@mouseleave="hoveredTaskId = null"
				>
					<div
						class="w-full px-4 py-3 transition-colors duration-150 group-hover/list-item:bg-surface-hover"
					>
						<div class="flex items-start gap-2 pr-16">
							<div
								v-if="draggable"
								class="task-drag-handle shrink-0 cursor-grab touch-none pt-0.5 text-ink-subtle select-none hover:text-ink-muted active:cursor-grabbing"
								:draggable="true"
								@dragstart="onDragStart($event, task)"
								@click.stop
							>
								<span class="material-icons pointer-events-none text-base"
									>drag_indicator</span
								>
							</div>
							<div class="min-w-0 flex-1">
								<CategoryBadge
									v-if="
										showCategoryBadges &&
										task.category &&
										showSurface('categories.badge')
									"
									class="mb-2 shrink-0 self-start"
									:category="
										typeof task.category === 'object' ? task.category : null
									"
								/>

								<button
									type="button"
									class="-mx-1 block w-[calc(100%+0.5rem)] px-1 text-left text-base leading-snug font-medium text-ink"
									:title="task.title"
								>
									<span class="line-clamp-2 break-words">{{ task.title }}</span>
								</button>
							</div>
							<TaskBlockedBadge class="mt-1" :task="task" />
							<TaskPriorityBadge class="mt-1" :priority="task.priority" />
							<AgentStatusChip
								:task-id="Number(task.id)"
								:workspace-id="Number(task.workspace_id) || undefined"
							/>
						</div>

						<Popover
							v-if="isFeatureEnabled('task.assignees')"
							v-model:open="assigneePopoverOpen[String(task.id)]"
						>
							<PopoverTrigger as-child>
								<button
									class="group/assignee absolute top-3 right-3 z-10 flex h-7 w-7 items-center justify-center rounded-pill text-ink-subtle transition-colors hover:bg-surface-hover hover:text-ink"
									@click.stop
									:title="
										visibleAssignees(task).length
											? $t('tasks.boardCard.changeAssignee')
											: $t('tasks.boardCard.assignSomeone')
									"
								>
									<UserPlus
										v-if="
											assigneePopoverOpen[String(task.id)] ||
											!visibleAssignees(task).length
										"
										class="h-6 w-6 rounded-pill bg-surface-sunken p-1"
									/>
									<template v-else>
										<UserPlus
											class="hidden h-6 w-6 rounded-pill bg-surface-sunken p-1 group-hover/assignee:block"
										/>
										<AssigneeUsers
											class="group-hover/assignee:hidden"
											:assignees="visibleAssignees(task)"
											avatarsClass="h-6 w-6"
											:show-assignee-controls="false"
										/>
									</template>
								</button>
							</PopoverTrigger>
							<PopoverContent
								class="z-50 w-52 p-0"
								align="end"
								side="bottom"
								@click.stop
							>
								<Command>
									<CommandInput
										:placeholder="$t('tasks.boardCard.searchMembers')"
										class="h-9"
									/>
									<CommandEmpty>{{
										$t('tasks.boardCard.noMembers')
									}}</CommandEmpty>
									<CommandList>
										<CommandGroup>
											<CommandItem
												v-for="member in workspaceMembers"
												:key="member.id"
												:value="member.id"
												@select="toggleAssignee(task, member.id)"
												class="cursor-pointer"
											>
												<Check
													:class="[
														'mr-2 h-4 w-4',
														isAssignedTo(task, member.id)
															? 'opacity-100'
															: 'opacity-0',
													]"
												/>
												<UserAvatar
													:user-id="member.id"
													:name="member.name"
													:has-avatar="member.has_avatar ?? false"
													:size="20"
													class="mr-2"
												/>
												<span class="truncate">{{ member.name }}</span>
											</CommandItem>
										</CommandGroup>
										<AssigneePersonaGroup
											v-if="isFeatureEnabled('personas')"
											:personas="assignablePersonas"
											:selected-ids="personaIdsOf(task)"
											@toggle="(persona) => togglePersona(task, persona)"
										/>
									</CommandList>
								</Command>
							</PopoverContent>
						</Popover>

						<DropdownMenu>
							<DropdownMenuTrigger as-child>
								<button
									type="button"
									class="absolute top-3 z-10 flex h-7 w-7 items-center justify-center rounded-pill text-ink-subtle transition-colors hover:bg-surface-hover hover:text-ink"
									:class="
										isFeatureEnabled('task.assignees') ? 'right-11' : 'right-3'
									"
									:aria-label="$t('tasks.boardCard.taskActions')"
									@click.stop
								>
									<MoreVertical class="h-4 w-4" />
								</button>
							</DropdownMenuTrigger>
							<DropdownMenuContent align="end" class="w-48">
								<DropdownMenuItem
									@click="$store.commit('setCurrentTaskIdForModal', task.id)"
								>
									<Eye class="mr-2 h-4 w-4" />
									<span>{{ $t('tasks.boardCard.openDetails') }}</span>
								</DropdownMenuItem>
								<DropdownMenuItem @click="settingsTask = task">
									<Settings2 class="mr-2 h-4 w-4" />
									<span>{{ $t('tasks.boardCard.settings') }}</span>
								</DropdownMenuItem>
								<DropdownMenuItem
									v-if="canArchive(task)"
									@click="archiveTask(task)"
								>
									<Archive class="mr-2 h-4 w-4" />
									<span>{{ $t('tasks.boardCard.archive') }}</span>
								</DropdownMenuItem>
								<DropdownMenuItem
									v-if="canUnarchive(task)"
									@click="unarchiveTask(task)"
								>
									<ArchiveRestore class="mr-2 h-4 w-4" />
									<span>{{ $t('tasks.list.restore') }}</span>
								</DropdownMenuItem>
								<DropdownMenuItem
									v-if="getShowButtons(task).restore"
									@click="restoreTask(task)"
								>
									<Undo2 class="mr-2 h-4 w-4" />
									<span>{{ $t('tasks.list.restoreFromTrash') }}</span>
								</DropdownMenuItem>
								<TaskShareItems :task="task" submenu />
								<PluginTaskMenuItems :task-id="task.id as number" />
								<template v-if="getShowButtons(task).deleteTask">
									<DropdownMenuSeparator />
									<DropdownMenuItem
										class="text-red-600 dark:text-red-400"
										@click="removeTask(task)"
									>
										<Trash2 class="mr-2 h-4 w-4" />
										<span>{{ $t('tasks.list.deleteTask') }}</span>
									</DropdownMenuItem>
								</template>
							</DropdownMenuContent>
						</DropdownMenu>

						<div
							v-if="isFeatureEnabled('task.countdown')"
							class="mt-3 flex items-center gap-2"
						>
							<AlarmClock
								class="h-4 w-4"
								:class="
									taskTimeExceeded[String(task.id)]
										? 'text-status-fix'
										: 'text-status-done'
								"
							/>
							<span
								v-if="task.start_time"
								class="h-[5px] w-[5px] animate-tmgr-pulse rounded-full bg-status-done"
								:title="$t('tasks.list.timerRunning')"
							></span>

							<span
								class="text-sm text-ink"
								:class="
									taskTimeExceeded[String(task.id)] && 'text-status-fix-fg'
								"
								:title="
									taskOvertimes[String(task.id)]
										? $t('tasks.list.overtime', {
												time: taskOvertimes[String(task.id)],
											})
										: undefined
								"
							>
								{{ taskFormattedTimes[String(task.id)] }}
							</span>

							<AppTooltip
								v-if="!task.start_time"
								:content="$t('tasks.boardCard.startTimer')"
								side="top"
							>
								<button
									type="button"
									:aria-label="$t('tasks.boardCard.startTimer')"
									:disabled="isLoadingActions[`start-${task.id}`]"
									class="ml-1 flex h-6 w-6 items-center justify-center rounded bg-status-done text-white shadow-tmgr-xs transition-opacity hover:opacity-90 disabled:opacity-50"
									@click.stop="startCountdown(task, `start-${task.id}`)"
								>
									<Play
										v-if="!isLoadingActions[`start-${task.id}`]"
										class="h-3 w-3 fill-current"
									/>
									<Loader v-else is-mini />
								</button>
							</AppTooltip>
							<AppTooltip
								v-else
								:content="$t('tasks.boardCard.stopTimer')"
								side="top"
							>
								<button
									type="button"
									:aria-label="$t('tasks.boardCard.stopTimer')"
									:disabled="isLoadingActions[`stop-${task.id}`]"
									class="ml-1 flex h-6 w-6 items-center justify-center rounded bg-status-fix text-white shadow-tmgr-xs transition-opacity hover:opacity-90 disabled:opacity-50"
									@click.stop="stopCountdown(task, `stop-${task.id}`)"
								>
									<Square
										v-if="!isLoadingActions[`stop-${task.id}`]"
										class="h-2.5 w-2.5 fill-current"
									/>
									<Loader v-else is-mini />
								</button>
							</AppTooltip>
						</div>

						<div
							class="mt-3 flex items-center gap-x-3 text-2xs text-ink-subtle"
						>
							<TaskTimeInfo
								:created-at="task.created_at"
								:updated-at="task.updated_at"
								:overtime="taskOvertimes[String(task.id)] ?? undefined"
							/>

							<span
								v-if="commentsCountOf(task) > 0"
								class="flex items-center gap-1 text-ink-subtle tabular-nums"
								data-testid="task-comment-count"
							>
								<MessageCircle class="size-2.5" aria-hidden="true" />
								<span aria-hidden="true">{{ commentsCountOf(task) }}</span>
								<span class="sr-only">{{ commentsLabelOf(task) }}</span>
							</span>

							<PersonaAssigneeChips
								v-if="
									isFeatureEnabled('task.assignees') &&
									isFeatureEnabled('personas')
								"
								class="ml-auto"
								:personas="personaAssigneesOf(task)"
								:size="20"
							/>
							<DoneCheckbox
								v-if="simpleMode"
								:class="personaAssigneesOf(task).length ? '' : 'ml-auto'"
								:model-value="isDoneTask(task)"
								:disabled="doneStatusId === null"
								:tooltip="doneDisabledTooltip()"
								@update:model-value="toggleDone(task, $event)"
							/>
							<span
								v-else
								class="flex items-center gap-1.5 text-ink-subtle"
								:class="personaAssigneesOf(task).length ? '' : 'ml-auto'"
							>
								<span>{{ taskStatusNames[String(task.id)] }}</span>
								<span
									class="inline-block h-2 w-2 rounded-full"
									:style="{
										backgroundColor: taskStatusColors[String(task.id)],
									}"
								/>
							</span>
						</div>
					</div>
				</div>
			</div>

			<MobilePagination
				v-if="pagination.total > pagination.per_page"
				class="mt-6 sm:hidden"
				:current="pagination.current_page"
				:last="pagination.last_page"
				:from="pagination.from"
				:to="pagination.to"
				:total="pagination.total"
				:per-page="perPage"
				@page="onPageChange"
				@per-page="
					(size) => {
						perPage = size;
						onPerPageChange();
					}
				"
			/>
			<!-- Add pagination controls -->
			<div
				v-if="pagination.total > pagination.per_page"
				class="mt-6 hidden items-center justify-between px-2 sm:flex"
			>
				<div class="flex items-center gap-3">
					<span class="text-sm text-ink-subtle">
						{{
							$t('tasks.list.showing', {
								from: pagination.from,
								to: pagination.to,
								total: pagination.total,
							})
						}}
					</span>

					<select
						v-model="perPage"
						@change="onPerPageChange"
						class="h-9 rounded-pill border border-line bg-surface px-3 text-sm text-ink outline-hidden"
					>
						<option :value="10">
							{{ $t('tasks.list.perPage', { n: 10 }) }}
						</option>
						<option :value="25">
							{{ $t('tasks.list.perPage', { n: 25 }) }}
						</option>
						<option :value="50">
							{{ $t('tasks.list.perPage', { n: 50 }) }}
						</option>
					</select>
				</div>

				<div class="flex items-center gap-2">
					<button
						:disabled="pagination.current_page === 1"
						@click="onPageChange(pagination.current_page - 1)"
						class="h-9 rounded-pill border border-line bg-surface px-4 text-sm text-ink hover:bg-surface-hover disabled:opacity-40"
					>
						{{ $t('tasks.list.previous') }}
					</button>

					<span class="px-2 text-sm whitespace-nowrap text-ink-subtle">
						{{
							$t('tasks.list.page', {
								page: pagination.current_page,
								last: pagination.last_page,
							})
						}}
					</span>

					<button
						:disabled="pagination.current_page === pagination.last_page"
						@click="onPageChange(pagination.current_page + 1)"
						class="h-9 rounded-pill border border-line bg-surface px-4 text-sm text-ink hover:bg-surface-hover disabled:opacity-40"
					>
						{{ $t('tasks.list.next') }}
					</button>
				</div>
			</div>
		</div>
		<SettingsComponent
			v-if="settingsTask"
			:form="settingsTask"
			hide-trigger
			@close="settingsTask = null"
		/>
	</div>

	<Confirm
		v-if="confirm"
		:body="confirm.body"
		:title="confirm.title"
		:hide-cancel="!!confirm.hideCancel"
		@onCancel="
			confirm = undefined;
			backlogStatusChangeConfirm = null;
		"
		@onOk="
			confirm.action();
			confirm = undefined;
			backlogStatusChangeConfirm = null;
		"
	/>
</template>

<script lang="ts">
	import { currentLocale, t } from '@/i18n';
	import { toast } from '@/components/ui/toast';
	import { isExportFeatureDisabled } from '@/utils/exportErrors';
	import { getAssignablePersonas } from '@/actions/tmgr/personas';
	import { getStatuses, Status } from '@/actions/tmgr/statuses';
	import {
		assignPersonaToTask,
		deleteTask,
		exportTasks,
		PaginationMeta,
		startTaskTimeCounter,
		stopTaskTimeCounter,
		Task,
		unassignPersonaFromTask,
		updateStatusOfTasks,
		updateTaskPartially,
		updateTaskStatus,
	} from '@/actions/tmgr/tasks';
	import {
		getWorkspaceMembers,
		WorkspaceMember,
	} from '@/actions/tmgr/workspaces';
	import AppTooltip from '@/components/general/AppTooltip.vue';
	import AssigneePersonaGroup from '@/components/general/AssigneePersonaGroup.vue';
	import AssigneeUsers from '@/components/general/AssigneeUsers.vue';
	import Button from '@/components/general/Button.vue';
	import CategoryBadge from '@/components/general/CategoryBadge.vue';
	import Confirm from '@/components/general/Confirm.vue';
	import MobilePagination from '@/components/general/MobilePagination.vue';
	import PersonaAssigneeChips from '@/components/general/PersonaAssigneeChips.vue';
	import UserAvatar from '@/components/general/UserAvatar.vue';
	import BounceLoader from '@/components/loaders/BounceLoader.vue';
	import Loader from '@/components/loaders/Loader.vue';
	import Modal from '@/components/Modal.vue';
	import PluginTaskMenuItems from '@/components/plugins/PluginTaskMenuItems.vue';
	import SettingsComponent from '@/components/SettingsComponent.vue';
	import AgentStatusChip from '@/components/tasks/AgentStatusChip.vue';
	import BulkAgentConfirmDialog from '@/components/tasks/BulkAgentConfirmDialog.vue';
	import DoneCheckbox from '@/components/tasks/DoneCheckbox.vue';
	import TaskBlockedBadge from '@/components/tasks/TaskBlockedBadge.vue';
	import TaskPriorityBadge from '@/components/tasks/TaskPriorityBadge.vue';
	import TaskShareItems from '@/components/tasks/TaskShareItems.vue';
	import TasksMultipleActionsModal from '@/components/tasks/TasksMultipleActionsModal.vue';
	import TaskTimeInfo from '@/components/tasks/TaskTimeInfo.vue';
	import {
		Command,
		CommandEmpty,
		CommandGroup,
		CommandInput,
		CommandItem,
		CommandList,
	} from '@/components/ui/command';
	import {
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuSeparator,
		DropdownMenuTrigger,
	} from '@/components/ui/dropdown-menu';
	import {
		Popover,
		PopoverContent,
		PopoverTrigger,
	} from '@/components/ui/popover';
	import { useFeatureToggles } from '@/composable/useFeatureToggles';
	import TaskActionsInTheListMixin from '@/mixins/TaskActionsInTheListMixin';
	import TasksListMixin from '@/mixins/TasksListMixin';
	import { selectionStarted, tourBus } from '@/tours/events';
	import {
		backlogTimerPrompt,
		type BacklogTimerPrompt,
	} from '@/utils/backlogTimerPrompt';
	import downloadFile from '@/utils/downloadFile';
	import { formatOvertime } from '@/utils/formatOvertime';
	import {
		isInteractiveTarget,
		nextFocusIndex,
		shouldIgnoreNavigationTarget,
	} from '@/utils/listKeyboardNavigation';
	import { liveTaskTime } from '@/utils/liveTaskTime';
	import {
		assigneeWritePayload,
		personaAssigneeIds,
		personaAssigneesOf,
		visibleHumanAssignees,
		type PersonaAssignee,
	} from '@/utils/personas';
	import {
		archiveTarget,
		doneDisabledTooltip,
		doneTarget,
		isTaskArchived,
		isTaskDone,
		openTarget,
	} from '@/utils/simpleStatus';
	import { formatStatusName } from '@/utils/statusLabel';
	import { formatRelativeTime } from '@/utils/timeUtils';
	import {
		AlarmClock,
		Archive,
		ArchiveRestore,
		Check,
		ClockPlus,
		Eye,
		MessageCircle,
		MoreVertical,
		Play,
		Settings2,
		Square,
		Trash2,
		Undo2,
		UserPlus,
	} from 'lucide-vue-next';
	import { PropType } from 'vue';

	type ExportType = Parameters<typeof exportTasks>[0];
	type ExportOptions = Omit<
		Parameters<typeof exportTasks>[1],
		'ids' | 'per_hour'
	>;

	export default {
		name: 'TasksListComponent',
		components: {
			BulkAgentConfirmDialog,
			MobilePagination,
			TaskTimeInfo,
			Button,
			CategoryBadge,
			Modal,
			Confirm,
			BounceLoader,
			Loader,
			TasksMultipleActionsModal,
			DoneCheckbox,
			Archive,
			ArchiveRestore,
			AssigneeUsers,
			AssigneePersonaGroup,
			PersonaAssigneeChips,
			AgentStatusChip,
			TaskBlockedBadge,
			TaskPriorityBadge,
			UserAvatar,
			AppTooltip,
			Popover,
			PopoverContent,
			PopoverTrigger,
			DropdownMenu,
			DropdownMenuContent,
			DropdownMenuItem,
			DropdownMenuSeparator,
			DropdownMenuTrigger,
			PluginTaskMenuItems,
			TaskShareItems,
			SettingsComponent,
			Command,
			CommandEmpty,
			CommandGroup,
			CommandInput,
			CommandItem,
			CommandList,
			UserPlus,
			Check,
			Eye,
			MessageCircle,
			MoreVertical,
			Settings2,
			ClockPlus,
			Play,
			Square,
			Trash2,
			Undo2,
			AlarmClock,
		},
		emits: ['reload-tasks', 'page-change', 'per-page-change'],
		props: {
			tasks: {
				type: Array as PropType<Task[]>,
				required: false,
				default: () => [],
			},
			status: {
				required: false,
				type: String,
				default: null,
			},
			useTaskStatusForButtons: {
				required: false,
				type: Boolean,
				default: false,
			},
			showCategoryBadges: {
				required: false,
				type: Boolean,
				default: true,
			},
			isLoadingActions: {
				required: true,
				type: Object,
			},
			draggable: {
				type: Boolean,
				required: false,
				default: false,
			},
			hasSelectable: {
				type: Boolean,
				required: false,
				default: false,
			},
			loadingActionTasksIds: {
				type: Array,
				required: false,
				default: () => [],
			},
			pagination: {
				type: Object as PropType<PaginationMeta>,
				required: true,
				default: () => ({
					current_page: 1,
					per_page: 10,
					total: 0,
					last_page: 1,
					from: 0,
					to: 0,
				}),
			},
		},
		watch: {
			selectedCount(next, prev) {
				if (selectionStarted(prev, next)) {
					tourBus.emit('tasks.selected', { count: next });
				}
			},
			hasSelectable(v) {
				if (!v) {
					this.selected = [];
					this.isShowSelectedTasksCommonTime = false;
				}
			},
			focusOrderKey() {
				// Selection is indexed; replacement/reordering must not select other tasks.
				this.resetSelectedTasks();
				if (this.focusedTaskId == null) {
					this.focusedIndex = -1;
					return;
				}
				const idx = this.tasks.findIndex((t) => t.id === this.focusedTaskId);
				this.focusedIndex = idx;
				if (idx === -1) this.focusedTaskId = null;
			},
			'pagination.per_page': {
				immediate: true,
				handler(value) {
					this.perPage = value;
				},
			},
			assigneePopoverOpen: {
				deep: true,
				handler(newVal) {
					if (Object.values(newVal).some((v) => v)) {
						this.loadWorkspaceMembers();
						this.loadAssignablePersonas();
					}
				},
			},
		},
		mixins: [TasksListMixin, TaskActionsInTheListMixin],
		data() {
			const { isFeatureEnabled, showSurface } = useFeatureToggles();
			return {
				isFeatureEnabled,
				showSurface,
				doneDisabledTooltip,
				// One shared clock for every running timer in the list (TM-148).
				nowSeconds: Math.floor(Date.now() / 1000),
				clockInterval: null as ReturnType<typeof setInterval> | null,
				showTaskForm: false,
				modalTaskId: null,
				confirm: null as
					| {
							title: string;
							body: string;
							action: () => void;
							hideCancel?: boolean;
					  }
					| null
					| undefined,
				settingsTask: null as Task | null,
				isShowSelectedTasksCommonTime: false,
				selected: [] as boolean[],
				bulkConfirmIds: [] as number[],
				selecting: [] as boolean[],
				showTimeInModal: false,
				timeForModal: null as string | null,
				loadingActionsForMultipleTasks: [] as string[],
				perPage: 10,
				statuses: [] as Status[],
				backlogStatusChangeConfirm: null as {
					task: Task;
					dotId: string | null;
					prompt: BacklogTimerPrompt;
				} | null,
				hoveredTaskId: null as number | null | undefined,
				assigneePopoverOpen: {} as Record<string, boolean>,
				workspaceMembers: [] as WorkspaceMember[],
				assignablePersonas: [] as PersonaAssignee[],
				focusedIndex: -1,
				focusedTaskId: null as number | null,
			};
		},
		async created() {
			try {
				this.statuses = await getStatuses();
			} catch (e) {
				console.error('Failed to load statuses:', e);
			}
		},
		mounted() {
			window.addEventListener('keydown', this.handleListKeydown);
			this.clockInterval = setInterval(() => {
				this.nowSeconds = Math.floor(Date.now() / 1000);
			}, 1000);
		},
		beforeUnmount() {
			window.removeEventListener('keydown', this.handleListKeydown);
			if (this.clockInterval) clearInterval(this.clockInterval);
		},
		computed: {
			selectedCount() {
				return this.selected.filter(Boolean).length;
			},
			simpleMode() {
				return !this.isFeatureEnabled('workflow');
			},
			doneStatusId() {
				return doneTarget(this.statuses);
			},
			focusOrderKey() {
				return this.tasks.map((t) => t.id).join(',');
			},
			isAnyModalOpen() {
				const state = this.$store.state;
				return (
					Boolean(state.currentTaskIdForModal) ||
					Boolean(state.showCreatingTaskModal) ||
					(state.openModals || 0) > 0 ||
					(state.modalStack?.length || 0) > 0
				);
			},
			allSelected() {
				return (
					this.tasks.length > 0 &&
					this.selected.length === this.tasks.length &&
					this.selected.every(Boolean)
				);
			},
			selectedSummary() {
				const tasks = this.getSelectedTasks();
				if (!tasks.length) return '';
				const totalSeconds = tasks.reduce(
					(s, t) => s + (t.common_time || 0),
					0,
				);
				const totalHours = (totalSeconds / 3600).toFixed(1);
				let overtimeSeconds = 0;
				for (const task of tasks) {
					const expected = this.getApproximatelyTime(task);
					const actual = task.common_time || 0;
					if (expected > 0 && actual > expected) {
						overtimeSeconds += actual - expected;
					}
				}
				const overtimeText = formatOvertime(overtimeSeconds);
				return t(
					overtimeText ? 'tasks.list.summaryOvertime' : 'tasks.list.summary',
					{
						selected: tasks.length,
						total: this.tasks.length,
						hours: totalHours,
						overtime: overtimeText,
					},
				);
			},
			taskComputedData() {
				return this.tasks.reduce(
					(acc, task) => {
						// Running timers tick: evaluate time-based fields against the live total.
						const live = task.start_time
							? { ...task, common_time: liveTaskTime(task, this.nowSeconds) }
							: task;
						acc[String(task.id)] = {
							timeExceeded: this.isTimeExceeded(live),
							formattedTime: this.getTaskFormattedTime(live),
							overtime: this.getTaskOvertime(live),
							statusName: this.getStatusName(task),
							statusColor: this.getStatusColor(task),
						};
						return acc;
					},
					{} as Record<
						string,
						{
							timeExceeded: boolean;
							formattedTime: string;
							overtime: string | null;
							statusName: string;
							statusColor: string;
						}
					>,
				);
			},
			taskTimeExceeded() {
				const data: Record<string, boolean> = {};
				for (const id in this.taskComputedData) {
					data[id] = this.taskComputedData[id].timeExceeded;
				}
				return data;
			},
			taskFormattedTimes() {
				const data: Record<string, string> = {};
				for (const id in this.taskComputedData) {
					data[id] = this.taskComputedData[id].formattedTime;
				}
				return data;
			},
			taskOvertimes() {
				const data: Record<string, string | null> = {};
				for (const id in this.taskComputedData) {
					data[id] = this.taskComputedData[id].overtime;
				}
				return data;
			},
			taskStatusNames() {
				const data: Record<string, string> = {};
				for (const id in this.taskComputedData) {
					data[id] = this.taskComputedData[id].statusName;
				}
				return data;
			},
			taskStatusColors() {
				const data: Record<string, string> = {};
				for (const id in this.taskComputedData) {
					data[id] = this.taskComputedData[id].statusColor;
				}
				return data;
			},
		},
		methods: {
			async loadWorkspaceMembers() {
				if (this.workspaceMembers.length > 0) return;
				try {
					const workspaceId = this.$store.state.user?.settings?.find(
						(s: any) => s.key === 'current_workspace',
					)?.value;
					if (workspaceId) {
						this.workspaceMembers = await getWorkspaceMembers(
							Number(workspaceId),
						);
					}
				} catch (e) {
					console.error('Failed to load workspace members:', e);
				}
			},
			getStatusColor(task: Task) {
				const status = this.statuses.find((s: any) => s.id === task.status_id);
				return status?.color || '#6b7280';
			},
			getStatusName(task: Task) {
				const status = this.statuses.find((s: any) => s.id === task.status_id);
				return formatStatusName(status?.name);
			},
			visibleAssignees(task: Task): any[] {
				return visibleHumanAssignees(task as any);
			},
			commentsCountOf(task: Task): number {
				return (
					Number((task as Task & { comments_count?: number }).comments_count) ||
					0
				);
			},
			commentsLabelOf(task: Task): string {
				const count = this.commentsCountOf(task);
				return t('tasks.boardCard.commentsLabel', { n: count }, count);
			},
			personaAssigneesOf(task: Task) {
				return personaAssigneesOf(task);
			},
			personaIdsOf(task: Task) {
				return personaAssigneeIds(task);
			},
			async loadAssignablePersonas() {
				const workspaceId = this.$store.state.user?.settings?.find(
					(s: any) => s.key === 'current_workspace',
				)?.value;
				if (!workspaceId || !this.isFeatureEnabled('personas')) return;
				try {
					this.assignablePersonas = await getAssignablePersonas(
						Number(workspaceId),
					);
				} catch (e) {
					console.error('Failed to load assignable personas:', e);
				}
			},
			applyAssignees(task: Task, data: any) {
				if (!data) return;
				if (data.assignees) task.assignees = data.assignees;
				if (data.persona_assignees)
					task.persona_assignees = data.persona_assignees;
			},
			async togglePersona(task: Task, persona: PersonaAssignee) {
				try {
					const data = personaAssigneeIds(task).includes(persona.id)
						? await unassignPersonaFromTask(task.id!, persona.id)
						: await assignPersonaToTask(task.id!, persona.id);
					this.applyAssignees(task, data);
				} catch (e) {
					console.error('Failed to update persona assignees:', e);
				}
			},
			isAssignedTo(task: Task, memberId: number) {
				return task.assignees?.some((a: any) => a.id === memberId) || false;
			},
			async toggleAssignee(task: Task, memberId: number) {
				if (personaAssigneesOf(task).some((p) => p.owner.id === memberId))
					return;
				const currentAssigneeIds = task.assignees?.map((a: any) => a.id) || [];
				let newAssigneeIds: number[];

				if (currentAssigneeIds.includes(memberId)) {
					newAssigneeIds = currentAssigneeIds.filter(
						(id: number) => id !== memberId,
					);
				} else {
					newAssigneeIds = [...currentAssigneeIds, memberId];
				}

				try {
					const updated = await updateTaskPartially(
						task.id!,
						assigneeWritePayload(task, newAssigneeIds) as any,
					);
					if (updated?.assignees) {
						this.applyAssignees(task, updated);
						return;
					}
					const member = this.workspaceMembers.find(
						(m: WorkspaceMember) => m.id === memberId,
					);
					if (currentAssigneeIds.includes(memberId)) {
						task.assignees = (task.assignees as Record<string, any>[])?.filter(
							(a: any) => a.id !== memberId,
						);
					} else if (member) {
						if (!task.assignees) task.assignees = [];
						(task.assignees as any[]).push(member);
					}
				} catch (e) {
					console.error('Failed to update assignees:', e);
				}
			},
			closeTaskModal() {
				this.$store.commit('closeTaskModal');
			},
			async stopCountdown(task: Task, dotId: string | null) {
				if (!task?.id) return;
				if (dotId) this.isLoadingActions[dotId] = true;
				try {
					const updatedTask = await stopTaskTimeCounter(task.id);
					if (updatedTask && typeof updatedTask === 'object') {
						Object.assign(task, updatedTask);
						this.$store.commit('updateSingleTask', updatedTask);
					} else {
						task.start_time = 0;
					}
				} catch (e) {
					console.error('Failed to stop timer:', e);
				} finally {
					if (dotId) this.isLoadingActions[dotId] = false;
				}
			},
			async startCountdown(task: Task, dotId: string | null) {
				if (!task.id) return;

				if (dotId) {
					this.isLoadingActions[dotId] = true;
				}
				try {
					const updatedTask = await startTaskTimeCounter(task.id);
					if (updatedTask && typeof updatedTask === 'object') {
						Object.assign(task, updatedTask);
						this.$store.commit('updateSingleTask', updatedTask);
					} else {
						task.start_time = Math.floor(Date.now() / 1000);
					}

					const prompt = this.simpleMode
						? null
						: backlogTimerPrompt(task, this.statuses);
					if (prompt) {
						this.backlogStatusChangeConfirm = { task, dotId, prompt };
						this.showBacklogStatusChangeConfirm();
					}
				} catch (e) {
					console.error('Failed to start timer:', e);
				} finally {
					if (dotId) this.isLoadingActions[dotId] = false;
				}
			},
			showBacklogStatusChangeConfirm() {
				if (!this.backlogStatusChangeConfirm) return;

				const { task, prompt } = this.backlogStatusChangeConfirm;
				const activeStatus = prompt.targetStatus;
				if (!activeStatus) {
					this.showConfirm(prompt.title, prompt.message, () => {}, true);
					return;
				}

				this.showConfirm(prompt.title, prompt.message, async () => {
					if (!this.backlogStatusChangeConfirm || !task.id) return;

					const { task: confirmTask, dotId: confirmDotId } =
						this.backlogStatusChangeConfirm;
					if (confirmDotId) {
						this.isLoadingActions[confirmDotId] = true;
					}

					try {
						await updateTaskStatus(confirmTask.id!, activeStatus.id);
						this.$store.commit('incrementReloadTasksKey');
						await this.loadTasks();
					} catch (e) {
						console.error('Failed to change status:', e);
					} finally {
						if (confirmDotId) {
							this.isLoadingActions[confirmDotId] = false;
						}
						this.backlogStatusChangeConfirm = null;
					}
				});
			},
			onDragStart(event: DragEvent, task: Task) {
				event.dataTransfer?.setData('task-id', String(task.id));
			},
			loadTasks() {
				this.$emit('reload-tasks');
			},
			getShowButtons(task: Task) {
				return {
					restore: !!task.deleted_at,
					deleteTask: !task.deleted_at && this.status === 'hidden',
				};
			},
			getApproximatelyTime(task: Task) {
				if (task.approximately_time) {
					return parseInt(String(task.approximately_time), 10);
				}
				const setting = task.settings?.find(
					(s: any) => s.key === 'approximately_time',
				);
				if (setting) {
					return parseInt(String(setting.value || setting.pivot?.value), 10);
				}
				return 0;
			},
			isTimeExceeded(task: Task) {
				const approximatelyTime = this.getApproximatelyTime(task);
				if (!approximatelyTime || approximatelyTime <= 0) {
					return false;
				}
				const currentTime = task.common_time || 0;
				return currentTime > approximatelyTime;
			},
			getTaskOvertime(task: Task) {
				const approximatelyTime = this.getApproximatelyTime(task);
				if (!approximatelyTime || approximatelyTime <= 0) {
					return null;
				}
				const overtime = (task.common_time || 0) - approximatelyTime;
				return formatOvertime(overtime);
			},
			async updateStatus(
				task: Task,
				status: string,
				dotId = null,
				loadTasks = true,
			) {
				try {
					this.setLoadingAction(dotId);
					await updateTaskStatus(task.id!, status);

					if (loadTasks) {
						this.loadTasks();
					}
				} catch (e) {
					console.error(e);
				} finally {
					this.setLoadingAction(dotId, false);
				}
			},
			isDoneTask(task: Task) {
				return isTaskDone(task, this.statuses);
			},
			canArchive(task: Task) {
				return (
					this.simpleMode &&
					!(task as { deleted_at?: unknown }).deleted_at &&
					archiveTarget(this.statuses) !== null &&
					!isTaskArchived(task, this.statuses)
				);
			},
			async toggleDone(task: Task, checked: boolean) {
				const target = checked
					? doneTarget(this.statuses)
					: openTarget(this.statuses);
				if (target === null) return;
				const previous = task.status_id;
				task.status_id = target;
				try {
					await updateTaskStatus(task.id!, target);
					this.loadTasks();
				} catch (e) {
					task.status_id = previous;
					console.error('Failed to update task:', e);
				}
			},
			canUnarchive(task: Task) {
				return (
					this.simpleMode &&
					openTarget(this.statuses) !== null &&
					isTaskArchived(task, this.statuses)
				);
			},
			async unarchiveTask(task: Task) {
				const target = openTarget(this.statuses);
				if (target === null) return;
				try {
					await updateTaskStatus(task.id!, target);
					this.loadTasks();
				} catch (e) {
					console.error('Failed to restore task:', e);
				}
			},
			async archiveTask(task: Task) {
				const target = archiveTarget(this.statuses);
				if (target === null) return;
				try {
					await updateTaskStatus(task.id!, target);
					this.loadTasks();
				} catch (e) {
					console.error('Failed to archive task:', e);
				}
			},
			async updateStatusForSelectedTasks(status: string) {
				this.loadingActionsForMultipleTasks.push(status);
				if (this.simpleMode) {
					const taskIds = this.tasks
						.filter((_, i) => this.selected[i])
						.map((task) => task.id as number);
					try {
						await updateStatusOfTasks(taskIds, Number(status));
					} catch (e) {
						console.error(e);
					}
				} else {
					for (let i = 0; i < this.tasks.length; ++i) {
						if (!this.selected[i]) {
							continue;
						}
						await this.updateStatus(this.tasks[i], status, null, false);
					}
				}
				await this.loadTasks();
				this.loadingActionsForMultipleTasks =
					this.loadingActionsForMultipleTasks.filter((s) => s !== status);
				this.resetSelectedTasks();
			},
			showConfirm(
				title: string,
				body: string,
				action: () => void,
				hideCancel = false,
			) {
				this.confirm = { title, body, action, hideCancel };
			},
			formatRelativeTime(dateString: string) {
				return formatRelativeTime(dateString);
			},
			formatFullDate(dateString: string) {
				if (!dateString) return '';
				const date = new Date(dateString);
				return date.toLocaleString(currentLocale(), {
					year: 'numeric',
					month: 'long',
					day: 'numeric',
					hour: '2-digit',
					minute: '2-digit',
					second: '2-digit',
					hour12: false,
				});
			},
			deleteSelectedTasks() {
				const deleteMultipleTasks = async () => {
					try {
						this.loadingActionsForMultipleTasks.push('delete');
						const selectedTasks = this.tasks.filter((_, i) => this.selected[i]);
						const deletePromises = selectedTasks.map(async (task) => {
							const deletedAt = await deleteTask(task.id!);
							task.deleted_at = deletedAt;
							return task;
						});
						await Promise.all(deletePromises);
					} catch (e) {
						console.error(e);
					} finally {
						this.confirm = null;
						this.loadingActionsForMultipleTasks =
							this.loadingActionsForMultipleTasks.filter((s) => s !== 'delete');
						this.resetSelectedTasks();
					}
				};
				this.showConfirm(
					t('tasks.list.deleteTasksTitle'),
					t('tasks.list.deleteTasksBody'),
					deleteMultipleTasks,
				);
			},
			selectedGetter() {
				return this.selected;
			},
			selectingSetter(arr: boolean[]) {
				if (arr.filter((item) => item).length >= 2) {
					this.selecting = arr;
				}
			},
			selectedSetter(arr: boolean[]) {
				this.selected = arr.map((v, i) =>
					this.selected[i] && v
						? false
						: v && !this.selected[i]
							? true
							: !v && this.selected[i],
				);

				this.selecting = [];
			},
			countTimeForModal() {
				const time = this.getSelectedTasks().reduce(
					(p, c) => p + (c.common_time || 0),
					0,
				);
				this.timeForModal = this.formatTime(time);
			},
			getSelectedTasks() {
				return this.tasks.filter((_, index) => this.selected[index]);
			},
			resetSelectedTasks() {
				this.isShowSelectedTasksCommonTime = false;
				this.selected = [];
				this.selecting = [];
			},
			openBulkAgentConfirm() {
				this.bulkConfirmIds = this.getSelectedTasks()
					.map((task: any) => task.id)
					.filter(Boolean);
				this.isShowSelectedTasksCommonTime = false;
			},
			closeBulkAgentConfirm() {
				this.bulkConfirmIds = [];
				this.resetSelectedTasks();
			},
			closeTimeInModal() {
				this.showTimeInModal = false;
				this.isShowSelectedTasksCommonTime = false;
				this.resetSelectedTasks();
			},
			async exportSelectedTasks(
				payload:
					ExportType | { type?: ExportType; settings?: ExportOptions } = {},
			) {
				const exportType =
					typeof payload === 'string' ? payload : payload.type || 'csv';
				const settings =
					typeof payload === 'string' ? {} : payload.settings || {};

				this.loadingActionsForMultipleTasks.push(exportType);
				const tasksIds = this.getSelectedTasks().map(({ id }) => id as number);

				try {
					const data = await exportTasks(exportType, {
						ids: tasksIds,
						...settings,
					});

					downloadFile(data, 'export.' + exportType);
				} catch (e) {
					if (await isExportFeatureDisabled(e)) {
						toast({
							description: t('tasks.exportDisabledForOthers'),
							variant: 'destructive',
						});
					} else {
						console.error(e);
					}
				} finally {
					this.loadingActionsForMultipleTasks =
						this.loadingActionsForMultipleTasks.filter(
							(type) => type !== exportType,
						);
				}
			},
			showProcessModal() {
				tourBus.emit('tasks.actions_opened');
				this.countTimeForModal();
				this.isShowSelectedTasksCommonTime = true;
			},
			selectAll() {
				if (this.allSelected) {
					this.selected = [];
					this.isShowSelectedTasksCommonTime = false;
				} else {
					this.selected = this.tasks.map(() => true);
				}
			},
			onPageChange(page: number) {
				if (page < 1 || page > this.pagination.last_page) return;
				this.$emit('page-change', page);
				this.resetSelectedTasks();
			},
			onPerPageChange() {
				if (this.perPage === this.pagination.per_page) return;
				this.$emit('per-page-change', this.perPage);
				this.resetSelectedTasks();
			},
			handleListKeydown(event: KeyboardEvent) {
				if (event.defaultPrevented) return;
				if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) {
					return;
				}
				if (!['ArrowDown', 'ArrowUp', 'Enter'].includes(event.key)) return;
				const root = this.$refs.listRoot as HTMLElement | null;
				if (!root) return;
				const target = event.target as Node | null;
				const focusInList = !!target && root.contains(target);
				// Page-level entry: when nothing meaningful holds focus (initial load,
				// just after a modal closes, or focus on <body>), let the list claim
				// Arrow/Enter so navigation works without first clicking/tabbing in.
				// Focus parked inside another element is left alone; inputs/editors are
				// still excluded below via shouldIgnoreNavigationTarget.
				const isPageLevel =
					!target ||
					target === document.body ||
					target === document.documentElement;
				if (!focusInList && !isPageLevel) return;
				if (this.isAnyModalOpen) return;
				if (shouldIgnoreNavigationTarget(event.target)) return;
				if (!this.tasks.length) return;

				if (event.key === 'Enter') {
					if (isInteractiveTarget(event.target)) return;
					if (this.focusedIndex >= 0 && this.focusedIndex < this.tasks.length) {
						event.preventDefault();
						this.openFocusedTask();
					}
					return;
				}

				event.preventDefault();
				this.focusedIndex = nextFocusIndex(
					this.focusedIndex,
					this.tasks.length,
					event.key === 'ArrowDown' ? 1 : -1,
				);
				this.focusedTaskId = this.tasks[this.focusedIndex]?.id ?? null;
				this.scrollFocusedIntoView();
			},
			openFocusedTask() {
				const task = this.tasks[this.focusedIndex];
				if (task) {
					this.$store.commit('setCurrentTaskIdForModal', task.id);
				}
			},
			scrollFocusedIntoView() {
				this.$nextTick(() => {
					const task = this.tasks[this.focusedIndex];
					if (!task) return;
					const root = this.$refs.listRoot as HTMLElement | null;
					const el = root?.querySelector(
						`[data-task-id="${task.id}"]`,
					) as HTMLElement | null;
					if (!el) return;
					// Roving tabindex: move real DOM focus onto the highlighted row so
					// DOM focus == visual focus. Enter then targets this row, and a
					// stale focus on some other card/control can't desync from the ring.
					if (typeof el.focus === 'function') {
						el.focus({ preventScroll: true });
					}
					if (typeof el.scrollIntoView === 'function') {
						el.scrollIntoView({ block: 'nearest' });
					}
				});
			},
		},
	};
</script>
