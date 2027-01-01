<template>
	<div>
		<FeatureGate
			feature-key="board"
			:title="$t('board.boardPage.featureGate.title')"
			:description="$t('board.boardPage.featureGate.description')"
			:icon="SquareKanban"
		>
			<template #preview>
				<BoardPreview />
			</template>

			<BaseLayout no-copyright width="full">
				<template #body>
					<div class="flex min-h-0 flex-1 flex-col justify-center">
						<div class="flex h-full min-h-0 w-full flex-col overflow-x-auto">
							<div
								class="min-h-[56px] shrink-0 px-4 py-2 max-sm:min-h-0 md:px-6"
								:class="isDesktop ? 'xl:hidden' : 'xl-custom:hidden'"
							>
								<div
									class="flex flex-wrap items-center gap-3"
									:class="
										isDesktop ? 'xl:flex-nowrap' : 'xl-custom:flex-nowrap'
									"
								>
									<WorkspaceUsers
										:users="workspaceUsersWithoutAll"
										:workspace-id="workspaceId"
									/>

									<BoardTaskCount v-if="tasksLoaded" :summary="sprintSummary" />
									<RemoveSampleTasksButton
										:tasks="boardTasks"
										@removed="retryBoard"
									/>

									<div
										class="ml-auto flex items-center gap-2"
										:class="isDesktop ? 'xl:hidden' : 'xl-custom:hidden'"
									>
										<button
											type="button"
											class="flex h-9 w-9 items-center justify-center rounded-pill text-ink-subtle hover:bg-surface-hover hover:text-ink"
											:title="$t('board.boardPage.refresh')"
											@click="retryBoard"
										>
											<span class="material-icons text-xl">refresh</span>
										</button>
										<button
											type="button"
											class="flex h-9 w-9 items-center justify-center rounded-pill hover:bg-surface-hover"
											:class="
												priorityViewActive
													? 'text-brand'
													: 'text-ink-subtle hover:text-ink'
											"
											:title="$t('board.boardPage.filters')"
											@click="isFiltersModalShown = true"
										>
											<span class="material-icons text-xl">filter_list</span>
										</button>
									</div>
								</div>

								<!-- Desktop: WorkspaceUsers + filters teleported into top header (right of breadcrumbs) -->
								<Teleport
									defer
									to="#page-header-actions"
									:disabled="!headerSlotReady"
								>
									<div
										data-tauri-drag-region
										class="hidden items-center gap-3"
										:class="isDesktop ? 'xl:flex' : 'xl-custom:flex'"
									>
										<WorkspaceUsers
											:users="workspaceUsersWithoutAll"
											:workspace-id="workspaceId"
										/>
										<BoardTaskCount
											v-if="tasksLoaded"
											:summary="sprintSummary"
										/>
										<RemoveSampleTasksButton
											:tasks="boardTasks"
											@removed="retryBoard"
										/>
										<div
											data-tauri-drag-region
											class="h-5 w-px shrink-0 bg-line"
										></div>
										<FiltersBoard
											v-if="workspaceUsers.length"
											:workspaceUsers="workspaceUsers"
											:workspace-id="workspaceId"
											@apply-view="syncBoardFilters"
											:persona-options="assignablePersonas"
											:categories="categories"
											:chosen-user.sync="chosenUser"
											@update:chosenUser="handleChosenUserUpdate"
											@handleChosenCategory="handleChosenCategory"
											:activeDraggable="activeDraggable"
											@handleUpdateDraggable="handleUpdateDraggable"
											@handleSearchTextChanged="handleSearchTextChanged"
											@loadTasks="retryBoard"
											@loadColumns="loadColumns"
										>
											<template #actions-start="{ active }">
												<a
													href="#"
													class="block px-4 py-2 text-sm text-ink hover:bg-surface-hover"
													:class="active ? 'bg-surface-hover' : ''"
													@click.prevent="openCreateStatusModal"
												>
													{{ $t('board.boardPage.addStatus') }}
												</a>
											</template>
										</FiltersBoard>
										<template v-if="pluginBoardFilters.length">
											<div class="h-5 w-px shrink-0 bg-line"></div>
											<button
												v-for="filter in pluginBoardFilters"
												:key="filter.key"
												type="button"
												:title="filter.pluginName"
												:class="[
													'rounded-pill border px-3 py-1 text-xs font-medium transition-colors',
													boardFilterToggles[filter.key]
														? 'border-brand bg-brand-bg text-ink'
														: 'border-line text-ink-subtle hover:bg-surface-hover',
												]"
												@click="toggleBoardFilter(filter.key)"
											>
												{{ filter.title }}
											</button>
										</template>
									</div>
								</Teleport>
							</div>

							<div
								class="relative"
								:class="isDesktop ? 'xl:hidden' : 'xl-custom:hidden'"
							>
								<Transition name="bounce-right-fade">
									<Modal
										v-if="isFiltersModalShown"
										preserve-url
										modal-class="max-h-[90dvh] w-96 overflow-y-auto p-6"
										close-on-bg-click
										@close="isFiltersModalShown = false"
									>
										<template #modal-body>
											<div class="relative">
												<button
													type="button"
													class="absolute -top-2 -right-2 z-10 opacity-50 transition-opacity hover:opacity-100"
													@click="isFiltersModalShown = false"
												>
													<span class="material-icons text-2xl text-ink-muted">
														close
													</span>
												</button>
												<div class="pt-10">
													<FiltersBoard
														v-if="workspaceUsers.length"
														:workspaceUsers="workspaceUsers"
														:workspace-id="workspaceId"
														@apply-view="syncBoardFilters"
														:persona-options="assignablePersonas"
														:categories="categories"
														:chosen-user.sync="chosenUser"
														@update:chosenUser="handleChosenUserUpdate"
														@handleChosenCategory="handleChosenCategory"
														:activeDraggable="activeDraggable"
														@handleUpdateDraggable="handleUpdateDraggable"
														@handleSearchTextChanged="handleSearchTextChanged"
														@loadTasks="retryBoard"
														@loadColumns="loadColumns"
														:isMobileModal="true"
														@close-modal="isFiltersModalShown = false"
														@open-reorder-modal="openMobileReorderModal"
													>
														<template #actions-start>
															<Button
																class="w-full justify-start"
																@click="openCreateStatusModal"
															>
																{{ $t('board.boardPage.addStatus') }}
															</Button>
														</template>
													</FiltersBoard>
												</div>
											</div>
										</template>
									</Modal>
								</Transition>
							</div>

							<div
								role="status"
								aria-live="polite"
								class="pointer-events-none fixed right-4 bottom-[calc(var(--statusbar-h,0px)+1rem)] z-20 [body:has([data-tour='nav.active-timers'])_&]:right-16"
							>
								<template v-if="boardLoading && tasksLoaded">
									<span
										class="flex h-8 w-8 items-center justify-center rounded-full border border-line bg-surface shadow-md"
									>
										<Loader2
											class="h-4 w-4 animate-spin text-ink-subtle"
											aria-hidden="true"
										/>
									</span>
									<span class="sr-only">{{
										$t('board.boardPage.refreshingTasks')
									}}</span>
								</template>
							</div>
							<div
								v-if="boardError"
								role="alert"
								class="mx-4 my-2 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-destructive/30 bg-destructive/5 px-4 py-3 text-sm text-ink dark:border-destructive/40 dark:bg-destructive/10"
							>
								<span>{{ boardError }}</span>
								<Button
									variant="outline"
									size="sm"
									:disabled="boardLoading"
									@click="retryBoard"
								>
									{{ $t('common.actions.retry') }}
								</Button>
							</div>
							<div class="board-wrapper">
								<!-- Loading indicator + skeleton -->
								<div
									v-if="!tasksLoaded && boardLoading"
									role="status"
									aria-live="polite"
									class="flex flex-col gap-3 pt-2"
								>
									<div
										class="flex items-center gap-2 px-5 text-sm font-medium text-ink-subtle"
									>
										<Loader2
											class="h-4 w-4 animate-spin text-brand"
											aria-hidden="true"
										/>
										<span>{{ $t('board.boardPage.loadingBoard') }}</span>
									</div>
									<BoardSkeleton
										class="pl-4"
										:columns-count="columns.length || 4"
									/>
								</div>

								<div
									v-show="tasksLoaded"
									ref="boardFocus"
									tabindex="-1"
									class="board-container"
								>
									<div class="w-fit pl-4" ref="cont1">
										<Draggable
											ref="cont2"
											:disabled="!activeDraggable"
											v-model="columns"
											group="columns"
											item-key="id"
											class="board-container"
											handle=".column-drag-handle"
											:force-fallback="true"
											:fallback-on-body="true"
											:fallback-tolerance="3"
											@end="onMove"
											data-id="column"
										>
											<template #item="{ element: column }">
												<div class="board-container__item pr-2">
													<div
														class="column-width flex h-full flex-col px-1 pb-3"
													>
														<div class="shrink-0">
															<div
																class="mx-1 mb-2.5 h-[3px] rounded-full"
																:style="{
																	backgroundColor: column.status.color || null,
																}"
																:class="
																	!column.status.color
																		? getStatusToneBg(column.status)
																		: ''
																"
															></div>

															<div
																class="group relative mb-2 flex items-center gap-2 px-1"
															>
																<div
																	v-if="activeDraggable"
																	class="column-drag-handle flex cursor-grab items-center text-ink-subtle active:cursor-grabbing"
																	:title="
																		$t('board.boardPage.dragToReorderColumns')
																	"
																>
																	<EllipsisVerticalIcon
																		class="h-3"
																		aria-hidden="true"
																	/>
																	<EllipsisVerticalIcon
																		class="-ml-2 h-3"
																		aria-hidden="true"
																	/>
																</div>

																<span
																	class="inline-flex items-center gap-1.5 rounded-pill px-2 py-0.5 text-2xs font-bold tracking-wide uppercase"
																	:class="getStatusBadgeClass(column.status)"
																>
																	<span
																		class="h-1.5 w-1.5 rounded-full"
																		:style="{
																			backgroundColor:
																				column.status.color || 'currentColor',
																		}"
																	></span>
																	{{ formatStatusName(column.title) }}
																</span>

																<span
																	v-if="
																		column.taskCount !== undefined &&
																		!(
																			wipBadges[column.status.id] &&
																			!wipBadges[column.status.id].unfiltered
																		)
																	"
																	class="text-xs text-ink-subtle tabular-nums"
																>
																	{{ column.taskCount }}
																</span>
																<span
																	v-if="wipBadges[column.status.id]"
																	data-testid="wip-badge"
																	class="text-xs tabular-nums"
																	:class="[
																		wipBadges[column.status.id].unfiltered &&
																			'rounded-pill border border-line px-1.5',
																		wipBadges[column.status.id].over
																			? 'font-semibold text-status-fix-fg'
																			: 'text-ink-subtle',
																	]"
																	:title="wipTitle(wipBadges[column.status.id])"
																>
																	{{ wipBadges[column.status.id].count }} /
																	{{ wipBadges[column.status.id].limit }}
																</span>

																<div class="ml-auto flex items-center gap-2">
																	<span
																		v-if="
																			column.summary &&
																			showSurface('timer.totals')
																		"
																		class="font-mono text-2xs text-ink-subtle tabular-nums"
																	>
																		{{ column.summary }}
																		<span
																			v-if="column.overtime"
																			class="ml-1 text-status-fix-fg"
																			:title="$t('board.boardPage.overtime')"
																		>
																			+{{ column.overtime }}
																		</span>
																	</span>

																	<AppTooltip
																		:content="$t('board.boardPage.createTask')"
																		side="left"
																	>
																		<button
																			data-tour="board.add-in-column"
																			class="flex h-5 w-5 items-center justify-center rounded text-ink-subtle opacity-0 transition-opacity group-hover:opacity-100 hover:bg-surface-hover hover:text-ink focus-visible:opacity-100 [@media(hover:none)]:opacity-100"
																			@click="openTaskModal(column)"
																		>
																			<span class="material-icons text-base"
																				>add</span
																			>
																		</button>
																	</AppTooltip>

																	<Dropdown>
																		<MenuItem v-slot="{ active }">
																			<a
																				href="#"
																				:class="[
																					'flex items-center gap-2 px-3 py-2 text-sm text-ink',
																					active ? 'bg-surface-hover' : '',
																				]"
																				@click.prevent="openTaskModal(column)"
																			>
																				<span
																					class="material-icons text-base text-ink-subtle"
																					>add</span
																				>
																				{{ $t('board.boardPage.createATask') }}
																			</a>
																		</MenuItem>
																		<MenuItem v-slot="{ active }">
																			<a
																				href="#"
																				:class="[
																					'flex items-center gap-2 px-3 py-2 text-sm text-ink',
																					active ? 'bg-surface-hover' : '',
																				]"
																				@click.prevent="openStatusModal(column)"
																			>
																				<span
																					class="material-icons text-base text-ink-subtle"
																					>edit</span
																				>
																				{{ $t('board.boardPage.editStatus') }}
																			</a>
																		</MenuItem>
																		<MenuItem
																			v-if="column.tasks.length > 0"
																			v-slot="{ active }"
																		>
																			<a
																				href="#"
																				:class="[
																					'flex items-center gap-2 px-3 py-2 text-sm text-ink',
																					active ? 'bg-surface-hover' : '',
																				]"
																				@click.prevent="
																					openMoveTasksModal(column)
																				"
																			>
																				<span
																					class="material-icons text-base text-ink-subtle"
																					>swap_horiz</span
																				>
																				{{
																					$t('board.boardPage.moveAllTasksTo')
																				}}
																			</a>
																		</MenuItem>
																		<MenuItem
																			v-if="column.status.type === 'completed'"
																			v-slot="{ active }"
																		>
																			<a
																				href="#"
																				:class="[
																					'flex items-center gap-2 px-3 py-2 text-sm text-ink',
																					active ? 'bg-surface-hover' : '',
																				]"
																				@click.prevent="
																					archiveColumnTasks(column)
																				"
																			>
																				<span
																					class="material-icons text-base text-ink-subtle"
																					>archive</span
																				>
																				{{ $t('board.boardPage.archiveAll') }}
																			</a>
																		</MenuItem>
																	</Dropdown>
																</div>
															</div>
														</div>

														<div
															class="board-card flex min-h-0 flex-1 flex-col"
														>
															<button
																v-if="
																	tasksLoaded &&
																	column.tasks.length === 0 &&
																	creatingTaskColumnId !== column.status.id
																"
																type="button"
																class="mx-1 mt-2 flex w-full items-center justify-center gap-2 rounded-md border-2 border-dashed border-line px-3 py-2.5 text-sm font-medium text-ink-muted transition-colors hover:border-brand hover:bg-surface-hover hover:text-ink"
																@click="startCreatingTask(column)"
															>
																<span class="material-icons text-base"
																	>add</span
																>
																{{ $t('board.boardPage.addTask') }}
															</button>
															<Draggable
																v-model="column.tasks"
																:animation="200"
																group="tasks"
																item-key="id"
																@end="onEnd"
																:disabled="false"
																:sort="cardsReorderable"
																:data-status="column.status.id"
																data-tour="board.column"
																:data-column-id="column.status.id"
																class="board-card-draggable min-h-0 flex-1"
																handle=".task-drag-handle"
																:force-fallback="true"
																:fallback-on-body="true"
																:fallback-tolerance="3"
																:touch-start-threshold="3"
															>
																<template #item="{ element: task }">
																	<ViewportTaskCard
																		:enabled="column.tasks.length > 100"
																		:task="task"
																		:statuses="statuses"
																		:can-reorder="cardsReorderable"
																		:column-status-id="column.status.id"
																		:class="[
																			'my-5',
																			{
																				hidden: !taskMatchesBoardFilters(task),
																			},
																		]"
																		:data-task-id="task.id"
																		v-bind="cardHandlers(task)"
																		@archive-confirmed="archiveConfirmed"
																	/>
																</template>
																<template #footer>
																	<template
																		v-if="
																			tasksLoaded &&
																			column.paging &&
																			!column.paging.complete
																		"
																	>
																		<ColumnSentinel
																			:key="`${column.tasks.length}:${column.paging.settled}`"
																			@visible="loadMoreTasks(column)"
																		/>
																	</template>

																	<!-- TM-151: quick-add right under the last card. In the
													     scroll container like the inline input; the drag handle selector
													     keeps Sortable from ever picking it up. -->
																	<template
																		v-if="
																			tasksLoaded &&
																			column.tasks.length > 0 &&
																			creatingTaskColumnId !== column.status.id
																		"
																	>
																		<button
																			key="quick-add"
																			type="button"
																			class="board-add-task mx-1 mt-1 flex w-[calc(100%-0.5rem)] items-center gap-1.5 rounded-md px-2 py-1.5 text-xs font-medium text-ink-muted transition-colors hover:bg-surface-hover hover:text-ink"
																			@click="startCreatingTask(column)"
																		>
																			<span class="material-icons text-sm"
																				>add</span
																			>
																			{{ $t('board.boardPage.addTask') }}
																		</button>
																	</template>

																	<template
																		v-if="
																			tasksLoaded &&
																			creatingTaskColumnId === column.status.id
																		"
																	>
																		<div
																			key="quick-add-input"
																			class="shrink-0 px-1 pt-1 pb-1"
																		>
																			<div class="flex flex-col gap-2">
																				<input
																					v-model="newTaskTitle"
																					@keyup.enter="createQuickTask(column)"
																					@keyup.esc="cancelCreatingTask"
																					@blur="handleInputBlur"
																					:placeholder="
																						$t(
																							'board.boardPage.taskTitlePlaceholder',
																						)
																					"
																					class="task-title-input w-full rounded-md border border-line bg-surface px-3 py-2 text-sm text-ink"
																				/>
																				<div class="flex gap-2">
																					<Button
																						size="sm"
																						class="flex-1"
																						@click="createQuickTask(column)"
																					>
																						{{ $t('common.actions.add') }}
																					</Button>
																					<Button
																						variant="secondary"
																						size="sm"
																						@click="cancelCreatingTask"
																					>
																						{{ $t('common.actions.cancel') }}
																					</Button>
																				</div>
																			</div>
																		</div>
																	</template>
																</template>
															</Draggable>
														</div>
													</div>
												</div>
											</template>
										</Draggable>
									</div>
								</div>
							</div>
						</div>

						<Transition name="bounce-right-fade">
							<div>
								<Modal
									v-if="isShowStatusModal"
									modal-class="p-6 w-96"
									@close="closeModal"
									@closing-modal="closingModal"
								>
									<template #modal-body>
										<div>
											<div v-if="!isShowColorPicker" class="relative">
												<button
													type="button"
													class="absolute -top-2 -right-2 opacity-50 transition-opacity hover:opacity-100"
													@click="closeModal"
												>
													<span class="material-icons text-2xl text-ink-muted">
														close
													</span>
												</button>
												<h1
													v-if="isCreatingStatus"
													class="mb-3 text-center text-xl"
												>
													{{ $t('board.boardPage.createStatus') }}
												</h1>
												<h1 v-else class="mb-3 text-center text-xl">
													{{ $t('board.boardPage.editStatus') }}
												</h1>
												<label class="mb-3 flex flex-col gap-2 font-medium">
													{{ $t('board.boardPage.statusForm.nameLabel') }}
													<TextField
														:placeholder="
															$t('board.boardPage.statusForm.namePlaceholder')
														"
														v-model="statusName"
														:errors="errors.name"
													/>
												</label>
												<label class="mb-4 flex flex-col gap-2 font-medium">
													{{ $t('board.boardPage.statusForm.typeLabel') }}
													<Select
														:placeholder="
															$t('board.boardPage.statusForm.typePlaceholder')
														"
														:options="statusTypes"
														v-model="statusType"
														:errors="errors.type"
														label-key="label"
														value-key="value"
													/>
												</label>
												<template v-if="!boardSettingsLocked">
													<label class="mb-3 flex flex-col gap-2 font-medium">
														{{ $t('board.boardPage.statusForm.wipLimitLabel') }}
														<TextField
															type="number"
															name="wip_limit"
															:placeholder="
																$t(
																	'board.boardPage.statusForm.wipLimitPlaceholder',
																)
															"
															v-model="statusWipLimit"
															:errors="errors.wip_limit"
														/>
														<span class="text-xs font-normal text-ink-subtle">
															{{
																$t('board.boardPage.statusForm.wipLimitHint')
															}}
														</span>
													</label>
													<label
														v-if="statusType === 'active'"
														class="mb-4 flex items-start gap-2 font-medium"
													>
														<input
															v-model="statusCountsInProgress"
															type="checkbox"
															name="counts_in_progress"
															class="mt-1"
														/>
														<span>
															{{
																$t(
																	'board.boardPage.statusForm.countsInProgressLabel',
																)
															}}
															<span
																class="block text-xs font-normal text-ink-subtle"
															>
																{{
																	$t(
																		'board.boardPage.statusForm.countsInProgressHint',
																	)
																}}
															</span>
														</span>
													</label>
												</template>
												<div
													class="mb-3 flex items-center justify-between font-medium"
												>
													<span>{{
														$t('board.boardPage.statusForm.colorLabel')
													}}</span>
													<button
														type="button"
														:style="{ backgroundColor: statusColor }"
														class="w-2/4 rounded px-4 py-2 font-bold text-white outline-hidden transition sm:mb-0"
														:class="'bg-' + '[' + statusColor + ']'"
														@click="openPickerModal"
													>
														{{ statusColor }}
													</button>
												</div>

												<Button
													class="mt-3 w-full"
													type="button"
													@click="saveNewStatus()"
												>
													{{
														isCreatingStatus
															? $t('common.actions.create')
															: $t('common.actions.save')
													}}
												</Button>

												<Button
													v-if="!isCreatingStatus"
													variant="outline"
													class="mt-3 w-full text-status-fix-fg hover:text-status-fix-fg"
													type="button"
													@click="deleteStatus"
												>
													{{ $t('common.actions.delete') }}
												</Button>
											</div>
										</div>
									</template>
								</Modal>
								<Modal
									id="modal2"
									v-if="isShowColorPicker"
									modal-class=""
									@close="closePickerModal"
									@closing-modal="closingModal"
								>
									<template #modal-body>
										<div class="relative p-8">
											<button
												type="button"
												:aria-label="$t('common.actions.close')"
												class="absolute top-1 right-1 opacity-50 transition-opacity hover:opacity-100"
												@click="closePickerModal"
											>
												<span class="material-icons text-2xl text-ink">
													close
												</span>
											</button>
											<color-picker
												:hue="color.hue"
												:saturation="color.saturation"
												:luminosity="color.luminosity"
												:alpha="color.alpha"
												variant="persistent"
												@input="onInput"
												@select="onColorSelect"
											/>
											<Button
												class="mt-6 w-full"
												type="button"
												@click="applyColor"
											>
												{{ $t('common.actions.apply') }}
											</Button>
										</div>
									</template>
								</Modal>
								<Modal
									v-if="isShowMoveTasksModal"
									modal-class="p-6 w-96"
									close-on-bg-click
									@close="closeMoveTasksModal"
								>
									<template #modal-body>
										<div>
											<h1 class="mb-4 text-center text-xl font-semibold">
												{{ $t('board.boardPage.moveModal.title') }}
											</h1>
											<p class="mb-4 text-center text-sm text-ink-muted">
												{{
													$t('board.boardPage.moveModal.description', {
														count: sourceColumnForMove?.tasks.length,
														title: sourceColumnForMove?.title,
													})
												}}
											</p>
											<div class="space-y-2">
												<button
													v-for="column in availableColumnsForMove"
													:key="column.status.id"
													@click="moveAllTasksToColumn(column)"
													class="w-full rounded-lg border-2 border-line px-4 py-3 text-left font-medium transition-all hover:bg-surface-hover"
													:style="{
														borderLeftColor: column.status.color,
														borderLeftWidth: '4px',
													}"
												>
													<div class="flex items-center justify-between">
														<span class="text-ink">{{
															formatStatusName(column.title)
														}}</span>
														<span class="text-xs text-ink-subtle"
															>({{ column.taskCount }})</span
														>
													</div>
												</button>
											</div>
											<Button
												variant="outline"
												class="mt-4 w-full"
												@click="closeMoveTasksModal"
											>
												{{ $t('common.actions.cancel') }}
											</Button>
										</div>
									</template>
								</Modal>
								<Modal
									v-if="isShowMobileReorderModal"
									modal-class="p-6 w-96"
									@close="closeMobileReorderModal"
								>
									<template #modal-body>
										<div>
											<div class="relative mb-4">
												<h1 class="text-center text-xl font-semibold">
													{{ $t('board.boardPage.reorderModal.title') }}
												</h1>
												<button
													type="button"
													class="absolute -top-2 -right-2 opacity-50 transition-opacity hover:opacity-100"
													@click="closeMobileReorderModal"
												>
													<span class="material-icons text-2xl text-ink-muted">
														close
													</span>
												</button>
											</div>
											<p class="mb-4 text-center text-sm text-ink-muted">
												{{ $t('board.boardPage.reorderModal.hint') }}
											</p>
											<Draggable
												v-model="mobileReorderColumns"
												:animation="200"
												item-key="status.id"
												handle=".drag-handle"
												class="space-y-2"
											>
												<template #item="{ element: column }">
													<div
														class="flex items-center gap-3 rounded-lg border-2 border-line bg-surface px-4 py-3"
														:style="{
															borderLeftColor: column.status.color,
															borderLeftWidth: '4px',
														}"
													>
														<div
															class="drag-handle flex cursor-move items-center"
														>
															<EllipsisVerticalIcon
																class="h-4 w-4 text-ink-subtle"
																aria-hidden="true"
															/>
															<EllipsisVerticalIcon
																class="-ml-2 h-4 w-4 text-ink-subtle"
																aria-hidden="true"
															/>
														</div>
														<div class="flex-1">
															<span class="font-medium text-ink">{{
																formatStatusName(column.title)
															}}</span>
														</div>
													</div>
												</template>
											</Draggable>
											<div class="mt-4 flex gap-2">
												<Button class="flex-1" @click="saveMobileReorder">
													{{ $t('board.boardPage.reorderModal.save') }}
												</Button>
												<Button
													variant="outline"
													@click="closeMobileReorderModal"
												>
													{{ $t('common.actions.cancel') }}
												</Button>
											</div>
										</div>
									</template>
								</Modal>
							</div>
						</Transition>
					</div>

					<Transition name="fade">
						<confirm
							v-if="confirm"
							:title="confirm.title"
							:body="confirm.body"
							@onOk="confirm.action()"
							@onCancel="confirm = undefined"
						/>
					</Transition>
					<BoardOutcomeDialog
						v-if="outcomeQueue.length && outcomeScope === outcomeQueue[0].scope"
						:key="outcomeQueue[0].sequence"
						:task="outcomeQueue[0]"
						@dismiss="dismissOutcome"
					/>
				</template>
			</BaseLayout>
		</FeatureGate>
	</div>
