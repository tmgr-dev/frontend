<template>
	<div class="mh2-menu" @keydown.esc="close">
		<button
			ref="trigger"
			type="button"
			class="ibd"
			aria-haspopup="menu"
			:aria-expanded="open ? 'true' : 'false'"
			:aria-label="label"
			:title="label"
			@click="open = !open"
		>
			…
		</button>
		<div v-if="open" class="mh2-menu-pop" role="menu">
			<button
				v-for="item in items"
				:key="item.id"
				type="button"
				role="menuitem"
				:class="['mh2-menu-item', { danger: item.danger }]"
				:disabled="item.disabled"
				@click="choose(item.id)"
			>
				{{ item.label }}
			</button>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';

	export interface HeaderMenuItem {
		id: string;
		label: string;
		danger?: boolean;
		disabled?: boolean;
	}

	export default defineComponent({
		name: 'ManagerHeaderMenu',
		props: {
			label: { type: String, required: true },
			items: { type: Array as PropType<HeaderMenuItem[]>, required: true },
		},
		emits: ['select'],
		data() {
			return { open: false };
		},
		mounted() {
			document.addEventListener('pointerdown', this.onDocumentPointer);
			document.addEventListener('keydown', this.onDocumentKey);
		},
		beforeUnmount() {
			document.removeEventListener('pointerdown', this.onDocumentPointer);
			document.removeEventListener('keydown', this.onDocumentKey);
		},
		methods: {
			onDocumentKey(event: KeyboardEvent): void {
				if (this.open && event.key === 'Escape') this.close();
			},
			onDocumentPointer(event: Event): void {
				if (this.open && !this.$el.contains(event.target as Node))
					this.open = false;
			},
			close(): void {
				if (!this.open) return;
				this.open = false;
				(this.$refs.trigger as HTMLButtonElement | undefined)?.focus();
			},
			choose(id: string): void {
				this.open = false;
				this.$emit('select', id);
			},
		},
	});
</script>
