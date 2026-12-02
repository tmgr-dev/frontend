<template>
	<div class="fp-root" @keydown="onKeydown">
		<template v-if="fallbackMode">
			<input
				id="mgr-new-folder"
				class="fld mono"
				type="text"
				:value="modelValue"
				placeholder="~/projects/app"
				data-autofocus
				@input="onFallbackInput"
			/>
			<p v-if="fallbackReason" class="mgr-hint fp-fallback-hint">
				{{ fallbackReason }}
			</p>
		</template>

		<div v-else class="fp-box">
			<div class="fp-input-row">
				<span :class="['fp-mtag', { remote: isRemote }]">{{ machineTag }}</span>
				<input
					id="mgr-new-folder"
					ref="queryInput"
					class="fp-input"
					type="text"
					autocomplete="off"
					:value="query"
					:placeholder="$t('manager.folderPicker.placeholder')"
					data-autofocus
					@input="onQueryInput"
				/>
				<button
					v-if="query"
					type="button"
					class="fp-clear"
					:aria-label="$t('manager.folderPicker.clearInput')"
					@click="clearQuery"
				>
					✕
				</button>
			</div>

			<div class="fp-tabs">
				<div class="fp-tab-group" role="tablist">
					<button
						type="button"
						role="tab"
						:aria-selected="tab === 'projects'"
						:class="['fp-tab', { on: tab === 'projects' }]"
						@click="setTab('projects')"
					>
						{{ $t('manager.folderPicker.tabs.projects') }}
						<span class="fp-cnt">{{ projects.length }}</span>
					</button>
					<button
						type="button"
						role="tab"
						:aria-selected="tab === 'browse'"
						:class="['fp-tab', { on: tab === 'browse' }]"
						@click="setTab('browse')"
					>
						{{ $t('manager.folderPicker.tabs.browse') }}
					</button>
					<button
						type="button"
						role="tab"
						:aria-selected="tab === 'worktrees'"
						:class="['fp-tab', { on: tab === 'worktrees' }]"
						@click="setTab('worktrees')"
					>
						{{ $t('manager.folderPicker.tabs.worktrees') }}
						<span class="fp-cnt">{{ worktrees.length }}</span>
					</button>
				</div>
				<div class="fp-actions-mini">
					<button
						type="button"
						class="fp-mini-btn"
						@click="openCreateBar('folder')"
					>
						{{ $t('manager.folderPicker.newFolder') }}
					</button>
					<button
						type="button"
						class="fp-mini-btn"
						@click="openCreateBar('worktree')"
					>
						{{ $t('manager.folderPicker.newWorktree') }}
					</button>
				</div>
			</div>

			<div v-if="createMode" class="fp-create-bar">
				<input
					ref="createInput"
					v-model="createInputValue"
					type="text"
					class="fp-create-input"
					:placeholder="createPlaceholder"
					@keydown.enter.prevent.stop="confirmCreate"
					@keydown.esc.prevent.stop="cancelCreate"
				/>
				<button
					type="button"
					class="fp-mini-btn fp-mini-ok"
					:disabled="createBusy || !createInputValue.trim()"
					@click="confirmCreate"
				>
					{{ $t('manager.folderPicker.create') }}
				</button>
				<button type="button" class="fp-mini-btn" @click="cancelCreate">
					{{ $t('manager.folderPicker.cancel') }}
				</button>
			</div>

			<div v-if="tab === 'browse' && !isPathQuery" class="fp-breadcrumbs">
				<button type="button" class="fp-crumb" @click="loadBrowse('/')">
					/
				</button>
				<template v-for="(crumb, idx) in breadcrumbs" :key="crumb.path">
					<span class="fp-crumb-sep">/</span>
					<button
						type="button"
						:class="['fp-crumb', { curr: idx === breadcrumbs.length - 1 }]"
						@click="loadBrowse(crumb.path)"
					>
						{{ crumb.name }}
					</button>
				</template>
				<button
					type="button"
					class="fp-select-curr"
					@click="selectPath(browseDir)"
				>
					{{ $t('manager.folderPicker.selectCurrent') }}
				</button>
			</div>

			<div class="fp-list" role="listbox">
				<div v-if="loading && visibleRows.length === 0" class="fp-empty">
					{{ $t('manager.folderPicker.loading') }}
				</div>
				<div v-else-if="visibleRows.length === 0" class="fp-empty">
					{{ $t('manager.folderPicker.empty') }}
				</div>
				<template v-else>
					<template v-for="(row, rawIdx) in visibleRows" :key="row.key">
						<div v-if="row.kind === 'header'" class="fp-sec-hdr">
							{{ row.label }}
						</div>
						<div
							v-else-if="row.kind === 'up'"
							role="option"
							:aria-selected="false"
							:class="['fp-row', { focused: row.sidx === focusIdx }]"
							@click="onRowClick(row)"
						>
							<span class="fp-icon-col">↩</span>
							<div class="fp-row-main">
								<div class="fp-row-name">
									{{ $t('manager.folderPicker.up') }}
								</div>
							</div>
						</div>
						<div
							v-else-if="row.kind === 'create'"
							role="option"
							:aria-selected="false"
							:class="['fp-row', { focused: row.sidx === focusIdx }]"
							@click="onRowClick(row)"
						>
							<span class="fp-icon-col fp-warn">+</span>
							<div class="fp-row-main">
								<div class="fp-row-name fp-warn">
									{{
										$t('manager.folderPicker.createPathTitle', {
											path: row.path,
										})
									}}
								</div>
								<div class="fp-row-path">
									{{
										$t('manager.folderPicker.createPathHint', {
											machine: machineTag,
										})
									}}
								</div>
							</div>
						</div>
						<div
							v-else
							role="option"
							:aria-selected="row.path === modelValue"
							:class="[
								'fp-row',
								{
									focused: row.sidx === focusIdx,
									selected: row.path === modelValue,
								},
							]"
							@click="onRowClick(row)"
						>
							<button
								type="button"
								:class="['fp-star', { pinned: row.pinned }]"
								:title="$t('manager.folderPicker.pinTitle')"
								@click.stop="togglePin(row.path)"
							>
								{{ row.pinned ? '★' : '☆' }}
							</button>
							<div class="fp-row-main">
								<div class="fp-row-top">
									<span class="fp-row-name">
										<template
											v-for="(seg, si) in highlightParts(
												row.name,
												activeFilter,
											)"
											:key="`${rawIdx}-n-${si}`"
										>
											<mark v-if="seg.hit">{{ seg.text }}</mark>
											<template v-else>{{ seg.text }}</template>
										</template>
									</span>
									<span v-if="row.kind === 'wt'" class="fp-badge wt">
										wt · {{ row.parent }}
									</span>
									<span v-if="row.live > 0" class="fp-badge live">
										●
										{{
											$t('manager.folderPicker.liveCount', {
												count: row.live,
											})
										}}
									</span>
								</div>
								<div class="fp-row-path">
									<template
										v-for="(seg, si) in highlightParts(
											shortPath(row.path),
											activeFilter,
										)"
										:key="`${rawIdx}-p-${si}`"
									>
										<mark v-if="seg.hit">{{ seg.text }}</mark>
										<template v-else>{{ seg.text }}</template>
									</template>
								</div>
							</div>
							<div class="fp-row-meta">
								<span v-if="row.branch" class="fp-badge git">
									{{ row.branch
									}}<span v-if="row.dirty" class="fp-dirty"> *</span>
								</span>
								<button
									v-if="row.hasChildren"
									type="button"
									class="fp-drill"
									:title="$t('manager.folderPicker.drillTitle')"
									@click.stop="drillInto(row.path)"
								>
									→
								</button>
							</div>
						</div>
					</template>
				</template>
			</div>

			<p v-if="localError" class="fp-inline-err" role="alert">
				{{ localError }}
			</p>

			<div class="fp-status">
				<div class="fp-status-path">
					<span>{{ $t('manager.folderPicker.selectedLabel') }}</span>
					<code class="mono">{{ modelValue || '—' }}</code>
				</div>
				<span
					v-if="modelValue"
					:class="selectedExists ? 'fp-status-ok' : 'fp-status-warn'"
				>
					{{
						selectedExists
							? $t('manager.folderPicker.existsOn', {
									machine: machineTag,
								})
							: $t('manager.folderPicker.willCreateOn', {
									machine: machineTag,
								})
					}}
				</span>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import {
		managerFolderBrowse,
		managerFolderCreateWorktree,
		managerFolderMkdir,
		managerFolderPin,
		managerFolderProjects,
		managerFolderUnpin,
		managerFolderWorktrees,
	} from '../api';
	import type {
		BrowseEntry,
		FolderBrowseResult,
		FolderCreateWorktreeResult,
		FolderMkdirResult,
		FolderPinResult,
		FolderProject,
		FolderProjectsResult,
		FolderWorktree,
		FolderWorktreesResult,
	} from '../types';

	export interface FolderPickerApi {
		projects: (machine: string) => Promise<FolderProjectsResult>;
		browse: (machine: string, dir: string) => Promise<FolderBrowseResult>;
		worktrees: (
			machine: string,
			repo?: string,
		) => Promise<FolderWorktreesResult>;
		pin: (machine: string, path: string) => Promise<FolderPinResult>;
		unpin: (machine: string, path: string) => Promise<FolderPinResult>;
		mkdir: (
			machine: string,
			parent: string,
			name: string,
		) => Promise<FolderMkdirResult>;
		createWorktree: (
			machine: string,
			repo: string,
			branch: string,
		) => Promise<FolderCreateWorktreeResult>;
	}

	const defaultApi: FolderPickerApi = {
		projects: managerFolderProjects,
		browse: managerFolderBrowse,
		worktrees: managerFolderWorktrees,
		pin: managerFolderPin,
		unpin: managerFolderUnpin,
		mkdir: managerFolderMkdir,
		createWorktree: managerFolderCreateWorktree,
	};

	type PickerTab = 'projects' | 'browse' | 'worktrees';

	interface PickerRow {
		key: string;
		kind: 'header' | 'project' | 'dir' | 'wt' | 'up' | 'create';
		sidx: number;
		label?: string;
		path: string;
		name: string;
		parent?: string;
		branch?: string;
		dirty?: boolean;
		live: number;
		pinned: boolean;
		hasChildren: boolean;
	}

	interface HighlightSeg {
		text: string;
		hit: boolean;
	}

	function isUnsupportedError(err: unknown): boolean {
		const msg = String(err ?? '').toLowerCase();
		return (
			msg.includes('unsupported') ||
			msg.includes('unknown method') ||
			msg.includes('command manager_folder_') ||
			msg.includes('not allowed') ||
			msg.includes('not available')
		);
	}

	export default defineComponent({
		name: 'ManagerFolderPicker',
		props: {
			machine: { type: String, required: true },
			machineLabel: { type: String, default: '' },
			isRemote: { type: Boolean, default: false },
			supportsFolders: { type: Boolean, default: true },
			modelValue: { type: String, default: '' },
			api: {
				type: Object as PropType<FolderPickerApi>,
				default: () => defaultApi,
			},
		},
		emits: ['update:modelValue'],
		data: () => ({
			tab: 'projects' as PickerTab,
			query: '',
			home: '',
			pins: [] as string[],
			projects: [] as FolderProject[],
			worktrees: [] as FolderWorktree[],
			browseDir: '',
			browseParent: null as string | null,
			browseExists: true,
			browseEntries: [] as BrowseEntry[],
			pathBrowseResult: null as FolderBrowseResult | null,
			focusIdx: 0,
			loading: false,
			rpcUnsupported: false,
			localError: '',
			createMode: null as null | 'folder' | 'worktree',
			createInputValue: '',
			createBusy: false,
			loadSeq: 0,
			browseSeq: 0,
			pathTimer: null as ReturnType<typeof setTimeout> | null,
		}),
		computed: {
			fallbackMode(): boolean {
				return !this.supportsFolders || this.rpcUnsupported;
			},
			fallbackReason(): string {
				if (!this.fallbackMode) return '';
				return this.$t('manager.folderPicker.unsupportedHint');
			},
			machineTag(): string {
				if (!this.isRemote) return this.$t('manager.folderPicker.localTag');
				return this.machineLabel || this.machine;
			},
			isPathQuery(): boolean {
				const q = this.query.trim();
				return q.startsWith('/') || q.startsWith('~');
			},
			activeFilter(): string {
				const q = this.query.trim();
				return this.isPathQuery ? '' : q;
			},
			breadcrumbs(): { name: string; path: string }[] {
				if (!this.browseDir || this.browseDir === '/') return [];
				const parts = this.browseDir.split('/').filter(Boolean);
				const out: { name: string; path: string }[] = [];
				let acc = '';
				for (const part of parts) {
					acc += `/${part}`;
					out.push({ name: part, path: acc });
				}
				return out;
			},
			createPlaceholder(): string {
				if (this.createMode === 'worktree') {
					return this.$t('manager.folderPicker.newWorktreePlaceholder');
				}
				return this.$t('manager.folderPicker.newFolderPlaceholder', {
					dir: this.browseDir || this.home || '~',
				});
			},
			selectedExists(): boolean {
				const p = this.modelValue.trim();
				if (!p) return false;
				if (this.projects.some((x) => x.path === p)) return true;
				if (this.worktrees.some((x) => x.path === p)) return true;
				if (this.browseDir === p && this.browseExists) return true;
				if (this.browseEntries.some((x) => x.path === p)) return true;
				if (this.pathBrowseResult) {
					if (this.pathBrowseResult.dir === p) {
						return this.pathBrowseResult.exists;
					}
					if (this.pathBrowseResult.entries.some((x) => x.path === p)) {
						return true;
					}
				}
				return false;
			},
			visibleRows(): PickerRow[] {
				const q = this.query.trim();
				const pinSet = new Set(this.pins);
				let sidx = 0;

				if (this.isPathQuery) {
					const expanded = this.expandPath(q);
					const isDirEnd = expanded.endsWith('/');
					const parent = isDirEnd
						? expanded.replace(/\/+$/, '') || '/'
						: expanded.slice(0, expanded.lastIndexOf('/')) || '/';
					const prefix = isDirEnd
						? ''
						: expanded.slice(expanded.lastIndexOf('/') + 1).toLowerCase();
					const entries =
						this.pathBrowseResult && this.pathBrowseResult.dir === parent
							? this.pathBrowseResult.entries
							: [];
					const matched = entries.filter((e) =>
						e.name.toLowerCase().startsWith(prefix),
					);
					const rows: PickerRow[] = matched.map((e) => ({
						key: `path:${e.path}`,
						kind: 'dir',
						sidx: sidx++,
						path: e.path,
						name: e.name,
						branch: e.branch,
						dirty: e.dirty,
						live: e.live ?? 0,
						pinned: pinSet.has(e.path) || !!e.pinned,
						hasChildren: !!e.has_children,
					}));
					const cleaned = expanded.replace(/\/+$/, '');
					if (
						rows.length === 0 &&
						cleaned.length > 1 &&
						cleaned.startsWith('/')
					) {
						rows.push({
							key: `create:${cleaned}`,
							kind: 'create',
							sidx: sidx++,
							path: cleaned,
							name: cleaned,
							live: 0,
							pinned: false,
							hasChildren: false,
						});
					}
					return rows;
				}

				if (this.tab === 'browse') {
					const ql = q.toLowerCase();
					const rows: PickerRow[] = [];
					if (this.browseParent) {
						rows.push({
							key: `up:${this.browseParent}`,
							kind: 'up',
							sidx: sidx++,
							path: this.browseParent,
							name: '..',
							live: 0,
							pinned: false,
							hasChildren: false,
						});
					}
					for (const e of this.browseEntries) {
						if (ql && !e.name.toLowerCase().includes(ql)) continue;
						rows.push({
							key: `dir:${e.path}`,
							kind: 'dir',
							sidx: sidx++,
							path: e.path,
							name: e.name,
							branch: e.branch,
							dirty: e.dirty,
							live: e.live ?? 0,
							pinned: pinSet.has(e.path) || !!e.pinned,
							hasChildren: !!e.has_children,
						});
					}
					return rows;
				}

				if (this.tab === 'worktrees') {
					const ql = q.toLowerCase();
					return this.worktrees
						.filter(
							(w) =>
								!ql ||
								w.name.toLowerCase().includes(ql) ||
								w.branch.toLowerCase().includes(ql) ||
								w.parent.toLowerCase().includes(ql),
						)
						.map((w) => ({
							key: `wt:${w.path}`,
							kind: 'wt' as const,
							sidx: sidx++,
							path: w.path,
							name: w.name,
							parent: w.parent,
							branch: w.branch,
							dirty: w.dirty,
							live: w.live ?? 0,
							pinned: pinSet.has(w.path) || !!w.pinned,
							hasChildren: true,
						}));
				}

				const ql = q.toLowerCase();
				const matches = (p: FolderProject) =>
					!ql ||
					p.name.toLowerCase().includes(ql) ||
					p.path.toLowerCase().includes(ql) ||
					(p.branch && p.branch.toLowerCase().includes(ql));
				const pinned = this.projects.filter(
					(p) => (pinSet.has(p.path) || p.pinned) && matches(p),
				);
				const recent = this.projects.filter(
					(p) => !(pinSet.has(p.path) || p.pinned) && matches(p),
				);
				const rows: PickerRow[] = [];
				if (pinned.length > 0) {
					rows.push({
						key: 'hdr:pinned',
						kind: 'header',
						sidx: -1,
						label: this.$t('manager.folderPicker.pinnedSection'),
						path: '',
						name: '',
						live: 0,
						pinned: false,
						hasChildren: false,
					});
					for (const p of pinned) {
						rows.push({
							key: `proj:${p.path}`,
							kind: 'project',
							sidx: sidx++,
							path: p.path,
							name: p.name,
							branch: p.branch,
							dirty: p.dirty,
							live: p.live,
							pinned: true,
							hasChildren: !!p.has_children,
						});
					}
				}
				if (recent.length > 0) {
					rows.push({
						key: 'hdr:recent',
						kind: 'header',
						sidx: -1,
						label: this.$t('manager.folderPicker.recentSection'),
						path: '',
						name: '',
						live: 0,
						pinned: false,
						hasChildren: false,
					});
					for (const p of recent) {
						rows.push({
							key: `proj:${p.path}`,
							kind: 'project',
							sidx: sidx++,
							path: p.path,
							name: p.name,
							branch: p.branch,
							dirty: p.dirty,
							live: p.live,
							pinned: false,
							hasChildren: !!p.has_children,
						});
					}
				}
				return rows;
			},
			selectableRows(): PickerRow[] {
				return this.visibleRows.filter((r) => r.kind !== 'header');
			},
		},
		watch: {
			machine: {
				immediate: true,
				handler() {
					if (this.pathTimer) {
						clearTimeout(this.pathTimer);
						this.pathTimer = null;
					}
					this.loadSeq++;
					this.browseSeq++;
					this.rpcUnsupported = false;
					this.localError = '';
					this.createMode = null;
					this.createBusy = false;
					this.query = '';
					this.home = '';
					this.pins = [];
					this.projects = [];
					this.worktrees = [];
					this.browseDir = '';
					this.browseParent = null;
					this.browseEntries = [];
					this.pathBrowseResult = null;
					this.focusIdx = 0;
					if (this.supportsFolders && this.machine) {
						void this.loadMachineData();
					}
				},
			},
			supportsFolders(ok: boolean) {
				if (this.pathTimer) {
					clearTimeout(this.pathTimer);
					this.pathTimer = null;
				}
				this.loadSeq++;
				this.browseSeq++;
				if (ok && this.machine) {
					this.rpcUnsupported = false;
					void this.loadMachineData();
				}
			},
		},
		beforeUnmount() {
			if (this.pathTimer) clearTimeout(this.pathTimer);
		},
		methods: {
			expandPath(raw: string): string {
				if (raw === '~') return this.home || '~';
				if (raw.startsWith('~/') && this.home) {
					return `${this.home}${raw.slice(1)}`;
				}
				return raw;
			},
			shortPath(p: string): string {
				if (this.home && p === this.home) return '~';
				if (this.home && p.startsWith(`${this.home}/`)) {
					return `~${p.slice(this.home.length)}`;
				}
				return p;
			},
			highlightParts(text: string, q: string): HighlightSeg[] {
				if (!q) return [{ text, hit: false }];
				const idx = text.toLowerCase().indexOf(q.toLowerCase());
				if (idx < 0) return [{ text, hit: false }];
				const out: HighlightSeg[] = [];
				if (idx > 0) out.push({ text: text.slice(0, idx), hit: false });
				out.push({ text: text.slice(idx, idx + q.length), hit: true });
				if (idx + q.length < text.length) {
					out.push({ text: text.slice(idx + q.length), hit: false });
				}
				return out;
			},
			onFallbackInput(e: Event) {
				this.$emit('update:modelValue', (e.target as HTMLInputElement).value);
			},
			onQueryInput(e: Event) {
				this.query = (e.target as HTMLInputElement).value;
				this.focusIdx = 0;
				this.localError = '';
				if (this.isPathQuery) {
					const expanded = this.expandPath(this.query.trim());
					this.$emit('update:modelValue', expanded.replace(/\/+$/, '') || '/');
					this.schedulePathBrowse(expanded);
				}
			},
			clearQuery() {
				this.query = '';
				this.focusIdx = 0;
				this.pathBrowseResult = null;
			},
			schedulePathBrowse(expanded: string) {
				if (this.pathTimer) clearTimeout(this.pathTimer);
				const targetMachine = this.machine;
				const seq = this.browseSeq;
				const parent = expanded.endsWith('/')
					? expanded.replace(/\/+$/, '') || '/'
					: expanded.slice(0, expanded.lastIndexOf('/')) || '/';
				this.pathTimer = setTimeout(() => {
					this.pathTimer = null;
					if (targetMachine !== this.machine || seq !== this.browseSeq) return;
					void this.fetchPathBrowse(parent, targetMachine);
				}, 120);
			},
			async fetchPathBrowse(dir: string, targetMachine?: string) {
				const machine = targetMachine ?? this.machine;
				const seq = ++this.browseSeq;
				try {
					const res = await this.api.browse(machine, dir);
					if (seq !== this.browseSeq || machine !== this.machine) return;
					this.pathBrowseResult = res;
				} catch {
					if (seq === this.browseSeq && machine === this.machine) {
						this.pathBrowseResult = null;
					}
				}
			},
			async loadMachineData() {
				const machine = this.machine;
				const seq = ++this.loadSeq;
				this.loading = true;
				this.localError = '';
				try {
					const res = await this.api.projects(machine);
					if (seq !== this.loadSeq || machine !== this.machine) return;
					this.home = res.home || '';
					this.pins = res.pins ?? [];
					this.projects = res.projects ?? [];
					const initialBrowse = this.projects[0]?.path || this.home || '/';
					if (!this.modelValue.trim() && this.projects[0]?.path) {
						this.$emit('update:modelValue', this.projects[0].path);
					}
					this.browseDir = initialBrowse;
					void this.loadWorktrees(seq, machine);
					if (this.tab === 'browse') {
						void this.loadBrowse(initialBrowse);
					}
				} catch (err) {
					if (seq !== this.loadSeq || machine !== this.machine) return;
					if (isUnsupportedError(err)) {
						this.rpcUnsupported = true;
					} else {
						this.localError = String(err);
					}
				} finally {
					if (seq === this.loadSeq && machine === this.machine) {
						this.loading = false;
					}
				}
			},
			async loadWorktrees(parentSeq?: number, targetMachine?: string) {
				const machine = targetMachine ?? this.machine;
				const seq = parentSeq ?? this.loadSeq;
				try {
					const res = await this.api.worktrees(machine);
					if (seq !== this.loadSeq || machine !== this.machine) return;
					this.worktrees = res.worktrees ?? [];
				} catch {
					if (seq === this.loadSeq && machine === this.machine) {
						this.worktrees = [];
					}
				}
			},
			async loadBrowse(dir: string) {
				const machine = this.machine;
				const seq = ++this.browseSeq;
				this.loading = true;
				this.localError = '';
				try {
					const res = await this.api.browse(machine, dir);
					if (seq !== this.browseSeq || machine !== this.machine) return;
					this.browseDir = res.dir;
					this.browseParent = res.parent ?? null;
					this.browseExists = res.exists;
					this.browseEntries = res.entries ?? [];
					this.focusIdx = 0;
				} catch (err) {
					if (seq === this.browseSeq && machine === this.machine) {
						this.localError = String(err);
					}
				} finally {
					if (seq === this.browseSeq && machine === this.machine) {
						this.loading = false;
					}
				}
			},
			setTab(next: PickerTab) {
				this.tab = next;
				this.focusIdx = 0;
				this.localError = '';
				if (next === 'browse') {
					void this.loadBrowse(this.browseDir || this.home || '/');
				} else if (next === 'worktrees') {
					void this.loadWorktrees();
				}
			},
			selectPath(path: string) {
				this.$emit('update:modelValue', path);
			},
			drillInto(path: string) {
				this.tab = 'browse';
				this.query = '';
				this.pathBrowseResult = null;
				void this.loadBrowse(path);
			},
			async togglePin(path: string) {
				const machine = this.machine;
				const seq = this.loadSeq;
				this.localError = '';
				const isPinned = this.pins.includes(path);
				try {
					const res = isPinned
						? await this.api.unpin(machine, path)
						: await this.api.pin(machine, path);
					if (machine !== this.machine || seq !== this.loadSeq) return;
					this.pins = res.pins ?? [];
					this.projects = this.projects.map((p) => ({
						...p,
						pinned: this.pins.includes(p.path),
					}));
				} catch (err) {
					if (machine === this.machine && seq === this.loadSeq) {
						this.localError = String(err);
					}
				}
			},
			async onRowClick(row: PickerRow) {
				this.focusIdx = row.sidx;
				if (row.kind === 'up') {
					await this.loadBrowse(row.path);
					return;
				}
				if (row.kind === 'create') {
					const machine = this.machine;
					const seq = this.loadSeq;
					const idx = row.path.lastIndexOf('/');
					const parent = idx > 0 ? row.path.slice(0, idx) : '/';
					const name = row.path.slice(idx + 1);
					if (!name) return;
					try {
						const res = await this.api.mkdir(machine, parent, name);
						if (machine !== this.machine || seq !== this.loadSeq) return;
						this.selectPath(res.path);
						this.clearQuery();
						void this.loadMachineData();
					} catch (err) {
						if (machine === this.machine && seq === this.loadSeq) {
							this.localError = String(err);
						}
					}
					return;
				}
				this.selectPath(row.path);
			},
			openCreateBar(mode: 'folder' | 'worktree') {
				this.createMode = mode;
				this.createInputValue = '';
				this.localError = '';
				this.$nextTick(() => {
					(this.$refs.createInput as HTMLInputElement | undefined)?.focus();
				});
			},
			cancelCreate() {
				this.createMode = null;
				this.createInputValue = '';
			},
			async confirmCreate() {
				const val = this.createInputValue.trim();
				if (!val || this.createBusy) return;
				const machine = this.machine;
				const seq = this.loadSeq;
				this.createBusy = true;
				this.localError = '';
				try {
					if (this.createMode === 'folder') {
						const parent = this.browseDir || this.home || '/';
						const res = await this.api.mkdir(machine, parent, val);
						if (machine !== this.machine || seq !== this.loadSeq) return;
						this.selectPath(res.path);
						this.createMode = null;
						this.createInputValue = '';
						if (this.tab === 'browse') {
							void this.loadBrowse(parent);
						} else {
							void this.loadMachineData();
						}
					} else if (this.createMode === 'worktree') {
						const repo = this.pickRepoForWorktree();
						if (!repo) {
							this.localError = this.$t(
								'manager.folderPicker.noGitRepoForWorktree',
							);
							return;
						}
						const res = await this.api.createWorktree(machine, repo, val);
						if (machine !== this.machine || seq !== this.loadSeq) return;
						this.worktrees = [
							res.worktree,
							...this.worktrees.filter((w) => w.path !== res.worktree.path),
						];
						this.selectPath(res.worktree.path);
						this.tab = 'worktrees';
						this.createMode = null;
						this.createInputValue = '';
					}
				} catch (err) {
					if (machine === this.machine && seq === this.loadSeq) {
						this.localError = String(err);
					}
				} finally {
					if (machine === this.machine && seq === this.loadSeq) {
						this.createBusy = false;
					}
				}
			},
			pickRepoForWorktree(): string | null {
				const current = this.projects.find(
					(p) => p.path === this.modelValue && p.branch,
				);
				if (current) return current.path;
				const firstGit = this.projects.find((p) => p.branch);
				if (firstGit) return firstGit.path;
				if (this.worktrees[0]?.parent_path) {
					return this.worktrees[0].parent_path;
				}
				return null;
			},
			onKeydown(e: KeyboardEvent) {
				if (this.fallbackMode || this.createMode) return;
				const inInput =
					document.activeElement === (this.$refs.queryInput as HTMLElement);
				const rows = this.selectableRows;

				if (e.key === 'ArrowDown') {
					e.preventDefault();
					if (rows.length > 0) {
						this.focusIdx = Math.min(rows.length - 1, this.focusIdx + 1);
					}
				} else if (e.key === 'ArrowUp') {
					e.preventDefault();
					if (rows.length > 0) {
						this.focusIdx = Math.max(0, this.focusIdx - 1);
					}
				} else if (e.key === 'Enter' && rows[this.focusIdx]) {
					e.preventDefault();
					e.stopPropagation();
					void this.onRowClick(rows[this.focusIdx]);
				} else if (e.key === 'ArrowRight' && !inInput) {
					const row = rows[this.focusIdx];
					if (row?.hasChildren) {
						e.preventDefault();
						this.drillInto(row.path);
					}
				} else if (
					e.key === 'ArrowLeft' &&
					!inInput &&
					this.tab === 'browse' &&
					this.browseParent
				) {
					e.preventDefault();
					void this.loadBrowse(this.browseParent);
				} else if (e.key === 'Tab' && inInput) {
					e.preventDefault();
					const order: PickerTab[] = ['projects', 'browse', 'worktrees'];
					const next = order[(order.indexOf(this.tab) + 1) % order.length];
					this.setTab(next);
				} else if (e.key === 'p' && !inInput) {
					const row = rows[this.focusIdx];
					if (row && row.path && row.kind !== 'up' && row.kind !== 'create') {
						e.preventDefault();
						void this.togglePin(row.path);
					}
				}
			},
		},
	});
</script>
