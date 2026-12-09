<template>
	<PageContainer width="wide">
		<div v-if="loading && !page" class="py-16 text-center text-ink-subtle">
			{{ $t('pages.view.loading') }}
		</div>
		<div
			v-else-if="loadError"
			role="alert"
			class="py-16 text-center"
			data-testid="page-load-error"
		>
			<p class="text-ink">
				{{
					loadError === 'not_found'
						? $t('pages.view.notFound')
						: loadError === 'forbidden'
							? $t('pages.view.forbidden')
							: $t('pages.view.loadFailed')
				}}
			</p>
			<button class="mt-2 text-brand underline" @click="load">
				{{ $t('common.actions.retry') }}
			</button>
		</div>

		<template v-else-if="page">
			<div
				v-if="updateBanner"
				class="mb-4 flex items-center justify-between gap-3 rounded-lg border border-status-progress bg-status-progress-bg px-3 py-2 text-sm text-status-progress-fg"
				role="status"
				data-testid="page-update-banner"
			>
				<span>{{
					$t('pages.view.updateBanner', { version: updateBanner })
				}}</span>
				<button
					type="button"
					class="rounded-md bg-status-progress-fg px-3 py-1 text-surface-base hover:opacity-90"
					@click="refresh"
				>
					{{ $t('pages.view.refresh') }}
				</button>
			</div>

			<div
				v-if="conflict && !conflictOpen"
				class="mb-4 flex items-center justify-between gap-3 rounded-lg border border-status-fix bg-status-fix-bg px-3 py-2 text-sm text-status-fix-fg"
				role="alert"
			>
				<span>{{ $t('pages.view.conflictBanner') }}</span>
				<button
					type="button"
					class="rounded-md bg-destructive px-3 py-1 text-destructive-foreground hover:bg-destructive/90"
					@click="conflictOpen = true"
				>
					{{ $t('pages.view.resolve') }}
				</button>
			</div>

			<div
				class="rounded-card border border-line bg-surface p-4 shadow-tmgr-xs md:p-6 md:pl-14"
			>
				<PageHeader class="[&>div:first-child]:flex-1">
					<template #title>
						<input
							v-model="form.title"
							type="text"
							class="w-full min-w-0 truncate border-0 bg-transparent p-0 text-[1.75rem] leading-tight font-bold tracking-tight text-ink placeholder:text-ink-subtle md:text-[2.25rem]"
							:placeholder="$t('pages.view.untitled')"
							:title="form.title"
							maxlength="255"
							data-testid="page-title-input"
							@blur="normalizeTitle"
							@keydown.enter.prevent="
								($event.target as HTMLInputElement).blur()
							"
						/>
					</template>
					<template #actions>
						<span
							class="text-xs text-ink-subtle"
							data-testid="page-save-status"
							role="status"
						>
							{{ saveStatus }}
						</span>
						<button
							v-if="saveError"
							type="button"
							class="text-xs text-status-fix-fg underline"
							@click="retrySave"
						>
							{{ $t('common.actions.retry') }}
						</button>
						<button
							type="button"
							class="inline-flex items-center gap-1 rounded-md border border-input px-2.5 py-1 text-sm text-ink hover:bg-surface-hover disabled:opacity-50"
							:disabled="followBusy"
							:aria-pressed="following"
							data-testid="page-follow"
							@click="toggleFollow"
						>
							<component :is="following ? BellOff : Bell" class="h-4 w-4" />
							{{
								following ? $t('pages.view.unfollow') : $t('pages.view.follow')
							}}
						</button>
						<button
							v-if="canOpenInWindow"
							type="button"
							class="inline-flex items-center gap-1 rounded-md border border-input px-2.5 py-1 text-sm text-ink hover:bg-surface-hover"
							data-testid="page-open-window"
							data-tour="task-form.open-window"
							@click="openInWindow"
						>
							<ExternalLink class="h-4 w-4" />
							{{ $t('pages.view.openInWindow') }}
						</button>
						<router-link
							:to="`/${workspaceCode}/pages/${page.slug}/versions`"
							data-tour="page.versions"
							class="inline-flex items-center gap-1 rounded-md border border-input px-2.5 py-1 text-sm text-ink hover:bg-surface-hover"
						>
							<History class="h-4 w-4" />
							{{ $t('pages.view.history') }}
						</router-link>
						<DropdownMenu>
							<DropdownMenuTrigger as-child>
								<button
									type="button"
									class="inline-flex items-center rounded-md border border-input px-2 py-1 text-ink hover:bg-surface-hover"
									:aria-label="$t('pages.view.moreActions')"
									data-testid="page-more-menu"
								>
									<MoreHorizontal class="h-4 w-4" />
								</button>
							</DropdownMenuTrigger>
							<DropdownMenuContent align="end" class="w-56">
								<PageShareItems
									v-if="sharePage"
									:page="sharePage"
									loaded
									:workspace-code="workspaceCode"
									submenu
									open-in-app
								/>
								<DropdownMenuItem
									data-testid="page-export-md"
									@select="io.exportPage(page.id)"
								>
									<Download class="mr-2 h-4 w-4" />
									<span>{{ $t('pages.view.exportMarkdown') }}</span>
								</DropdownMenuItem>
								<DropdownMenuItem
									data-testid="page-export-subtree"
									@select="io.exportSubtree(page.id)"
								>
									<Download class="mr-2 h-4 w-4" />
									<span>{{ $t('pages.view.exportSubtree') }}</span>
								</DropdownMenuItem>
								<DropdownMenuItem
									data-testid="page-import-here"
									@select="io.openImport({ id: page.id, title: page.title })"
								>
									<Upload class="mr-2 h-4 w-4" />
									<span>{{ $t('pages.view.importHere') }}</span>
								</DropdownMenuItem>
							</DropdownMenuContent>
						</DropdownMenu>
					</template>
				</PageHeader>

				<PageProperties
					:page="page"
					:properties="form.properties"
					:directory="directory"
					:errors="propertyErrors"
					@update="onPropertiesUpdate"
					@navigate="onNavigate"
				/>

				<div class="grid gap-8 lg:grid-cols-[minmax(0,1fr)_16rem]">
					<div
						:key="page.id"
						ref="contentRef"
						class="page-doc max-w-[46rem] min-w-0"
						data-testid="page-content"
						data-tour="page.editor"
						@mouseup="scheduleSelectionRead"
						@keyup="scheduleSelectionRead"
					>
						<template
							v-for="(segment, index) in segments"
							:key="`${editorKey}-${index}`"
						>
							<p
								v-if="
									index === 0 &&
									segment.kind === 'free' &&
									page.type === 'context' &&
									segments.some(
										(part) =>
											part.kind === 'section' && part.owner === 'agents',
									)
								"
								class="mb-2 text-sm text-ink-muted"
							>
								{{ $t('pages.agentSection.rulesHint') }}
							</p>
							<PageEditor
								v-if="segment.kind === 'free'"
								:model-value="segment.text"
								:directory="directory"
								:upload-file="uploadImage"
								:placeholder="$t('pages.view.editorPlaceholder')"
								@change="
									(md: string, dirty: boolean) => onFreeChange(index, md, dirty)
								"
								@make-task="openTaskDialog($event, false)"
								@upload-error="onUploadError"
								@navigate="onNavigate"
							/>
							<PageSection
								v-else
								:section="segment"
								:directory="directory"
								:saving="sectionSaving"
								@save="onSectionSave"
								@navigate="onNavigate"
							/>
						</template>
					</div>

					<PageSidePanel
						class="border-t border-line pt-6 lg:border-t-0 lg:border-l lg:pt-0 lg:pl-6"
						:toc="toc"
						:backlinks="page.backlinks || []"
						:versions="versions"
						:workspace-code="workspaceCode"
						:slug="page.slug"
						@toc="scrollToHeading"
					>
						<template #files>
							<PageFilesPanel
								:files="files"
								:uploading="uploading"
								:error="uploadError"
								@upload="uploadFiles"
								@open="openFile"
							/>
						</template>
						<template #actions>
							<PageActionLines
								:lines="actionLines"
								@convert="openTaskDialog($event, true)"
							/>
						</template>
					</PageSidePanel>
				</div>
			</div>

			<Teleport to="body">
				<button
					v-if="selection && !taskDialog"
					type="button"
					class="fixed z-50 inline-flex items-center gap-1 rounded-md bg-primary px-2.5 py-1 text-xs font-medium text-primary-foreground shadow-lg hover:bg-primary/90"
					:style="{ left: `${selection.x}px`, top: `${selection.y}px` }"
					data-testid="selection-to-task"
					@mousedown.prevent
					@click="openTaskDialog(selection.text, false)"
				>
					{{ $t('pages.view.makeTask') }}
				</button>
			</Teleport>

			<TaskFromSelectionDialog
				v-if="taskDialog"
				:text="taskDialog.text"
				:busy="taskBusy"
				:error="taskError"
				@submit="submitTask"
				@cancel="closeTaskDialog"
			/>

			<PageConflictDialog
				v-if="conflict && conflictOpen"
				:theirs="conflict"
				:draft-body="form.body"
				:comparing="comparing"
				@choose="onConflictChoose"
				@dismiss="conflictOpen = false"
			/>
		</template>
	</PageContainer>
