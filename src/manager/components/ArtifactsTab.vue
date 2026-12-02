<template>
	<div :class="['artifacts-tab', { 'artifacts-tab-inline': showingViewer }]">
		<template v-if="showingViewer && room">
			<div class="artifacts-inline-nav">
				<button
					type="button"
					class="btn sm artifacts-back-btn"
					:disabled="viewerBusy"
					:aria-label="$t('manager.artifacts.backToList')"
					@click="$emit('list')"
				>
					← {{ $t('manager.artifacts.allCount', { count: items.length }) }}
				</button>
				<div class="artifacts-inline-nav-actions">
					<button
						v-if="viewMode !== 'create'"
						type="button"
						class="btn sm"
						:disabled="!hasRoom || viewerBusy"
						@click="$emit('create')"
					>
						+ {{ $t('manager.artifacts.newShort') }}
					</button>
					<button
						type="button"
						class="btn sm artifacts-expand-btn"
						:disabled="viewerBusy"
						:aria-label="$t('manager.artifacts.expandAria')"
						:title="$t('manager.artifacts.expand')"
						@click="onExpand"
					>
						<Icon name="expand" />
						<span>{{ $t('manager.artifacts.expand') }}</span>
					</button>
				</div>
			</div>
			<ArtifactViewer
				:room="room"
				:artifact-name="viewMode === 'create' ? '' : effectiveName"
				:artifact-version="viewMode === 'create' ? undefined : selectedVersion"
				:create="viewMode === 'create'"
				:refresh-token="refreshToken"
				:pending-replies="pendingReplies"
				compact
				id-prefix="mgr-artifact-inline"
				@saved="$emit('saved', $event)"
				@quote="$emit('quote', $event)"
				@add-pending-reply="$emit('add-pending-reply', $event)"
				@send-immediate-reply="$emit('send-immediate-reply', $event)"
				@copy="$emit('copy', $event)"
				@cancel-create="onCancelCreate"
				@state-change="onViewerState"
				@busy-change="onViewerBusy"
			/>
		</template>

		<template v-else>
			<div class="artifacts-bar">
				<button
					type="button"
					class="btn sm primary"
					:disabled="!hasRoom"
					@click="$emit('create')"
				>
					+ {{ $t('manager.artifacts.newArtifact') }}
				</button>
				<button
					type="button"
					class="btn sm"
					:disabled="!hasRoom || loading"
					:aria-label="$t('manager.artifacts.refresh')"
					@click="$emit('refresh')"
				>
					{{ $t('manager.artifacts.refresh') }}
				</button>
			</div>
			<p v-if="error" class="mgr-error" role="alert">{{ error }}</p>
			<p v-else-if="loading && items.length === 0" class="muted">
				{{ $t('manager.artifacts.loading') }}
			</p>
			<p v-else-if="items.length === 0" class="muted">
				{{ $t('manager.artifacts.empty') }}
			</p>
			<ul v-else class="artifacts-list">
				<li v-for="item in items" :key="item.name">
					<button
						type="button"
						:class="['artifact-row', { active: item.name === effectiveName }]"
						@click="$emit('select', { name: item.name })"
					>
						<div class="artifact-row-top">
							<span class="artifact-row-name">{{ item.name }}</span>
							<span class="artifact-card-ver">v{{ item.latest_version }}</span>
						</div>
						<div class="artifact-row-meta">
							<span class="artifact-diff-add">+{{ item.added_lines }}</span>
							<span class="artifact-diff-del">-{{ item.removed_lines }}</span>
							<span>·</span>
							<span>{{
								item.updated_by === 'agent'
									? $t('manager.artifacts.author.agent')
									: $t('manager.artifacts.author.user')
							}}</span>
							<span>·</span>
							<span>{{ formatTime(item.updated_at_ms) }}</span>
						</div>
						<p v-if="item.summary" class="artifact-row-summary">
							{{ item.summary }}
						</p>
					</button>
				</li>
			</ul>
		</template>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { ArtifactMode } from '../artifacts';
	import { pickMostRecentArtifact } from '../artifacts';
	import { formatTime } from '../format';
	import type { PendingReply } from '../pendingReplies';
	import type { ArtifactSummary, RoomRef } from '../types';
	import ArtifactViewer, {
		type ArtifactViewerState,
	} from './ArtifactViewer.vue';
	import Icon from './Icon.vue';

	export type ArtifactsTabViewMode = 'viewer' | 'list' | 'create';

	export default defineComponent({
		name: 'ManagerArtifactsTab',
		components: { ArtifactViewer, Icon },
		props: {
			room: { type: Object as PropType<RoomRef>, default: undefined },
			items: {
				type: Array as PropType<ArtifactSummary[]>,
				default: () => [],
			},
			loading: { type: Boolean, default: false },
			error: { type: String, default: '' },
			hasRoom: { type: Boolean, default: false },
			selectedName: { type: String, default: '' },
			selectedVersion: { type: Number, default: undefined },
			viewMode: {
				type: String as PropType<ArtifactsTabViewMode>,
				default: 'viewer',
			},
			refreshToken: { type: Number, default: 0 },
			pendingReplies: {
				type: Array as PropType<PendingReply[]>,
				default: () => [],
			},
		},
		emits: [
			'select',
			'list',
			'create',
			'expand',
			'refresh',
			'saved',
			'quote',
			'add-pending-reply',
			'send-immediate-reply',
			'copy',
			'state-change',
			'busy-change',
		],
		data() {
			return {
				viewerBusy: false,
				viewerState: {
					name: '',
					mode: 'view' as ArtifactMode,
					create: false,
				} as ArtifactViewerState,
			};
		},
		computed: {
			effectiveName(): string {
				if (this.selectedName) return this.selectedName;
				return pickMostRecentArtifact(this.items)?.name ?? '';
			},
			showingViewer(): boolean {
				if (!this.room) return false;
				if (this.viewMode === 'create') return true;
				return this.viewMode === 'viewer' && !!this.effectiveName;
			},
		},
		methods: {
			formatTime(ts: number): string {
				return formatTime(ts, Date.now());
			},
			onViewerState(state: ArtifactViewerState) {
				this.viewerState = state;
				this.$emit('state-change', state);
			},
			onViewerBusy(busy: boolean) {
				this.viewerBusy = busy;
				this.$emit('busy-change', busy);
			},
			onExpand() {
				const isCreate = this.viewMode === 'create';
				const stateMatches =
					this.viewerState.create === isCreate &&
					(isCreate || this.viewerState.name === this.effectiveName);
				const name = isCreate ? '' : this.effectiveName;
				const version = isCreate
					? undefined
					: stateMatches
						? (this.viewerState.version ?? this.selectedVersion)
						: this.selectedVersion;
				this.$emit('expand', {
					name,
					version,
					mode: isCreate
						? 'edit'
						: stateMatches
							? this.viewerState.mode
							: 'view',
					create: isCreate,
					draftName:
						isCreate && stateMatches ? this.viewerState.draftName : undefined,
					draftContent: stateMatches
						? this.viewerState.draftContent
						: undefined,
					draftSummary: stateMatches
						? this.viewerState.draftSummary
						: undefined,
				});
			},
			onCancelCreate() {
				if (this.effectiveName) {
					this.$emit('select', { name: this.effectiveName });
				} else {
					this.$emit('list');
				}
			},
		},
	});
</script>
