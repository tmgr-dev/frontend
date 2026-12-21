<template>
	<div class="audit">
		<div class="audit-head">
			<p class="hint">{{ $t('manager.panel.auditHint') }}</p>
			<button
				type="button"
				class="audit-refresh"
				:disabled="loading"
				:aria-label="$t('manager.panel.auditRefresh')"
				@click="$emit('refresh')"
			>
				{{ $t('manager.panel.auditRefresh') }}
			</button>
		</div>
		<p v-if="error" class="mgr-error" role="alert">{{ error }}</p>
		<div
			v-for="(a, i) in entries"
			:key="`${a.ts_ms}-${a.action}-${i}`"
			class="ar"
		>
			<i class="mono" :title="fullTime(a.ts_ms)">{{ clock(a.ts_ms) }}</i>
			<div>
				<b class="mono">{{ a.action }}</b>
				<small v-if="metaLine(a)" class="audit-meta">{{ metaLine(a) }}</small>
				<small v-if="a.detail">{{ a.detail }}</small>
			</div>
			<span :class="{ ow: a.needs_approval }">{{
				a.needs_approval
					? $t('manager.panel.needsApproval')
					: $t('manager.panel.auto')
			}}</span>
		</div>
		<div v-if="!entries.length && !error" class="empty">
			<b>{{ $t('manager.panel.auditEmpty') }}</b>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { AuditEntry } from '../types';
	import { dayKey, formatClock } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerAuditTab',
		props: {
			entries: { type: Array as PropType<AuditEntry[]>, required: true },
			error: { type: String, default: '' },
			loading: { type: Boolean, default: false },
		},
		emits: ['refresh'],
		methods: {
			clock(tsMs: number): string {
				const time = formatClock(tsMs);
				if (dayKey(tsMs) === dayKey(Date.now())) return time;
				const day = new Date(tsMs).toLocaleDateString(undefined, {
					month: 'short',
					day: 'numeric',
				});
				return `${day}, ${time}`;
			},
			fullTime(tsMs: number): string {
				return new Date(tsMs).toLocaleString();
			},
			metaLine(entry: AuditEntry): string {
				const parts: string[] = [];
				if (entry.source) parts.push(entry.source);
				if (entry.actor) parts.push(entry.actor);
				if (
					entry.outcome &&
					entry.outcome !== 'ok' &&
					!entry.detail.includes(entry.outcome)
				) {
					parts.push(entry.outcome);
				}
				return parts.join(' \u00b7 ');
			},
		},
	});
</script>