</template>
<script>
	import BoardOutcomeDialog from '@/components/board/BoardOutcomeDialog.vue';
	import Modal from '@/components/Modal.vue';
	import { Button } from '@/components/ui/button';
	import Draggable from 'vuedraggable';

	import { getCategories } from '@/actions/tmgr/categories';
	import { getAssignablePersonas } from '@/actions/tmgr/personas';
	import {
		createStatus,
		deleteStatus,
		getStatusTaskCounts,
		updateStatus,
		updateStatusBoardSettings,
	} from '@/actions/tmgr/statuses';
	import {
		createTask,
		getSortedTasksByStatus,
		getTasksByStatusPage,
		moveTask,
		refreshAssignedTask,
		updateStatusOfTasks,
		updateTaskOrders,
		updateTaskStatus,
	} from '@/actions/tmgr/tasks';
	import { getUser, getUserSettings, updateUser } from '@/actions/tmgr/user';
	import {
		getWorkspaceMembers,
		getWorkspaces,
		getWorkspaceStatuses,
		updateWorkspaceOrder,
	} from '@/actions/tmgr/workspaces';
	import BoardTaskCount from '@/components/board/BoardTaskCount.vue';
	import ColumnSentinel from '@/components/board/ColumnSentinel.vue';
	import AppTooltip from '@/components/general/AppTooltip.vue';
	import Confirm from '@/components/general/Confirm.vue';
	import Dropdown from '@/components/general/Dropdown.vue';
	import FeatureGate from '@/components/general/FeatureGate.vue';
	import FiltersBoard from '@/components/general/FiltersBoard.vue';
	import Select from '@/components/general/Select.vue';
	import TextField from '@/components/general/TextField.vue';
	import WorkspaceUsers from '@/components/general/WorkspaceUsers.vue';
	import FilterIcon from '@/components/icons/FilterIcon.vue';
	import RemoveSampleTasksButton from '@/components/onboarding/RemoveSampleTasksButton.vue';
	import BoardPreview from '@/components/previews/BoardPreview.vue';
	import ViewportTaskCard from '@/components/tasks/ViewportTaskCard.vue';
	import { BreadcrumbItem, BreadcrumbLink } from '@/components/ui/breadcrumb';
	import { useToast } from '@/components/ui/toast';
	import { setDocumentTitle } from '@/composable/useDocumentTitle';
	import { useFeatureToggles } from '@/composable/useFeatureToggles';
	import { usePusher } from '@/composable/usePusher';
	import { createCardBadgeFeed } from '@/pluginSystem/cardBadges';
	import { pluginState } from '@/pluginSystem/state';
	import { formatStatusName } from '@/utils/statusLabel';
	import {
		formatApiError,
		isAbortError,
		reportApiError,
	} from '@/utils/apiError';
	import {
		createBoardLoader,
		filterBoardTasks,
		MY_PERSONAS_FILTER,
	} from '@/utils/boardLoading';
	import {
		applyTotals,
		BOARD_PAGE_SIZE,
		beginOwnMove,
		bumpColumnEpochs,
		completeOwnMove,
		createColumnPaging,
		createRealtimeBuffer,
		dedupeFirstPages,
		isKeysetResponse,
		loadAllPages,
		loadNextPage,
		mergeRealtimeTask,
		placementAt,
		reloadWindow,
		removeRealtimeTask,
		resyncPagedColumns,
	} from '@/utils/boardColumnPaging';
	import {
		canReorderCards,
		isSubsetFiltered,
		unpagedDropSave,
	} from '@/utils/boardDropPlan';
	import { isLocalWorkspaceId } from '@/local/classify';
	import {
		boardViewQuery,
		isBlockedFilterAllowed,
		resolveOnlyBlockedQuery,
		withBoardView,
	} from '@/utils/boardViewQuery';
	import { boardTaskCounts } from '@/utils/boardSummary';
	import {
		columnWipLimit,
		parseWipLimit,
		statusSavePlan,
		wipBadge,
	} from '@/utils/wipLimit';
	import { currentLocale, t } from '@/i18n';
	import { hexToHsl, hslToHex } from '@/utils/colors';
	import { isDesktopApp } from '@/utils/desktop';
	import {
		parsePriorityFilter,
		serializePriorityFilter,
		sortByPriority,
	} from '@/utils/priority';
	import { createRequestSequence } from '@/utils/requestSequence';
	import { MenuItem } from '@headlessui/vue';
	import { EllipsisVerticalIcon } from '@heroicons/vue/20/solid';
	import ColorPicker from '@radial-color-picker/vue-color-picker';
	import { Loader2, SquareKanban } from 'lucide-vue-next';
	import { markRaw } from 'vue';

	export default {
		name: 'Board',
		provide() {
			return { pluginBadges: this.pluginBadgeFeed.badges };
		},
		components: {
			BoardOutcomeDialog,
			BreadcrumbItem,
			BreadcrumbLink,
			FilterIcon,
			AppTooltip,
			ViewportTaskCard,
			EllipsisVerticalIcon,
			MenuItem,
			Dropdown,
			TextField,
			Modal,
			FiltersBoard,
			Button,
			Draggable,
			ColorPicker,
			Select,
			Confirm,
			WorkspaceUsers,
			BoardTaskCount,
			ColumnSentinel,
			RemoveSampleTasksButton,
			FeatureGate,
			BoardPreview,
			Loader2,
		},

		setup() {
			const pusher = usePusher();
			const { showSurface } = useFeatureToggles();
			const { toast } = useToast();
			return {
				showSurface,
				SquareKanban,
				pusher,
				toast,
			};
		},

		data: () => ({
			title: 'Board',
			user: {
				name: null,
				password: null,
				password_confirmation: null,
			},
			userData: {},
			workspacesData: [],
			workspaceId: 0,
			memberList: null,
			assignablePersonas: [],
			categoryList: null,
			chosenUser: null,
			chosenCategory: null,
			errors: {},
			archivedStatus: null,
			searchText: '',
			filteredTasksArray: [],
			isShowStatusModal: false,
			isCreatingStatus: false,
			statusName: '',
			statusType: '',
			statusColor: '#077fe8',
			statusId: '',
			// TM-1135: board settings of the column in the status modal.
			statusWipLimit: '',
			statusCountsInProgress: true,
			statusOriginal: null,
			// A status created by the modal whose board settings still have to be saved.
			pendingBoardStatusId: null,
			wipCounts: null,
			wipCountsTimer: null,
			wipCountsInterval: null,
			oldColumns: [
				{
					title: 'Backlog',
					status: 'created',
					tasks: [],
				},
				{
					title: 'In Progress',
					status: 'active',
					tasks: [],
				},
				{
					title: 'Hidden',
					status: 'hidden',
					tasks: [],
				},
			],
			columns: [],
			pluginBadgeFeed: markRaw(createCardBadgeFeed()),
			cardHandlerCache: markRaw(new WeakMap()),
			boardFilterToggles: {},
			activeDraggable: false,
			color: {
				hue: 235,
				saturation: 100,
				luminosity: 50,
				alpha: 1,
			},
			isShowColorPicker: false,
			colorTouched: false,
			confirm: null,
			tasks: [],
			isFiltersModalShown: false,
			headerSlotReady: false,
			isDesktop: isDesktopApp(),
			hasHorizontalScroll: false,
			isMobile: window.innerWidth <= 768,
			statuses: null,
			creatingTaskColumnId: null,
			newTaskTitle: '',
			tasksLoaded: false,
			boardLoading: true,
			boardError: '',
			boardReady: false,
			dragSaveQueue: Promise.resolve(),
			outcomeQueue: [],
			outcomeSequence: 0,
			pendingMoveIds: markRaw(new Set()),
			menuMoveIds: markRaw(new Set()),
			loadedSubset: false,
			loadedSorted: false,
			dirtyStatusIds: markRaw(new Set()),
			unpagedRefreshSequence: 0,
			realtimeBuffer: markRaw(createRealtimeBuffer()),
			boardInstanceId: `board-${Date.now()}-${Math.random().toString(36).slice(2)}`,
			totalsTimer: null,
			listTopObserver: null,
			listTopFrame: 0,
			boardInitializing: false,
			boardDisposed: false,
			boardLoader: null,
			columnSequence: createRequestSequence(),
			isShowMoveTasksModal: false,
			sourceColumnForMove: null,
			isShowMobileReorderModal: false,
			mobileReorderColumns: [],
			newCommentTaskIds: new Set(),
			pusherSubscriptionId: '',
		}),

		watch: {
			outcomeScope() {
				this.outcomeQueue = [];
			},
			pluginBadgeKey() {
				this.pluginBadgeFeed.update(
					this.columns.flatMap((column) => column.tasks),
				);
			},
			needsFullLoad() {
				if (!this.boardReady) return;
				this.invalidateColumnLoads();
				this.boardLoader.schedule();
			},
			'$store.state.reloadTasksKey'() {
				this.loadTasks();
			},
			'$store.state.updatedTaskKey'() {
				const updatedTask = this.$store.state.updatedTaskData;
				if (updatedTask) {
					this.updateSingleTaskInBoard(updatedTask);
				}
			},
			'$store.state.createdTaskKey'() {
				const createdTask = this.$store.state.createdTaskData;
				if (createdTask) {
					this.updateSingleTaskInBoard(createdTask);
				}
			},
			'$store.state.deletedTaskKey'() {
				const deletedId = this.$store.state.deletedTaskId;
				if (deletedId) {
					this.removeTaskFromBoard(deletedId);
				}
			},
			'$store.state.currentTaskIdForModal'(newVal, oldVal) {
				if (oldVal && !newVal) {
					this.$nextTick(() => {
						this.updateScrollContainers();
					});
				}
			},
			$route() {
				this.isMobile = window.innerWidth <= 768;
			},

			'$route.query': {
				handler() {
					this.syncBoardFilters();
				},
				deep: true,
			},
			'$store.state.filter': {
				handler() {
					if (!this.boardReady) return;
					this.invalidateColumnLoads();
					this.boardLoader.schedule();
				},
				deep: true,
			},
			blockedFilterAllowed(allowed) {
				if (!allowed && this.$store.state.filter.onlyBlocked) {
					this.$store.commit('updateOnlyBlocked', false);
				}
				if (!allowed && this.$route.query.blocked !== undefined) {
					this.syncBoardQuery();
				}
			},
			'$store.getters.currentWorkspaceId'(next) {
				if (isLocalWorkspaceId(next) && this.$store.state.filter.onlyBlocked) {
					this.$store.commit('updateOnlyBlocked', false);
				}
			},
			pluginBoardFilters(next) {
				const valid = new Set(next.map((filter) => filter.key));
				const kept = Object.fromEntries(
					Object.entries(this.boardFilterToggles).filter(([key]) =>
						valid.has(key),
					),
				);
				if (
					Object.keys(kept).length !==
					Object.keys(this.boardFilterToggles).length
				) {
					this.boardFilterToggles = kept;
				}
			},
		},
		computed: {
			boardSettingsLocked() {
				return (
					!!this.$store.getters.isLocalOnly ||
					isLocalWorkspaceId(this.workspaceId)
				);
			},
			boardFiltered() {
				return (
					!!this.loadedSubset || isSubsetFiltered(this.$store.state.filter)
				);
			},
			hasWipLimits() {
				return this.columns.some(
					(column) => columnWipLimit(column.status) !== null,
				);
			},
			wipBadges() {
				const badges = {};
				for (const column of this.columns) {
					const badge = wipBadge(column, this.boardFiltered, this.wipCounts);
					if (badge) badges[column.status.id] = badge;
				}
				return badges;
			},
			boardScopeActive() {
				const code = this.$route.params.workspace_code;
				return (
					this.boardReady &&
					!this.boardDisposed &&
					!!this.workspaceId &&
					Number(this.$store.getters.currentWorkspaceId) === this.workspaceId &&
					(!code ||
						this.workspacesData.some(
							(item) => item.id === this.workspaceId && item.code === code,
						))
				);
			},
			statusTypes() {
				return ['active', 'hidden', 'archived', 'completed'].map((value) => ({
					value,
					label: this.$t('board.boardPage.statusForm.types.' + value),
				}));
			},
			outcomeScope() {
				const { user, sessionGeneration } = this.$store.state;
				const workspace = Number(this.$store.getters.currentWorkspaceId);
				if (
					!user?.id ||
					!workspace ||
					workspace !== Number(this.workspaceId) ||
					!this.showSurface('comments.composer') ||
					!this.$store.state.userSettings?.askForBoardOutcome
				)
					return '';
				return JSON.stringify([
					sessionGeneration,
					user.id,
					workspace,
					this.$route.params.workspace_code,
				]);
			},
			blockedFilterAllowed() {
				if (this.$store.getters.isLocalOnly) return false;
				if (this.workspaceId) {
					return isBlockedFilterAllowed(false, this.workspaceId);
				}
				if (!this.$route.params.workspace_code) {
					return isBlockedFilterAllowed(
						false,
						this.$store.getters.currentWorkspaceId,
					);
				}
				return true;
			},
			dropPlanState() {
				return {
					sorted: this.loadedSorted || this.prioritySortActive,
					subset:
						this.loadedSubset ||
						isSubsetFiltered({
							...this.$store.state.filter,
							onlyBlocked:
								this.blockedFilterAllowed &&
								!!this.$store.state.filter.onlyBlocked,
						}),
					local:
						!!this.$store.getters.isLocalOnly ||
						isLocalWorkspaceId(this.workspaceId),
				};
			},
			cardsReorderable() {
				return canReorderCards(this.dropPlanState);
			},
			prioritySortActive() {
				return this.$store.state.filter.prioritySort;
			},
			priorityViewActive() {
				const filter = this.$store.state.filter;
				return filter.prioritySort || filter.selectedPriorities.length > 0;
			},
			pluginBadgeKey() {
				return this.columns
					.flatMap((column) => column.tasks)
					.map(
						(t) =>
							`${t.id}:${t.common_time}:${t.approximately_time}:${t.start_time}`,
					)
					.join(',');
			},
			needsFullLoad() {
				const filter = this.$store.state.filter;
				return (
					filter.prioritySort ||
					filter.selectedPriorities.length > 0 ||
					this.activeBoardFilters.length > 0
				);
			},
			workspaceUsers() {
				return this.memberList
					? [{ id: 0, name: t('board.boardPage.allUsers') }, ...this.memberList]
					: [];
			},
			categories() {
				return this.categoryList
					? [
							{ id: 0, title: t('board.boardPage.allCategories') },
							...this.categoryList,
						]
					: [];
			},
			workspaceUsersWithoutAll() {
				return (this.memberList ?? []).filter((user) => user.id !== 0);
			},
			availableColumnsForMove() {
				if (!this.sourceColumnForMove) {
					return [];
				}
				return this.columns.filter(
					(col) => col.status.id !== this.sourceColumnForMove.status.id,
				);
			},
			sprintSummary() {
				return boardTaskCounts(this.columns);
			},
			boardTasks() {
				return this.columns.flatMap((column) => column.tasks || []);
			},
			pluginBoardFilters() {
				return Object.values(pluginState.plugins)
					.filter((plugin) => plugin.status === 'running')
					.flatMap((plugin) =>
						plugin.manifest.contributes.boardFilters.map((filter) => ({
							key: `${plugin.manifest.id}::${filter.id}`,
							pluginId: plugin.manifest.id,
							pluginName: plugin.manifest.name,
							title: filter.title,
							badgeId: filter.badge,
							badgeKey: filter.key,
						})),
					);
			},
			activeBoardFilters() {
				return this.pluginBoardFilters.filter(
					(filter) => this.boardFilterToggles[filter.key],
				);
			},
		},
		methods: {
			formatStatusName,
			offerOutcome(task, source, target, scope) {
				if (
					!scope ||
					this.boardDisposed ||
					scope !== this.outcomeScope ||
					source === target
				)
					return;
				const from = this.statuses.find((s) => s.id === source);
				const to = this.statuses.find((s) => s.id === target);
				const closed = (status) =>
					['completed', 'archived'].includes(status?.type);
				if (from && !closed(from) && closed(to))
					this.outcomeQueue.push({
						id: task.id,
						title: task.title,
						scope,
						sequence: ++this.outcomeSequence,
						workspaceId: this.workspaceId,
					});
			},
			async archiveConfirmed(task, source) {
				if (this.menuMoveIds.has(task.id) || this.pendingMoveIds.has(task.id))
					return;
				const target = this.statuses.find(
					(status) => status.type === 'archived',
				);
				if (!target) {
					this.toast({
						title: t('tasks.boardCard.archiveStatusMissing'),
						description: t('tasks.boardCard.archiveStatusMissingHint'),
						variant: 'destructive',
					});
					return;
				}
				const scope = this.outcomeScope;
				const boardWorkspace = this.workspaceId;
				const generation = this.$store.state.sessionGeneration;
				this.menuMoveIds.add(task.id);
				try {
					const saved = await updateTaskStatus(task.id, target.id);
					if (
						this.boardDisposed ||
						generation !== this.$store.state.sessionGeneration ||
						Number(this.$store.getters.currentWorkspaceId) !== boardWorkspace
					)
						return;
					this.updateSingleTaskInBoard({
						...task,
						...saved,
						status_id: target.id,
					});
					this.offerOutcome(task, source, target.id, scope);
				} catch {
					this.toast({
						title: t('tasks.boardCard.archiveFailed'),
						description: t('tasks.boardCard.tryAgain'),
						variant: 'destructive',
					});
				} finally {
					this.menuMoveIds.delete(task.id);
				}
			},
			dismissOutcome(sequence, posted = false) {
				const outcome = this.outcomeQueue[0];
				if (outcome?.sequence !== sequence) return;
				this.outcomeQueue.shift();
				if (posted) {
					const task = this.boardTasks.find((card) => card.id === outcome.id);
					if (task)
						task.comments_count = (Number(task.comments_count) || 0) + 1;
				}
				if (!this.outcomeQueue.length)
					this.$nextTick(() => {
						const card = this.$refs.boardFocus?.querySelector(
							`[data-task-id="${outcome.id}"]`,
						);
						const focus =
							card?.getClientRects().length &&
							card.querySelector('[data-card-menu]');
						(focus || this.$refs.boardFocus)?.focus();
					});
			},
			toggleBoardFilter(key) {
				this.boardFilterToggles = {
					...this.boardFilterToggles,
					[key]: !this.boardFilterToggles[key],
				};
			},
			taskMatchesBoardFilters(task) {
				if (!this.activeBoardFilters.length) return true;
				const badges = this.pluginBadgeFeed.badges[task.id] || [];
				return this.activeBoardFilters.every((filter) =>
					badges.some(
						(badge) =>
							badge.pluginId === filter.pluginId &&
							badge.badgeId === filter.badgeId &&
							(!filter.badgeKey || badge.key === filter.badgeKey),
					),
				);
			},
			updateSingleTaskInBoard(updatedTask) {
				if (!this.boardScopeActive) return;
				const affectedColumns = this.columns.filter(
					(column) =>
						column.status.id === updatedTask.status_id ||
						column.tasks.some((task) => task.id === updatedTask.id),
				);
				if (isSubsetFiltered(this.$store.state.filter)) {
					const target = updatedTask.status_id;
					if (target != null && !this.pendingMoveIds.has(updatedTask.id)) {
						for (const column of affectedColumns) {
							if (column.status.id !== target)
								column.tasks = column.tasks.filter(
									(task) => task.id !== updatedTask.id,
								);
						}
					}
					const ids = affectedColumns.map((column) => column.status.id);
					if (ids.length)
						void this.refreshFilteredWindows([
							...ids.filter((id) => id !== target),
							...ids.filter((id) => id === target),
						]);
					return;
				}
				if (
					this.pendingMoveIds.size &&
					!this.pendingMoveIds.has(updatedTask.id)
				)
					this.markDirty(
						updatedTask.status_id,
						this.columns.find((c) =>
							c.tasks.some((t) => t.id === updatedTask.id),
						)?.status.id,
					);
				const patch = mergeRealtimeTask(
					this.columns,
					updatedTask,
					this.pendingMoveIds,
					this.dirtyStatusIds,
				);
				this.scheduleTotalsRefresh();
				if (patch === 'reload') {
					this.reloadOrMark(updatedTask.status_id);
					return;
				}
				if (patch === 'ignored') return;
				const affected = new Set(
					affectedColumns.map((column) => column.status.id),
				);
				if (this.prioritySortActive) this.sortColumnsByPriority(affected);
				this.refreshColumnSummaries(affected);
			},
			sortColumnsByPriority(statusIds) {
				for (const column of this.columns) {
					if (statusIds.has(column.status.id))
						column.tasks = sortByPriority(column.tasks);
				}
			},
			removeTaskFromBoard(taskId) {
				if (this.pendingMoveIds.size)
					this.markDirty(
						this.columns.find((c) => c.tasks.some((t) => t.id === taskId))
							?.status.id,
					);
				if (removeRealtimeTask(this.columns, taskId)) {
					this.refreshColumnSummaries();
				}
				this.scheduleTotalsRefresh();
			},
			fetchKeysetPage(statusId, cursor, limit, signal) {
				if (!this.boardScopeActive) throw new Error('Board workspace changed');
				const filter = this.$store.state.filter;
				const params = { limit, fields: 'card' };
				if (isLocalWorkspaceId(this.workspaceId))
					params.workspace_id = this.workspaceId;
				if (cursor) params.cursor = cursor;
				if (filter.searchText) params.search = filter.searchText;
				if (filter.selectedCategory)
					params.project_category_id = filter.selectedCategory;
				if (filter.selectedUser) params.assignee_id = filter.selectedUser;
				if (this.blockedFilterAllowed && filter.onlyBlocked) params.blocked = 1;
				if (filter.selectedPersona === MY_PERSONAS_FILTER)
					params.my_personas = 1;
				else if (filter.selectedPersona)
					params.persona = filter.selectedPersona;
				return getTasksByStatusPage(statusId, params, signal);
			},
			replayBufferedEvents() {
				for (const event of this.realtimeBuffer.take()) {
					if (event.kind === 'update') this.updateSingleTaskInBoard(event.task);
					else if (event.kind === 'remove') this.removeTaskFromBoard(event.id);
					else if (event.kind === 'reload') this.reloadOrMark(event.statusId);
					else this.resyncColumns();
				}
			},
			resyncColumns() {
				for (const statusId of resyncPagedColumns(this.columns))
					this.reloadOrMark(statusId);
			},
			invalidateColumnLoads() {
				bumpColumnEpochs(
					this.columns,
					this.columns.map((c) => c.status.id),
				);
			},
			markDirty(...statusIds) {
				for (const id of statusIds)
					if (id != null) this.dirtyStatusIds.add(Number(id));
			},
			async refreshFilteredWindows(ids) {
				if (!this.boardScopeActive) return;
				if (!this.columns.some((column) => column.paging)) {
					this.boardLoader?.schedule();
					return;
				}
				for (const id of ids) {
					if (!this.boardScopeActive) return;
					if (this.pendingMoveIds.size) this.markDirty(id);
					else await this.refreshFilteredColumn(id);
				}
			},
			async refreshFilteredColumn(id) {
				const column = this.findColumn(id);
				if (!column || !this.boardScopeActive) return;
				if (column.paging) return this.reloadColumnWindow(id);
				const request = ++this.unpagedRefreshSequence;
				column.unpagedRefresh = request;
				const filter = {
					...this.$store.state.filter,
					onlyBlocked:
						this.blockedFilterAllowed && !!this.$store.state.filter.onlyBlocked,
					myUserId: this.$store.state.user?.id,
				};
				try {
					const tasks = await this.fetchUnpagedTasks(id, filter);
					if (
						this.boardScopeActive &&
						column === this.findColumn(id) &&
						column.unpagedRefresh === request
					) {
						column.tasks = filterBoardTasks(tasks, filter);
						this.refreshColumnSummaries(new Set([id]));
					}
				} catch {
					if (this.boardScopeActive)
						this.boardError = t('board.boardPage.errors.refreshColumn');
				}
			},
			reloadOrMark(statusId) {
				if (this.pendingMoveIds.size) this.markDirty(statusId);
				else void this.reloadColumnWindow(Number(statusId));
			},
			async flushDirtyColumns() {
				const ids = [...this.dirtyStatusIds];
				this.dirtyStatusIds.clear();
				for (const id of ids) await this.refreshFilteredColumn(id);
			},
			async loadMoreTasks(column) {
				try {
					await loadNextPage(
						() => this.columns,
						column.status.id,
						this.fetchKeysetPage,
						{ limit: BOARD_PAGE_SIZE, pending: this.pendingMoveIds },
					);
					this.refreshColumnSummaries(new Set([column.status.id]));
				} catch {
					this.boardError = t('board.boardPage.errors.loadMoreTasks');
					const paging = column.paging;
					setTimeout(() => {
						if (!this.boardDisposed) paging.settled++;
					}, 3000);
				}
			},
			async reloadColumnWindow(statusId) {
				try {
					await reloadWindow(
						() => this.columns,
						statusId,
						this.fetchKeysetPage,
						{ limit: BOARD_PAGE_SIZE },
					);
					this.refreshColumnSummaries(new Set([statusId]));
				} catch {
					this.boardError = t('board.boardPage.errors.refreshColumn');
				}
			},
			async ensureColumnComplete(column) {
				if (!column?.paging || column.paging.complete) return true;
				try {
					await loadAllPages(
						() => this.columns,
						column.status.id,
						this.fetchKeysetPage,
						{ pending: this.pendingMoveIds },
					);
				} catch {
					this.toast({
						title: t('board.boardPage.toasts.loadAllFailed.title'),
						description: t('board.boardPage.toasts.loadAllFailed.description'),
						variant: 'destructive',
					});
					return false;
				}
				this.refreshColumnSummaries(new Set([column.status.id]));
				return !!this.findColumn(column.status.id)?.paging?.complete;
			},
			scheduleTotalsRefresh() {
				if (!this.columns.some((c) => c.paging && !c.paging.complete)) return;
				clearTimeout(this.totalsTimer);
				this.totalsTimer = setTimeout(() => {
					void this.refreshTotals();
				}, 800);
			},
			async refreshTotals() {
				if (this.boardDisposed) return;
				const targets = this.columns.filter(
					(c) => c.paging && !c.paging.complete,
				);
				await Promise.all(
					targets.map(async (column) => {
						const paging = column.paging;
						try {
							const page = await this.fetchKeysetPage(
								column.status.id,
								null,
								1,
							);
							if (this.findColumn(column.status.id)?.paging === paging)
								applyTotals(paging, page.meta);
						} catch {}
					}),
				);
				if (!this.boardDisposed) this.refreshColumnSummaries();
			},
			refreshColumnSummaries(affected = null) {
				this.columns = this.columns.map((column) => {
					if (affected && !affected.has(column.status.id)) return column;
					const tasksInColumn = column.tasks;
					const paging = column.paging;
					const serverTotals =
						paging && !paging.complete && paging.total !== undefined;
					const taskCount = serverTotals ? paging.total : tasksInColumn.length;
					const summary = serverTotals
						? Number(paging.totalSeconds) || 0
						: tasksInColumn.reduce(
								(acc, task) => (task.common_time || 0) + acc,
								0,
							);
					const summaryInHours = this.formatTime(summary);
					const overtimeSeconds = serverTotals
						? Number(paging.totalOvertimeSeconds) || 0
						: this.calculateColumnOvertime(tasksInColumn);
					const overtimeFormatted = this.formatOvertime(overtimeSeconds);

					return {
						...column,
						summary: summaryInHours,
						taskCount: taskCount,
						overtime: overtimeFormatted,
					};
				});
				// Column contents changed (load, move, realtime): the unfiltered limit counts may have too.
				this.scheduleWipCountsRefresh();
			},
			scrollHorizontally() {
				document.querySelector('.board-container').scrollTo({
					left: document.querySelector('.board-container').scrollLeft + 200,
					behavior: 'smooth',
				});
			},
			getStatusToneBg(status) {
				const type = status?.type;
				const map = {
					default: 'bg-status-todo',
					active: 'bg-status-progress',
					hidden: 'bg-status-fix',
					completed: 'bg-status-done',
					archived: 'bg-line-strong',
				};
				return map[type] || 'bg-line-strong';
			},
			getStatusBadgeClass(status) {
				const type = status?.type;
				const map = {
					default: 'bg-status-todo-bg text-status-todo-fg',
					active: 'bg-status-progress-bg text-status-progress-fg',
					hidden: 'bg-status-fix-bg text-status-fix-fg',
					completed: 'bg-status-done-bg text-status-done-fg',
					archived: 'bg-surface-sunken text-ink-subtle',
				};
				return map[type] || 'bg-surface-sunken text-ink-muted';
			},
			onColorSelect() {
				this.commitPickedColor();
			},
			applyColor() {
				this.commitPickedColor();
				this.closePickerModal();
			},
			/**
			 * Only rewrite the hex when the wheel was actually moved: the HSL round-trip
			 * rounds to whole degrees / percents and would shift an untouched colour by a
			 * channel or two (#1d4ed8 -> #1d4fd7).
			 */
			commitPickedColor() {
				if (!this.colorTouched) {
					return;
				}
				this.statusColor = hslToHex(
					this.color.hue,
					this.color.saturation,
					this.color.luminosity,
				);
			},
			handleFilter() {
				this.isFiltersModalShown = !this.isFiltersModalShown;
			},
			closeFilterModal() {
				this.isFiltersModalShown = false;
			},

			onInput(hue) {
				this.colorTouched = true;
				this.color.hue = hue;
			},
			/**
			 * The radial picker only edits the hue; saturation and lightness come from the
			 * status colour itself, so opening the picker and applying without moving keeps
			 * the exact colour instead of snapping to the fully saturated hue (TM-135).
			 */
			setColorFromHex(hex) {
				this.colorTouched = false;
				const { h, s, l } = hexToHsl(hex || '#0044ff');
				this.color.hue = h;
				this.color.saturation = s;
				this.color.luminosity = l;
			},
			handleChosenUserUpdate(newChosenUser) {
				this.chosenUser = newChosenUser;
			},
			handleChosenCategory(newChosenCategory) {
				this.chosenCategory = newChosenCategory;
			},
			openPickerModal() {
				this.isShowColorPicker = true;
				this.$store.commit('openModal');
			},
			closingModal() {
				if (this.isShowStatusModal && this.isShowColorPicker) {
					this.isShowColorPicker = false;
					this.$store.commit('closeModal');
					return;
				}
				if (!this.isShowColorPicker) {
					this.closeModal();
					return;
				}
			},
			closeModal() {
				this.clearStatus();
				this.isShowStatusModal = false;
				this.isShowColorPicker = false;
				this.setColorFromHex(this.statusColor);
				this.$store.commit('resetOpenModals');
			},
			closePickerModal() {
				this.isShowColorPicker = false;
				this.setColorFromHex(this.statusColor);
				this.$store.commit('closeModal');
			},
			clearStatus() {
				this.statusName = '';
				this.statusType = '';
				this.statusColor = '#077fe8';
				this.statusWipLimit = '';
				this.statusCountsInProgress = true;
				this.statusOriginal = null;
				this.pendingBoardStatusId = null;
				this.errors = {};
			},
			async saveNewStatus() {
				const wipLimit = this.boardSettingsLocked
					? null
					: parseWipLimit(this.statusWipLimit);
				if (wipLimit === undefined) {
					this.errors = {
						wip_limit: [t('board.boardPage.statusForm.wipLimitInvalid')],
					};
					return;
				}
				const edited = {
					name: this.statusName,
					type: this.statusType,
					color: this.statusColor,
					wipLimit,
					countsInProgress: !!this.statusCountsInProgress,
				};
				// A retry after a failed settings save must not create the status again.
				const plan = this.pendingBoardStatusId
					? { shared: null, board: statusSavePlan(null, edited).board }
					: statusSavePlan(
							this.isCreatingStatus ? null : this.statusOriginal,
							edited,
						);
				if (this.boardSettingsLocked) plan.board = null;

				let statusId = this.pendingBoardStatusId || this.statusId;
				try {
					if (plan.shared && this.isCreatingStatus) {
						const created = await createStatus(this.workspaceId, plan.shared);
						statusId = created?.id;
						if (plan.board && statusId) this.pendingBoardStatusId = statusId;
					} else if (plan.shared) {
						await updateStatus(this.statusId, plan.shared);
						// A retry of failed board settings must not send the same PUT again.
						if (this.statusOriginal)
							this.statusOriginal = { ...this.statusOriginal, ...plan.shared };
					}
				} catch (error) {
					if (error) {
						this.errors = error.response?.data?.errors || {};
					}
					return;
				}
				if (plan.board && statusId) {
					try {
						await updateStatusBoardSettings(
							this.workspaceId,
							Number(statusId),
							plan.board,
						);
						this.pendingBoardStatusId = null;
					} catch (error) {
						// The status itself is saved; only the board settings are retried.
						if (plan.shared) {
							await this.loadColumns();
							await this.loadTasks();
						}
						this.errors = {
							wip_limit: [
								error?.response?.data?.message ||
									t('board.boardPage.statusForm.boardSettingsFailed'),
							],
						};
						return;
					}
				}
				this.closeModal();
				await this.loadColumns();
				await this.loadTasks();
			},
			showConfirm(title, body, action) {
				this.confirm = { title, body, action };
			},
			async deleteStatus() {
				const deleteStatusConfirmation = async () => {
					await deleteStatus(this.statusId);
					this.closeModal();
					this.confirm = undefined;
					// this.showAlert('Saved', 'The status was deleted');
					await this.loadColumns();
					await this.loadTasks();
				};
				this.showConfirm(
					t('board.boardPage.confirms.deleteStatus.title'),
					t('board.boardPage.confirms.deleteStatus.body'),
					deleteStatusConfirmation,
				);
			},
			openStatusModal(column) {
				this.isShowStatusModal = true;
				this.isCreatingStatus = false;
				this.statusType = column.status.type;
				this.statusName = column.status.name;
				this.statusColor = column.status.color;
				this.statusId = column.status.id;
				const limit = columnWipLimit(column.status);
				this.statusWipLimit = limit === null ? '' : String(limit);
				this.statusCountsInProgress =
					column.status.pivot?.counts_in_progress !== false;
				this.statusOriginal = {
					name: column.status.name,
					type: column.status.type,
					color: column.status.color,
					wipLimit: limit,
					countsInProgress: this.statusCountsInProgress,
				};
				this.pendingBoardStatusId = null;
				this.setColorFromHex(this.statusColor);
			},
			wipTitle(badge) {
				if (!badge) return '';
				const text = t('board.boardPage.wipLimit.tooltip', {
					count: badge.count,
					limit: badge.limit,
				});
				return badge.unfiltered
					? `${text} ${t('board.boardPage.wipLimit.filtersIgnored')}`
					: text;
			},
			async refreshWipCounts() {
				if (this.boardDisposed || this.boardSettingsLocked) return;
				if (!this.workspaceId || !this.hasWipLimits) {
					this.wipCounts = null;
					return;
				}
				const workspaceId = this.workspaceId;
				try {
					const counts = await getStatusTaskCounts(workspaceId);
					if (!this.boardDisposed && this.workspaceId === workspaceId)
						this.wipCounts = counts;
				} catch (e) {
					console.error('Failed to load column task counts:', e);
				}
			},
			scheduleWipCountsRefresh() {
				if (this.boardSettingsLocked || !this.hasWipLimits) return;
				clearTimeout(this.wipCountsTimer);
				this.wipCountsTimer = setTimeout(() => {
					void this.refreshWipCounts();
				}, 1000);
			},
			openTaskModal(column) {
				this.$store.commit('setShowCreatingTaskModal', column.status.id);
			},
			async onEnd({ to, from, item, oldIndex, newIndex }) {
				if (from === to && oldIndex === newIndex) return;
				const status = Number(to.dataset.status);
				const sourceStatus = Number(from.dataset.status);
				const id = Number(item.dataset.taskId);
				const task = this.columns
					.flatMap((column) => column.tasks)
					.find((task) => task.id === id);
				if (!task) return;
				const sorted = this.prioritySortActive;
				const target = this.findColumn(status);
				if (
					target &&
					(target.paging || this.findColumn(sourceStatus)?.paging)
				) {
					const index = target.tasks.findIndex((t) => t.id === id);
					if (index === -1) return;
					task.status_id = status;
					await this.moveCardKeyset(
						task,
						sourceStatus,
						status,
						placementAt(target.tasks, index),
					);
					return;
				}
				if (sorted && target)
					this.sortColumnsByPriority(new Set([target.status.id]));
				const plan = unpagedDropSave(this.dropPlanState);
				const visible = target
					? target.tasks.filter(
							(t) => t.id === id || this.taskMatchesBoardFilters(t),
						)
					: [];
				const index = visible.findIndex((t) => t.id === id);
				const placement =
					plan === 'move' && index !== -1 ? placementAt(visible, index) : null;
				this.refreshColumnSummaries(new Set([sourceStatus, status]));
				const dropOrder = (statusId) =>
					plan === 'orders' ? this.findColumn(statusId)?.tasks.slice() : null;
				const targetTasks = dropOrder(status);
				const sourceTasks = sourceStatus !== status && dropOrder(sourceStatus);
				const scope = this.outcomeScope;
				let moveFailed = false;
				this.dragSaveQueue = this.dragSaveQueue
					.then(async () => {
						if (placement) {
							await moveTask(
								id,
								{ status_id: status, ...placement },
								this.boardInstanceId,
							);
							task.status_id = status;
							this.offerOutcome(task, sourceStatus, status, scope);
							return;
						}
						if (sourceStatus !== status) {
							await updateTaskStatus(id, status);
							this.offerOutcome(task, sourceStatus, status, scope);
						}
						task.status_id = status;
						if (targetTasks) await this.saveOrders(targetTasks);
						if (sourceTasks) await this.saveOrders(sourceTasks);
					})
					.catch(() => {
						if (placement) moveFailed = true;
						else this.boardError = t('board.boardPage.errors.saveOrder');
					});
				await this.dragSaveQueue;
				if (moveFailed) await this.reloadAfterFailedMove();
				else if (plan === 'status' && this.dropPlanState.local)
					await this.loadTasks();
			},
			async moveCardKeyset(task, sourceStatus, targetStatus, placement) {
				const scope = this.outcomeScope;
				const id = task.id;
				beginOwnMove(
					this.columns,
					id,
					[sourceStatus, targetStatus],
					this.pendingMoveIds,
				);
				this.dragSaveQueue = this.dragSaveQueue
					.then(async () => {
						const result = await completeOwnMove({
							getColumns: () => this.columns,
							taskId: id,
							sourceStatus,
							targetStatus,
							pending: this.pendingMoveIds,
							send: async () => {
								const result = await moveTask(
									id,
									{ status_id: targetStatus, ...placement },
									this.boardInstanceId,
								);
								this.offerOutcome(task, sourceStatus, targetStatus, scope);
								return result;
							},
							fetchPage: this.fetchKeysetPage,
							limit: BOARD_PAGE_SIZE,
						});

						if (!result.ok && result.error?.response?.status !== 409)
							this.boardError = t('board.boardPage.errors.moveRefreshed');
						if (this.pendingMoveIds.size === 0) await this.flushDirtyColumns();
						this.refreshColumnSummaries();
						this.scheduleTotalsRefresh();
					})
					.catch(() => {
						this.pendingMoveIds.delete(id);
						this.boardError = t('board.boardPage.errors.moveRestore');
					});
				await this.dragSaveQueue;
			},
			async onMove() {
				// The Java API's pivot carries only { is_active, order } (Laravel also
				// echoed status_id), so take the id from the status itself.
				const sortedStats = this.columns.map((col, index) => {
					col.status.pivot.order = index + 1;
					return { status_id: col.status.id, order: index + 1 };
				});

				await updateWorkspaceOrder(this.workspaceId, {
					statuses_with_order: sortedStats,
				});
			},
			async saveOrders(tasks) {
				const orders = [];
				tasks.forEach(({ id }, index) => {
					orders.push({
						id: id,
						order: index + 1,
					});
				});

				await updateTaskOrders({
					tasks: orders,
				});
			},
			cardHandlers(task) {
				let handlers = this.cardHandlerCache.get(task);
				if (!handlers) {
					const columnOf = () =>
						this.columns.find((column) =>
							column.tasks.some((t) => t.id === task.id),
						);
					handlers = {
						onMoveToTop: () => this.handleMoveToTop(task, columnOf()),
						onMoveToBottom: () => this.handleMoveToBottom(task, columnOf()),
						onMoveToStatus: (statusId, keyboard) =>
							this.handleMoveToStatus(task, columnOf(), statusId, keyboard),
						onTaskDeleted: () => this.removeTaskFromBoard(task.id),
					};
					this.cardHandlerCache.set(task, handlers);
				}
				return handlers;
			},
			async handleMoveToTop(task, column) {
				if (!this.cardsReorderable) return;
				const taskIndex = column.tasks.findIndex((t) => t.id === task.id);
				const plan = column.paging ? null : unpagedDropSave(this.dropPlanState);
				if (taskIndex === -1 || (taskIndex === 0 && plan !== 'move')) {
					return;
				}
				if (column.paging) {
					column.tasks.splice(taskIndex, 1);
					column.tasks.unshift(task);
					await this.moveCardKeyset(task, column.status.id, column.status.id, {
						position: 'top',
					});
					return;
				}

				column.tasks.splice(taskIndex, 1);
				column.tasks.unshift(task);
				if (plan === 'move') {
					await this.queueMove(task, column.status.id, { position: 'top' });
					return;
				}
				await this.queueOrderSave(column.tasks.slice());
			},
			async handleMoveToBottom(task, column) {
				if (!this.cardsReorderable) return;
				const taskIndex = column.tasks.findIndex((t) => t.id === task.id);
				const plan = column.paging ? null : unpagedDropSave(this.dropPlanState);
				const last = taskIndex === column.tasks.length - 1;
				if (taskIndex === -1 || (last && plan !== 'move')) {
					return;
				}
				if (column.paging) {
					column.tasks.splice(taskIndex, 1);
					if (column.paging.complete) column.tasks.push(task);
					await this.moveCardKeyset(task, column.status.id, column.status.id, {
						position: 'bottom',
					});
					return;
				}

				column.tasks.splice(taskIndex, 1);
				column.tasks.push(task);
				if (plan === 'move') {
					await this.queueMove(task, column.status.id, { position: 'bottom' });
					return;
				}
				await this.queueOrderSave(column.tasks.slice());
			},
			async handleMoveToStatus(task, column, statusId, keyboard = false) {
				const target = this.findColumn(statusId);
				if (!column || !target || target === column) return;
				if (this.pendingMoveIds.has(task.id) || this.menuMoveIds.has(task.id))
					return;
				const index = column.tasks.findIndex((t) => t.id === task.id);
				if (index === -1) return;
				const sourceStatus = column.status.id;
				const targetStatus = target.status.id;
				column.tasks.splice(index, 1);
				target.tasks.unshift(task);
				task.status_id = targetStatus;
				if (keyboard) this.focusMovedCard(task.id);
				if (target.paging || column.paging) {
					this.menuMoveIds.add(task.id);
					try {
						await this.moveCardKeyset(task, sourceStatus, targetStatus, {
							position: 'top',
						});
					} finally {
						this.menuMoveIds.delete(task.id);
					}
					const landed = this.findColumn(targetStatus)?.tasks.some(
						(t) => t.id === task.id,
					);
					if (keyboard && !landed) this.focusMovedCard(task.id);
					return;
				}
				const sorted = this.prioritySortActive;
				if (sorted) this.sortColumnsByPriority(new Set([targetStatus]));
				this.refreshColumnSummaries(new Set([sourceStatus, targetStatus]));
				const local = this.dropPlanState.local;
				const saveOrder =
					local && unpagedDropSave(this.dropPlanState) === 'orders';
				const targetTasks = saveOrder ? target.tasks.slice() : null;
				const sourceTasks = saveOrder ? column.tasks.slice() : null;
				let failed = false;
				const scope = this.outcomeScope;
				let statusSaved = false;
				this.menuMoveIds.add(task.id);
				try {
					this.dragSaveQueue = this.dragSaveQueue
						.then(async () => {
							if (!local) {
								await moveTask(
									task.id,
									{ status_id: targetStatus, position: 'top' },
									this.boardInstanceId,
								);
								this.offerOutcome(task, sourceStatus, targetStatus, scope);
								return;
							}
							await updateTaskStatus(task.id, targetStatus);
							statusSaved = true;
							this.offerOutcome(task, sourceStatus, targetStatus, scope);
							if (targetTasks) await this.saveOrders(targetTasks);
							if (sourceTasks) await this.saveOrders(sourceTasks);
						})
						.catch(() => {
							failed = true;
						});
					await this.dragSaveQueue;
					if (!failed) {
						if (local && !saveOrder) await this.loadTasks();
						return;
					}
					await this.loadTasks();
					if (!this.boardError)
						this.boardError = t(
							statusSaved
								? 'board.boardPage.errors.saveOrder'
								: 'board.boardPage.errors.moveRefreshed',
						);
					if (keyboard) this.focusMovedCard(task.id);
				} finally {
					this.menuMoveIds.delete(task.id);
				}
			},
			focusMovedCard(taskId) {
				const findCard = () =>
					document.querySelector(`.board-container [data-task-id="${taskId}"]`);
				this.$nextTick(() =>
					requestAnimationFrame(async () => {
						const card = findCard();
						if (!card || card.classList.contains('hidden')) return;
						if (!card.querySelector('[data-card-menu]')) {
							card.focus?.();
							await this.$nextTick();
						}
						findCard()?.querySelector('[data-card-menu]')?.focus();
					}),
				);
			},
			watchListTop() {
				if (!(this.$el instanceof HTMLElement)) return;
				window.addEventListener('resize', this.scheduleListTop);
				if (typeof ResizeObserver !== 'undefined') {
					this.listTopObserver = markRaw(
						new ResizeObserver(this.scheduleListTop),
					);
					this.listTopObserver.observe(this.$el);
					this.listTopObserver.observe(document.body);
				}
				this.scheduleListTop();
			},
			scheduleListTop() {
				cancelAnimationFrame(this.listTopFrame);
				this.listTopFrame = requestAnimationFrame(() => {
					const lists = this.$el?.querySelectorAll?.('.board-card') ?? [];
					for (const list of lists) {
						const rect = list.getBoundingClientRect();
						if (!rect.height && !rect.width) continue;
						const top = Math.max(0, Math.round(rect.top));
						list.style.setProperty('--board-list-top', `${top}px`);
					}
				});
			},
			async queueMove(task, statusId, placement) {
				let failed = false;
				this.dragSaveQueue = this.dragSaveQueue
					.then(() =>
						moveTask(
							task.id,
							{ status_id: statusId, ...placement },
							this.boardInstanceId,
						),
					)
					.catch(() => {
						failed = true;
					});
				await this.dragSaveQueue;
				if (failed) await this.reloadAfterFailedMove();
			},
			async reloadAfterFailedMove() {
				await this.loadTasks();
				if (!this.boardError)
					this.boardError = t('board.boardPage.errors.moveRefreshed');
			},
			queueOrderSave(tasks) {
				this.dragSaveQueue = this.dragSaveQueue
					.then(() => this.saveOrders(tasks))
					.catch(() => {
						this.boardError = t('board.boardPage.errors.saveOrder');
					});
				return this.dragSaveQueue;
			},
			findTask(status, taskId) {
				const column = this.findColumn(status);
				if (!column) {
					return null;
				}
				const { tasks } = column;
				for (let i = 0; i < tasks.length; ++i) {
					const task = tasks[i];
					if (task.id === taskId) {
						return task;
					}
				}
				return null;
			},
			async archiveColumnTasks(column) {
				if (!column) {
					return null;
				}
				if (!(await this.ensureColumnComplete(column))) return;
				column = this.findColumn(column.status.id) ?? column;
				const { tasks } = column;
				const taskIds = tasks.map((t) => t.id);
				if (!taskIds.length) {
					this.toast({ title: t('board.boardPage.toasts.noTasksToArchive') });
					return;
				}
				const archiveStatus = this.statuses?.find((s) => s.type === 'archived');
				if (!archiveStatus) {
					this.toast({
						title: t('board.boardPage.toasts.archiveStatusMissing.title'),
						description: t(
							'board.boardPage.toasts.archiveStatusMissing.description',
						),
						variant: 'destructive',
					});
					return;
				}
				const archiveAll = async () => {
					this.confirm = undefined;
					try {
						await updateStatusOfTasks(taskIds, archiveStatus.id);
						await this.loadTasks();
					} catch {
						this.toast({
							title: t('board.boardPage.toasts.archiveFailed.title'),
							description: t(
								'board.boardPage.toasts.archiveFailed.description',
							),
							variant: 'destructive',
						});
					}
				};
				this.showConfirm(
					t('board.boardPage.confirms.archive.title', taskIds.length),
					t('board.boardPage.confirms.archive.body', {
						name: column.status.name,
					}),
					archiveAll,
				);
			},
			async openMoveTasksModal(column) {
				if (!(await this.ensureColumnComplete(column))) return;
				this.sourceColumnForMove = this.findColumn(column.status.id) ?? column;
				this.isShowMoveTasksModal = true;
				this.$store.commit('openModal');
			},
			closeMoveTasksModal() {
				this.isShowMoveTasksModal = false;
				this.sourceColumnForMove = null;
				this.$store.commit('closeModal');
			},
			openMobileReorderModal() {
				this.mobileReorderColumns = JSON.parse(JSON.stringify(this.columns));
				this.isShowMobileReorderModal = true;
				this.$store.commit('openModal');
			},
			closeMobileReorderModal() {
				this.isShowMobileReorderModal = false;
				this.mobileReorderColumns = [];
				this.$store.commit('closeModal');
			},
			async saveMobileReorder() {
				const sortedStats = this.mobileReorderColumns.map((col, index) => {
					col.status.pivot.order = index + 1;
					const { status_id, order } = col.status.pivot;
					return { status_id, order };
				});

				await updateWorkspaceOrder(this.workspaceId, {
					statuses_with_order: sortedStats,
				});

				await this.loadColumns();
				await this.loadTasks();
				this.closeMobileReorderModal();
			},
			async moveAllTasksToColumn(targetColumn) {
				if (!this.sourceColumnForMove || !targetColumn) {
					return;
				}

				const { tasks } = this.sourceColumnForMove;
				if (tasks.length === 0) {
					this.closeMoveTasksModal();
					return;
				}

				const taskIds = tasks.map((t) => t.id);
				const targetStatusId = targetColumn.status.id;
				const sourceColumnTitle = this.sourceColumnForMove.title;
				const targetColumnTitle = targetColumn.title;
				const taskCount = tasks.length;

				const confirmMove = async () => {
					try {
						await updateStatusOfTasks(taskIds, targetStatusId);
						this.confirm = undefined;
						await this.loadTasks();
					} catch (error) {
						console.error('Failed to move tasks:', error);
						this.confirm = undefined;
					}
				};

				this.closeMoveTasksModal();
				this.showConfirm(
					t('board.boardPage.confirms.move.title'),
					t('board.boardPage.confirms.move.body', {
						count: taskCount,
						source: sourceColumnTitle,
						target: targetColumnTitle,
					}),
					confirmMove,
				);
			},
			findColumn(status) {
				const { columns } = this;
				for (let i = 0; i < columns.length; ++i) {
					const column = columns[i];
					if (column.status.id === status) {
						return column;
					}
				}
				return null;
			},
			async loadColumns() {
				const request = this.columnSequence.begin();
				const columns = [];
				const statuses = await getWorkspaceStatuses();
				if (!this.columnSequence.isCurrent(request)) return;
				this.statuses = statuses;
				this.statuses.sort((a, b) => a.pivot.order - b.pivot.order);

				for (let i = 0; i < this.statuses.length; ++i) {
					let status = this.statuses[i];
					if (status.type === 'archived') {
						this.archivedStatus = status;
						continue;
					}

					columns.push({
						title: status.name,
						status: status,
						tasks:
							this.columns.find((column) => column.status.id === status.id)
								?.tasks || [],
						paging: this.columns.find(
							(column) => column.status.id === status.id,
						)?.paging,
					});
				}

				await this.$nextTick(() => {
					if (this.columnSequence.isCurrent(request)) this.columns = columns;
				});
			},
			handleSearchTextChanged(newValue) {
				this.searchText = newValue;
			},
			formatTime(taskTime) {
				if (taskTime < 3600) {
					const min = Math.ceil(taskTime / 60);
					return t('board.duration.minutes', { n: min });
				} else {
					const hoursDecimal = taskTime / 3600;
					const formatted = new Intl.NumberFormat(currentLocale(), {
						minimumFractionDigits: 2,
						maximumFractionDigits: 2,
						useGrouping: false,
					}).format(hoursDecimal);
					return t('board.duration.hours', { n: formatted });
				}
			},
			getApproximatelyTime(task) {
				if (task.approximately_time) {
					return parseInt(task.approximately_time, 10);
				}
				const setting = task.settings?.find(
					(s) => s.key === 'approximately_time',
				);
				if (setting) {
					return parseInt(setting.value || setting.pivot?.value, 10);
				}
				return 0;
			},
			formatOvertime(overtimeSeconds) {
				if (overtimeSeconds <= 0) return null;
				const hours = Math.floor(overtimeSeconds / 3600);
				const minutes = Math.floor((overtimeSeconds % 3600) / 60);
				const parts = [];
				if (hours > 0) {
					parts.push(t('tasks.duration.hoursShort', { n: hours }));
				}
				if (minutes > 0) {
					parts.push(t('tasks.duration.minutesShort', { n: minutes }));
				}
				return parts.length > 0 ? parts.join(' ') : null;
			},
			calculateColumnOvertime(tasks) {
				let overtime = 0;
				for (const task of tasks) {
					const approximatelyTime = this.getApproximatelyTime(task);
					if (approximatelyTime > 0) {
						const currentTime = task.common_time || 0;
						if (currentTime > approximatelyTime) {
							overtime += currentTime - approximatelyTime;
						}
					}
				}
				return overtime;
			},
			loadTasks() {
				if (!this.boardReady || this.boardDisposed) return;
				return this.boardLoader?.run();
			},
			fetchUnpagedTasks(statusId, filter, signal) {
				if (!this.boardScopeActive) throw new Error('Board workspace changed');
				return getSortedTasksByStatus(statusId, {
					params: {
						fields: 'card',
						'order[column]': 'order',
						'order[direction]': 'asc',
						...(isLocalWorkspaceId(this.workspaceId)
							? { workspace_id: this.workspaceId }
							: {}),
						...(filter.searchText ? { search: filter.searchText } : {}),
						...(filter.onlyBlocked ? { blocked: 1 } : {}),
					},
					signal,
				});
			},
			async fetchBoardTasks(signal) {
				if (!this.boardScopeActive) throw new Error('Board workspace changed');
				this.realtimeBuffer.begin();
				const columns = this.columns;
				const filter = {
					...this.$store.state.filter,
					onlyBlocked:
						this.blockedFilterAllowed && !!this.$store.state.filter.onlyBlocked,
					myUserId: this.$store.state.user?.id,
				};
				const keyset = !this.needsFullLoad && !this.$store.getters.isLocalOnly;
				const results = await Promise.all(
					columns.map(async (column) => {
						if (keyset) {
							try {
								const page = await this.fetchKeysetPage(
									column.status.id,
									null,
									BOARD_PAGE_SIZE,
									signal,
								);
								if (isKeysetResponse(page)) return { page };
							} catch (error) {
								if (isAbortError(error) || signal?.aborted) throw error;
								const status = error?.response?.status;
								if (status === 401 || status === 403) throw error;
							}
						}
						return {
							tasks: await this.fetchUnpagedTasks(
								column.status.id,
								filter,
								signal,
							),
						};
					}),
				);
				const pages = dedupeFirstPages(
					results.map((result) => result.page ?? { data: [] }),
				);
				return columns.map((column, index) => {
					const { page, tasks } = results[index];
					if (!page)
						return {
							...column,
							tasks: filterBoardTasks(tasks, filter),
							paging: undefined,
						};
					return {
						...column,
						tasks: pages[index],
						paging: createColumnPaging(page.meta),
					};
				});
			},
			syncBoardFilters(query = this.$route.query) {
				this.$store.commit(
					'updateSearchText',
					typeof query.search === 'string' ? query.search : '',
				);
				this.$store.commit('updateSelectedUser', Number(query.user) || 0);
				this.$store.commit(
					'updateSelectedPersona',
					query.my_personas === '1'
						? MY_PERSONAS_FILTER
						: typeof query.persona === 'string'
							? query.persona
							: '',
				);
				this.$store.commit(
					'updateSelectedCategory',
					Number(query.category) || 0,
				);
				const priorities = parsePriorityFilter(query.priority);
				if (
					priorities.join(',') !==
					serializePriorityFilter(this.$store.state.filter.selectedPriorities)
				)
					this.$store.commit('updateSelectedPriorities', priorities);
				this.$store.commit('updatePrioritySort', query.priority_sort === '1');
				this.$store.commit(
					'updateOnlyBlocked',
					resolveOnlyBlockedQuery(query, this.blockedFilterAllowed),
				);
				if (
					!this.blockedFilterAllowed &&
					this.$route.query.blocked !== undefined
				) {
					this.syncBoardQuery();
				}
			},
			syncBoardQuery() {
				const query = withBoardView(
					this.$route.query,
					boardViewQuery(this.$store.state.filter, {
						allowBlocked: this.blockedFilterAllowed,
					}),
				);
				if (JSON.stringify(query) !== JSON.stringify(this.$route.query)) {
					void this.$router.replace({
						path: this.$route.path,
						query,
						hash: this.$route.hash,
					});
				}
			},
			async retryBoard() {
				if (this.boardDisposed) return;
				if (!this.boardReady) {
					await this.initializeBoard();
					return;
				}
				this.boardLoading = true;
				this.boardError = '';
				try {
					await this.loadColumns();
					await this.loadTasks();
				} catch (error) {
					if (!this.boardDisposed && !isAbortError(error)) {
						reportApiError('Board.retryBoard', error);
						this.boardError = formatApiError(
							error,
							t('board.boardPage.errors.refreshBoard'),
						);
						this.boardLoading = false;
					}
				}
			},
			async initializeBoard() {
				if (this.boardInitializing || this.boardDisposed) return;
				this.boardInitializing = true;
				this.boardLoading = true;
				this.boardError = '';
				try {
					const user = this.$store.state.user?.id
						? this.$store.state.user
						: await getUser();
					if (this.boardDisposed) return;
					const workspaceCode = this.$route.params.workspace_code;
					const currentWorkspaceId = (
						available = this.$store.state.workspaces,
					) =>
						Number(
							workspaceCode
								? available.find(
										(workspace) => workspace.code === workspaceCode,
									)?.id
								: this.$store.getters.currentWorkspaceId,
						) || 0;
					const personasEnabled = () =>
						this.$store.getters['featureToggles/isFeatureEnabled']('personas');
					const fetchMembers = (id) =>
						id ? getWorkspaceMembers(id).catch(() => null) : [];
					const fetchPersonas = (id) =>
						id && personasEnabled()
							? getAssignablePersonas(id).catch(() => [])
							: null;
					const guessedWorkspaceId = currentWorkspaceId();
					let [workspaces, categories, users, personas] = await Promise.all([
						getWorkspaces(),
						getCategories(),
						fetchMembers(guessedWorkspaceId),
						fetchPersonas(guessedWorkspaceId),
						this.loadColumns(),
						getUserSettings().catch(() => {}),
					]);
					if (this.boardDisposed) return;
					const resolvedWorkspaceId = currentWorkspaceId(workspaces);
					if (
						!resolvedWorkspaceId ||
						Number(this.$store.getters.currentWorkspaceId) !==
							resolvedWorkspaceId
					) {
						this.boardError = t('board.boardPage.errors.loadBoard');
						this.boardLoading = false;
						return;
					}
					this.workspaceId = resolvedWorkspaceId;
					if (!this.blockedFilterAllowed) {
						if (this.$store.state.filter.onlyBlocked) {
							this.$store.commit('updateOnlyBlocked', false);
						}
						if (this.$route.query.blocked !== undefined) {
							this.syncBoardQuery();
						}
					}
					if (this.workspaceId !== guessedWorkspaceId) {
						[users, personas] = await Promise.all([
							fetchMembers(this.workspaceId),
							fetchPersonas(this.workspaceId),
							this.loadColumns(),
						]);
						if (this.boardDisposed) return;
					}
					this.userData = user;
					this.workspacesData = workspaces;
					this.categoryList = categories;
					if (this.workspaceId) {
						if (users === null)
							users = await getWorkspaceMembers(this.workspaceId);
						if (this.boardDisposed) return;
						this.memberList = users;
						this.assignablePersonas =
							personas ?? (await fetchPersonas(this.workspaceId)) ?? [];
						if (this.boardDisposed) return;
					}
					if (this.boardDisposed) return;
					this.boardReady = true;
					await this.loadTasks();
					if (this.boardDisposed) return;
					// Bulk status moves and category transfers send no realtime event, so limit counts are
					// also refreshed once a minute while the board is visible.
					clearInterval(this.wipCountsInterval);
					this.wipCountsInterval = setInterval(() => {
						if (document.visibilityState === 'visible')
							void this.refreshWipCounts();
					}, 60000);
					this.setColorFromHex(this.statusColor);
					if (this.workspaceId) {
						this.pusherSubscriptionId = this.pusher.subscribeToWorkspace(
							this.workspaceId,
							{
								onTaskUpdated: (task, action, _userId, sourceInstanceId) => {
									if (sourceInstanceId === this.boardInstanceId) return;
									this.realtimeBuffer.record(
										action === 'deleted'
											? { kind: 'remove', id: task.id }
											: { kind: 'update', task },
									);
									if (action === 'deleted') {
										this.removeTaskFromBoard(task.id);
									} else {
										this.updateSingleTaskInBoard(task);
									}
								},
								onTasksReordered: (statusId, sourceInstanceId) => {
									if (sourceInstanceId === this.boardInstanceId) return;
									if (this.realtimeBuffer.record({ kind: 'reload', statusId }))
										return;
									this.reloadOrMark(statusId);
								},
								onReconnect: () => {
									if (this.realtimeBuffer.record({ kind: 'resync' })) return;
									this.resyncColumns();
								},
								onTaskAssignmentChanged: ({ task_id }) => {
									if (this.$store.state.filter.selectedUser) {
										const known = this.columns.find((column) =>
											column.tasks.some((task) => task.id === task_id),
										);
										void this.refreshFilteredWindows(
											known
												? [known.status.id]
												: this.columns.map((column) => column.status.id),
										);
										return;
									}
									const onBoard = this.columns.some((column) =>
										column.tasks.some((t) => t.id === task_id),
									);
									if (onBoard)
										void refreshAssignedTask(task_id).catch(() => {});
								},
								onCommentAdded: (comment) => {
									for (const column of this.columns) {
										const taskExists = column.tasks.some(
											(t) => t.id === comment.task_id,
										);
										if (taskExists) {
											this.newCommentTaskIds.add(comment.task_id);
											break;
										}
									}
								},
							},
						);
					}
				} catch (error) {
					if (!this.boardDisposed && !isAbortError(error)) {
						reportApiError('Board.initializeBoard', error);
						this.boardError = formatApiError(
							error,
							t('board.boardPage.errors.loadBoard'),
						);
						this.boardLoading = false;
					}
				} finally {
					this.boardInitializing = false;
				}
			},
			async saveUser() {
				try {
					this.user = await updateUser(this.user);
					this.showAlert(
						t('board.boardPage.userSaved.title'),
						t('board.boardPage.userSaved.body'),
					);
				} catch (e) {
					this.errors = e.response?.data?.errors || {};
				}
			},
			handleUpdateDraggable(value) {
				this.activeDraggable = value;
			},
			openCreateStatusModal() {
				this.isShowStatusModal = true;
				this.isCreatingStatus = true;
				this.clearStatus(); // Clear fields for new status
				this.$store.commit('openModal');
			},
			updateScrollContainers() {
				this.$nextTick(() => {
					if (this.boardDisposed) return;
					const boardCards = document.querySelectorAll('.board-card');
					boardCards.forEach((card) => {
						if (card.scrollHeight > card.clientHeight) {
							card.style.overflowY = 'auto';
						}
					});
				});
			},
			startCreatingTask(column) {
				this.creatingTaskColumnId = column.status.id;
				this.newTaskTitle = '';
				this.$nextTick(() => {
					const input = document.querySelector('.task-title-input');
					if (input) {
						input.focus();
					}
				});
			},
			cancelCreatingTask() {
				this.creatingTaskColumnId = null;
				this.newTaskTitle = '';
			},
			handleInputBlur() {
				if (!this.newTaskTitle.trim()) {
					setTimeout(() => {
						if (!this.newTaskTitle.trim()) {
							this.cancelCreatingTask();
						}
					}, 200);
				}
			},
			async createQuickTask(column) {
				if (!this.newTaskTitle.trim()) {
					return;
				}

				const taskTitle = this.newTaskTitle.trim();
				this.newTaskTitle = '';
				this.creatingTaskColumnId = null;

				try {
					const user = this.$store.state.user;
					const currentWorkspaceId = this.workspaceId;

					const newTask = {
						title: taskTitle,
						description: '',
						description_json: null,
						approximately_time: 0,
						assignees: [],
						status: column.status.type || 'created',
						status_id: column.status.id,
						project_category_id: null,
						common_time: 0,
						is_daily_routine: false,
						order: 0,
						start_time: 0,
						user_id: user?.id || 0,
						workspace_id: currentWorkspaceId,
						id: undefined,
						category: 0,
						user: {
							id: user?.id || 0,
							name: user?.name || '',
						},
						checkpoints: [],
					};

					const createdTask = await createTask(newTask);
					this.updateSingleTaskInBoard(createdTask);
				} catch (error) {
					console.error('Failed to create task:', error);
					this.newTaskTitle = taskTitle;
					this.creatingTaskColumnId = column.status.id;
				}
			},
		},
		created() {
			this.syncBoardFilters();
			this.boardLoader = createBoardLoader(
				(signal) => {
					this.syncBoardQuery();
					return this.dragSaveQueue.then(() => {
						const filter = {
							...this.$store.state.filter,
							onlyBlocked:
								this.blockedFilterAllowed &&
								!!this.$store.state.filter.onlyBlocked,
						};
						const snapshot = {
							subset: isSubsetFiltered(filter),
							sorted: !!filter.prioritySort,
						};
						return this.fetchBoardTasks(signal).then((columns) => ({
							columns,
							...snapshot,
						}));
					});
				},
				({ columns, subset, sorted }) => {
					this.columns = columns;
					this.loadedSubset = subset;
					this.loadedSorted = sorted;
					this.replayBufferedEvents();
					this.refreshColumnSummaries();
					this.tasksLoaded = true;
					this.updateScrollContainers();
					this.scheduleListTop();
				},
				(cause) => {
					this.realtimeBuffer.take();
					reportApiError('Board.loadTasks', cause);
					this.boardError = formatApiError(
						cause,
						t('board.boardPage.errors.refreshTasks'),
					);
				},
				(loading) => {
					this.boardLoading = loading;
					if (loading) this.boardError = '';
				},
			);
		},
		mounted() {
			setDocumentTitle(this.title);
			document.body.classList.add('overflow-hidden');
			this.watchListTop();
			this.$nextTick(() => {
				if (!this.boardDisposed)
					this.headerSlotReady = !!document.getElementById(
						'page-header-actions',
					);
			});
			void this.initializeBoard();
		},
		beforeUnmount() {
			this.boardDisposed = true;
			this.listTopObserver?.disconnect();
			window.removeEventListener('resize', this.scheduleListTop);
			cancelAnimationFrame(this.listTopFrame);
			this.pluginBadgeFeed.dispose();
			this.boardLoader.dispose();
			this.columnSequence.dispose();
			clearTimeout(this.totalsTimer);
			clearTimeout(this.wipCountsTimer);
			clearInterval(this.wipCountsInterval);
		},
		unmounted() {
			document.body.classList.remove('overflow-hidden');
			if (this.workspaceId && this.pusherSubscriptionId) {
				this.pusher.unsubscribeHandlerFromWorkspace(
					this.workspaceId,
					this.pusherSubscriptionId,
				);
			}
		},
	};
