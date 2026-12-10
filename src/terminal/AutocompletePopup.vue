<template>
	<div
		v-if="visible && items.length > 0"
		class="ac-pop"
		:style="popupStyle"
		role="listbox"
		aria-label="Command suggestions"
		data-testid="autocomplete-popup"
		@mousedown.prevent
	>
		<div class="ac-list">
			<div
				v-for="(item, idx) in items"
				:key="item.id"
				class="ac-item"
				:class="{ active: idx === selectedIndex }"
				role="option"
				:aria-selected="idx === selectedIndex"
				@mousemove="$emit('select', idx)"
				@click="$emit('accept', idx)"
			>
				<span class="ac-badge" :class="`ac-src-${item.source}`">
					{{ badgeLabel(item.source) }}
				</span>
				<span class="ac-text">{{ item.displayText }}</span>
				<span v-if="item.description" class="ac-desc">
					{{ item.description }}
				</span>
			</div>
		</div>
		<div class="ac-foot">
			<span><kbd>Tab</kbd> accept</span>
			<span><kbd>↑</kbd><kbd>↓</kbd> select</span>
			<span v-if="userNavigated"><kbd>Enter</kbd> insert</span>
			<span><kbd>Esc</kbd> close</span>
		</div>
	</div>
</template>

<script lang="ts">
	import { computed, defineComponent, type PropType } from 'vue';
	import type { PredictionItem, PredictionSource } from './predictions';

	const BADGES: Record<PredictionSource, string> = {
		spec: 'CLI',
		history: 'HIST',
		path: 'PATH',
		git: 'GIT',
		npm: 'NPM',
		make: 'MAKE',
		llm: 'AI',
	};

	export default defineComponent({
		name: 'AutocompletePopup',
		props: {
			visible: { type: Boolean, default: false },
			items: {
				type: Array as PropType<PredictionItem[]>,
				default: () => [],
			},
			selectedIndex: { type: Number, default: 0 },
			userNavigated: { type: Boolean, default: false },
			anchorX: { type: Number, default: 12 },
			anchorY: { type: Number, default: 36 },
			flipAbove: { type: Boolean, default: false },
		},
		emits: {
			select: (_index: number) => true,
			accept: (_index: number) => true,
		},
		setup(props) {
			const popupStyle = computed(() => ({
				left: `${Math.max(8, Math.round(props.anchorX))}px`,
				top: `${Math.max(8, Math.round(props.anchorY))}px`,
				transform: props.flipAbove ? 'translateY(-100%)' : 'none',
			}));

			const badgeLabel = (source: PredictionSource) =>
				BADGES[source] ?? source.toUpperCase();

			return { popupStyle, badgeLabel };
		},
	});
</script>
