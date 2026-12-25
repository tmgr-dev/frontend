<template>
	<div :class="['artifact-viewer', { 'artifact-viewer-compact': compact }]">
		<div class="reader-head artifact-viewer-head">
			<div class="reader-meta artifact-viewer-meta">
				<h2 :id="titleId || undefined" class="artifact-viewer-title">
					{{
						isCreate
							? $t('manager.artifacts.newArtifact')
							: (doc?.name ?? artifactName)
					}}
				</h2>
				<div v-if="!isCreate && versions.length > 0" class="artifact-ver-row">
					<select
						:value="selectedVersion"
						class="artifact-ver-select"
						:aria-label="$t('manager.artifacts.selectVersion')"
						:disabled="busy"
						@change="onSelectVersion"
					>
						<option
							v-for="v in versionsDesc"
							:key="v.version"
							:value="v.version"
						>
							{{ versionOptionLabel(v) }}
						</option>
					</select>
				</div>
				<span
					v-if="!isCreate && autosaveStatusLabel"
					:class="['artifact-autosave-pill', `is-${autosaveStatus}`]"
					role="status"
				>
					{{ autosaveStatusLabel }}
				</span>
			</div>
			<div class="reader-actions artifact-viewer-actions">
				<div v-if="!isCreate && doc" class="artifact-modes" role="tablist">
					<button
						type="button"
						role="tab"
						class="btn sm"
						:disabled="loading || busy"
						:aria-selected="mode === 'view'"
						:class="{ primary: mode === 'view' }"
						@click="setMode('view')"
					>
						{{ $t('manager.artifacts.mode.view') }}
					</button>
					<button
						v-if="doc.version > 1"
						type="button"
						role="tab"
						class="btn sm"
						:disabled="loading || busy"
						:aria-selected="mode === 'diff'"
						:class="{ primary: mode === 'diff' }"
						@click="openDiff"
					>
						{{ $t('manager.artifacts.mode.diff') }}
					</button>
					<button
						type="button"
						role="tab"
						class="btn sm"
						:disabled="loading || busy"
						:aria-selected="mode === 'edit'"
						:class="{ primary: mode === 'edit' }"
						@click="enterEdit"
					>
						{{ $t('manager.artifacts.mode.edit') }}
					</button>
				</div>
				<button
					v-if="!isCreate && doc"
					type="button"
					class="btn sm"
					:disabled="loading || busy"
					@click="onQuote"
				>
					{{
						selectedText
							? $t('manager.artifacts.quoteSelection')
							: $t('manager.artifacts.askAgent')
					}}
				</button>
				<button
					v-if="!isCreate && doc"
					type="button"
					class="btn sm reader-copy"
					:disabled="loading || busy"
					:aria-label="copyLabel"
					@click="onCopy"
				>
					<Icon :name="copied ? 'check' : 'copy'" />
					<span>{{ copyLabel }}</span>
				</button>
				<slot name="head-trailing" />
			</div>
		</div>

		<div v-if="conflict" class="artifact-banner artifact-banner-warn">
			<span>{{ $t('manager.artifacts.conflict') }}</span>
			<div class="artifact-banner-actions">
				<button type="button" class="btn sm" @click="reloadLatest">
					{{ $t('manager.artifacts.reloadLatest') }}
				</button>
				<button
					type="button"
					class="btn sm primary"
					:disabled="busy"
					@click="overwriteLatest"
				>
					{{ $t('manager.artifacts.overwrite') }}
				</button>
			</div>
		</div>
		<div v-else-if="error" class="artifact-banner artifact-banner-err">
			{{ error }}
		</div>
		<div
			v-if="!isCreate && doc && doc.version < doc.latest_version"
			class="artifact-banner artifact-banner-info"
		>
			<span>{{
				$t('manager.artifacts.viewingOlder', {
					version: doc.version,
					latest: doc.latest_version,
				})
			}}</span>
			<button
				type="button"
				class="btn sm primary"
				:disabled="busy || loading"
				@click="onRollback"
			>
				{{
					$t('manager.artifacts.rollbackTo', {
						version: doc.version,
					})
				}}
			</button>
		</div>

		<div class="reader-body artifact-body">
			<div v-if="loading" class="muted">
				{{ $t('manager.artifacts.loading') }}
			</div>

			<form
				v-else-if="isCreate || mode === 'edit'"
				class="artifact-edit-form"
				@submit.prevent="onSave()"
			>
				<div v-if="isCreate" class="artifact-field">
					<label :for="`${idPrefix}-name`">{{
						$t('manager.artifacts.nameLabel')
					}}</label>
					<input
						:id="`${idPrefix}-name`"
						v-model.trim="draftName"
						type="text"
						:placeholder="$t('manager.artifacts.namePlaceholder')"
						autocomplete="off"
						required
					/>
					<p v-if="draftName && !nameValid" class="artifact-field-err">
						{{ $t('manager.artifacts.invalidName') }}
					</p>
				</div>
				<div class="artifact-field artifact-field-grow">
					<div class="artifact-field-head">
						<label :for="`${idPrefix}-content`">{{
							$t('manager.artifacts.contentLabel')
						}}</label>
						<span :class="['artifact-bytes', { over: contentOverLimit }]">{{
							sizeDisplay
						}}</span>
					</div>
					<textarea
						:id="`${idPrefix}-content`"
						v-model="draftContent"
						class="artifact-textarea"
						:rows="compact ? 14 : 18"
						spellcheck="false"
					></textarea>
				</div>
				<div class="artifact-field">
					<label :for="`${idPrefix}-summary`">{{
						$t('manager.artifacts.summaryLabel')
					}}</label>
					<input
						:id="`${idPrefix}-summary`"
						v-model="draftSummary"
						type="text"
						maxlength="256"
						:placeholder="$t('manager.artifacts.summaryPlaceholder')"
					/>
				</div>
				<div class="artifact-edit-actions">
					<button
						type="button"
						class="btn sm"
						:disabled="busy"
						@click="onCancelEdit"
					>
						{{ $t('manager.artifacts.cancel') }}
					</button>
					<button
						type="submit"
						class="btn sm primary"
						:disabled="!canSave || busy"
					>
						{{
							busy
								? $t('manager.artifacts.saving')
								: $t('manager.artifacts.save')
						}}
					</button>
				</div>
			</form>

			<div v-else-if="mode === 'diff' && doc" class="artifact-diff-view">
				<p v-if="diffLoading" class="muted">
					{{ $t('manager.artifacts.loading') }}
				</p>
				<pre v-else class="artifact-diff-pre"><div
					v-for="(line, idx) in diffLines"
					:key="idx"
					:class="['artifact-diff-line', `diff-${line.kind}`]"
				><span class="diff-sigil">{{ line.kind === 'add' ? '+' : line.kind === 'del' ? '-' : ' ' }}</span><span>{{ line.text }}</span></div></pre>
			</div>

			<div
				v-else-if="doc"
				ref="viewBody"
				class="artifact-view-body"
				@mouseup="captureSelection"
				@keyup="captureSelection"
			>
				<ArtifactMilkdownEditor
					v-if="isMarkdown"
					ref="milkdown"
					:model-value="liveContent"
					:readonly="doc.version < doc.latest_version"
					:live-changed-blocks="liveChangedBlocks"
					:live-highlight-token="liveHighlightToken"
					@update:model-value="onLiveContentInput"
					@selection-change="captureSelection"
				/>
				<pre v-else class="artifact-code-pre"><code><span
					v-for="(line, idx) in codeLines"
					:key="idx"
					:class="['artifact-code-line', { 'artifact-live-highlight': liveChangedLines.has(idx) }]"
				>{{ line }}{{ idx < codeLines.length - 1 ? '\n' : '' }}</span></code></pre>
			</div>
		</div>
		<InlineReplyPopover
			v-if="selectedText && selectionRect && replyPopoverMode && doc"
			:mode="replyPopoverMode"
			:anchor-rect="selectionRect"
			:excerpt="selectedText"
			:artifact-name="doc.name"
			:artifact-version="doc.version"
			:busy="replySubmitting"
			:quick-replies="quickReplies"
			@open-compose="replyPopoverMode = 'compose'"
			@open-manage="replyPopoverMode = 'manage'"
			@close-manage="replyPopoverMode = 'pill'"
			@add="onAddPendingReply"
			@send="onSendImmediateReply"
			@add-quick-reply="onAddQuickReply"
			@remove-quick-reply="onRemoveQuickReply"
			@move-quick-reply="onMoveQuickReply"
			@close="clearReplyPopover"
		/>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import {
		AUTOSAVE_DEBOUNCE_MS,
		computeChangedLinesAndBlocks,
		LIVE_HIGHLIGHT_MS,
		type ArtifactAutosaveStatus,
	} from '../artifactLiveEdit';
	import {
		managerArtifactRead,
		managerArtifactRollback,
		managerArtifactVersions,
		managerArtifactWrite,
	} from '../api';
	import {
		computeLineDiff,
		formatArtifactQuote,
		formatArtifactSize,
		isConflictError,
		isMarkdownArtifact,
		MAX_ARTIFACT_CONTENT_BYTES,
		utf8ByteLength,
		validArtifactName,
		type ArtifactMode,
		type DiffLine,
	} from '../artifacts';
	import { formatTime } from '../format';
	import {
		findReplyHighlightRanges,
		rangeTextOffsets,
		REPLY_HIGHLIGHT_NAME,
		setOwnerHighlightRanges,
		type NewPendingReply,
		type PendingReply,
		type SelectionRect,
	} from '../pendingReplies';
	import {
		roomKey,
		type ArtifactDocument,
		type ArtifactVersionMeta,
		type RoomRef,
	} from '../types';
	import ArtifactMilkdownEditor from './ArtifactMilkdownEditor.vue';
	import Icon from './Icon.vue';
	import { quickRepliesStore } from '../quickReplies';
	import InlineReplyPopover, {
		type InlineReplyMode,
	} from './InlineReplyPopover.vue';

	const COPIED_MS = 1500;
	let viewerHighlightSeq = 0;
	const recoverableDrafts = new Map<
		string,
		Map<string, { content: string; baseVersion: number }>
	>();
	const pendingExitFlushes = new Map<string, Promise<void>>();
	function setOwnedDraft(
		key: string,
		ownerId: string,
		entry: { content: string; baseVersion: number },
	): void {
		let byOwner = recoverableDrafts.get(key);
		if (!byOwner) {
			byOwner = new Map();
			recoverableDrafts.set(key, byOwner);
		}
		byOwner.delete(ownerId);
		byOwner.set(ownerId, entry);
	}
	function getOwnedOrLatestDraft(
		key: string,
		ownerId: string,
	): { content: string; baseVersion: number; fromOwnerId: string } | undefined {
		const byOwner = recoverableDrafts.get(key);
		if (!byOwner || byOwner.size === 0) return undefined;
		const own = byOwner.get(ownerId);
		if (own) return { ...own, fromOwnerId: ownerId };
		const last = Array.from(byOwner.entries()).pop();
		return last ? { ...last[1], fromOwnerId: last[0] } : undefined;
	}
	function deleteOwnedDraft(key: string, ownerId: string): void {
		const byOwner = recoverableDrafts.get(key);
		if (!byOwner) return;
		byOwner.delete(ownerId);
		if (byOwner.size === 0) recoverableDrafts.delete(key);
	}

	export interface ArtifactViewerState {
		name: string;
		version?: number;
		mode: ArtifactMode;
		create: boolean;
		draftName?: string;
		draftContent?: string;
		draftSummary?: string;
	}

	export default defineComponent({
		name: 'ManagerArtifactViewer',
		components: { ArtifactMilkdownEditor, Icon, InlineReplyPopover },
		props: {
			room: { type: Object as PropType<RoomRef>, required: true },
			artifactName: { type: String, default: '' },
			artifactVersion: { type: Number, default: undefined },
			initialMode: {
				type: String as PropType<ArtifactMode>,
				default: 'view',
			},
			initialDraftName: { type: String, default: undefined },
			initialDraftContent: { type: String, default: undefined },
			initialDraftSummary: { type: String, default: undefined },
			create: { type: Boolean, default: false },
			compact: { type: Boolean, default: false },
			refreshToken: { type: Number, default: 0 },
			titleId: { type: String, default: undefined },
			idPrefix: { type: String, default: 'mgr-artifact' },
			pendingReplies: {
				type: Array as PropType<PendingReply[]>,
				default: () => [],
			},
		},
		emits: [
			'saved',
			'quote',
			'add-pending-reply',
			'send-immediate-reply',
			'copy',
			'cancel-create',
			'state-change',
			'busy-change',
		],
		data() {
			return {
				isCreate: this.create,
				mode: (this.create ? 'edit' : this.initialMode) as ArtifactMode,
				loading: false,
				busy: false,
				error: '',
				conflict: false,
				doc: null as ArtifactDocument | null,
				loadedRoom: null as RoomRef | null,
				versions: [] as ArtifactVersionMeta[],
				selectedVersion: this.artifactVersion ?? 0,
				draftName: this.create ? (this.initialDraftName ?? '') : '',
				draftContent: this.create ? (this.initialDraftContent ?? '') : '',
				draftSummary: this.create ? (this.initialDraftSummary ?? '') : '',
				liveContent: '',
				lastSavedContent: '',
				autosaveStatus: 'idle' as ArtifactAutosaveStatus,
				autosaveTimer: 0,
				autosaveInFlight: false,
				autosaveInFlightContent: null as string | null,
				autosaveQueued: false,
				autosavePromise: null as Promise<number | null> | null,
				refreshSeq: 0,
				applyingExternalUpdate: false,
				highlightOwnerId: `art_${++viewerHighlightSeq}`,
				liveChangedLines: new Set<number>(),
				liveChangedBlocks: [] as string[],
				liveHighlightToken: 0,
				liveLineHighlightTimer: 0,
				diffLoading: false,
				diffLines: [] as DiffLine[],
				selectedText: '',
				selectionRect: null as SelectionRect | null,
				selectionOffsets: null as {
					startOffset: number;
					endOffset: number;
				} | null,
				replyPopoverMode: null as InlineReplyMode | null,
				replySubmitting: false,
				copied: false,
				copyTimer: 0,
				targetGen: 0,
				mutationSeq: 0,
				pendingRefresh: false,
				loadSeq: 0,
				diffSeq: 0,
				versionsSeq: 0,
				unmounted: false,
			};
		},
		computed: {
			quickReplies(): string[] {
				return quickRepliesStore.items;
			},
			roomKey(): string {
				return roomKey(this.room);
			},
			targetKey(): string {
				return `${this.roomKey}|${this.create ? '1' : '0'}|${this.artifactName}|${this.artifactVersion ?? ''}`;
			},
			versionsDesc(): ArtifactVersionMeta[] {
				return [...this.versions].sort((a, b) => b.version - a.version);
			},
			nameValid(): boolean {
				return validArtifactName(this.draftName);
			},
			contentBytes(): number {
				return utf8ByteLength(this.draftContent);
			},
			contentOverLimit(): boolean {
				return this.contentBytes > MAX_ARTIFACT_CONTENT_BYTES;
			},
			sizeDisplay(): string {
				return `${formatArtifactSize(this.contentBytes)} / 512 KiB`;
			},
			canSave(): boolean {
				if (this.contentOverLimit) return false;
				if (this.isCreate) return this.nameValid;
				return this.doc !== null;
			},
			isMarkdown(): boolean {
				return this.doc
					? isMarkdownArtifact(this.doc.name, this.doc.mime)
					: false;
			},
			codeLines(): string[] {
				if (!this.doc || this.isMarkdown) return [];
				return this.doc.content.replace(/\r\n?/g, '\n').split('\n');
			},
			isDirty(): boolean {
				return (
					!this.isCreate &&
					this.doc !== null &&
					this.liveContent !== this.lastSavedContent
				);
			},
			autosaveStatusLabel(): string {
				if (this.autosaveStatus === 'saving') {
					return this.$t('manager.artifacts.saving');
				}
				if (this.autosaveStatus === 'saved' && this.doc) {
					return this.$t('manager.artifacts.savedVersion', {
						version: this.doc.version,
					});
				}
				return '';
			},
			copyLabel(): string {
				return this.copied
					? this.$t('manager.messages.copied')
					: this.$t('manager.messages.copy');
			},
		},
		watch: {
			targetKey() {
				this.flushAutosaveOnExit();
				this.syncTarget(false);
			},
			refreshToken() {
				if (this.create || this.isCreate || !this.artifactName) return;
				if (this.busy) {
					this.pendingRefresh = true;
					return;
				}
				if (
					this.doc &&
					this.doc.name === this.artifactName &&
					this.artifactVersion === undefined &&
					this.doc.version === this.doc.latest_version
				) {
					void this.refreshInPlace();
					return;
				}
				void this.loadArtifact(this.artifactName, this.artifactVersion, 'view');
			},
			pendingReplies: {
				handler() {
					void this.$nextTick(() => this.syncHighlights());
				},
				deep: true,
			},
			doc() {
				void this.$nextTick(() => this.syncHighlights());
			},
			mode() {
				void this.$nextTick(() => this.syncHighlights());
			},
			draftName() {
				if (this.isCreate) this.emitState();
			},
			draftContent() {
				if (this.isCreate || this.mode === 'edit') this.emitState();
			},
			draftSummary() {
				if (this.isCreate || this.mode === 'edit') this.emitState();
			},
			busy(next: boolean) {
				this.$emit('busy-change', next);
			},
		},
		mounted() {
			this.syncTarget(true);
		},
		beforeUnmount() {
			this.flushAutosaveOnExit();
			this.unmounted = true;
			this.targetGen += 1;
			this.mutationSeq += 1;
			this.loadSeq += 1;
			this.diffSeq += 1;
			this.versionsSeq += 1;
			if (this.busy) this.$emit('busy-change', false);
			window.clearTimeout(this.copyTimer);
			window.clearTimeout(this.autosaveTimer);
			window.clearTimeout(this.liveLineHighlightTimer);
			setOwnerHighlightRanges(
				`${REPLY_HIGHLIGHT_NAME}-art`,
				this.highlightOwnerId,
				[],
			);
		},
		methods: {
			emitState() {
				const state: ArtifactViewerState = {
					name: this.isCreate
						? this.draftName
						: (this.doc?.name ?? this.artifactName),
					version: this.isCreate
						? undefined
						: this.selectedVersion > 0
							? this.selectedVersion
							: (this.doc?.version ?? this.artifactVersion),
					mode: this.isCreate ? 'edit' : this.mode,
					create: this.isCreate,
					draftName: this.isCreate ? this.draftName : undefined,
					draftContent:
						this.isCreate || this.mode === 'edit'
							? this.draftContent
							: undefined,
					draftSummary:
						this.isCreate || this.mode === 'edit'
							? this.draftSummary
							: undefined,
				};
				this.$emit('state-change', state);
			},
			syncTarget(initial: boolean) {
				window.clearTimeout(this.autosaveTimer);
				window.clearTimeout(this.liveLineHighlightTimer);
				this.targetGen += 1;
				this.mutationSeq += 1;
				this.pendingRefresh = false;
				this.busy = false;
				this.autosaveStatus = 'idle';
				this.autosaveInFlight = false;
				this.autosaveInFlightContent = null;
				this.autosaveQueued = false;
				this.autosavePromise = null;
				this.refreshSeq += 1;
				this.loadedRoom = null;
				this.liveChangedLines = new Set();
				this.liveChangedBlocks = [];
				this.selectionRect = null;
				this.selectionOffsets = null;
				this.replyPopoverMode = null;
				if (this.create) {
					this.loadSeq += 1;
					this.diffSeq += 1;
					this.versionsSeq += 1;
					this.isCreate = true;
					this.mode = 'edit';
					this.loading = false;
					this.diffLoading = false;
					this.error = '';
					this.conflict = false;
					this.doc = null;
					this.versions = [];
					this.diffLines = [];
					this.selectedVersion = 0;
					this.selectedText = '';
					this.liveContent = '';
					this.lastSavedContent = '';
					this.draftName = initial ? (this.initialDraftName ?? '') : '';
					this.draftContent = initial ? (this.initialDraftContent ?? '') : '';
					this.draftSummary = initial ? (this.initialDraftSummary ?? '') : '';
					this.emitState();
					return;
				}
				this.isCreate = false;
				this.doc = null;
				this.versions = [];
				this.diffLines = [];
				this.selectedText = '';
				this.liveContent = '';
				this.lastSavedContent = '';
				this.error = '';
				this.conflict = false;
				if (!this.artifactName) {
					this.loadSeq += 1;
					this.diffSeq += 1;
					this.versionsSeq += 1;
					this.loading = false;
					this.diffLoading = false;
					this.selectedVersion = 0;
					this.draftContent = '';
					this.draftSummary = '';
					this.mode = 'view';
					this.emitState();
					return;
				}
				const nextMode: ArtifactMode = initial ? this.initialMode : 'view';
				this.mode = nextMode;
				this.selectedVersion = this.artifactVersion ?? 0;
				this.draftContent = initial ? (this.initialDraftContent ?? '') : '';
				this.draftSummary = initial ? (this.initialDraftSummary ?? '') : '';
				this.emitState();
				void this.loadArtifact(
					this.artifactName,
					this.artifactVersion,
					nextMode,
					initial ? this.initialDraftContent : undefined,
					initial ? this.initialDraftSummary : undefined,
				);
			},
			versionOptionLabel(v: ArtifactVersionMeta): string {
				const who =
					v.author === 'agent'
						? this.$t('manager.artifacts.author.agent')
						: this.$t('manager.artifacts.author.user');
				const time = formatTime(v.ts_ms, Date.now());
				const rb =
					v.rolled_back_from != null ? ` (↩ v${v.rolled_back_from})` : '';
				return `v${v.version} · ${who} · ${time} · +${v.added_lines}/-${v.removed_lines}${rb}`;
			},
			async loadArtifact(
				name: string,
				version?: number,
				desiredMode: ArtifactMode = 'view',
				overrideDraftContent?: string,
				overrideDraftSummary?: string,
				skipRecovery = false,
			) {
				const seq = ++this.loadSeq;
				this.diffSeq += 1;
				this.versionsSeq += 1;
				this.loading = true;
				this.error = '';
				this.conflict = false;
				this.selectedText = '';
				try {
					const flushKey = `${this.roomKey}|${name}`;
					while (pendingExitFlushes.has(flushKey)) {
						await pendingExitFlushes.get(flushKey);
						if (this.unmounted || seq !== this.loadSeq) return;
					}
					const [doc, vers] = await Promise.all([
						managerArtifactRead(this.room, name, version),
						managerArtifactVersions(this.room, name).catch(() => null),
					]);
					if (this.unmounted || seq !== this.loadSeq) return;
					this.isCreate = false;
					this.doc = doc;
					this.loadedRoom = this.room;
					if (vers) {
						this.versions = vers.versions;
					}
					this.selectedVersion = doc.version;
					const draftKey = `${this.roomKey}|${doc.name}`;
					const recovered =
						version === undefined && !skipRecovery
							? getOwnedOrLatestDraft(draftKey, this.highlightOwnerId)
							: undefined;
					const hasRecovered =
						recovered !== undefined && recovered.content !== doc.content;
					this.applyingExternalUpdate = true;
					this.liveContent = hasRecovered ? recovered.content : doc.content;
					this.lastSavedContent = doc.content;
					if (hasRecovered) {
						if (recovered.fromOwnerId !== this.highlightOwnerId) {
							deleteOwnedDraft(draftKey, recovered.fromOwnerId);
						}
						setOwnedDraft(draftKey, this.highlightOwnerId, {
							content: recovered.content,
							baseVersion: recovered.baseVersion,
						});
						const diverged = recovered.baseVersion !== doc.latest_version;
						this.conflict = diverged;
						this.autosaveStatus = diverged ? 'conflict' : 'dirty';
						if (!diverged) {
							window.clearTimeout(this.autosaveTimer);
							this.autosaveTimer = window.setTimeout(() => {
								void this.runAutosave();
							}, AUTOSAVE_DEBOUNCE_MS);
						}
					} else {
						deleteOwnedDraft(draftKey, this.highlightOwnerId);
						this.autosaveStatus = 'idle';
					}
					this.liveChangedLines = new Set();
					this.liveChangedBlocks = [];
					void this.$nextTick(() => {
						this.applyingExternalUpdate = false;
					});
					this.draftContent =
						desiredMode === 'edit' && overrideDraftContent !== undefined
							? overrideDraftContent
							: this.liveContent;
					this.draftSummary =
						desiredMode === 'edit' && overrideDraftSummary !== undefined
							? overrideDraftSummary
							: '';
					if (desiredMode === 'edit') {
						this.mode = 'edit';
					} else if (desiredMode === 'diff' && doc.version > 1) {
						this.mode = 'diff';
						void this.openDiff();
					} else {
						this.mode = 'view';
					}
					this.emitState();
				} catch (e) {
					if (this.unmounted || seq !== this.loadSeq) return;
					this.selectedVersion = this.doc?.version ?? 0;
					this.error = e instanceof Error ? e.message : String(e);
					this.emitState();
				} finally {
					if (!this.unmounted && seq === this.loadSeq) {
						this.loading = false;
					}
				}
			},
			setMode(next: ArtifactMode) {
				this.mode = next;
				this.emitState();
			},
			onSelectVersion(e: Event) {
				const v = Number((e.target as HTMLSelectElement).value);
				if (!this.doc || !Number.isFinite(v) || v < 1) return;
				this.selectedVersion = v;
				this.emitState();
				void this.loadArtifact(this.doc.name, v);
			},
			enterEdit() {
				if (!this.doc) return;
				window.clearTimeout(this.autosaveTimer);
				this.diffSeq += 1;
				this.draftContent = this.liveContent;
				this.draftSummary = '';
				this.conflict = false;
				this.error = '';
				this.mode = 'edit';
				this.emitState();
			},
			onCancelEdit() {
				if (this.isCreate) {
					this.$emit('cancel-create');
				} else {
					this.setMode('view');
				}
			},
			async openDiff() {
				if (!this.doc || this.doc.version <= 1) return;
				const seq = ++this.diffSeq;
				const targetDoc = this.doc;
				this.mode = 'diff';
				this.diffLoading = true;
				this.error = '';
				this.emitState();
				try {
					const prev = await managerArtifactRead(
						this.room,
						targetDoc.name,
						targetDoc.version - 1,
					);
					if (this.unmounted || seq !== this.diffSeq) return;
					this.diffLines = computeLineDiff(prev.content, targetDoc.content);
				} catch (e) {
					if (this.unmounted || seq !== this.diffSeq) return;
					this.error = e instanceof Error ? e.message : String(e);
					this.diffLines = [];
				} finally {
					if (!this.unmounted && seq === this.diffSeq) {
						this.diffLoading = false;
					}
				}
			},
			async reloadLatest() {
				const name = this.doc?.name || this.draftName || this.artifactName;
				if (!name) return;
				deleteOwnedDraft(`${this.roomKey}|${name}`, this.highlightOwnerId);
				await this.loadArtifact(
					name,
					undefined,
					'view',
					undefined,
					undefined,
					true,
				);
			},
			async refreshVersions(name: string, expectedGen: number) {
				const seq = ++this.versionsSeq;
				try {
					const vers = await managerArtifactVersions(this.room, name);
					if (
						this.unmounted ||
						seq !== this.versionsSeq ||
						expectedGen !== this.targetGen ||
						this.doc?.name !== name
					) {
						return;
					}
					this.versions = vers.versions;
				} catch {
					// Keep committed doc visible if secondary versions fetch fails.
				}
			},
			async onSave(forceOverwrite = false) {
				if (!this.canSave || this.busy || this.loading) return;
				window.clearTimeout(this.autosaveTimer);
				this.autosaveQueued = false;
				const gen = this.targetGen;
				const mSeq = ++this.mutationSeq;
				const reqRoomKey = this.roomKey;
				this.loadSeq += 1;
				this.diffSeq += 1;
				this.versionsSeq += 1;
				this.loading = false;
				this.diffLoading = false;
				this.busy = true;
				this.error = '';
				this.conflict = false;
				let saved: ArtifactDocument | null = null;
				try {
					while (this.autosaveInFlight && this.autosavePromise) {
						await this.autosavePromise;
						if (this.unmounted || gen !== this.targetGen) return;
					}
					const name = this.isCreate ? this.draftName : this.doc!.name;
					let expectedVersion = this.isCreate ? 0 : this.doc!.latest_version;
					if (forceOverwrite && !this.isCreate) {
						const latest = await managerArtifactRead(this.room, name);
						if (this.unmounted || gen !== this.targetGen) return;
						expectedVersion = latest.latest_version;
					}
					saved = await managerArtifactWrite({
						room: this.room,
						name,
						content: this.draftContent,
						summary: this.draftSummary.trim() || undefined,
						expectedVersion,
					});
					if (this.unmounted || gen !== this.targetGen) {
						if (reqRoomKey === this.roomKey) {
							this.$emit('saved', undefined);
						}
						return;
					}
					this.loadSeq += 1;
					this.diffSeq += 1;
					this.isCreate = false;
					this.doc = saved;
					this.loadedRoom = this.room;
					deleteOwnedDraft(
						`${this.roomKey}|${saved.name}`,
						this.highlightOwnerId,
					);
					this.selectedVersion = saved.version;
					this.applyingExternalUpdate = true;
					this.liveContent = saved.content;
					this.lastSavedContent = saved.content;
					this.autosaveStatus = 'saved';
					void this.$nextTick(() => {
						this.applyingExternalUpdate = false;
					});
					this.draftSummary = '';
					this.diffLines = [];
					this.mode = 'view';
					this.emitState();
					this.$emit('saved', saved);
				} catch (e) {
					if (this.unmounted || gen !== this.targetGen) return;
					if (isConflictError(e)) {
						this.conflict = true;
					} else {
						this.error = e instanceof Error ? e.message : String(e);
					}
				} finally {
					if (!this.unmounted && mSeq === this.mutationSeq) {
						const shouldRefresh = this.pendingRefresh && !saved;
						this.pendingRefresh = false;
						this.busy = false;
						if (
							shouldRefresh &&
							gen === this.targetGen &&
							!this.isCreate &&
							this.artifactName
						) {
							void this.loadArtifact(
								this.artifactName,
								this.artifactVersion,
								'view',
							);
						}
					}
				}
				if (saved && !this.unmounted && gen === this.targetGen) {
					await this.refreshVersions(saved.name, gen);
				}
			},
			async onRollback() {
				if (!this.doc || this.busy || this.loading) return;
				const gen = this.targetGen;
				const mSeq = ++this.mutationSeq;
				const reqRoomKey = this.roomKey;
				this.loadSeq += 1;
				this.diffSeq += 1;
				this.versionsSeq += 1;
				this.loading = false;
				this.diffLoading = false;
				this.busy = true;
				this.error = '';
				this.conflict = false;
				let saved: ArtifactDocument | null = null;
				try {
					saved = await managerArtifactRollback({
						room: this.room,
						name: this.doc.name,
						targetVersion: this.doc.version,
						expectedVersion: this.doc.latest_version,
					});
					if (this.unmounted || gen !== this.targetGen) {
						if (reqRoomKey === this.roomKey) {
							this.$emit('saved', undefined);
						}
						return;
					}
					this.loadSeq += 1;
					this.diffSeq += 1;
					this.doc = saved;
					this.selectedVersion = saved.version;
					this.diffLines = [];
					this.mode = 'view';
					this.emitState();
					this.$emit('saved', saved);
				} catch (e) {
					if (this.unmounted || gen !== this.targetGen) return;
					if (isConflictError(e)) {
						this.conflict = true;
					} else {
						this.error = e instanceof Error ? e.message : String(e);
					}
				} finally {
					if (!this.unmounted && mSeq === this.mutationSeq) {
						const shouldRefresh = this.pendingRefresh && !saved;
						this.pendingRefresh = false;
						this.busy = false;
						if (
							shouldRefresh &&
							gen === this.targetGen &&
							!this.isCreate &&
							this.artifactName
						) {
							void this.loadArtifact(
								this.artifactName,
								this.artifactVersion,
								'view',
							);
						}
					}
				}
				if (saved && !this.unmounted && gen === this.targetGen) {
					await this.refreshVersions(saved.name, gen);
				}
			},
			onLiveContentInput(next: string) {
				if (this.applyingExternalUpdate || !this.doc || this.isCreate) return;
				if (this.doc.version < this.doc.latest_version) return;
				this.liveContent = next;
				this.draftContent = next;
				window.clearTimeout(this.autosaveTimer);
				if (next === this.lastSavedContent && !this.autosaveInFlight) {
					if (this.autosaveStatus === 'dirty') this.autosaveStatus = 'idle';
					return;
				}
				this.autosaveStatus = 'dirty';
				this.autosaveTimer = window.setTimeout(() => {
					void this.runAutosave();
				}, AUTOSAVE_DEBOUNCE_MS);
			},
			async runAutosave(forceOverwrite = false): Promise<void> {
				if (!this.doc || this.isCreate || this.busy || this.loading) return;
				if (!forceOverwrite && !this.isDirty) return;
				if (this.autosaveInFlight) {
					this.autosaveQueued = true;
					await this.autosavePromise;
					return;
				}
				if (utf8ByteLength(this.liveContent) > MAX_ARTIFACT_CONTENT_BYTES) {
					this.error = this.$t('manager.artifacts.tooLarge');
					this.autosaveStatus = 'error';
					return;
				}
				const gen = this.targetGen;
				const targetRoom = this.loadedRoom ?? this.room;
				const targetName = this.doc.name;
				const contentToSave = this.liveContent;
				let expectedVersion = this.doc.latest_version;
				this.autosaveInFlight = true;
				this.autosaveInFlightContent = contentToSave;
				this.autosaveStatus = 'saving';
				this.error = '';
				if (forceOverwrite) {
					this.conflict = false;
				}
				const run = (async (): Promise<number | null> => {
					try {
						if (forceOverwrite) {
							const latest = await managerArtifactRead(targetRoom, targetName);
							if (this.unmounted || gen !== this.targetGen) return null;
							expectedVersion = latest.latest_version;
						}
						const saved = await managerArtifactWrite({
							room: targetRoom,
							name: targetName,
							content: contentToSave,
							expectedVersion,
						});
						if (this.unmounted || gen !== this.targetGen) {
							return saved.latest_version;
						}
						this.doc = saved;
						this.loadedRoom = targetRoom;
						deleteOwnedDraft(
							`${roomKey(targetRoom)}|${saved.name}`,
							this.highlightOwnerId,
						);
						this.selectedVersion = saved.version;
						this.lastSavedContent = saved.content;
						this.conflict = false;
						this.autosaveStatus = 'saved';
						this.$emit('saved', saved);
						void this.refreshVersions(saved.name, gen);
						return saved.latest_version;
					} catch (e) {
						if (this.unmounted || gen !== this.targetGen) return null;
						if (isConflictError(e)) {
							this.conflict = true;
							this.autosaveStatus = 'conflict';
						} else {
							this.error = e instanceof Error ? e.message : String(e);
							this.autosaveStatus = 'error';
						}
						return null;
					} finally {
						if (!this.unmounted && gen === this.targetGen) {
							this.autosaveInFlight = false;
							this.autosaveInFlightContent = null;
							this.autosavePromise = null;
						}
					}
				})();
				this.autosavePromise = run;
				const savedVersion = await run;
				if (
					savedVersion !== null &&
					(this.autosaveQueued || this.isDirty) &&
					!this.unmounted &&
					gen === this.targetGen &&
					!this.conflict
				) {
					this.autosaveQueued = false;
					await this.runAutosave();
				} else {
					this.autosaveQueued = false;
				}
			},
			async overwriteLatest() {
				if (this.mode === 'edit' || this.isCreate) {
					await this.onSave(true);
					return;
				}
				await this.runAutosave(true);
			},
			flushAutosaveOnExit() {
				window.clearTimeout(this.autosaveTimer);
				const roomSnapshot = this.loadedRoom;
				const docSnapshot = this.doc;
				const contentSnapshot = this.liveContent;
				const inflightPromise = this.autosavePromise;
				if (this.isCreate || !roomSnapshot || !docSnapshot) {
					return;
				}
				const draftKey = `${roomKey(roomSnapshot)}|${docSnapshot.name}`;
				const needsFlush =
					this.isDirty ||
					(this.autosaveInFlight &&
						this.autosaveInFlightContent !== contentSnapshot);
				if (!needsFlush) {
					deleteOwnedDraft(draftKey, this.highlightOwnerId);
					return;
				}
				const ownerId = this.highlightOwnerId;
				const draftEntry = {
					content: contentSnapshot,
					baseVersion: docSnapshot.latest_version,
				};
				setOwnedDraft(draftKey, ownerId, draftEntry);
				if (
					this.conflict ||
					this.busy ||
					docSnapshot.version < docSnapshot.latest_version ||
					utf8ByteLength(contentSnapshot) > MAX_ARTIFACT_CONTENT_BYTES
				) {
					return;
				}
				const clearIfCurrent = () => {
					const current = recoverableDrafts.get(draftKey)?.get(ownerId);
					if (current === draftEntry) {
						deleteOwnedDraft(draftKey, ownerId);
					}
				};
				const enqueueExitFlush = (task: () => Promise<void>) => {
					const prev = pendingExitFlushes.get(draftKey) ?? Promise.resolve();
					const wrapped = prev
						.catch(() => undefined)
						.then(task)
						.catch(() => undefined)
						.finally(() => {
							if (pendingExitFlushes.get(draftKey) === wrapped) {
								pendingExitFlushes.delete(draftKey);
							}
						});
					pendingExitFlushes.set(draftKey, wrapped);
				};
				if (inflightPromise) {
					if (this.autosaveInFlightContent === contentSnapshot) {
						enqueueExitFlush(async () => {
							const savedVersion = await inflightPromise;
							if (savedVersion !== null) clearIfCurrent();
						});
						return;
					}
					enqueueExitFlush(async () => {
						const savedVersion = await inflightPromise;
						if (savedVersion === null) return;
						await managerArtifactWrite({
							room: roomSnapshot,
							name: docSnapshot.name,
							content: contentSnapshot,
							expectedVersion: savedVersion,
						});
						clearIfCurrent();
					});
					return;
				}
				enqueueExitFlush(async () => {
					await managerArtifactWrite({
						room: roomSnapshot,
						name: docSnapshot.name,
						content: contentSnapshot,
						expectedVersion: docSnapshot.latest_version,
					});
					clearIfCurrent();
				});
			},
			async refreshInPlace() {
				if (!this.doc || !this.artifactName) return;
				const gen = this.targetGen;
				const rSeq = ++this.refreshSeq;
				while (this.autosaveInFlight && this.autosavePromise) {
					await this.autosavePromise;
					if (
						this.unmounted ||
						gen !== this.targetGen ||
						rSeq !== this.refreshSeq
					) {
						return;
					}
				}
				try {
					const [nextDoc, vers] = await Promise.all([
						managerArtifactRead(this.room, this.artifactName),
						managerArtifactVersions(this.room, this.artifactName).catch(
							() => null,
						),
					]);
					if (
						this.unmounted ||
						gen !== this.targetGen ||
						rSeq !== this.refreshSeq
					) {
						return;
					}
					if (vers) this.versions = vers.versions;
					const curDoc = this.doc;
					if (!curDoc || nextDoc.version < curDoc.version) {
						return;
					}
					if (
						nextDoc.version === curDoc.version &&
						nextDoc.content === curDoc.content
					) {
						return;
					}
					const hasUnsavedDraft =
						this.isDirty ||
						(this.mode === 'edit' && this.draftContent !== curDoc.content);
					if (hasUnsavedDraft || this.autosaveStatus === 'conflict') {
						if (nextDoc.version > curDoc.version) {
							this.conflict = true;
							this.autosaveStatus = 'conflict';
						}
						return;
					}
					const viewBody = this.$refs.viewBody as HTMLElement | undefined;
					const savedScrollTop = viewBody?.scrollTop ?? 0;
					this.clearReplyPopover();
					const { changedLineIndices, changedBlockTexts } =
						computeChangedLinesAndBlocks(curDoc.content, nextDoc.content);
					this.applyingExternalUpdate = true;
					this.doc = nextDoc;
					this.selectedVersion = nextDoc.version;
					this.liveContent = nextDoc.content;
					this.lastSavedContent = nextDoc.content;
					this.draftContent = nextDoc.content;
					this.autosaveStatus = 'idle';
					this.liveChangedLines = changedLineIndices;
					this.liveChangedBlocks = changedBlockTexts;
					this.liveHighlightToken += 1;
					window.clearTimeout(this.liveLineHighlightTimer);
					if (changedLineIndices.size > 0) {
						this.liveLineHighlightTimer = window.setTimeout(() => {
							this.liveChangedLines = new Set();
						}, LIVE_HIGHLIGHT_MS);
					}
					void this.$nextTick(() => {
						this.applyingExternalUpdate = false;
						if (viewBody) viewBody.scrollTop = savedScrollTop;
						this.syncHighlights();
					});
				} catch {
					// Keep existing view intact on transient background refresh error.
				}
			},
			captureSelection() {
				const root = this.$refs.viewBody as HTMLElement | undefined;
				const sel = window.getSelection();
				if (!root || !sel || sel.isCollapsed || sel.rangeCount !== 1) {
					if (
						this.replyPopoverMode !== 'compose' &&
						this.replyPopoverMode !== 'manage'
					) {
						this.selectedText = '';
						this.selectionRect = null;
						this.selectionOffsets = null;
						this.replyPopoverMode = null;
					}
					return;
				}
				const range = sel.getRangeAt(0);
				if (
					!root.contains(range.startContainer) ||
					!root.contains(range.endContainer)
				) {
					if (
						this.replyPopoverMode !== 'compose' &&
						this.replyPopoverMode !== 'manage'
					) {
						this.selectedText = '';
						this.selectionRect = null;
						this.selectionOffsets = null;
						this.replyPopoverMode = null;
					}
					return;
				}
				const text = sel.toString().trim();
				if (!text) {
					if (
						this.replyPopoverMode !== 'compose' &&
						this.replyPopoverMode !== 'manage'
					) {
						this.selectedText = '';
						this.selectionRect = null;
						this.selectionOffsets = null;
						this.replyPopoverMode = null;
					}
					return;
				}
				const rect =
					typeof range.getBoundingClientRect === 'function'
						? range.getBoundingClientRect()
						: null;
				this.selectedText = text;
				this.selectionOffsets = rangeTextOffsets(root, range);
				if (rect && (rect.width > 0 || rect.height > 0)) {
					this.selectionRect = {
						top: rect.top,
						left: rect.left,
						bottom: rect.bottom,
						right: rect.right,
						width: rect.width,
						height: rect.height,
					};
					if (!this.replyPopoverMode) {
						this.replyPopoverMode = 'pill';
					}
				}
			},
			clearReplyPopover() {
				this.selectedText = '';
				this.selectionRect = null;
				this.selectionOffsets = null;
				this.replyPopoverMode = null;
				window.getSelection()?.removeAllRanges();
			},
			buildArtifactReplyPayload(comment: string): NewPendingReply | null {
				if (!this.doc || !this.selectedText) return null;
				return {
					kind: 'artifact',
					roomKey: this.roomKey,
					artifactName: this.doc.name,
					artifactVersion: this.doc.version,
					artifactLatestVersion: this.doc.latest_version,
					excerpt: this.selectedText,
					comment,
					...(this.selectionOffsets ?? {}),
				};
			},
			async ensureSavedBeforeReply(): Promise<boolean> {
				while (
					(this.isDirty || this.autosaveInFlight) &&
					!this.conflict &&
					!this.unmounted &&
					this.autosaveStatus !== 'error'
				) {
					window.clearTimeout(this.autosaveTimer);
					if (this.autosaveInFlight && this.autosavePromise) {
						await this.autosavePromise;
					} else if (this.isDirty) {
						if (
							this.busy ||
							this.loading ||
							!this.doc ||
							this.isCreate ||
							this.doc.version < this.doc.latest_version
						) {
							return false;
						}
						await this.runAutosave();
						if (this.isDirty && !this.autosaveInFlight) {
							return false;
						}
					}
				}
				return !this.unmounted && !this.conflict && !this.isDirty;
			},
			async onAddPendingReply(comment: string) {
				if (this.replySubmitting) return;
				this.replySubmitting = true;
				try {
					const ok = await this.ensureSavedBeforeReply();
					if (!ok) return;
					const payload = this.buildArtifactReplyPayload(comment);
					if (payload) this.$emit('add-pending-reply', payload);
					this.clearReplyPopover();
				} finally {
					this.replySubmitting = false;
				}
			},
			async onSendImmediateReply(comment: string) {
				if (this.replySubmitting) return;
				this.replySubmitting = true;
				try {
					const ok = await this.ensureSavedBeforeReply();
					if (!ok) return;
					const payload = this.buildArtifactReplyPayload(comment);
					if (payload) this.$emit('send-immediate-reply', payload);
					this.clearReplyPopover();
				} finally {
					this.replySubmitting = false;
				}
			},
			onAddQuickReply(text: string) {
				quickRepliesStore.add(text);
			},
			onRemoveQuickReply(index: number) {
				quickRepliesStore.remove(index);
			},
			onMoveQuickReply(payload: { from: number; to: number }) {
				quickRepliesStore.move(payload.from, payload.to);
			},
			syncHighlights() {
				const root = this.$refs.viewBody as HTMLElement | undefined;
				if (!root || !this.doc || this.mode !== 'view') {
					setOwnerHighlightRanges(
						`${REPLY_HIGHLIGHT_NAME}-art`,
						this.highlightOwnerId,
						[],
					);
					return;
				}
				const items = this.pendingReplies.filter(
					(r) =>
						r.kind === 'artifact' &&
						r.roomKey === this.roomKey &&
						r.artifactName === this.doc?.name &&
						(r.artifactVersion === undefined ||
							r.artifactVersion === this.doc?.version),
				);
				if (items.length === 0) {
					setOwnerHighlightRanges(
						`${REPLY_HIGHLIGHT_NAME}-art`,
						this.highlightOwnerId,
						[],
					);
					return;
				}
				const ranges = findReplyHighlightRanges(root, items);
				setOwnerHighlightRanges(
					`${REPLY_HIGHLIGHT_NAME}-art`,
					this.highlightOwnerId,
					ranges,
				);
			},
			async onQuote() {
				if (!this.doc || this.loading || this.replySubmitting) return;
				this.replySubmitting = true;
				try {
					const ok = await this.ensureSavedBeforeReply();
					if (!ok || !this.doc) return;
					const text = formatArtifactQuote(
						this.doc.name,
						this.doc.version,
						this.doc.latest_version,
						this.selectedText,
					);
					this.$emit('quote', text);
				} finally {
					this.replySubmitting = false;
				}
			},
			onCopy() {
				if (!this.doc || this.loading) return;
				this.$emit('copy', this.doc.content);
				this.copied = true;
				window.clearTimeout(this.copyTimer);
				this.copyTimer = window.setTimeout(() => {
					this.copied = false;
				}, COPIED_MS);
			},
		},
	});
</script>