</script>

<style lang="scss">
	@import '@radial-color-picker/vue-color-picker/dist/vue-color-picker.min.css';
</style>

<style lang="scss" scoped>
	.settings-container {
		max-width: 700px;
		margin: 50px auto;
		padding: 20px;
		box-shadow: rgb(233 233 233) 1px 4px 20px;
	}

	.reset-scroll {
		&::-webkit-scrollbar {
			all: initial !important;
		}
		&::-webkit-scrollbar-button {
			all: initial !important;
		}
		&::-webkit-scrollbar-track {
			all: initial !important;
		}
		&::-webkit-scrollbar-track-piece {
			all: initial !important;
		}
		&::-webkit-scrollbar-thumb {
			all: initial !important;
		}
		&::-webkit-scrollbar-corner {
			all: initial !important;
		}
		&::-webkit-resizer {
			all: initial !important;
		}
	}

	.custom-scroll {
		&::-webkit-scrollbar {
			width: 6px;
		}

		&::-webkit-scrollbar-track {
			background: transparent;
			box-shadow: none;
			margin-block: 8px;
		}

		&::-webkit-scrollbar-thumb {
			background-color: var(--line-strong-color);
			border-radius: 999px;
		}

		&::-webkit-scrollbar-thumb:hover {
			background-color: var(--fg-faint);
		}
	}

	.board-wrapper {
		position: relative;
		flex-grow: 1;
		min-height: 0;
		height: 100%;

		&::after {
			content: '';
			position: absolute;
			top: 20px;
			right: 0;
			bottom: 20px;
			width: 24px;
			background: linear-gradient(to right, transparent, rgba(0, 0, 0, 0.15));
			pointer-events: none;
			z-index: 10;
			border-radius: 20px 0 0 20px;
		}

		@media (max-width: 768px) {
			&::after {
				top: 10px;
				bottom: 10px;
				width: 20px;
				background: linear-gradient(to right, transparent, rgba(0, 0, 0, 0.18));
				border-radius: 16px 0 0 16px;
			}
		}
	}

	:global(.dark) .board-wrapper::after {
		background: linear-gradient(
			to right,
			transparent,
			rgba(255, 255, 255, 0.15)
		);
	}

	.board-container {
		display: flex;
		flex-wrap: nowrap;
		flex-grow: 1;
		overflow-x: auto;
		overflow-y: hidden;
		width: calc(100vw - var(--sidebar-width, 16rem) - var(--canvas-gap, 0px));
		height: 100%;
		min-height: 0;

		@extend .reset-scroll;

		&__item {
			width: 300px;
			flex-shrink: 0;
			height: calc(100vh - var(--app-chrome-h, 64px));
			display: flex;
			flex-direction: column;
			min-height: 0;

			@supports (height: 100dvh) {
				height: calc(100dvh - var(--app-chrome-h, 64px));
			}

			@media (max-width: 768px) {
				height: 100%;
			}
		}

		@media (max-width: 768px) {
			width: 100vw;
		}
	}

	:global(.peer[data-state='collapsed'] ~ main .board-container) {
		width: calc(
			100vw - var(--sidebar-width-icon, 3rem) - var(--canvas-gap, 0px)
		);
	}

	.column-width {
		display: flex;
		flex-direction: column;
		height: 100%;
		min-height: 0;
	}
	.shadow-radial::before {
		content: '';
		position: absolute;
		top: 0;
		bottom: 0;
		left: 0;
		right: 0;
		background: radial-gradient(circle, rgba(0, 0, 0, 0.5), transparent);
	}

	.board-card {
		margin-top: 8px;
		flex: 1 1 0%;
		min-height: 0;

		@media (max-width: 768px) {
			max-height: calc(100vh - var(--board-list-top, 110px) - 12px);

			@supports (height: 100dvh) {
				max-height: calc(100dvh - var(--board-list-top, 110px) - 12px);
			}
		}
	}

	.board-card-draggable {
		@extend .custom-scroll;
		overflow-x: hidden;
		overflow-y: auto;
		padding-right: 4px;
		padding-bottom: 12px;

		div:first-child {
			margin-top: 0 !important;
		}
	}
</style>
