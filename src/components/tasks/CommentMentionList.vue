<template>
	<div
		:id="id"
		ref="list"
		role="listbox"
		:aria-label="label"
		data-testid="comment-mention-options"
		class="absolute bottom-full left-3 z-20 mb-1 max-h-64 w-64 overflow-y-auto rounded-lg border border-line bg-surface shadow-md"
		@mousedown.prevent
	>
		<button
			v-for="(member, index) in options"
			:id="`${id}-${index}`"
			:key="member.id"
			type="button"
			role="option"
			tabindex="-1"
			:aria-selected="index === active"
			class="block w-full truncate px-3 py-1.5 text-left text-sm text-ink hover:bg-surface-hover"
			:class="index === active ? 'bg-surface-hover' : ''"
			@click="emit('pick', member)"
		>
			{{ member.name }}
		</button>
	</div>
</template>

<script setup lang="ts">
	import { nextTick, ref, watch } from 'vue';

	// The @-mention picker of the task comment box (TM-1136). The textarea keeps the focus (mousedown never takes it)
	// and drives the list by keyboard; a click picks.
	const props = defineProps<{
		id: string;
		label: string;
		options: { id: number; name: string }[];
		active: number;
	}>();
	const emit = defineEmits<{
		(e: 'pick', member: { id: number; name: string }): void;
	}>();
	const list = ref<HTMLElement | null>(null);

	watch(
		() => props.active,
		async (index) => {
			await nextTick();
			(
				list.value?.children[index] as HTMLElement | undefined
			)?.scrollIntoView?.({ block: 'nearest' });
		},
	);
</script>
