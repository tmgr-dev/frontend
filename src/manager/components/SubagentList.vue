<template>
	<div class="hb hsub-wrap">
		<div class="hl hsub-head">
			<span>{{ $t('manager.hierarchy.subagents') }}</span>
			<span
				v-if="totalCount"
				:class="['hsub-count', { muted: !active.length }]"
				>{{ active.length || totalCount }}</span
			>
		</div>
		<p v-if="loading && !totalCount" class="hint">
			{{ $t('manager.hierarchy.loading') }}
		</p>
		<template v-else-if="totalCount">
			<div v-if="active.length" class="hsub-list hsub-list-active">
				<div
					v-for="item in active"
					:key="item.node.id"
					class="hsub-item"
					:style="
						item.depth > 0 ? { marginLeft: `${item.depth * 14}px` } : undefined
					"
				>
					<button
						type="button"
						:class="[
							'hsub-row',
							`sub-${item.node.status}`,
							{
								expandable: !!item.node.last_summary,
								expanded: !!expandedIds[item.node.id],
							},
						]"
						@click="$emit('toggle-expand', item.node)"
					>
						<span
							:class="['hsub-dot', `sub-${item.node.status}`]"
							:title="statusLabel(item.node.status)"
						></span>
						<span class="hsub-role">{{ item.node.role }}</span>
						<span v-if="item.node.model" class="hsub-model">{{
							shortModel(item.node)
						}}</span>
						<span v-if="relativeTime(item.node)" class="hsub-time">{{
							relativeTime(item.node)
						}}</span>
					</button>
					<div
						v-if="item.node.last_summary && expandedIds[item.node.id]"
						class="hsub-summary"
					>
						{{ item.node.last_summary }}
					</div>
				</div>
			</div>
			<p v-else class="hint hsub-empty-active">
				{{ $t('manager.hierarchy.noActiveSubagents') }}
			</p>

			<div v-if="expired.length" class="hsub-expired">
				<button
					type="button"
					class="hsub-expired-toggle"
					:aria-expanded="showExpired"
					@click="$emit('toggle-expired')"
				>
					<span class="hsub-expired-caret" aria-hidden="true">{{
						showExpired ? '▾' : '▸'
					}}</span>
					<span>{{ $t('manager.hierarchy.expired') }}</span>
					<span class="hsub-expired-count">({{ expired.length }})</span>
				</button>
				<div v-if="showExpired" class="hsub-list hsub-list-expired">
					<div
						v-for="item in expired"
						:key="item.node.id"
						class="hsub-item"
						:style="
							item.depth > 0
								? { marginLeft: `${item.depth * 14}px` }
								: undefined
						"
					>
						<button
							type="button"
							:class="[
								'hsub-row',
								'is-expired',
								`sub-${item.node.status}`,
								{
									expandable: !!item.node.last_summary,
									expanded: !!expandedIds[item.node.id],
								},
							]"
							@click="$emit('toggle-expand', item.node)"
						>
							<span
								:class="['hsub-dot', `sub-${item.node.status}`]"
								:title="statusLabel(item.node.status)"
							></span>
							<span class="hsub-role">{{ item.node.role }}</span>
							<span v-if="item.node.model" class="hsub-model">{{
								shortModel(item.node)
							}}</span>
							<span v-if="relativeTime(item.node)" class="hsub-time">{{
								relativeTime(item.node)
							}}</span>
						</button>
						<div
							v-if="item.node.last_summary && expandedIds[item.node.id]"
							class="hsub-summary"
						>
							{{ item.node.last_summary }}
						</div>
					</div>
				</div>
			</div>
		</template>
		<p v-else class="hint">
			{{ $t('manager.hierarchy.noSubagents') }}
		</p>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { SubagentTreeNode } from '../hierarchy';
	import type { SubagentNode, SubagentStatus } from '../types';
	import { modelFamily } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerSubagentList',
		props: {
			active: {
				type: Array as PropType<SubagentTreeNode[]>,
				required: true,
			},
			expired: {
				type: Array as PropType<SubagentTreeNode[]>,
				required: true,
			},
			loading: {
				type: Boolean,
				default: false,
			},
			showExpired: {
				type: Boolean,
				default: false,
			},
			expandedIds: {
				type: Object as PropType<Record<string, boolean>>,
				required: true,
			},
			nowMs: {
				type: Number,
				required: true,
			},
		},
		emits: ['toggle-expand', 'toggle-expired'],
		computed: {
			totalCount(): number {
				return this.active.length + this.expired.length;
			},
		},
		methods: {
			shortModel(node: SubagentNode): string {
				return modelFamily(node.agent, node.model);
			},
			statusLabel(status: SubagentStatus): string {
				const map: Record<SubagentStatus, string> = {
					running: 'manager.hierarchy.statusRunning',
					idle: 'manager.hierarchy.statusIdle',
					done: 'manager.hierarchy.statusDone',
					error: 'manager.hierarchy.statusError',
				};
				return this.$t(map[status] ?? 'manager.hierarchy.statusIdle');
			},
			relativeTime(node: SubagentNode): string {
				const ts = node.last_step_ms ?? node.started_at_ms;
				if (!ts) return '';
				const diffSec = Math.max(0, Math.floor((this.nowMs - ts) / 1000));
				if (diffSec < 60) return `${diffSec}s`;
				const diffMin = Math.floor(diffSec / 60);
				if (diffMin < 60) return `${diffMin}m`;
				const diffHr = Math.floor(diffMin / 60);
				if (diffHr < 24) return `${diffHr}h`;
				return `${Math.floor(diffHr / 24)}d`;
			},
		},
	});
</script>