</template>

<script lang="ts">
	import { fetchFileObjectUrl } from '@/actions/tmgr/files';
	import {
		followPage,
		getPage,
		getPageFiles,
		getPageVersions,
		type Page,
		PageConflictError,
		type PageFile,
		type PageVersion,
		setPageSection,
		taskFromSelection,
		unfollowPage,
		updatePage,
		uploadPageFile,
	} from '@/actions/tmgr/pages';
	import {
		forgetPlace,
		restoredPath,
	} from '@/components/desktop/rail/sectionPlace';
	import PageContainer from '@/components/layouts/PageContainer.vue';
	import PageHeader from '@/components/layouts/PageHeader.vue';
	import PageActionLines from '@/components/pages/PageActionLines.vue';
	import PageConflictDialog from '@/components/pages/PageConflictDialog.vue';
	import PageEditor from '@/components/pages/PageEditor.vue';
	import PageFilesPanel from '@/components/pages/PageFilesPanel.vue';
	import PageProperties from '@/components/pages/PageProperties.vue';
	import PageSection from '@/components/pages/PageSection.vue';
	import PageShareItems from '@/components/pages/PageShareItems.vue';
	import PageSidePanel from '@/components/pages/PageSidePanel.vue';
	import TaskFromSelectionDialog from '@/components/pages/TaskFromSelectionDialog.vue';
	import { useTmgrDirectory } from '@/components/pages/useTmgrDirectory';
	import {
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuTrigger,
	} from '@/components/ui/dropdown-menu';
	import { ToastAction, useToast } from '@/components/ui/toast';
	import { useDebouncedAutoSave } from '@/composable/useDebouncedAutoSave';
	import { setDocumentTitle } from '@/composable/useDocumentTitle';
	import { usePagesMarkdownIo } from '@/composable/usePagesMarkdownIo';
	import { openTaskLinkInModal } from '@/composable/useTaskKeyLinks';
	import { t } from '@/i18n';
	import store from '@/store';
	import type { RootState } from '@/types/store';
	import { isDesktopApp } from '@/utils/desktop';
	import {
		changedFields,
		type ConflictChoice,
		type PageDraft,
		resolveConflict,
	} from '@/utils/pages/conflict';
	import {
		parsePropertyErrors,
		type PropertyErrors,
		validateProperties,
	} from '@/utils/pages/properties';
	import {
		type PageUpdatedEvent,
		refreshAction,
		shouldShowUpdateBanner,
	} from '@/utils/pages/realtime';
	import {
		applyFreeEdit,
		joinSegments,
		padSegments,
		replaceSectionInner,
		sectionInner,
		type Segment,
		splitBody,
	} from '@/utils/pages/sections';
	import {
		findSelectionInSource,
		meetingActionLines,
	} from '@/utils/pages/selection';
	import {
		rememberCategory,
		taskFromSelectionError,
		taskKeyLabel,
	} from '@/utils/pages/taskFromSelection';
	import type { ParsedTmgrUrl } from '@/utils/pages/tmgrLinks';
	import { extractToc, type TocEntry } from '@/utils/pages/toc';
	import {
		isInPageWindow,
		openPageWindow,
		pageWindowTarget,
		setPageWindowTitle,
	} from '@/utils/pageWindow';
	import { isSaveHotkey } from '@/utils/saveHotkey';
	import {
		Bell,
		BellOff,
		Download,
		ExternalLink,
		History,
		MoreHorizontal,
		Upload,
	} from 'lucide-vue-next';
	import {
		computed,
		defineComponent,
		h,
		onBeforeUnmount,
		onMounted,
		ref,
		watch,
	} from 'vue';
	import { useRoute, useRouter } from 'vue-router';

	const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value));

	export default defineComponent({
		name: 'PageView',
		components: {
			Download,
			DropdownMenu,
			DropdownMenuContent,
			DropdownMenuItem,
			DropdownMenuTrigger,
			ExternalLink,
			History,
			MoreHorizontal,
			Upload,
			PageActionLines,
			PageConflictDialog,
			PageContainer,
			PageEditor,
			PageFilesPanel,
			PageHeader,
			PageProperties,
			PageSection,
			PageShareItems,
			PageSidePanel,
			TaskFromSelectionDialog,
		},
		setup() {
			const route = useRoute();
			const router = useRouter();
			const workspaceCode = computed(() => String(route.params.workspace_code));
			const slug = computed(() => String(route.params.slug));
			const directory = useTmgrDirectory(() => workspaceCode.value);
			const io = usePagesMarkdownIo(() => workspaceCode.value);
			const inPageWindow = isInPageWindow();
			const canOpenInWindow = isDesktopApp() && !inPageWindow;

			const page = ref<Page | null>(null);
			const loading = ref(false);
			const loadError = ref<'not_found' | 'forbidden' | 'error' | null>(null);
			const form = ref<PageDraft>({ title: '', body: '', properties: {} });
			const savedState = ref<PageDraft>({
				title: '',
				body: '',
				properties: {},
			});
			const segments = ref<Segment[]>([]);
			let originals: Segment[] = [];
			const editorKey = ref(0);
			const contentRef = ref<HTMLElement | null>(null);
			const versions = ref<PageVersion[]>([]);
			const conflict = ref<Page | null>(null);
			const conflictOpen = ref(false);
			const comparing = ref(false);
			const updateBanner = ref<number | null>(null);
			const saveError = ref(false);
			const sectionSaving = ref(false);
			const serverPropertyErrors = ref<PropertyErrors>({});
			const ownVersions = new Set<number>();
			let blockedProperties: string | null = null;
			let applying = false;
			let chain: Promise<unknown> = Promise.resolve();
			let loadSeq = 0;

			const runExclusive = <T,>(task: () => Promise<T>): Promise<T> => {
				const next = chain.then(task, task);
				chain = next.catch(() => undefined);
				return next;
			};

			const clientPropertyErrors = computed<PropertyErrors>(() =>
				page.value
					? validateProperties(page.value.type, form.value.properties)
					: {},
			);
			const propertyErrors = computed<PropertyErrors>(() => ({
				...serverPropertyErrors.value,
				...clientPropertyErrors.value,
			}));

			const toaster = useToast();
			const following = ref(false);
			const followBusy = ref(false);
			const files = ref<PageFile[]>([]);
			const uploading = ref(false);
			const uploadError = ref('');

			const toggleFollow = async () => {
				if (!page.value || followBusy.value) return;
				const id = page.value.id;
				const next = !following.value;
				followBusy.value = true;
				following.value = next;
				try {
					if (next) await followPage(id);
					else await unfollowPage(id);
				} catch {
					following.value = !next;
					toaster.toast({
						title: t('pages.view.subscriptionFailed'),
						variant: 'destructive',
					});
				} finally {
					followBusy.value = false;
				}
			};

			async function loadFiles() {
				if (!page.value) return;
				const id = page.value.id;
				files.value = page.value.files ?? files.value;
				try {
					const list = await getPageFiles(id);
					if (page.value?.id === id) files.value = list;
				} catch {
					return;
				}
			}

			const uploadImage = async (file: File): Promise<number> => {
				if (!page.value) throw new Error('no page');
				const created = await uploadPageFile(page.value.id, file);
				files.value = [...files.value, created];
				return created.id;
			};

			const onUploadError = (file: File) => {
				uploadError.value = t('pages.view.uploadFailed', { name: file.name });
			};

			const uploadFiles = async (list: File[]) => {
				uploading.value = true;
				uploadError.value = '';
				for (const file of list) {
					try {
						await uploadImage(file);
					} catch {
						onUploadError(file);
					}
				}
				uploading.value = false;
			};

			const openFile = async (file: PageFile) => {
				try {
					const url = await fetchFileObjectUrl(file.id);
					window.open(url, '_blank', 'noopener');
					setTimeout(() => URL.revokeObjectURL(url), 60000);
				} catch {
					uploadError.value = t('pages.view.openFileFailed', {
						name: file.name,
					});
				}
			};

			const selection = ref<{ text: string; x: number; y: number } | null>(
				null,
			);
			const taskDialog = ref<{ text: string; source: boolean } | null>(null);
			const taskBusy = ref(false);
			const taskError = ref('');
			let selectionTimer: ReturnType<typeof setTimeout> | undefined;

			const actionLines = computed(() =>
				page.value?.type === 'meeting'
					? meetingActionLines(form.value.body)
					: [],
			);

			const readSelection = () => {
				const root = contentRef.value;
				const current = window.getSelection();
				if (!root || !current || current.isCollapsed || !current.rangeCount) {
					selection.value = null;
					return;
				}
				const range = current.getRangeAt(0);
				const anchor = range.commonAncestorContainer;
				const element = (
					anchor.nodeType === Node.ELEMENT_NODE ? anchor : anchor.parentElement
				) as HTMLElement | null;
				const text = current.toString().trim();
				if (
					!text ||
					!element ||
					!root.contains(element) ||
					element.closest('[data-read-only="true"]') ||
					(element.closest('.page-editor') && !element.closest('.cm-editor'))
				) {
					selection.value = null;
					return;
				}
				const rect = range.getBoundingClientRect();
				selection.value = {
					text,
					x: Math.max(8, Math.min(rect.right, window.innerWidth - 160)),
					y:
						rect.top >= 44
							? rect.top - 36
							: Math.min(rect.bottom + 8, window.innerHeight - 40),
				};
			};

			const scheduleSelectionRead = () => {
				clearTimeout(selectionTimer);
				selectionTimer = setTimeout(readSelection, 0);
			};

			const onSelectionChange = () => {
				if (selection.value && window.getSelection()?.isCollapsed) {
					selection.value = null;
				}
			};

			const openTaskDialog = (text: string, source: boolean) => {
				taskError.value = '';
				taskDialog.value = { text, source };
				selection.value = null;
			};

			const closeTaskDialog = () => {
				if (taskBusy.value) return;
				taskDialog.value = null;
				taskError.value = '';
			};

			const submitTask = async (payload: {
				category_id: number;
				status_id: number | null;
			}) => {
				const dialog = taskDialog.value;
				if (!dialog || !page.value || taskBusy.value) return;
				if (conflict.value) {
					taskError.value = t('pages.view.resolveFirst');
					return;
				}
				taskBusy.value = true;
				taskError.value = '';
				try {
					await flush();
					if (!page.value || conflict.value) {
						taskError.value = t('pages.view.resolveFirst');
						return;
					}
					const text = dialog.source
						? dialog.text
						: findSelectionInSource(form.value.body, dialog.text)?.text;
					if (!text) {
						taskError.value = taskFromSelectionError({
							response: { status: 422, data: { error: 'selection_not_found' } },
						});
						return;
					}
					const pageId = page.value.id;
					const result = await runExclusive(() =>
						taskFromSelection(pageId, {
							text,
							category_id: payload.category_id,
							...(payload.status_id ? { status_id: payload.status_id } : {}),
							version: page.value!.version,
						}),
					);
					rememberCategory(payload.category_id);
					adopt(result.page);
					taskDialog.value = null;
					const label = taskKeyLabel(result.task);
					toaster.toast({
						title: t('pages.view.taskCreated'),
						description: `${label} ${result.task.title}`,
						action: h(
							ToastAction,
							{
								altText: t('pages.view.openTask'),
								onClick: () =>
									void router.push(
										`/${workspaceCode.value}/tasks/${result.task.id}`,
									),
							},
							() => label,
						),
					});
				} catch (error) {
					if (error instanceof PageConflictError) onConflict(error.current);
					taskError.value = taskFromSelectionError(error);
				} finally {
					taskBusy.value = false;
				}
			};

			const toc = computed<TocEntry[]>(() => extractToc(form.value.body));

			const mergeSaved = (updated: Page) => {
				if (!page.value) return;
				ownVersions.add(updated.version);
				page.value = {
					...page.value,
					version: updated.version,
					updated_at: updated.updated_at,
					updated_by: updated.updated_by,
					title: updated.title,
					slug: updated.slug,
					sections: updated.sections ?? page.value.sections,
					backlinks: updated.backlinks ?? page.value.backlinks,
				};
				if (inPageWindow) void setPageWindowTitle(updated.title);
				void loadVersions();
			};

			const onConflict = (current: Page) => {
				cancel();
				comparing.value = false;
				conflict.value = current;
				conflictOpen.value = true;
			};

			const sendUpdate = (snapshot: PageDraft) =>
				runExclusive(async () => {
					if (!page.value || conflict.value) return;
					const fields = changedFields(snapshot, savedState.value);
					if (
						fields.properties &&
						(Object.keys(clientPropertyErrors.value).length ||
							JSON.stringify(fields.properties) === blockedProperties)
					) {
						delete fields.properties;
					}
					if (!Object.keys(fields).length) return;
					try {
						const updated = await updatePage(page.value.id, {
							version: page.value.version,
							...fields,
						});
						savedState.value = clone({ ...savedState.value, ...fields });
						if (fields.properties) {
							serverPropertyErrors.value = {};
							blockedProperties = null;
						}
						saveError.value = false;
						mergeSaved(updated);
					} catch (error) {
						const invalid = fields.properties
							? parsePropertyErrors(error)
							: null;
						if (error instanceof PageConflictError) {
							onConflict(error.current);
						} else if (invalid) {
							serverPropertyErrors.value = invalid;
							blockedProperties = JSON.stringify(fields.properties);
							saveError.value = false;
							const { properties: _blocked, ...rest } = fields;
							if (Object.keys(rest).length) {
								try {
									const updated = await updatePage(page.value.id, {
										version: page.value.version,
										...rest,
									});
									savedState.value = clone({ ...savedState.value, ...rest });
									mergeSaved(updated);
								} catch (retryError) {
									if (retryError instanceof PageConflictError) {
										onConflict(retryError.current);
									} else {
										saveError.value = true;
									}
								}
							}
						} else {
							saveError.value = true;
						}
					}
				});

			const [isSaving, cancel, flush, saveNow, hasPending] =
				useDebouncedAutoSave<PageDraft>({
					formRef: form,
					onSave: sendUpdate,
					fieldsToWatch: ['title', 'body', 'properties'],
					delay: 2000,
					enabled: () =>
						!applying &&
						!conflict.value &&
						!sectionSaving.value &&
						!!page.value,
				});

			const saveStatus = computed(() => {
				if (saveError.value) return t('pages.view.saveFailed');
				if (conflict.value) return t('pages.view.versionConflict');
				if (isSaving.value) return t('pages.view.saving');
				if (hasPending.value) return t('pages.view.unsaved');
				return page.value
					? t('pages.view.saved', { version: page.value.version })
					: '';
			});

			const retrySave = () => {
				saveError.value = false;
				void flush(true);
			};

			async function loadVersions() {
				if (!page.value) return;
				const id = page.value.id;
				try {
					const list = await getPageVersions(id);
					if (page.value?.id === id) versions.value = list.slice(0, 5);
				} catch {
					versions.value = [];
				}
			}

			const adopt = (next: Page) => {
				applying = true;
				cancel();
				page.value = next;
				form.value = {
					title: next.title,
					body: next.body,
					properties: clone(next.properties ?? {}),
				};
				savedState.value = clone(form.value);
				originals = padSegments(splitBody(next.body));
				segments.value = clone(originals);
				editorKey.value++;
				conflict.value = null;
				conflictOpen.value = false;
				comparing.value = false;
				updateBanner.value = null;
				saveError.value = false;
				serverPropertyErrors.value = {};
				blockedProperties = null;
				ownVersions.clear();
				ownVersions.add(next.version);
				setDocumentTitle(next.title);
				if (next.following !== undefined) following.value = !!next.following;
				if (inPageWindow) void setPageWindowTitle(next.title);
				applying = false;
				void loadVersions();
				void loadFiles();
			};

			async function load() {
				const seq = ++loadSeq;
				loading.value = true;
				loadError.value = null;
				try {
					const loaded = await getPage(slug.value);
					if (seq !== loadSeq) return;
					adopt(loaded);
				} catch (error: any) {
					if (seq !== loadSeq) return;
					const status = error?.response?.status;
					loadError.value =
						status === 404
							? 'not_found'
							: status === 403
								? 'forbidden'
								: 'error';
					page.value = null;
					if (
						(status === 404 || status === 403) &&
						restoredPath.value === route.fullPath
					) {
						restoredPath.value = null;
						forgetPlace('pages');
						void router.replace(`/${workspaceCode.value}/pages`);
					}
				} finally {
					if (seq === loadSeq) loading.value = false;
				}
			}

			const refresh = () =>
				runExclusive(async () => {
					if (!page.value) return;
					const id = page.value.id;
					let current: Page;
					try {
						current = await getPage(id);
					} catch {
						return;
					}
					if (page.value?.id !== id) return;
					const action = refreshAction({
						serverVersion: current.version,
						loadedVersion: page.value.version,
						ownVersions,
						form: form.value,
						saved: savedState.value,
					});
					if (action === 'ignore') {
						updateBanner.value = null;
					} else if (action === 'conflict') {
						cancel();
						comparing.value = false;
						conflict.value = current;
						conflictOpen.value = true;
					} else {
						adopt(current);
					}
				});

			const onFreeChange = (
				index: number,
				markdown: string,
				dirty: boolean,
			) => {
				const next = dirty
					? applyFreeEdit(segments.value, index, markdown)
					: segments.value.map((segment, i) =>
							i === index ? originals[index] : segment,
						);
				segments.value = next;
				form.value.body = joinSegments(next);
			};

			const onPropertiesUpdate = (properties: Record<string, any>) => {
				serverPropertyErrors.value = {};
				form.value.properties = properties;
			};

			const normalizeTitle = () => {
				if (!form.value.title.trim()) {
					form.value.title = savedState.value.title;
				}
			};

			const onSectionSave = async (payload: {
				id: string;
				markdown: string;
				done: (ok: boolean) => void;
			}) => {
				if (!page.value || conflict.value) {
					payload.done(false);
					return;
				}
				await flush();
				if (conflict.value || !page.value) {
					payload.done(false);
					return;
				}
				sectionSaving.value = true;
				let ok = false;
				try {
					await runExclusive(async () => {
						try {
							const updated = await setPageSection(
								page.value!.id,
								payload.id,
								payload.markdown,
							);
							const inner =
								sectionInner(updated.body, payload.id) ?? payload.markdown;
							segments.value = segments.value.map((segment) =>
								segment.kind === 'section' && segment.id === payload.id
									? { ...segment, inner }
									: segment,
							);
							originals = originals.map((segment) =>
								segment.kind === 'section' && segment.id === payload.id
									? { ...segment, inner }
									: segment,
							);
							applying = true;
							form.value.body = replaceSectionInner(
								form.value.body,
								payload.id,
								inner,
							);
							savedState.value = {
								...savedState.value,
								body: replaceSectionInner(
									savedState.value.body,
									payload.id,
									inner,
								),
							};
							applying = false;
							mergeSaved(updated);
							ok = true;
						} catch (error) {
							if (error instanceof PageConflictError) onConflict(error.current);
							else saveError.value = true;
						}
					});
				} finally {
					sectionSaving.value = false;
				}
				payload.done(ok);
				if (
					ok &&
					changedFields(form.value, savedState.value).body !== undefined
				) {
					void saveNow(clone(form.value));
				}
			};

			const onConflictChoose = async (choice: ConflictChoice) => {
				if (!conflict.value || !page.value) return;
				const theirs = conflict.value;
				const outcome = resolveConflict(choice, {
					draft: form.value,
					base: savedState.value,
					theirs,
				});
				if (outcome.kind === 'compare') {
					comparing.value = true;
					return;
				}
				if (outcome.kind === 'adopt') {
					adopt(theirs);
					return;
				}
				try {
					const updated = await runExclusive(() =>
						updatePage(theirs.id, outcome.payload),
					);
					adopt(updated);
				} catch (error) {
					if (error instanceof PageConflictError) {
						conflict.value = error.current;
						comparing.value = false;
					} else {
						saveError.value = true;
					}
				}
			};

			const onNavigate = async (parsed: ParsedTmgrUrl) => {
				if (parsed.form === 'storage' && parsed.kind === 'file') return;
				if (openTaskLinkInModal(parsed)) return;
				let target = directory.pathFor(parsed);
				if (!target && parsed.form === 'storage') {
					await directory.ensure([{ kind: parsed.kind, id: parsed.id }]);
					target = directory.pathFor(parsed);
				}
				if (target) void router.push(target);
			};

			const openInWindow = async () => {
				if (!page.value) return;
				await flush();
				const target = pageWindowTarget(page.value, workspaceCode.value);
				if (target) await openPageWindow(target).catch(() => undefined);
			};

			const scrollToHeading = (entry: TocEntry) => {
				const headings = Array.from(
					contentRef.value?.querySelectorAll('h2') ?? [],
				).filter((h) => (h.textContent || '').trim() === entry.text);
				headings[entry.occurrence]?.scrollIntoView({
					behavior: 'smooth',
					block: 'start',
				});
			};

			const onRealtime = (event: PageUpdatedEvent) => {
				if (!page.value) return;
				const version = shouldShowUpdateBanner({
					pageId: page.value.id,
					loadedVersion: page.value.version,
					ownVersions,
					event,
				});
				if (version) updateBanner.value = version;
			};

			watch(
				() => (store.state as RootState).pagesEvent?.seq,
				() => {
					const event = (store.state as RootState).pagesEvent;
					// The echo of our own save can arrive before its PATCH response.
					if (event?.type === 'page.updated') {
						void runExclusive(async () => onRealtime(event));
					}
				},
			);

			const onKeydown = (event: KeyboardEvent) => {
				if (!isSaveHotkey(event)) return;
				event.preventDefault();
				void flush(true);
			};

			onMounted(() => {
				void load();
				window.addEventListener('keydown', onKeydown);
				document.addEventListener('selectionchange', onSelectionChange);
			});

			onBeforeUnmount(() => {
				window.removeEventListener('keydown', onKeydown);
				document.removeEventListener('selectionchange', onSelectionChange);
				clearTimeout(selectionTimer);
			});

			watch(slug, (next, previous) => {
				if (next !== previous && page.value?.slug !== next) {
					void flush().then(load);
				}
			});

			const sharePage = computed<Page | null>(() =>
				page.value ? { ...page.value, ...form.value } : null,
			);

			return {
				workspaceCode,
				sharePage,
				io,
				directory,
				page,
				loading,
				loadError,
				load,
				form,
				segments,
				editorKey,
				contentRef,
				versions,
				toc,
				conflict,
				conflictOpen,
				comparing,
				updateBanner,
				saveError,
				saveStatus,
				sectionSaving,
				refresh,
				retrySave,
				normalizeTitle,
				onFreeChange,
				propertyErrors,
				selection,
				following,
				followBusy,
				toggleFollow,
				Bell,
				BellOff,
				files,
				uploading,
				uploadError,
				uploadImage,
				onUploadError,
				uploadFiles,
				openFile,
				taskDialog,
				taskBusy,
				taskError,
				actionLines,
				scheduleSelectionRead,
				openTaskDialog,
				closeTaskDialog,
				submitTask,
				onPropertiesUpdate,
				onSectionSave,
				onConflictChoose,
				onNavigate,
				scrollToHeading,
				canOpenInWindow,
				openInWindow,
			};
		},
	});
</script>
