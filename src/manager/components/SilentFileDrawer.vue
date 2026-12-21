<template>
	<div
		class="sfe-backdrop"
		data-testid="silent-file-drawer"
		role="dialog"
		aria-modal="true"
		:aria-label="headerTitle"
		@pointerdown.self="requestClose"
		@keydown="onDrawerKeydown"
	>
		<div class="sfe-drawer">
			<header class="sfe-head">
				<div class="sfe-title-wrap">
					<button
						type="button"
						class="sfe-picker-toggle"
						:class="{ active: pickerOpen }"
						data-testid="silent-file-picker-btn"
						:title="$t('manager.silentFiles.switchFileHint')"
						@click="togglePicker"
					>
						<Icon name="folder" />
						<span class="sfe-path">{{ headerTitle }}</span>
						<span
							v-if="isDirty"
							class="sfe-dirty-dot"
							data-testid="silent-file-dirty"
							:title="$t('manager.silentFiles.unsaved')"
							aria-label="unsaved"
							>●</span
						>
					</button>
					<span
						class="sfe-hidden-badge"
						data-testid="silent-file-badge"
						:title="$t('manager.silentFiles.hiddenFromChatHint')"
					>
						<Icon name="eyeOff" />
						<span>{{ $t('manager.silentFiles.hiddenFromChat') }}</span>
					</span>
				</div>
				<div class="sfe-acts">
					<button
						v-if="currentFile"
						type="button"
						class="btn sm"
						data-testid="silent-file-reload"
						:disabled="loading || saving"
						:title="$t('manager.silentFiles.reload')"
						@click="reloadCurrent"
					>
						<Icon name="refresh" />
						<span>{{ $t('manager.silentFiles.reload') }}</span>
					</button>
					<button
						v-if="currentFile"
						type="button"
						class="btn sm pri"
						data-testid="silent-file-save"
						:disabled="!canSave"
						:title="$t('manager.silentFiles.saveHint')"
						@click="save(false)"
					>
						<span>{{
							saving
								? $t('manager.silentFiles.saving')
								: $t('manager.silentFiles.save')
						}}</span>
					</button>
					<button
						type="button"
						class="ibd"
						data-testid="silent-file-close"
						:aria-label="$t('manager.silentFiles.close')"
						:title="$t('manager.silentFiles.close')"
						@click="requestClose"
					>
						<Icon name="x" />
					</button>
				</div>
			</header>

			<div
				v-if="conflict"
				class="sfe-banner sfe-banner-warn"
				data-testid="silent-file-conflict"
				role="alert"
			>
				<span>{{ $t('manager.silentFiles.conflict') }}</span>
				<div class="sfe-banner-acts">
					<button
						type="button"
						class="btn sm"
						data-testid="silent-file-conflict-reload"
						:disabled="loading || saving"
						@click="reloadCurrent"
					>
						{{ $t('manager.silentFiles.reload') }}
					</button>
					<button
						type="button"
						class="btn sm pri"
						data-testid="silent-file-conflict-overwrite"
						:disabled="loading || saving"
						@click="save(true)"
					>
						{{ $t('manager.silentFiles.overwrite') }}
					</button>
				</div>
			</div>
			<div
				v-else-if="error"
				class="sfe-banner sfe-banner-err"
				data-testid="silent-file-error"
				role="alert"
			>
				<span>{{ error }}</span>
			</div>

			<div
				v-if="pickerOpen"
				class="sfe-picker"
				data-testid="silent-file-picker"
			>
				<div class="sfe-picker-search-wrap">
					<Icon name="search" />
					<input
						ref="searchInput"
						v-model="query"
						type="text"
						class="sfe-picker-input"
						data-testid="silent-file-search"
						:placeholder="$t('manager.silentFiles.searchPlaceholder')"
						@keydown.down.prevent="movePickerSelection(1)"
						@keydown.up.prevent="movePickerSelection(-1)"
						@keydown.enter.prevent="openSelectedEntry"
					/>
				</div>
				<div v-if="listing" class="sfe-picker-state">
					{{ $t('manager.silentFiles.loadingFiles') }}
				</div>
				<div v-else-if="entries.length === 0" class="sfe-picker-state">
					{{ $t('manager.silentFiles.noMatches') }}
				</div>
				<ul v-else class="sfe-picker-list" role="listbox">
					<li
						v-for="(entry, idx) in entries"
						:key="entry.rel_path"
						:class="['sfe-picker-item', { selected: idx === selectedIdx }]"
						role="option"
						:aria-selected="idx === selectedIdx ? 'true' : 'false'"
						:data-testid="`silent-file-entry-${idx}`"
						@click="openFile(entry.rel_path)"
						@mouseenter="selectedIdx = idx"
					>
						<Icon name="file" />
						<span class="sfe-entry-path">{{ entry.rel_path }}</span>
						<span class="sfe-entry-size">{{
							formatSize(entry.size_bytes)
						}}</span>
					</li>
				</ul>
			</div>

			<div class="sfe-body">
				<div v-if="loading" class="sfe-empty">
					{{ $t('manager.silentFiles.loadingFile') }}
				</div>
				<div v-else-if="!currentFile" class="sfe-empty">
					<p>{{ $t('manager.silentFiles.emptyHint') }}</p>
				</div>
				<div v-else class="sfe-editor-wrap">
					<div
						ref="gutter"
						class="sfe-gutter"
						aria-hidden="true"
						data-testid="silent-file-gutter"
					>
						<div v-for="n in lineCount" :key="n" class="sfe-ln">{{ n }}</div>
					</div>
					<textarea
						ref="editor"
						v-model="draft"
						class="sfe-textarea"
						data-testid="silent-file-editor"
						spellcheck="false"
						autocapitalize="off"
						autocomplete="off"
						autocorrect="off"
						:readonly="currentFile.read_only"
						:aria-label="currentFile.rel_path"
						@scroll="syncGutterScroll"
						@keydown.tab.prevent="onTabKey"
					></textarea>
				</div>
			</div>

			<footer class="sfe-foot">
				<div class="sfe-foot-meta">
					<template v-if="currentFile">
						<span>{{
							$t('manager.silentFiles.linesCount', { count: lineCount })
						}}</span>
						<span>·</span>
						<span>{{ formatSize(draftBytes) }}</span>
						<span>·</span>
						<span>UTF-8</span>
						<span v-if="currentFile.read_only" class="sfe-ro-tag">{{
							$t('manager.silentFiles.readOnly')
						}}</span>
					</template>
					<span v-else class="sfe-cwd-label">{{ cwd }}</span>
				</div>
				<div class="sfe-foot-status">
					<span
						v-if="savedNotice"
						class="sfe-saved-toast"
						data-testid="silent-file-saved-toast"
						role="status"
					>
						<Icon name="check" />
						<span>{{ $t('manager.silentFiles.savedLocally') }}</span>
					</span>
					<span v-else-if="isDirty" class="sfe-unsaved-label">
						{{ $t('manager.silentFiles.unsaved') }}
					</span>
				</div>
			</footer>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import {
		managerSessionListFiles,
		managerSessionReadFile,
		managerSessionWriteFile,
	} from '../api';
	import { formatFileSize, isConflictError } from '../silentFiles';
	import type { SessionFileContent, SessionFileEntry } from '../types';
	import Icon from './Icon.vue';

	const SAVED_TOAST_MS = 3200;
	const SEARCH_DEBOUNCE_MS = 120;

	export default defineComponent({
		name: 'SilentFileDrawer',
		components: { Icon },
		props: {
			cwd: { type: String, required: true },
			initialPath: { type: String as PropType<string | null>, default: null },
		},
		emits: ['close'],
		data() {
			return {
				pickerOpen: !this.initialPath,
				query: '',
				entries: [] as SessionFileEntry[],
				listing: false,
				selectedIdx: 0,
				currentFile: null as SessionFileContent | null,
				draft: '',
				savedContent: '',
				loading: false,
				saving: false,
				conflict: false,
				error: '',
				savedNotice: false,
				savedTimer: 0,
				searchTimer: 0,
				listSeq: 0,
				readSeq: 0,
			};
		},
		computed: {
			headerTitle(): string {
				if (this.currentFile) return this.currentFile.rel_path;
				return this.$t('manager.silentFiles.title');
			},
			isDirty(): boolean {
				return this.currentFile !== null && this.draft !== this.savedContent;
			},
			canSave(): boolean {
				return (
					this.currentFile !== null &&
					!this.currentFile.read_only &&
					!this.loading &&
					!this.saving &&
					(this.isDirty || this.conflict)
				);
			},
			lineCount(): number {
				if (!this.draft) return 1;
				return this.draft.split('\n').length;
			},
			draftBytes(): number {
				return new TextEncoder().encode(this.draft).length;
			},
		},
		watch: {
			initialPath(next: string | null) {
				if (next) {
					void this.openFile(next);
				} else {
					this.pickerOpen = true;
					void this.fetchFiles();
				}
			},
			cwd() {
				this.currentFile = null;
				this.draft = '';
				this.savedContent = '';
				this.conflict = false;
				this.error = '';
				if (this.initialPath) {
					void this.openFile(this.initialPath);
				} else {
					this.pickerOpen = true;
					void this.fetchFiles();
				}
			},
			query() {
				window.clearTimeout(this.searchTimer);
				this.searchTimer = window.setTimeout(() => {
					void this.fetchFiles();
				}, SEARCH_DEBOUNCE_MS);
			},
		},
		mounted() {
			if (this.initialPath) {
				void this.openFile(this.initialPath);
			} else {
				this.pickerOpen = true;
				void this.fetchFiles();
				this.focusSearch();
			}
		},
		beforeUnmount() {
			window.clearTimeout(this.savedTimer);
			window.clearTimeout(this.searchTimer);
		},
		methods: {
			formatSize: formatFileSize,
			focusSearch() {
				void this.$nextTick(() => {
					(this.$refs.searchInput as HTMLInputElement | undefined)?.focus();
				});
			},
			focusEditor() {
				void this.$nextTick(() => {
					(this.$refs.editor as HTMLTextAreaElement | undefined)?.focus();
				});
			},
			togglePicker() {
				this.pickerOpen = !this.pickerOpen;
				if (this.pickerOpen) {
					void this.fetchFiles();
					this.focusSearch();
				}
			},
			async fetchFiles() {
				const seq = ++this.listSeq;
				this.listing = true;
				try {
					const items = await managerSessionListFiles(
						this.cwd,
						this.query.trim() || undefined,
						200,
					);
					if (seq !== this.listSeq) return;
					this.entries = items;
					this.selectedIdx = 0;
				} catch (err) {
					if (seq !== this.listSeq) return;
					this.entries = [];
					this.error = err instanceof Error ? err.message : String(err);
				} finally {
					if (seq === this.listSeq) this.listing = false;
				}
			},
			movePickerSelection(delta: number) {
				if (this.entries.length === 0) return;
				this.selectedIdx =
					(this.selectedIdx + delta + this.entries.length) %
					this.entries.length;
			},
			openSelectedEntry() {
				const entry = this.entries[this.selectedIdx];
				if (entry) void this.openFile(entry.rel_path);
			},
			async openFile(path: string) {
				const seq = ++this.readSeq;
				this.loading = true;
				this.error = '';
				this.conflict = false;
				this.savedNotice = false;
				try {
					const file = await managerSessionReadFile(this.cwd, path);
					if (seq !== this.readSeq) return;
					this.currentFile = file;
					this.draft = file.content;
					this.savedContent = file.content;
					this.pickerOpen = false;
					this.focusEditor();
				} catch (err) {
					if (seq !== this.readSeq) return;
					this.error = err instanceof Error ? err.message : String(err);
				} finally {
					if (seq === this.readSeq) this.loading = false;
				}
			},
			async reloadCurrent() {
				if (!this.currentFile) return;
				await this.openFile(this.currentFile.rel_path);
			},
			async save(force = false) {
				if (!this.currentFile || this.saving || this.currentFile.read_only) {
					return;
				}
				const targetRelPath = this.currentFile.rel_path;
				const contentToSave = this.draft;
				const expectedModifiedMs = this.currentFile.modified_ms;
				this.saving = true;
				this.error = '';
				this.conflict = false;
				try {
					const res = await managerSessionWriteFile({
						cwd: this.cwd,
						path: targetRelPath,
						content: contentToSave,
						expectedModifiedMs,
						force,
					});
					if (this.currentFile?.rel_path !== targetRelPath) return;
					this.currentFile = {
						...this.currentFile,
						path: res.path,
						rel_path: res.rel_path,
						size_bytes: res.size_bytes,
						modified_ms: res.modified_ms,
						content: contentToSave,
					};
					this.savedContent = contentToSave;
					this.showSavedNotice();
				} catch (err) {
					if (this.currentFile?.rel_path !== targetRelPath) return;
					if (isConflictError(err)) {
						this.conflict = true;
					} else {
						this.error = err instanceof Error ? err.message : String(err);
					}
				} finally {
					this.saving = false;
				}
			},
			showSavedNotice() {
				this.savedNotice = true;
				window.clearTimeout(this.savedTimer);
				this.savedTimer = window.setTimeout(() => {
					this.savedNotice = false;
				}, SAVED_TOAST_MS);
			},
			syncGutterScroll() {
				const editor = this.$refs.editor as HTMLTextAreaElement | undefined;
				const gutter = this.$refs.gutter as HTMLElement | undefined;
				if (editor && gutter) {
					gutter.scrollTop = editor.scrollTop;
				}
			},
			onTabKey(e: KeyboardEvent) {
				if (this.currentFile?.read_only) return;
				const el = e.target as HTMLTextAreaElement | null;
				if (!el) return;
				const start = el.selectionStart;
				const end = el.selectionEnd;
				const indent = '\t';
				this.draft =
					this.draft.slice(0, start) + indent + this.draft.slice(end);
				void this.$nextTick(() => {
					el.selectionStart = el.selectionEnd = start + indent.length;
				});
			},
			onDrawerKeydown(e: KeyboardEvent) {
				if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 's') {
					e.preventDefault();
					e.stopPropagation();
					if (this.canSave) void this.save(false);
					return;
				}
				if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'p') {
					e.preventDefault();
					e.stopPropagation();
					this.togglePicker();
					return;
				}
				if (e.key === 'Escape') {
					e.preventDefault();
					e.stopPropagation();
					if (this.pickerOpen && this.currentFile) {
						this.pickerOpen = false;
						this.focusEditor();
					} else {
						this.requestClose();
					}
				}
			},
			requestClose() {
				this.$emit('close');
			},
		},
	});
</script>
