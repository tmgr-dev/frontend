<template>
	<div class="vct">
		<h5>{{ $t('manager.voiceTest.title') }}</h5>
		<p class="hint">{{ $t('manager.voiceTest.hint') }}</p>
		<form class="vt-row" @submit.prevent="run">
			<input
				v-model="phrase"
				class="vct-input"
				type="text"
				:placeholder="$t('manager.voiceTest.placeholder')"
				:aria-label="$t('manager.voiceTest.title')"
			/>
			<button type="submit" class="btn sm vct-run">
				{{ $t('manager.voiceTest.run') }}
			</button>
		</form>
		<p v-if="outcome" class="vct-result" role="status">
			<template v-if="outcome.matched">
				{{ $t('manager.voiceTest.matched') }}
				<code class="vct-kind">{{ outcome.kind }}</code>
				<code v-if="outcome.args" class="vct-args">{{ outcome.args }}</code>
			</template>
			<template v-else>
				{{ $t('manager.voiceTest.noMatch') }}
			</template>
		</p>
	</div>
</template>

<script lang="ts">
	import { defineComponent, ref } from 'vue';
	import { parseCustomPhrases, routeVoiceInput } from '../stt/commandRouter';
	import { sttSettings } from '../stt/talkMode';

	interface Outcome {
		matched: boolean;
		kind: string;
		args: string;
	}

	export default defineComponent({
		name: 'VoiceCommandTest',
		setup() {
			const phrase = ref('');
			const outcome = ref<Outcome | null>(null);
			const run = (): void => {
				if (!phrase.value.trim()) {
					outcome.value = null;
					return;
				}
				const { settings } = sttSettings;
				const cmd = routeVoiceInput(phrase.value, {
					rooms: [],
					techNormalize: settings.techNormalize,
					customSleepPhrases: parseCustomPhrases(settings.sleepPhrases),
					customSendPhrases: parseCustomPhrases(settings.sendPhrases),
				});
				const { kind, ...args } = cmd;
				outcome.value = {
					matched: kind !== 'dictate',
					kind,
					args: Object.keys(args).length ? JSON.stringify(args) : '',
				};
			};
			return { phrase, outcome, run };
		},
	});
</script>

<style scoped>
	.vct {
		margin-top: 12px;
	}
	.vct-input {
		flex: 1;
	}
	.vct-result code {
		margin-left: 6px;
	}
</style>
