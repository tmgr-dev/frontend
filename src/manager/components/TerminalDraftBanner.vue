<template>
	<div
		class="tdraft"
		role="region"
		:aria-label="$t('manager.terminalDraft.label')"
	>
		<div class="tdraft-head">
			<span class="tdraft-title">{{ $t('manager.terminalDraft.label') }}</span>
			<span v-if="warningText" class="tdraft-warn">{{ warningText }}</span>
			<div class="tdraft-actions">
				<button
					v-if="local"
					type="button"
					class="btn sm pri"
					:disabled="busy || blocked"
					@click="$emit('submit')"
				>
					{{ $t('manager.terminalDraft.send') }}
				</button>
				<button
					type="button"
					class="btn sm"
					:disabled="busy"
					@click="$emit('pull')"
				>
					{{
						canAutoClear
							? $t('manager.terminalDraft.moveHere')
							: $t('manager.terminalDraft.copyToInput')
					}}
				</button>
			</div>
		</div>
		<p class="tdraft-preview" :title="draft.text">{{ preview }}</p>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { TerminalDraft } from '../types';
	import { truncate } from './viewHelpers';

	export default defineComponent({
		name: 'TerminalDraftBanner',
		props: {
			draft: { type: Object as PropType<TerminalDraft>, required: true },
			state: { type: String, default: '' },
			local: { type: Boolean, default: false },
			busy: { type: Boolean, default: false },
		},
		emits: ['submit', 'pull'],
		computed: {
			working(): boolean {
				return this.state === 'working';
			},
			blocked(): boolean {
				return this.state === 'blocked';
			},
			knownIdle(): boolean {
				return this.state === 'waiting' || this.state === 'idle';
			},
			canAutoClear(): boolean {
				return (
					this.local === true &&
					this.draft.clearable === true &&
					!this.draft.truncated &&
					this.knownIdle
				);
			},
			preview(): string {
				const oneLine = this.draft.text.replace(/\s+/g, ' ').trim();
				return truncate(oneLine, 140);
			},
			warningText(): string {
				if (!this.local) return this.$t('manager.terminalDraft.warnRemote');
				if (this.blocked) return this.$t('manager.terminalDraft.warnBlocked');
				if (this.working) return this.$t('manager.terminalDraft.warnWorking');
				if (this.draft.truncated)
					return this.$t('manager.terminalDraft.warnTruncated');
				if (this.draft.clearable !== true || !this.knownIdle)
					return this.$t('manager.terminalDraft.warnManualClear');
				return '';
			},
		},
	});
</script>
