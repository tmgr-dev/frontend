<template>
	<div class="trust-overlay" @click.self="$emit('close')">
		<div
			ref="dialog"
			class="trust-dialog artifact-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby="mgr-artifact-title"
			@keydown="onKey"
		>
			<div class="reader-head">
				<div class="reader-meta">
					<h2 id="mgr-artifact-title">
						{{
							isCreate
								? $t('manager.artifacts.newArtifact')
								: (doc?.name ?? initialName)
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
				</div>
				<div class="reader-actions">
					<div v-if="!isCreate && doc" class="artifact-modes" role="tablist">
						<button
							type="button"
							role="tab"
							class="btn sm"
							:aria-selected="mode === 'view'"
							:class="{ primary: mode === 'view' }"
							@click="mode = 'view'"
						>
							{{ $t('manager.artifacts.mode.view') }}
						</button>
						<button
							v-if="doc.version > 1"
							type="button"
							role="tab"
							class="btn sm"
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
						:aria-label="copyLabel"
						@click="onCopy"
					>
						<Icon :name="copied ? 'check' : 'copy'" />
						<span>{{ copyLabel }}</span>
					</button>
					<button
						type="button"
						class="reader-close"
						data-autofocus
						:aria-label="$t('manager.messages.closeReader')"
						:title="$t('manager.messages.closeReader')"
						@click="$emit('close')"
					>
						<Icon name="x" />
					</button>
				</div>
			</div>

			<div v-if="conflict" class="artifact-banner artifact-banner-warn">
				<span>{{ $t('manager.artifacts.conflict') }}</span>
				<button type="button" class="btn sm" @click="reloadLatest">
					{{ $t('manager.artifacts.reloadLatest') }}
				</button>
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
					@submit.prevent="onSave"
				>
					<div v-if="isCreate" class="artifact-field">
						<label for="mgr-artifact-name">{{
							$t('manager.artifacts.nameLabel')
						}}</label>
						<input
							id="mgr-artifact-name"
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
							<label for="mgr-artifact-content">{{
								$t('manager.artifacts.contentLabel')
							}}</label>
							<span :class="['artifact-bytes', { over: contentOverLimit }]">{{
								sizeDisplay
							}}</span>
						</div>
						<textarea
							id="mgr-artifact-content"
							v-model="draftContent"
							class="artifact-textarea"
							rows="18"
							spellcheck="false"
						></textarea>
					</div>
					<div class="artifact-field">
						<label for="mgr-artifact-summary">{{
							$t('manager.artifacts.summaryLabel')
						}}</label>
						<input
							id="mgr-artifact-summary"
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
							@click="isCreate ? $emit('close') : (mode = 'view')"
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
					<div
						v-if="isMarkdown"
						class="txt"
						v-html="renderedHtml"
						@click="onBodyClick"
					></div>
					<pre
						v-else
						class="artifact-code-pre"
					><code>{{ doc.content }}</code></pre>
				</div>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { renderMarkdown } from '@/decisions/markdown';
	import {
		managerArtifactRead,
		managerArtifactRollback,
		managerArtifactVersions,
		managerArtifactWrite,
		managerOpenExternalUrl,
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
		type DiffLine,
	} from '../artifacts';
	import {
		addCopyButtons,
		clickedExternalLink,
		copyBlockText,
		copyText,
		flashCopied,
		formatTime,
	} from '../format';
	import type {
		ArtifactDocument,
		ArtifactVersionMeta,
		RoomRef,
	} from '../types';
	import Icon from './Icon.vue';
	import { dialogKeydown, focusInitial } from './trust/trustHelpers';

	const COPIED_MS = 1500;

	export default defineComponent({
		name: 'ManagerArtifactDialog',
		components: { Icon },
		props: {
			room: { type: Object as PropType<RoomRef>, required: true },
			initialName: { type: String, default: '' },
			initialVersion: { type: Number, default: undefined },
			create: { type: Boolean, default: false },
		},
		emits: ['close', 'saved', 'quote', 'copy'],
		data() {
			return {
				opener: null as HTMLElement | null,
				isCreate: this.create,
				mode: (this.create ? 'edit' : 'view') as 'view' | 'edit' | 'diff',
				loading: false,
				busy: false,
				error: '',
				conflict: false,
				doc: null as ArtifactDocument | null,
				versions: [] as ArtifactVersionMeta[],
				selectedVersion: this.initialVersion ?? 0,
				draftName: '',
				draftContent: '',
				draftSummary: '',
				diffLoading: false,
				diffLines: [] as DiffLine[],
				selectedText: '',
				copied: false,
				copyTimer: 0,
				loadSeq: 0,
				diffSeq: 0,
				versionsSeq: 0,
				unmounted: false,
			};
		},
		mounted() {
			this.opener = document.activeElement as HTMLElement | null;
			focusInitial(this.$refs.dialog as HTMLElement);
			window.addEventListener('keydown', this.onWindowKey);
			if (!this.isCreate && this.initialName) {
				void this.loadArtifact(this.initialName, this.initialVersion);
			}
		},
		beforeUnmount() {
			this.unmounted = true;
			this.loadSeq += 1;
			this.diffSeq += 1;
			this.versionsSeq += 1;
			window.removeEventListener('keydown', this.onWindowKey);
			window.clearTimeout(this.copyTimer);
			if (this.opener?.isConnected) this.opener.focus();
		},
		computed: {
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
			renderedHtml(): string {
				if (!this.doc || !this.isMarkdown) return '';
				return addCopyButtons(renderMarkdown(this.doc.content), {
					copy: this.$t('manager.messages.copy'),
					copied: this.$t('manager.messages.copied'),
				});
			},
			copyLabel(): string {
				return this.copied
					? this.$t('manager.messages.copied')
					: this.$t('manager.messages.copy');
			},
		},
		methods: {
			onKey(e: KeyboardEvent) {
				dialogKeydown(this.$refs.dialog as HTMLElement, e, () =>
					this.$emit('close'),
				);
			},
			onWindowKey(e: KeyboardEvent) {
				if (e.key === 'Escape') {
					e.stopPropagation();
					this.$emit('close');
				}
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
			async loadArtifact(name: string, version?: number) {
				const seq = ++this.loadSeq;
				this.diffSeq += 1;
				this.loading = true;
				this.error = '';
				this.conflict = false;
				this.selectedText = '';
				try {
					const [doc, vers] = await Promise.all([
						managerArtifactRead(this.room, name, version),
						managerArtifactVersions(this.room, name),
					]);
					if (this.unmounted || seq !== this.loadSeq) return;
					this.doc = doc;
					this.versions = vers.versions;
					this.selectedVersion = doc.version;
					this.draftContent = doc.content;
					this.draftSummary = '';
					this.mode = 'view';
				} catch (e) {
					if (this.unmounted || seq !== this.loadSeq) return;
					this.error = e instanceof Error ? e.message : String(e);
				} finally {
					if (!this.unmounted && seq === this.loadSeq) {
						this.loading = false;
					}
				}
			},
			onSelectVersion(e: Event) {
				const v = Number((e.target as HTMLSelectElement).value);
				if (!this.doc || !Number.isFinite(v) || v < 1) return;
				void this.loadArtifact(this.doc.name, v);
			},
			enterEdit() {
				if (!this.doc) return;
				this.diffSeq += 1;
				this.draftContent = this.doc.content;
				this.draftSummary = '';
				this.conflict = false;
				this.error = '';
				this.mode = 'edit';
			},
			async openDiff() {
				if (!this.doc || this.doc.version <= 1) return;
				const seq = ++this.diffSeq;
				const targetDoc = this.doc;
				this.mode = 'diff';
				this.diffLoading = true;
				this.error = '';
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
				const name = this.doc?.name || this.draftName || this.initialName;
				if (!name) return;
				this.isCreate = false;
				await this.loadArtifact(name);
			},
			async refreshVersions(name: string) {
				const seq = ++this.versionsSeq;
				try {
					const vers = await managerArtifactVersions(this.room, name);
					if (this.unmounted || seq !== this.versionsSeq) return;
					this.versions = vers.versions;
				} catch {
					// Keep committed doc visible if secondary versions fetch fails.
				}
			},
			async onSave() {
				if (!this.canSave || this.busy || this.loading) return;
				this.loadSeq += 1;
				this.diffSeq += 1;
				this.loading = false;
				this.diffLoading = false;
				this.busy = true;
				this.error = '';
				this.conflict = false;
				let saved: ArtifactDocument | null = null;
				try {
					const name = this.isCreate ? this.draftName : this.doc!.name;
					const expectedVersion = this.isCreate ? 0 : this.doc!.latest_version;
					saved = await managerArtifactWrite({
						room: this.room,
						name,
						content: this.draftContent,
						summary: this.draftSummary.trim() || undefined,
						expectedVersion,
					});
					if (this.unmounted) return;
					this.isCreate = false;
					this.doc = saved;
					this.selectedVersion = saved.version;
					this.draftSummary = '';
					this.diffLines = [];
					this.mode = 'view';
					this.$emit('saved', saved);
				} catch (e) {
					if (this.unmounted) return;
					if (isConflictError(e)) {
						this.conflict = true;
					} else {
						this.error = e instanceof Error ? e.message : String(e);
					}
				} finally {
					if (!this.unmounted) this.busy = false;
				}
				if (saved && !this.unmounted) {
					await this.refreshVersions(saved.name);
				}
			},
			async onRollback() {
				if (!this.doc || this.busy || this.loading) return;
				this.loadSeq += 1;
				this.diffSeq += 1;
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
					if (this.unmounted) return;
					this.doc = saved;
					this.selectedVersion = saved.version;
					this.diffLines = [];
					this.mode = 'view';
					this.$emit('saved', saved);
				} catch (e) {
					if (this.unmounted) return;
					if (isConflictError(e)) {
						this.conflict = true;
					} else {
						this.error = e instanceof Error ? e.message : String(e);
					}
				} finally {
					if (!this.unmounted) this.busy = false;
				}
				if (saved && !this.unmounted) {
					await this.refreshVersions(saved.name);
				}
			},
			captureSelection() {
				const root = this.$refs.viewBody as HTMLElement | undefined;
				const sel = window.getSelection();
				if (!root || !sel || sel.isCollapsed || sel.rangeCount !== 1) {
					this.selectedText = '';
					return;
				}
				const range = sel.getRangeAt(0);
				if (
					!root.contains(range.startContainer) ||
					!root.contains(range.endContainer)
				) {
					this.selectedText = '';
					return;
				}
				this.selectedText = sel.toString().trim();
			},
			onQuote() {
				if (!this.doc) return;
				const text = formatArtifactQuote(
					this.doc.name,
					this.doc.version,
					this.doc.latest_version,
					this.selectedText,
				);
				this.$emit('quote', text);
			},
			onCopy() {
				if (!this.doc) return;
				this.$emit('copy', this.doc.content);
				this.copied = true;
				window.clearTimeout(this.copyTimer);
				this.copyTimer = window.setTimeout(() => {
					this.copied = false;
				}, COPIED_MS);
			},
			onBodyClick(e: MouseEvent) {
				const target = e.target;
				if (!(target instanceof Element)) return;
				const btn = target.closest<HTMLElement>('.blk-copy');
				if (btn) {
					void copyText(copyBlockText(btn.parentElement)).then((ok) => {
						if (ok) flashCopied(btn);
					});
					return;
				}
				const href = clickedExternalLink(e);
				if (href) {
					const selection = window.getSelection();
					if (selection && !selection.isCollapsed) return;
					void managerOpenExternalUrl(href).catch(() => undefined);
				}
			},
		},
	});
</script>
