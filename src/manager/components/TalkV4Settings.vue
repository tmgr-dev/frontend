<template>
	<div class="tv4">
		<h5>{{ $t('manager.talkV4.title') }}</h5>
		<label class="vt-row">
			<input
				class="tv4-self-correction"
				type="checkbox"
				:checked="talkV4.settings.selfCorrection"
				@change="onToggle('selfCorrection', $event)"
			/>
			<span>{{ $t('manager.talkV4.selfCorrection') }}</span>
		</label>
		<label class="vt-row">
			<input
				class="tv4-smart-format"
				type="checkbox"
				:checked="talkV4.settings.smartFormat"
				@change="onToggle('smartFormat', $event)"
			/>
			<span>{{ $t('manager.talkV4.smartFormat') }}</span>
		</label>
		<label class="vt-row tv4-dict-row">
			<span>{{ $t('manager.talkV4.dictionary') }}</span>
			<textarea
				class="tv4-dictionary"
				rows="4"
				spellcheck="false"
				:value="talkV4.settings.dictionary"
				:placeholder="$t('manager.talkV4.dictionaryPlaceholder')"
				@input="onDictionary"
			></textarea>
		</label>
		<p class="hint">{{ $t('manager.talkV4.dictionaryHint') }}</p>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { talkV4, type TalkV4Settings } from '../stt/talkV4Settings';

	export default defineComponent({
		name: 'TalkV4Settings',
		setup() {
			const onToggle = (
				key: 'selfCorrection' | 'smartFormat',
				event: Event,
			): void => {
				talkV4.update({
					[key]: (event.target as HTMLInputElement).checked,
				} as Partial<TalkV4Settings>);
			};
			const onDictionary = (event: Event): void => {
				talkV4.update({
					dictionary: (event.target as HTMLTextAreaElement).value,
				});
			};
			return { talkV4, onToggle, onDictionary };
		},
	});
</script>

<style scoped>
	.tv4 {
		margin-top: 12px;
	}
	.tv4-dict-row {
		align-items: flex-start;
		flex-direction: column;
	}
	.tv4-dictionary {
		width: 100%;
		font-family: var(--mono, ui-monospace, monospace);
		font-size: 12px;
	}
</style>
