<template>
	<nav class="sidebar">
		<div class="sect">
			{{ $t('decisions.queue.title')
			}}<span>{{
				$t('decisions.queue.count', {
					pending: progress.pending,
					total: progress.total,
				})
			}}</span>
		</div>
		<div class="prog"><i :style="{ width: progress.percent + '%' }"></i></div>
		<div v-if="showHeaderRow" class="clear-row">
			<button
				v-if="clearIds.length > 0 && !confirmingClear"
				type="button"
				class="clear-all"
				@click="openConfirm"
			>
				{{ $t('decisions.queue.clearAll') }}
			</button>
			<button
				v-if="
					bulkCheck.status === 'running' ||
					(bulkCheck.status === 'idle' && staleCount > 0)
				"
				type="button"
				class="bulk-still-relevant"
				data-bulk-still-relevant
				:disabled="bulkCheck.status === 'running'"
				:title="$t('decisions.queue.bulkStillRelevantTitle')"
				@click="$emit('bulk-still-relevant')"
			>
				{{ bulkStillRelevantLabel }}
			</button>
			<span
				v-else-if="bulkCheck.status === 'done'"
				class="bulk-still-relevant-status"
				:class="{ error: bulkCheck.failed > 0 }"
				data-bulk-still-relevant-status
				role="status"
				aria-live="polite"
			>
				{{ bulkStillRelevantDoneLabel }}
			</span>
		</div>
		<div
			v-if="clearIds.length > 0 && confirmingClear"
			class="clear-confirm"
			role="alertdialog"
			:aria-label="$t('decisions.queue.clearAll')"
			@keydown.esc.stop.prevent="closeConfirm"
			@focusout="onConfirmFocusOut"
		>
			<p>
				{{
					$t(
						'decisions.queue.clearConfirm',
						{ n: pendingClear.length },
						pendingClear.length,
					)
				}}
			</p>
			<div class="clear-actions">
				<button ref="cancelClear" type="button" @click="closeConfirm">
					{{ $t('decisions.queue.clearCancel') }}
				</button>
				<button type="button" class="danger" @click="confirmClear">
					{{ $t('decisions.queue.clearAll') }}
				</button>
			</div>
		</div>
		<input
			type="text"
			autocomplete="off"
			class="queue-search"
			:placeholder="$t('decisions.queue.search')"
			:aria-label="$t('decisions.queue.search')"
			:value="query"
			@input="onInput"
			@keydown.esc="clearQuery"
		/>
		<div class="sort-row" data-queue-sort>
			<select
				class="sort-select"
				:value="sort.key"
				:aria-label="$t('decisions.queue.sort.label')"
				@change="onSortKey"
			>
				<option v-for="key in sortKeys" :key="key" :value="key">
					{{ $t('decisions.queue.sort.' + key) }}
				</option>
			</select>
			<button
				v-if="sort.key !== 'default'"
				type="button"
				class="sort-dir"
				data-sort-dir
				@click="toggleSortDir"
			>
				{{ $t('decisions.queue.sort.dir.' + sort.key + '.' + sort.dir) }}
			</button>
		</div>
		<div v-if="hasFilterOptions" class="filters" data-queue-filters>
			<template v-for="dim in dimensions" :key="dim.key">
				<button
					v-for="option in dim.options"
					:key="dim.key + ':' + option.value"
					type="button"
					class="fchip"
					:class="{ on: filter[dim.key].includes(option.value) }"
					:aria-pressed="filter[dim.key].includes(option.value)"
					:title="
						dim.key === 'groups' ? option.value.replace(/^\w+:/, '') : undefined
					"
					:data-filter-chip="dim.key + ':' + option.value"
					@click="toggle(dim.key, option.value)"
				>
					{{ option.label }}<span>{{ option.count }}</span>
				</button>
			</template>
			<button
				v-if="filtering"
				type="button"
				class="fchip reset"
				data-filter-reset
				@click="$emit('update:filter', emptyFilter())"
			>
				{{ $t('decisions.queue.filterReset') }}
			</button>
		</div>
		<div
			v-if="progress.total > 0 && progress.pending === 0"
			class="doom-complete"
		>
			<span class="grass" aria-hidden="true">🌱</span>
			{{ $t('decisions.queue.complete') }}
		</div>
		<div v-if="groups.length === 0" class="empty-queue">
			{{
				(query.trim() || filtering) && progress.total > 0
					? $t('decisions.queue.noMatches')
					: $t('decisions.queue.empty')
			}}
		</div>
		<template v-for="group in groups" :key="group.key">
			<div v-if="group.pinned" class="pin group" :data-pinned="group.pinned">
				{{
					group.pinned === 'top'
						? $t('decisions.queue.pinnedTop')
						: $t('decisions.queue.pinnedBottom')
				}}
			</div>
			<div v-else-if="!group.flat" class="group" :title="group.agent">
				{{ group.label }} · {{ group.agent }}
			</div>
			<div
				v-for="card in group.cards"
				:key="card.id"
				class="itemw"
				:data-card-id="card.id"
			>
				<button
					type="button"
					class="item"
					:class="{ active: card.id === selectedId, done: isDone(card) }"
					@click="$emit('select', card.id)"
				>
					<div class="row">
						<span class="tag" :class="'t-' + card.kind">{{
							kindLabel(card.kind)
						}}</span>
						<span
							v-if="priorityLabel(card)"
							class="prio"
							:class="'p-' + card.priority"
							>{{ priorityLabel(card) }}</span
						>
						<span v-if="group.pinned || group.flat" class="k">{{
							groupLabel(card)
						}}</span>
						<span v-if="card.state === 'deferred'" class="k">{{
							$t('decisions.queue.deferred')
						}}</span>
						<span v-if="card.updated_ms" class="upd">{{
							$t('decisions.queue.updated')
						}}</span>
						<span v-if="card.reopened" class="unpicked">{{
							$t('decisions.reopened.badge')
						}}</span>
						<span v-if="card.unpicked" class="unpicked">{{
							$t('decisions.unpicked')
						}}</span>
						<span
							v-if="card.blocking && !isDone(card) && !card.session_gone"
							class="block"
							:title="$t('decisions.queue.agentWaiting')"
						></span>
					</div>
					<span class="t">{{ card.title }}</span>
					<div
						v-if="pendingMap[card.id]"
						class="item-pending"
						data-queue-pending
					>
						<span>{{
							$t('decisions.pending.sendingIn', {
								seconds: pendingMap[card.id].remainingSeconds,
							})
						}}</span>
						<button
							type="button"
							class="item-pending-undo"
							data-queue-undo
							@click.stop="$emit('undo', card.id)"
						>
							{{ $t('decisions.pending.undo') }}
						</button>
					</div>
				</button>
				<span v-if="!isDone(card) && !pendingMap[card.id]" class="move">
					<button
						type="button"
						data-move="top"
						:aria-label="$t('decisions.queue.moveTop')"
						:title="$t('decisions.queue.moveTop')"
						@click.stop="$emit('move', card.id, 'top')"
					>
						⇡
					</button>
					<button
						type="button"
						data-move="bottom"
						:aria-label="$t('decisions.queue.moveBottom')"
						:title="$t('decisions.queue.moveBottom')"
						@click.stop="$emit('move', card.id, 'bottom')"
					>
						⇣
					</button>
					<button
						v-if="card.manual_rank != null"
						type="button"
						data-move="auto"
						:aria-label="$t('decisions.queue.moveReset')"
						:title="$t('decisions.queue.moveReset')"
						@click.stop="$emit('move', card.id, 'auto')"
					>
						↺
					</button>
				</span>
				<button
					v-if="!isDone(card) && !pendingMap[card.id]"
					type="button"
					class="close"
					:aria-label="$t('decisions.queue.closeCard')"
					:title="$t('decisions.queue.closeCard')"
					@click.stop="$emit('dismiss', card.id)"
				>
					×
				</button>
			</div>
		</template>
		<template v-if="withdrawn.length > 0">
			<button
				type="button"
				class="wd-head group"
				:aria-expanded="withdrawnOpen"
				data-withdrawn-toggle
				@click="withdrawnOpen = !withdrawnOpen"
			>
				{{ withdrawnOpen ? '▾' : '▸' }}
				{{ $t('decisions.queue.withdrawn') }} · {{ withdrawn.length }}
			</button>
			<template v-if="withdrawnOpen">
				<button
					v-for="card in withdrawn"
					:key="card.id"
					type="button"
					class="item done wd"
					:class="{ active: card.id === selectedId }"
					data-withdrawn-item
					:title="card.withdrawn?.reason"
					@click="$emit('select', card.id)"
				>
					<span class="t">{{ card.title }}</span>
					<span class="wd-reason">{{ card.withdrawn?.reason }}</span>
				</button>
			</template>
		</template>
	</nav>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { kindLabel, priorityLabel } from '../format';
	import type { PendingDecisionPayload, PendingEntry } from '../pendingSend';
	import {
		emptyFilter,
		filterActive,
		groupLabel,
		isPending,
		type FilterOptions,
		type QueueFilter,
		type QueueGroup,
		type QueueProgress,
	} from '../queue';
	import {
		DEFAULT_SORT,
		SORT_KEYS,
		naturalDir,
		type QueueSort,
		type SortKey,
	} from '../sort';
	import { IDLE_BULK_CHECK, type BulkCheckState } from '../staleCheck';
	import type { CardView } from '../types';

	export default defineComponent({
		name: 'QueueList',
		props: {
			groups: { type: Array as PropType<QueueGroup[]>, required: true },
			selectedId: { type: String as PropType<string | null>, default: null },
			progress: { type: Object as PropType<QueueProgress>, required: true },
			query: { type: String, default: '' },
			clearIds: { type: Array as PropType<string[]>, default: () => [] },
			withdrawn: { type: Array as PropType<CardView[]>, default: () => [] },
			filter: {
				type: Object as PropType<QueueFilter>,
				default: () => emptyFilter(),
			},
			sort: {
				type: Object as PropType<QueueSort>,
				default: () => DEFAULT_SORT,
			},
			filterOptions: {
				type: Object as PropType<FilterOptions | null>,
				default: null,
			},
			pendingMap: {
				type: Object as PropType<
					Record<string, PendingEntry<PendingDecisionPayload>>
				>,
				default: () => ({}),
			},
			staleCount: { type: Number, default: 0 },
			bulkCheck: {
				type: Object as PropType<BulkCheckState>,
				default: () => IDLE_BULK_CHECK,
			},
		},
		emits: [
			'select',
			'dismiss',
			'move',
			'update:query',
			'update:filter',
			'update:sort',
			'clear-all',
			'confirming',
			'undo',
			'bulk-still-relevant',
		],
		data() {
			return {
				confirmingClear: false,
				pendingClear: [] as string[],
				withdrawnOpen: true,
				sortKeys: SORT_KEYS,
			};
		},
		computed: {
			showHeaderRow(): boolean {
				return (
					(this.clearIds.length > 0 && !this.confirmingClear) ||
					this.staleCount > 0 ||
					this.bulkCheck.status !== 'idle'
				);
			},
			bulkStillRelevantLabel(): string {
				if (this.bulkCheck.status === 'running') {
					return this.$t('decisions.queue.bulkStillRelevantProgress', {
						done: this.bulkCheck.completed,
						total: this.bulkCheck.total,
					});
				}
				return this.$t('decisions.queue.bulkStillRelevant', {
					n: this.staleCount,
				});
			},
			bulkStillRelevantDoneLabel(): string {
				if (this.bulkCheck.failed > 0) {
					return this.$t('decisions.queue.bulkStillRelevantPartial', {
						succeeded: this.bulkCheck.succeeded,
						failed: this.bulkCheck.failed,
					});
				}
				return this.$t('decisions.queue.bulkStillRelevantDone', {
					n: this.bulkCheck.succeeded,
				});
			},
			filtering(): boolean {
				return filterActive(this.filter);
			},
			dimensions() {
				const options = this.filterOptions;
				return options
					? ([
							{ key: 'kinds', options: options.kinds },
							{ key: 'priorities', options: options.priorities },
							{ key: 'groups', options: options.groups },
						] as const)
					: [];
			},
			hasFilterOptions(): boolean {
				return this.dimensions.some((dim) => dim.options.length > 0);
			},
		},
		watch: {
			clearIds(ids: string[]) {
				if (ids.length === 0) this.closeConfirm();
			},
		},
		methods: {
			openConfirm() {
				this.pendingClear = [...this.clearIds];
				this.confirmingClear = true;
				this.$emit('confirming', true);
				void this.$nextTick(() => {
					(this.$refs.cancelClear as HTMLButtonElement | undefined)?.focus();
				});
			},
			onConfirmFocusOut(event: FocusEvent) {
				const box = event.currentTarget as HTMLElement;
				if (!box.contains(event.relatedTarget as Node | null)) {
					this.closeConfirm();
				}
			},
			closeConfirm() {
				if (!this.confirmingClear) return;
				this.confirmingClear = false;
				this.$emit('confirming', false);
			},
			confirmClear() {
				const ids = this.pendingClear;
				this.closeConfirm();
				this.$emit('clear-all', ids);
			},
			kindLabel,
			priorityLabel,
			groupLabel,
			emptyFilter,
			toggle(dim: keyof QueueFilter, value: string) {
				const current = this.filter[dim];
				this.$emit('update:filter', {
					...this.filter,
					[dim]: current.includes(value)
						? current.filter((v) => v !== value)
						: [...current, value],
				});
			},
			onSortKey(event: Event) {
				const key = (event.target as HTMLSelectElement).value as SortKey;
				this.$emit('update:sort', { key, dir: naturalDir(key) });
			},
			toggleSortDir() {
				this.$emit('update:sort', {
					key: this.sort.key,
					dir: this.sort.dir === 'asc' ? 'desc' : 'asc',
				});
			},
			onInput(event: Event) {
				this.$emit('update:query', (event.target as HTMLInputElement).value);
			},
			clearQuery(event: KeyboardEvent) {
				if (!this.query || event.isComposing) return;
				event.preventDefault();
				this.$emit('update:query', '');
			},
			isDone(card: CardView): boolean {
				return !isPending(card);
			},
		},
	});
</script>
