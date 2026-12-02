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
				:aria-selected="t === tab"
				:class="{ on: t === tab }"
				@click="$emit('tab', t)"
			>
				{{ $t(`manager.panel.tabs.${t}`) }}
				<span v-if="t === 'artifacts' && artifactBadge > 0" class="tab-badge">{{
					artifactBadge
				}}</span>
			</button>
		</div>
		<div class="dbody" role="tabpanel">
			<SessionTab v-if="tab === 'session'" :info="info" :messages="messages" />
			<ArtifactsTab
				v-else-if="tab === 'artifacts'"
				:items="artifacts"
				:loading="artifactsLoading"
				:error="artifactsError"
				:has-room="!!info"
				@open="$emit('open-artifact', $event)"
				@create="$emit('create-artifact')"
				@refresh="$emit('refresh-artifacts')"
			/>
			<HierarchyTab
				v-else-if="tab === 'hierarchy'"
				:rooms="rooms"
				:machines="machines"
				:active-key="activeKey"
				@select="$emit('select', $event)"
			/>
			<AuditTab
				v-else-if="tab === 'audit'"
				:entries="audit"
				:error="auditError"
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
	import type {
		ArtifactSummary,
		AuditEntry,
		ChatMessage,
		ManagerMachine,
		RoomInfo,
		TrustState,
	} from '../types';
	import ArtifactsTab from './ArtifactsTab.vue';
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
		'encryption',
		'voice',
	];

	export default defineComponent({
		name: 'ManagerDetailPanel',
		components: {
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
			activeKey: { type: String, default: null },
			messages: { type: Array as PropType<ChatMessage[]>, default: () => [] },
			audit: { type: Array as PropType<AuditEntry[]>, default: () => [] },
			auditError: { type: String, default: '' },
			trust: { type: Object as PropType<TrustState | null>, default: null },
			artifacts: {
				type: Array as PropType<ArtifactSummary[]>,
				default: () => [],
			},
			artifactsLoading: { type: Boolean, default: false },
			artifactsError: { type: String, default: '' },
		},
		emits: [
			'tab',
			'select',
			'devices',
			'open-artifact',
			'create-artifact',
			'refresh-artifacts',
		],
		computed: {
			artifactBadge(): number {
				return this.artifacts.length || this.info?.artifact_count || 0;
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
