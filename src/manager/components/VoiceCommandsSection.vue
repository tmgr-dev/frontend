<template>
	<div class="vs-stack">
		<p v-if="error" class="vs-error" role="alert">{{ error }}</p>
		<small class="vs-hint">{{ $t('manager.voice.sy.cmd.intro') }}</small>
		<label class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sy.cmd.wake') }}</span>
			<input
				v-model="draft.wakePhrases"
				class="vt-stt-wake"
				type="text"
				:placeholder="$t('manager.voice.sttWakePhrasesPlaceholder')"
				@blur="commit('wakePhrases')"
				@keydown.enter="commit('wakePhrases')"
			/>
		</label>
		<label class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sy.cmd.sleep') }}</span>
			<input
				v-model="draft.sleepPhrases"
				class="vt-stt-sleep"
				type="text"
				:placeholder="$t('manager.voice.sttSleepPhrasesPlaceholder')"
				@blur="commit('sleepPhrases')"
				@keydown.enter="commit('sleepPhrases')"
			/>
		</label>
		<label class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sy.cmd.send') }}</span>
			<input
				v-model="draft.sendPhrases"
				class="vt-stt-send-phrases"
				type="text"
				:placeholder="$t('manager.voice.sttSendPhrasesPlaceholder')"
				@blur="commit('sendPhrases')"
				@keydown.enter="commit('sendPhrases')"
			/>
		</label>
		<VoiceSwitch
			class="vt-stt-bg-focus"
			:model-value="sttSettings.settings.allowBackgroundFocus"
			:label="$t('manager.voice.sy.cmd.backgroundLabel')"
			:hint="$t('manager.voice.sy.cmd.backgroundHint')"
			@change="onBackgroundFocus"
		/>
		<label v-if="sttSettings.settings.allowBackgroundFocus" class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sy.cmd.focus') }}</span>
			<input
				v-model="draft.focusPhrases"
				class="vt-stt-focus-phrases"
				type="text"
				:placeholder="$t('manager.voice.sttFocusPhrasesPlaceholder')"
				@blur="commit('focusPhrases')"
				@keydown.enter="commit('focusPhrases')"
			/>
		</label>
		<details class="vs-more">
			<summary>{{ $t('manager.voice.sy.cmd.builtin') }}</summary>
			<small class="vt-stt-wake-hint">{{
				$t('manager.voice.sttWakeSleepHint')
			}}</small>
		</details>
		<VoiceCommandTest />
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import {
		sttSettings,
		type SttSettings,
		type SttSettingsPatch,
	} from '../stt/talkMode';
	import VoiceCommandTest from './VoiceCommandTest.vue';
	import VoiceSwitch from './VoiceSwitch.vue';

	type PhraseKey =
		'wakePhrases' | 'sleepPhrases' | 'sendPhrases' | 'focusPhrases';

	const PHRASE_KEYS: PhraseKey[] = [
		'wakePhrases',
		'sleepPhrases',
		'sendPhrases',
		'focusPhrases',
	];

	export default defineComponent({
		name: 'VoiceCommandsSection',
		components: { VoiceCommandTest, VoiceSwitch },
		data() {
			return {
				sttSettings,
				error: '',
				draft: {
					wakePhrases: sttSettings.settings.wakePhrases,
					sleepPhrases: sttSettings.settings.sleepPhrases,
					sendPhrases: sttSettings.settings.sendPhrases,
					focusPhrases: sttSettings.settings.focusPhrases,
				},
			};
		},
		watch: {
			'sttSettings.settings'(next: SttSettings, prev: SttSettings) {
				for (const key of PHRASE_KEYS) {
					if (this.draft[key] === prev[key]) this.draft[key] = next[key];
				}
			},
		},
		beforeUnmount() {
			for (const key of PHRASE_KEYS) void this.commit(key);
		},
		methods: {
			async commit(key: PhraseKey) {
				if (this.draft[key] === sttSettings.settings[key]) return;
				this.error = '';
				const partial: SttSettingsPatch = { [key]: this.draft[key] };
				const ok = await sttSettings.patch(partial);
				if (ok) return;
				this.draft[key] = sttSettings.settings[key];
				this.error = sttSettings.saveError ?? '';
			},
			async onBackgroundFocus(on: boolean, el: HTMLInputElement) {
				this.error = '';
				const ok = await sttSettings.patch({ allowBackgroundFocus: on });
				if (ok) return;
				el.checked = sttSettings.settings.allowBackgroundFocus;
				this.error = sttSettings.saveError ?? '';
			},
		},
	});
</script>
