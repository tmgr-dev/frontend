<template>
	<div class="vs-stack">
		<p v-if="error" class="vs-error" role="alert">{{ error }}</p>
		<div class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sy.talk.sendLabel') }}</span>
			<VoiceSegmented
				:model-value="sttSettings.settings.sendMode"
				:options="sendOptions"
				:label="$t('manager.voice.sy.talk.sendLabel')"
				@update:model-value="setSendMode"
			/>
			<small>{{
				sttSettings.settings.sendMode === 'auto'
					? $t('manager.voice.sy.talk.sendHintAuto')
					: $t('manager.voice.sy.talk.sendHintConfirm')
			}}</small>
		</div>
		<label class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sy.talk.delayLabel') }}</span>
			<select
				class="vt-confirm-delay"
				:value="String(talkV4.settings.confirmDelayMs)"
				@change="onDelay"
			>
				<option value="0">
					{{ $t('manager.voice.sy.talk.delayDefault') }}
				</option>
				<option :value="String(delayOff)">
					{{ $t('manager.voice.sy.talk.delayOff') }}
				</option>
				<option v-for="ms in delayPresets" :key="ms" :value="String(ms)">
					{{ $t('manager.talkV4.confirmDelaySeconds', { seconds: ms / 1000 }) }}
				</option>
			</select>
			<small>{{ $t('manager.voice.sy.talk.delayHint') }}</small>
		</label>
		<div class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sy.talk.pttLabel') }}</span>
			<VoiceSegmented
				:model-value="sttSettings.settings.pttHotkey"
				:options="pttOptions"
				:label="$t('manager.voice.sy.talk.pttLabel')"
				@update:model-value="setPtt"
			/>
			<small>{{ $t('manager.voice.sy.talk.pttHint') }}</small>
		</div>
		<div class="vs-grp">{{ $t('manager.voice.sy.talk.asleepGroup') }}</div>
		<VoiceSwitch
			class="vt-rescue"
			:model-value="talkV4.settings.standbyRescue"
			:label="$t('manager.voice.sy.talk.rescueLabel')"
			:hint="$t('manager.voice.sy.talk.rescueHint')"
			@change="setTalkFlag('standbyRescue', $event)"
		/>
		<VoiceSwitch
			class="vt-thud"
			:model-value="talkV4.settings.standbyThud"
			:label="$t('manager.voice.sy.talk.thudLabel')"
			:hint="$t('manager.voice.sy.talk.thudHint')"
			@change="setTalkFlag('standbyThud', $event)"
		/>
		<div class="vs-grp">{{ $t('manager.voice.sy.talk.listenGroup') }}</div>
		<VoiceSwitch
			class="vt-barge"
			:model-value="talkV4.settings.bargeIn"
			:label="$t('manager.voice.sy.talk.bargeLabel')"
			:hint="$t('manager.voice.sy.talk.bargeHint')"
			@change="setTalkFlag('bargeIn', $event)"
		/>
		<div class="vs-grp">{{ $t('manager.voice.sy.talk.walkGroup') }}</div>
		<label class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sy.talk.walkLabel') }}</span>
			<span class="vs-row2">
				<input
					class="vt-walk-idle vs-num"
					type="number"
					min="5"
					max="30"
					step="1"
					:value="talkV4.settings.walkIdleMinutes"
					:aria-label="$t('manager.voice.sy.talk.walkAria')"
					@change="onWalkIdle"
				/>
				<small>{{ $t('manager.voice.sy.talk.walkUnit') }}</small>
			</span>
			<small>{{ $t('manager.voice.sy.talk.walkHint') }}</small>
		</label>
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
	import { sttSettings, type PttHotkey, type SendMode } from '../stt/talkMode';
	import VoiceSegmented from './VoiceSegmented.vue';
	import VoiceSwitch from './VoiceSwitch.vue';

	export default defineComponent({
		name: 'VoiceTalkSection',
		components: { VoiceSegmented, VoiceSwitch },
		data() {
			return {
				sttSettings,
				talkV4,
				error: '',
				delayOff: CONFIRM_DELAY_OFF,
				delayPresets: CONFIRM_DELAY_PRESETS_MS,
			};
		},
		computed: {
			sendOptions(): Array<{ value: string; label: string }> {
				return [
					{
						value: 'explicit',
						label: this.$t('manager.voice.sy.talk.sendConfirm'),
					},
					{ value: 'auto', label: this.$t('manager.voice.sy.talk.sendAuto') },
				];
			},
			pttOptions(): Array<{ value: string; label: string }> {
				return [
					{ value: 'Alt+Space', label: 'Alt + Space' },
					{ value: 'Ctrl+Shift+Space', label: 'Ctrl + Shift + Space' },
					{ value: 'F9', label: 'F9' },
				];
			},
		},
		methods: {
			setTalkFlag(
				key: 'standbyRescue' | 'standbyThud' | 'bargeIn',
				on: boolean,
			) {
				talkV4.update({ [key]: on } as Partial<TalkV4Settings>);
			},
			async patchStt(partial: Parameters<typeof sttSettings.patch>[0]) {
				this.error = '';
				const ok = await sttSettings.patch(partial);
				if (!ok) this.error = sttSettings.saveError ?? '';
				return ok;
			},
			setSendMode(value: string) {
				void this.patchStt({ sendMode: value as SendMode });
			},
			setPtt(value: string) {
				void this.patchStt({ pttHotkey: value as PttHotkey });
			},
			onDelay(event: Event) {
				talkV4.update({
					confirmDelayMs: Number((event.target as HTMLSelectElement).value),
				});
			},
			onWalkIdle(event: Event) {
				const input = event.target as HTMLInputElement;
				talkV4.update({ walkIdleMinutes: Number(input.value) });
				input.value = String(talkV4.settings.walkIdleMinutes);
			},
		},
	});
</script>
