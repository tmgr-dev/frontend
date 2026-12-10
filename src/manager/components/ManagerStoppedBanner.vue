<template>
	<div
		class="mgr-banner mgr-stopped-banner"
		role="status"
		:aria-label="$t('manager.startManager.label')"
	>
		<div class="mgr-stopped-head">
			<div class="mgr-stopped-title">
				{{ $t('manager.startManager.title', { machine: machineLabel }) }}
			</div>
			<div class="mgr-stopped-hint">
				{{
					local
						? $t('manager.startManager.localHint')
						: $t('manager.startManager.remoteHint')
				}}
			</div>
		</div>
		<div class="mgr-stopped-controls">
			<div
				v-if="local && !agentsLoaded"
				class="mgr-stopped-empty"
			>
				{{ $t('manager.startManager.checkingAgents') }}
			</div>
			<div
				v-else-if="visibleAgents.length > 0"
				class="mgr-stopped-agents"
				role="radiogroup"
				:aria-label="$t('manager.startManager.agentLabel')"
			>
				<button
					v-for="opt in visibleAgents"
					:key="opt.id"
					type="button"
					role="radio"
					:aria-checked="selectedAgent === opt.id"
					:class="['mgr-stopped-chip', { on: selectedAgent === opt.id }]"
					:disabled="busy"
					@click="pickAgent(opt.id)"
				>
					{{ opt.label }}
				</button>
			</div>
			<div v-else class="mgr-stopped-empty">
				{{ $t('manager.startManager.noAgentsInstalled') }}
			</div>
			<label class="mgr-stopped-top">
				<input
					type="checkbox"
					:checked="top"
					:disabled="busy"
					@change="
						$emit(
							'update:top',
							($event.target as HTMLInputElement).checked,
						)
					"
				/>
				<span>{{ $t('manager.startManager.topToggle') }}</span>
			</label>
			<div class="mgr-stopped-actions">
				<button
					v-if="local"
					type="button"
					class="btn sm pri"
					:disabled="busy || !agentsLoaded || visibleAgents.length === 0"
					@click="$emit('start', { agent: selectedAgent, top })"
				>
					{{
						busy
							? $t('manager.startManager.starting')
							: $t('manager.startManager.startButton')
					}}
				</button>
				<template v-else>
					<code class="mgr-stopped-cmd">{{ command }}</code>
					<button
						type="button"
						class="btn sm pri"
						@click="$emit('copy-command', command)"
					>
						{{
							copied
								? $t('manager.startManager.copied')
								: $t('manager.startManager.copyCommand')
						}}
					</button>
				</template>
			</div>
		</div>
		<div v-if="error" class="mgr-stopped-error" role="alert">
			{{ error }}
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { buildManagerStartCommand } from '../delivery';
	import type { ManagerAgentId, ManagerAgentOption } from '../types';

	const REMOTE_AGENTS: ManagerAgentOption[] = [
		{ id: 'claude-code', label: 'Claude Code', installed: true },
		{ id: 'codex', label: 'Codex', installed: true },
		{ id: 'agy', label: 'Antigravity', installed: true },
	];

	export default defineComponent({
		name: 'ManagerStoppedBanner',
		props: {
			machineLabel: { type: String, required: true },
			local: { type: Boolean, default: false },
			agents: {
				type: Array as PropType<ManagerAgentOption[]>,
				default: () => [],
			},
			agentsLoaded: { type: Boolean, default: true },
			agent: {
				type: String as PropType<ManagerAgentId>,
				default: 'claude-code',
			},
			top: { type: Boolean, default: false },
			busy: { type: Boolean, default: false },
			error: { type: String, default: '' },
			copied: { type: Boolean, default: false },
		},
		emits: ['update:agent', 'update:top', 'start', 'copy-command'],
		computed: {
			visibleAgents(): ManagerAgentOption[] {
				if (!this.local) return REMOTE_AGENTS;
				if (!this.agentsLoaded) return [];
				return this.agents.filter((a) => a.installed);
			},
			selectedAgent(): ManagerAgentId {
				const list = this.visibleAgents;
				if (list.some((a) => a.id === this.agent)) return this.agent;
				return list[0]?.id ?? 'claude-code';
			},
			command(): string {
				return buildManagerStartCommand(this.selectedAgent, this.top);
			},
		},
		methods: {
			pickAgent(id: ManagerAgentId) {
				this.$emit('update:agent', id);
			},
		},
	});
</script>
