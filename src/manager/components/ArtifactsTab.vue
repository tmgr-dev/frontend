<template>
	<div class="artifacts-tab">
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
					class="artifact-row"
					@click="$emit('open', { name: item.name })"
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
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { formatTime } from '../format';
	import type { ArtifactSummary } from '../types';

	export default defineComponent({
		name: 'ManagerArtifactsTab',
		props: {
			items: {
				type: Array as PropType<ArtifactSummary[]>,
				default: () => [],
			},
			loading: { type: Boolean, default: false },
			error: { type: String, default: '' },
			hasRoom: { type: Boolean, default: false },
		},
		emits: ['open', 'create', 'refresh'],
		methods: {
			formatTime(ts: number): string {
				return formatTime(ts, Date.now());
			},
		},
	});
</script>
