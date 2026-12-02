<template>
	<button
		type="button"
		class="artifact-card"
		:aria-label="
			$t('manager.artifacts.openAria', {
				name: card.name,
				version: card.version,
			})
		"
		@click="$emit('open', { name: card.name, version: card.version })"
	>
		<div class="artifact-card-head">
			<span class="artifact-card-name">{{ card.name }}</span>
			<span class="artifact-card-ver">v{{ card.version }}</span>
			<span class="artifact-card-action">{{ actionLabel }}</span>
		</div>
		<div class="artifact-card-meta">
			<span class="artifact-diff-add">+{{ card.added_lines }}</span>
			<span class="artifact-diff-del">-{{ card.removed_lines }}</span>
			<span class="artifact-card-sep">·</span>
			<span>{{ authorLabel }}</span>
			<span class="artifact-card-sep">·</span>
			<span>{{ sizeLabel }}</span>
			<span class="artifact-card-open">{{ $t('manager.artifacts.open') }}</span>
		</div>
		<p v-if="card.summary" class="artifact-card-summary">{{ card.summary }}</p>
	</button>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { formatArtifactSize } from '../artifacts';
	import type { ArtifactCard } from '../types';

	export default defineComponent({
		name: 'ManagerArtifactCard',
		props: {
			card: { type: Object as PropType<ArtifactCard>, required: true },
		},
		emits: ['open'],
		computed: {
			actionLabel(): string {
				if (this.card.action === 'created') {
					return this.$t('manager.artifacts.action.created');
				}
				if (
					this.card.action === 'rolled_back' &&
					this.card.rolled_back_from != null
				) {
					return this.$t('manager.artifacts.action.rolledBackFrom', {
						version: this.card.rolled_back_from,
					});
				}
				return this.$t('manager.artifacts.action.updated');
			},
			authorLabel(): string {
				return this.card.author === 'agent'
					? this.$t('manager.artifacts.author.agent')
					: this.$t('manager.artifacts.author.user');
			},
			sizeLabel(): string {
				return formatArtifactSize(this.card.size);
			},
		},
	});
</script>
