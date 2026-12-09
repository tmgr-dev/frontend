<template>
	<Teleport to="body">
		<div
			class="fixed inset-0 z-[10001] flex items-center justify-center bg-black/55 p-3 sm:p-5"
			@click.self="emit('close')"
			@keydown.esc.stop="emit('close')"
		>
			<div
				ref="rootRef"
				tabindex="-1"
				role="dialog"
				:aria-label="$t('dailyRoutine.labels.manageTitle')"
				class="flex max-h-[calc(100vh-40px)] w-full max-w-[440px] flex-col overflow-hidden rounded-card border border-line bg-surface shadow-tmgr-lg outline-hidden"
			>
				<div class="flex items-center gap-3 border-b border-line px-5 py-3.5">
					<div class="flex-1 text-sm font-semibold text-ink">
						{{ $t('dailyRoutine.labels.manageTitle') }}
					</div>
					<button
						type="button"
						:aria-label="$t('dailyRoutine.labels.close')"
						class="flex h-7 w-7 items-center justify-center rounded-md bg-surface-sunken hover:bg-surface-hover"
						@click="emit('close')"
					>
						<DRIcon name="close" :size="13" stroke="currentColor" />
					</button>
				</div>
				<div class="flex flex-1 flex-col gap-2 overflow-auto p-4">
					<div v-if="!labels.length" class="text-xs text-ink-subtle">
						{{ $t('dailyRoutine.labels.empty') }}
					</div>
					<div
						v-for="l in labels"
						:key="l.id"
						class="flex flex-col gap-2 rounded-card border border-line p-2"
						data-testid="routine-label-row"
					>
						<div class="flex items-center gap-2">
							<button
								type="button"
								:aria-label="$t('dailyRoutine.labels.recolor')"
								class="h-5 w-5 shrink-0 rounded-pill"
								:style="{ background: l.color }"
								@click="colorOpenId = colorOpenId === l.id ? null : l.id"
							/>
							<input
								:value="l.name"
								type="text"
								maxlength="32"
								:aria-label="$t('dailyRoutine.labels.rename')"
								class="min-w-0 flex-1 rounded-md border border-line bg-surface-sunken px-2 py-1 text-sm text-ink outline-hidden focus:border-line-strong"
								@keydown.enter.prevent="
									($event.target as HTMLInputElement).blur()
								"
								@blur="rename(l, $event.target as HTMLInputElement)"
							/>
							<button
								type="button"
								:aria-label="$t('dailyRoutine.labels.delete')"
								class="flex h-7 w-7 items-center justify-center rounded-md text-status-fix-fg hover:bg-status-fix-bg/60"
								@click="confirmId = l.id"
							>
								<DRIcon name="trash" :size="13" stroke="currentColor" />
							</button>
						</div>
						<LabelPalette
							v-if="colorOpenId === l.id"
							:model-value="l.color"
							:aria-label="$t('dailyRoutine.labels.recolor')"
							@update:model-value="recolor(l, $event)"
						/>
						<div
							v-if="confirmId === l.id"
							class="flex flex-col gap-2 rounded-md bg-status-fix-bg/40 p-2 text-xs text-ink"
							data-testid="routine-label-delete-confirm"
						>
							<span>{{
								$t(
									'dailyRoutine.labels.deleteConfirm',
									{ name: l.name, n: countFor(l.id) },
									countFor(l.id),
								)
							}}</span>
							<div class="flex gap-2">
								<button
									type="button"
									class="rounded-md bg-status-fix-fg px-2.5 py-1 font-semibold text-white"
									@click="remove(l)"
								>
									{{ $t('dailyRoutine.labels.deleteYes') }}
								</button>
								<button
									type="button"
									class="rounded-md border border-line px-2.5 py-1 text-ink-subtle hover:text-ink"
									@click="confirmId = null"
								>
									{{ $t('dailyRoutine.labels.cancel') }}
								</button>
							</div>
						</div>
					</div>
					<div
						v-if="error"
						role="alert"
						class="rounded-card border border-status-fix-fg/40 bg-status-fix-bg px-3 py-2 text-xs text-status-fix-fg"
					>
						{{ error }}
					</div>
				</div>
			</div>
		</div>
	</Teleport>
</template>

<script setup lang="ts">
	import { t } from '@/i18n';
	import type { RoutineLabel } from '@/types/dailyRoutine';
	import { routineCountForLabel } from '@/utils/dailyRoutines/categoryMap';
	import { computed, onMounted, ref } from 'vue';
	import { useStore } from 'vuex';
	import DRIcon from './DRIcon.vue';
	import LabelPalette from './LabelPalette.vue';

	const emit = defineEmits<{ (e: 'close'): void }>();

	const store = useStore();
	const rootRef = ref<HTMLElement | null>(null);
	const labels = computed<RoutineLabel[]>(
		() => store.state.routineLabels.labels,
	);
	const colorOpenId = ref<number | null>(null);
	const confirmId = ref<number | null>(null);
	const error = ref('');

	const countFor = (id: number) =>
		routineCountForLabel(store.state.dailyRoutines.entries, id, labels.value);

	function errorText(e: any): string {
		return (
			e?.response?.data?.errors?.name?.[0] ??
			e?.response?.data?.message ??
			t('dailyRoutine.labels.saveError')
		);
	}

	async function patch(id: number, body: { name?: string; color?: string }) {
		error.value = '';
		try {
			await store.dispatch('routineLabels/update', { id, ...body });
			return true;
		} catch (e) {
			error.value = errorText(e);
			return false;
		}
	}

	async function rename(l: RoutineLabel, input: HTMLInputElement) {
		const name = input.value.trim();
		if (!name || name === l.name) {
			input.value = l.name;
			return;
		}
		if (!(await patch(l.id, { name }))) input.value = l.name;
	}

	function recolor(l: RoutineLabel, color: string) {
		if (color !== l.color) void patch(l.id, { color });
	}

	async function remove(l: RoutineLabel) {
		error.value = '';
		try {
			await store.dispatch('routineLabels/remove', l.id);
			confirmId.value = null;
		} catch (e) {
			error.value = errorText(e);
		}
	}

	onMounted(() => rootRef.value?.focus());
</script>
