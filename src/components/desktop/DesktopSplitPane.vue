<template>
	<div
		data-testid="desktop-split-pane"
		class="flex h-full min-h-0 min-w-0 flex-1 overflow-hidden"
	>
		<aside
			v-if="!isCollapsed"
			data-testid="desktop-split-pane-sidebar"
			class="flex min-h-0 shrink-0 flex-col overflow-hidden border-r border-border bg-sidebar"
			:style="{ width: `${width}px` }"
		>
			<slot name="sidebar" />
		</aside>
		<div
			v-if="!isCollapsed"
			role="separator"
			aria-orientation="vertical"
			:aria-label="ariaLabel"
			:aria-valuemin="minWidth"
			:aria-valuemax="maxWidth"
			:aria-valuenow="width"
			tabindex="0"
			data-testid="desktop-split-pane-handle"
			class="group relative z-10 -mx-1 w-2 shrink-0 cursor-col-resize select-none focus-visible:outline-hidden"
			:class="dragging && 'bg-brand/20'"
			@pointerdown="onPointerDown"
			@dblclick="resetWidth"
			@keydown="onHandleKeydown"
		>
			<span
				aria-hidden="true"
				class="pointer-events-none absolute inset-y-0 left-1/2 w-px -translate-x-1/2 transition-colors group-hover:bg-brand/60 group-focus-visible:bg-brand"
				:class="dragging ? 'bg-brand' : 'bg-transparent'"
			/>
		</div>
		<div
			data-testid="desktop-split-pane-content"
			class="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden"
		>
			<slot />
		</div>
	</div>
</template>

<script setup lang="ts">
	import { isTypingTarget } from '@/utils/dashboardHelpers';
	import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';

	const KEYBOARD_STEP = 16;

	const props = withDefaults(
		defineProps<{
			storageKey?: string;
			defaultWidth?: number;
			minWidth?: number;
			maxWidth?: number;
			collapsed?: boolean;
			hotkeyActive?: boolean;
			ariaLabel?: string;
		}>(),
		{
			storageKey: undefined,
			defaultWidth: 260,
			minWidth: 180,
			maxWidth: 480,
			collapsed: undefined,
			hotkeyActive: false,
			ariaLabel: 'Resize sidebar',
		},
	);

	const emit = defineEmits<{
		'update:collapsed': [value: boolean];
		'update:width': [value: number];
	}>();

	const clampWidth = (value: number): number => {
		const min = Math.min(props.minWidth, props.maxWidth);
		const max = Math.max(props.minWidth, props.maxWidth);
		if (!Number.isFinite(value))
			return Math.min(max, Math.max(min, props.defaultWidth));
		return Math.round(Math.min(max, Math.max(min, value)));
	};

	const readStoredWidth = (): number => {
		if (!props.storageKey) return clampWidth(props.defaultWidth);
		try {
			const raw = localStorage.getItem(props.storageKey);
			if (raw === null) return clampWidth(props.defaultWidth);
			const parsed = Number(raw);
			return Number.isFinite(parsed)
				? clampWidth(parsed)
				: clampWidth(props.defaultWidth);
		} catch {
			return clampWidth(props.defaultWidth);
		}
	};

	const writeStoredWidth = (value: number) => {
		if (!props.storageKey) return;
		try {
			localStorage.setItem(props.storageKey, String(value));
		} catch {
			return;
		}
	};

	const width = ref(readStoredWidth());
	const internalCollapsed = ref(false);
	const dragging = ref(false);

	const isCollapsed = computed(() =>
		props.collapsed !== undefined ? props.collapsed : internalCollapsed.value,
	);

	const setCollapsed = (next: boolean) => {
		if (props.collapsed === undefined) {
			internalCollapsed.value = next;
		}
		emit('update:collapsed', next);
	};

	const setWidth = (next: number, persist = true) => {
		const clamped = clampWidth(next);
		if (clamped !== width.value) {
			width.value = clamped;
			emit('update:width', clamped);
		}
		if (persist) {
			writeStoredWidth(clamped);
		}
	};

	const resetWidth = () => {
		setWidth(props.defaultWidth, true);
	};

	watch(
		() => props.storageKey,
		() => {
			width.value = readStoredWidth();
		},
	);

	watch(
		() => [props.minWidth, props.maxWidth],
		() => {
			const clamped = clampWidth(width.value);
			if (clamped !== width.value) {
				width.value = clamped;
				emit('update:width', clamped);
				writeStoredWidth(clamped);
			}
		},
	);

	let startX = 0;
	let startWidth = 0;

	const stopDrag = () => {
		if (!dragging.value) return;
		dragging.value = false;
		window.removeEventListener('pointermove', onPointerMove);
		window.removeEventListener('pointerup', onPointerUp);
		window.removeEventListener('pointercancel', onPointerUp);
		writeStoredWidth(width.value);
	};

	const onPointerMove = (event: PointerEvent) => {
		if (!dragging.value) return;
		const next = clampWidth(startWidth + (event.clientX - startX));
		if (next !== width.value) {
			width.value = next;
			emit('update:width', next);
		}
	};

	const onPointerUp = () => {
		stopDrag();
	};

	const onPointerDown = (event: PointerEvent) => {
		if (event.button !== 0) return;
		event.preventDefault();
		startX = event.clientX;
		startWidth = width.value;
		dragging.value = true;
		window.addEventListener('pointermove', onPointerMove);
		window.addEventListener('pointerup', onPointerUp);
		window.addEventListener('pointercancel', onPointerUp);
	};

	const onHandleKeydown = (event: KeyboardEvent) => {
		if (event.key === 'ArrowLeft') {
			event.preventDefault();
			setWidth(width.value - KEYBOARD_STEP, true);
		} else if (event.key === 'ArrowRight') {
			event.preventDefault();
			setWidth(width.value + KEYBOARD_STEP, true);
		} else if (event.key === 'Home') {
			event.preventDefault();
			setWidth(props.minWidth, true);
		} else if (event.key === 'End') {
			event.preventDefault();
			setWidth(props.maxWidth, true);
		} else if (event.key === 'Enter') {
			event.preventDefault();
			resetWidth();
		}
	};

	const onWindowKeydown = (event: KeyboardEvent) => {
		if (!props.hotkeyActive) return;
		if (event.shiftKey || event.altKey) return;
		if (!(event.metaKey || event.ctrlKey) || event.code !== 'Backslash') return;
		if (isTypingTarget(event.target)) return;
		event.preventDefault();
		setCollapsed(!isCollapsed.value);
	};

	onMounted(() => {
		window.addEventListener('keydown', onWindowKeydown);
	});

	onBeforeUnmount(() => {
		stopDrag();
		window.removeEventListener('keydown', onWindowKeydown);
	});
</script>
