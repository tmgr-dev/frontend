<template>
	<div
		class="tp-modal-backdrop"
		data-testid="history-search-popup"
		@mousedown.self="$emit('close')"
	>
		<div
			class="hist-pop"
			role="dialog"
			aria-modal="true"
			aria-label="Command history search"
			@keydown.stop="onKeyDown"
		>
			<div class="hist-head">
				<span class="hist-title">History Search</span>
				<button
					v-if="cwd"
					type="button"
					class="hist-cwd-toggle"
					:class="{ on: cwdOnly }"
					:aria-pressed="cwdOnly"
					title="Toggle filter to current folder (Alt+C)"
					@click="cwdOnly = !cwdOnly"
				>
					{{ cwdOnly ? `Folder: ${cwdTail}` : 'All folders' }}
				</button>
				<span class="hist-count">{{ results.length }} matches</span>
			</div>

			<input
				ref="inputEl"
				v-model="query"
				type="text"
				class="hist-input"
				placeholder="Fuzzy search command history..."
				autocomplete="off"
				spellcheck="false"
			/>

			<div class="hist-list" role="listbox">
				<div
					v-for="(item, idx) in results"
					:key="`${item.entry.command}:${item.entry.cwd}`"
					class="hist-item"
					:class="{ active: idx === selectedIndex }"
					role="option"
					:aria-selected="idx === selectedIndex"
					@mousemove="selectedIndex = idx"
					@click="insertSelected(false)"
				>
					<span
						v-if="item.entry.exitCode !== null"
						class="hist-exit"
						:class="item.entry.exitCode === 0 ? 'ok' : 'err'"
						:title="`Exit code ${item.entry.exitCode}`"
					>
						{{ item.entry.exitCode === 0 ? '✓' : `✗ ${item.entry.exitCode}` }}
					</span>
					<span v-else class="hist-exit neutral">•</span>
					<span class="hist-cmd">
						<template
							v-for="(seg, si) in segments(item.entry.command, item.indices)"
							:key="si"
						>
							<mark v-if="seg.match" class="hist-hl">{{ seg.text }}</mark>
							<span v-else>{{ seg.text }}</span>
						</template>
					</span>
					<span v-if="item.entry.cwd" class="hist-dir">
						{{ shortDir(item.entry.cwd) }}
					</span>
					<span class="hist-time">{{
						relativeTime(item.entry.lastUsedMs)
					}}</span>
				</div>
				<div v-if="results.length === 0" class="hist-empty">
					No matching commands in history
				</div>
			</div>

			<div v-if="selected" class="hist-preview">
				<div class="hist-preview-label">Preview</div>
				<pre class="hist-preview-code">{{ selected.entry.command }}</pre>
			</div>

			<div class="hist-foot">
				<span><kbd>Enter</kbd> insert</span>
				<span><kbd>⇧Enter</kbd> run</span>
				<span><kbd>Ctrl+R</kbd> next</span>
				<span v-if="cwd"><kbd>Alt+C</kbd> folder filter</span>
				<span><kbd>Esc</kbd> close</span>
				<div class="hist-foot-actions">
					<button
						type="button"
						class="hist-btn"
						:disabled="!selected"
						@click="insertSelected(false)"
					>
						Insert
					</button>
					<button
						type="button"
						class="hist-btn primary"
						:disabled="!selected"
						@click="insertSelected(true)"
					>
						Run
					</button>
				</div>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import {
		computed,
		defineComponent,
		nextTick,
		onMounted,
		ref,
		watch,
		type PropType,
	} from 'vue';
	import { splitHighlight } from './fuzzy';
	import type { HistoryStore } from './historyStore';

	export default defineComponent({
		name: 'HistorySearchPopup',
		props: {
			store: {
				type: Object as PropType<HistoryStore>,
				required: true,
			},
			cwd: { type: String, default: '' },
			initialQuery: { type: String, default: '' },
		},
		emits: {
			close: () => true,
			insert: (_command: string, _run: boolean) => true,
		},
		setup(props, { emit }) {
			const inputEl = ref<HTMLInputElement | null>(null);
			const query = ref(props.initialQuery);
			const cwdOnly = ref(false);
			const selectedIndex = ref(0);

			const results = computed(() =>
				props.store.search(query.value, {
					cwd: props.cwd,
					cwdOnly: cwdOnly.value,
					limit: 50,
				}),
			);

			const selected = computed(
				() => results.value[selectedIndex.value] ?? null,
			);

			const shortDir = (path: string): string => {
				const parts = path.replace(/\/+$/, '').split('/').filter(Boolean);
				return parts[parts.length - 1] || path;
			};

			const cwdTail = computed(() => shortDir(props.cwd));

			const relativeTime = (ts: number): string => {
				const sec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
				if (sec < 60) return 'now';
				const min = Math.floor(sec / 60);
				if (min < 60) return `${min}m`;
				const hr = Math.floor(min / 60);
				if (hr < 24) return `${hr}h`;
				const days = Math.floor(hr / 24);
				return `${days}d`;
			};

			watch([query, cwdOnly], () => {
				selectedIndex.value = 0;
			});

			const insertSelected = (run: boolean) => {
				const item = selected.value;
				if (!item) return;
				emit('insert', item.entry.command, run);
			};

			const onKeyDown = (event: KeyboardEvent) => {
				if (event.isComposing) return;
				const len = results.value.length;
				if (event.key === 'Escape') {
					event.preventDefault();
					emit('close');
					return;
				}
				if (event.key === 'ArrowDown' && len > 0) {
					event.preventDefault();
					selectedIndex.value = (selectedIndex.value + 1) % len;
					return;
				}
				if (event.key === 'ArrowUp' && len > 0) {
					event.preventDefault();
					selectedIndex.value = (selectedIndex.value - 1 + len) % len;
					return;
				}
				if (event.ctrlKey && event.key.toLowerCase() === 'r' && len > 0) {
					event.preventDefault();
					selectedIndex.value = (selectedIndex.value + 1) % len;
					return;
				}
				if (event.altKey && event.key.toLowerCase() === 'c' && props.cwd) {
					event.preventDefault();
					cwdOnly.value = !cwdOnly.value;
					return;
				}
				if (event.key === 'Enter' && selected.value) {
					event.preventDefault();
					insertSelected(event.shiftKey);
				}
			};

			onMounted(() => {
				void nextTick(() => {
					inputEl.value?.focus();
					inputEl.value?.select();
				});
			});

			return {
				inputEl,
				query,
				cwdOnly,
				selectedIndex,
				results,
				selected,
				cwdTail,
				shortDir,
				relativeTime,
				segments: splitHighlight,
				insertSelected,
				onKeyDown,
			};
		},
	});
</script>
