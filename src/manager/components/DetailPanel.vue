<template>
	<aside class="det">
		<div
			ref="tabs"
			class="tabs"
			:class="{ 'fade-l': fadeLeft, 'fade-r': fadeRight }"
			role="tablist"
			data-tauri-drag-region
			@scroll.passive="updateFade"
		>
			<button
				v-for="t in TABS"
				:key="t"
				type="button"
				role="tab"
				:disabled="artifactBusy && t !== tab"
				:aria-selected="t === tab"
				:class="{ on: t === tab }"
				@click="$emit('tab', t)"
			>
				{{ $t(`manager.panel.tabs.${t}`) }}
				<span v-if="t === 'artifacts' && artifactBadge > 0" class="tab-badge">{{
					artifactBadge
				}}</span>
				<span
					v-else-if="t === 'alarms' && activeAlarmBadge > 0"
					class="tab-badge"
					>{{ activeAlarmBadge }}</span
				>
			</button>
		</div>
		<div
			:class="['dbody', { 'dbody-artifacts': tab === 'artifacts' }]"
			role="tabpanel"
		>
			<SessionTab
				v-if="tab === 'session'"
				:info="info"
				:messages="messages"
				:quota="quota"
			/>
			<ArtifactsTab
				v-else-if="tab === 'artifacts'"
				:room="info?.room"
				:items="artifacts"
				:loading="artifactsLoading"
				:error="artifactsError"
				:has-room="!!info"
				:selected-name="artifactName"
				:selected-version="artifactVersion"
				:view-mode="artifactViewMode"
				:refresh-token="artifactRefreshToken"
				:pending-replies="pendingReplies"
				@select="$emit('open-artifact', $event)"
				@list="$emit('list-artifacts')"
				@create="$emit('create-artifact')"
				@expand="$emit('expand-artifact', $event)"
				@refresh="$emit('refresh-artifacts')"
				@saved="$emit('artifact-saved', $event)"
				@quote="$emit('artifact-quote', $event)"
				@add-pending-reply="$emit('add-pending-reply', $event)"
				@send-immediate-reply="$emit('send-immediate-reply', $event)"
				@copy="$emit('copy', $event)"
				@state-change="$emit('artifact-state', $event)"
				@busy-change="$emit('artifact-busy', $event)"
			/>
			<HierarchyTab
				v-else-if="tab === 'hierarchy'"
				:rooms="rooms"
				:machines="machines"
				:info="info"
				:active-key="activeKey"
				@select="$emit('select', $event)"
			/>
			<AuditTab
				v-else-if="tab === 'audit'"
				:entries="audit"
				:error="auditError"
				:loading="auditLoading"
				@refresh="$emit('refresh-audit')"
			/>
			<AlarmsTab
				v-else-if="tab === 'alarms'"
				:alarms="alarms"
				:rooms="rooms"
				:loading="alarmsLoading"
				:error="alarmsError"
				@refresh="$emit('refresh-alarms')"
				@delete="$emit('delete-alarm', $event)"
				@clear-all="$emit('clear-alarms')"
				@select="$emit('select', $event)"
			/>
			<EncryptionTab
				v-else-if="tab === 'encryption'"
				:self-fp="trust?.self_fp ?? ''"
				:devices="trust?.devices ?? []"
				@devices="$emit('devices')"
			/>
			<VoiceTab v-else />
		</div>
	</aside>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { AlarmHistoryEntry } from '../alarmHistory';
	import type { PendingReply } from '../pendingReplies';
	import type { ProviderQuotaSummary } from '../providerLimits';
	import type {
		ArtifactSummary,
		AuditEntry,
		ChatMessage,
		ManagerMachine,
		RoomInfo,
		TrustState,
	} from '../types';
	import AlarmsTab from './AlarmsTab.vue';
	import ArtifactsTab, { type ArtifactsTabViewMode } from './ArtifactsTab.vue';
	import AuditTab from './AuditTab.vue';
	import EncryptionTab from './EncryptionTab.vue';
	import HierarchyTab from './HierarchyTab.vue';
	import SessionTab from './SessionTab.vue';
	import VoiceTab from './VoiceTab.vue';

	const TABS = [
		'session',
		'artifacts',
		'hierarchy',
		'audit',
		'alarms',
		'encryption',
		'voice',
	];

	export default defineComponent({
		name: 'ManagerDetailPanel',
		components: {
			AlarmsTab,
			ArtifactsTab,
			AuditTab,
			EncryptionTab,
			HierarchyTab,
			SessionTab,
			VoiceTab,
		},
		props: {
			tab: { type: String, required: true },
			rooms: { type: Array as PropType<RoomInfo[]>, required: true },
			machines: {
				type: Array as PropType<ManagerMachine[]>,
				default: () => [],
			},
			info: { type: Object as PropType<RoomInfo>, default: undefined },
			quota: {
				type: Object as PropType<ProviderQuotaSummary | null>,
				default: null,
			},
			activeKey: { type: String, default: null },
			messages: { type: Array as PropType<ChatMessage[]>, default: () => [] },
			audit: { type: Array as PropType<AuditEntry[]>, default: () => [] },
			auditLoading: { type: Boolean, default: false },
			auditError: { type: String, default: '' },
			alarms: {
				type: Array as PropType<AlarmHistoryEntry[]>,
				default: () => [],
			},
			alarmsLoading: { type: Boolean, default: false },
			alarmsError: { type: String, default: '' },
			trust: { type: Object as PropType<TrustState | null>, default: null },
			artifacts: {
				type: Array as PropType<ArtifactSummary[]>,
				default: () => [],
			},
			artifactsLoading: { type: Boolean, default: false },
			artifactsError: { type: String, default: '' },
			artifactName: { type: String, default: '' },
			artifactVersion: { type: Number, default: undefined },
			artifactViewMode: {
				type: String as PropType<ArtifactsTabViewMode>,
				default: 'viewer',
			},
			artifactRefreshToken: { type: Number, default: 0 },
			artifactBusy: { type: Boolean, default: false },
			pendingReplies: {
				type: Array as PropType<PendingReply[]>,
				default: () => [],
			},
		},
		emits: [
			'tab',
			'select',
			'devices',
			'open-artifact',
			'list-artifacts',
			'create-artifact',
			'expand-artifact',
			'refresh-artifacts',
			'refresh-audit',
			'artifact-saved',
			'artifact-quote',
			'add-pending-reply',
			'send-immediate-reply',
			'artifact-state',
			'artifact-busy',
			'refresh-alarms',
			'delete-alarm',
			'clear-alarms',
			'copy',
		],
		computed: {
			artifactBadge(): number {
				return this.artifacts.length || this.info?.artifact_count || 0;
			},
			activeAlarmBadge(): number {
				return this.alarms.filter((a) => a.status === 'active').length;
			},
		},
		data: () => ({
			TABS,
			fadeLeft: false,
			fadeRight: false,
			resizeObserver: null as ResizeObserver | null,
		}),
		watch: {
			tab() {
				void this.$nextTick(() => {
					this.revealTab();
					this.updateFade();
				});
			},
		},
		mounted() {
			this.revealTab();
			this.updateFade();
			const tabs = this.$refs.tabs as HTMLElement | undefined;
			if (tabs && typeof ResizeObserver !== 'undefined') {
				this.resizeObserver = new ResizeObserver(() => this.updateFade());
				this.resizeObserver.observe(tabs);
				for (const b of Array.from(tabs.children))
					this.resizeObserver.observe(b);
			}
		},
		beforeUnmount() {
			this.resizeObserver?.disconnect();
		},
		methods: {
			revealTab() {
				const tabs = this.$refs.tabs as HTMLElement | undefined;
				tabs
					?.querySelector<HTMLElement>('[aria-selected="true"]')
					?.scrollIntoView?.({ inline: 'nearest', block: 'nearest' });
			},
			updateFade() {
				const tabs = this.$refs.tabs as HTMLElement | undefined;
				if (!tabs) return;
				this.fadeLeft = tabs.scrollLeft > 1;
				this.fadeRight =
					tabs.scrollLeft + tabs.clientWidth < tabs.scrollWidth - 1;
			},
		},
	});
</script>
