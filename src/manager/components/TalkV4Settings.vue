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
		<label class="vt-row">
			<input
				class="tv4-quiet-whisper"
				type="checkbox"
				:checked="talkV4.settings.quietWhisper"
				@change="onToggle('quietWhisper', $event)"
			/>
			<span>{{ $t('manager.talkV4.quietWhisper') }}</span>
		</label>
		<label class="vt-row">
			<input
				class="tv4-barge-in"
				type="checkbox"
				:checked="talkV4.settings.bargeIn"
				@change="onToggle('bargeIn', $event)"
			/>
			<span>{{ $t('manager.talkV4.bargeIn') }}</span>
		</label>
		<p v-if="talkV4.settings.bargeIn" class="hint">
			{{ $t('manager.talkV4.bargeInHint') }}
		</p>
		<label class="vt-row">
			<input
				class="tv4-standby-rescue"
				type="checkbox"
				:checked="talkV4.settings.standbyRescue"
				@change="onToggle('standbyRescue', $event)"
			/>
			<span>{{ $t('manager.talkV4.standbyRescue') }}</span>
		</label>
		<label class="vt-row">
			<input
				class="tv4-standby-thud"
				type="checkbox"
				:checked="talkV4.settings.standbyThud"
				@change="onToggle('standbyThud', $event)"
			/>
			<span>{{ $t('manager.talkV4.standbyThud') }}</span>
		</label>
		<label class="vt-row">
			<span>{{ $t('manager.talkV4.walkIdleMinutes') }}</span>
			<input
				class="tv4-walk-idle"
				type="number"
				min="5"
				max="30"
				step="1"
				:value="talkV4.settings.walkIdleMinutes"
				@change="onWalkIdle"
			/>
		</label>
		<p class="hint">{{ $t('manager.talkV4.walkHint') }}</p>
		<label class="vt-row">
			<span>{{ $t('manager.talkV4.confirmDelay') }}</span>
			<select
				class="tv4-confirm-delay"
				:value="talkV4.settings.confirmDelayMs"
				@change="onConfirmDelay"
			>
				<option :value="0">
					{{ $t('manager.talkV4.confirmDelayDefault') }}
				</option>
				<option :value="delayOff">
					{{ $t('manager.talkV4.confirmDelayOff') }}
				</option>
				<option v-for="ms in delayPresets" :key="ms" :value="ms">
					{{ $t('manager.talkV4.confirmDelaySeconds', { seconds: ms / 1000 }) }}
				</option>
			</select>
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
	import {
		CONFIRM_DELAY_OFF,
		CONFIRM_DELAY_PRESETS_MS,
		talkV4,
		type TalkV4Settings,
	} from '../stt/talkV4Settings';

	type ToggleKey = {
		[K in keyof TalkV4Settings]: TalkV4Settings[K] extends boolean ? K : never;
	}[keyof TalkV4Settings];

	export default defineComponent({
		name: 'TalkV4Settings',
		setup() {
			const onToggle = (key: ToggleKey, event: Event): void => {
				talkV4.update({
					[key]: (event.target as HTMLInputElement).checked,
				} as Partial<TalkV4Settings>);
			};
			const onDictionary = (event: Event): void => {
				talkV4.update({
					dictionary: (event.target as HTMLTextAreaElement).value,
				});
			};
			const onWalkIdle = (event: Event): void => {
				talkV4.update({
					walkIdleMinutes: Number((event.target as HTMLInputElement).value),
				});
			};
			const onConfirmDelay = (event: Event): void => {
				talkV4.update({
					confirmDelayMs: Number((event.target as HTMLSelectElement).value),
				});
			};
			return {
				talkV4,
				onToggle,
				onDictionary,
				onWalkIdle,
				onConfirmDelay,
				delayPresets: CONFIRM_DELAY_PRESETS_MS,
				delayOff: CONFIRM_DELAY_OFF,
			};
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
