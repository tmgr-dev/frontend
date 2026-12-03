<template>
	<div class="vct">
		<h5>{{ $t('manager.voiceTest.title') }}</h5>
		<p class="hint">{{ $t('manager.voiceTest.hint') }}</p>
		<form class="vt-row" @submit.prevent="run">
			<input
				v-model="phrase"
				@input="outcome = null"
				class="vct-input"
				type="text"
				:placeholder="$t('manager.voiceTest.placeholder')"
				:aria-label="$t('manager.voiceTest.title')"
			/>
			<button type="submit" class="btn sm vct-run">
				{{ $t('manager.voiceTest.run') }}
			</button>
		</form>
		<label class="vt-row">
			<input
				v-model="numbersActive"
				class="vct-numbers"
				type="checkbox"
				@change="outcome = null"
			/>
			<span>{{ $t('manager.voiceTest.numbersActive') }}</span>
		</label>
		<p v-if="outcome" class="vct-result" role="status">
			<template v-if="outcome.matched">
				{{ $t('manager.voiceTest.matched') }}
				<code class="vct-kind">{{ outcome.kind }}</code>
				<code v-if="outcome.args" class="vct-args">{{ outcome.args }}</code>
			</template>
			<template v-else>
				{{ $t('manager.voiceTest.noMatch') }}
				<code v-if="outcome.args" class="vct-text">{{ outcome.args }}</code>
			</template>
		</p>
		<p v-if="outcome && outcome.llmMayResolve" class="hint vct-llm">
			{{ $t('manager.voiceTest.llmMayResolve') }}
		</p>
	</div>
</template>

<script lang="ts">
	import { defineComponent, ref } from 'vue';
	import { parseCustomPhrases, routeVoiceInput } from '../stt/commandRouter';
	import { sttSettings } from '../stt/talkMode';
	import { looksShortOrCommandLike } from '../stt/voiceLlm';

	interface Outcome {
		matched: boolean;
		kind: string;
		args: string;
		llmMayResolve: boolean;
	}

	export default defineComponent({
		name: 'VoiceCommandTest',
		setup() {
			const phrase = ref('');
			const numbersActive = ref(false);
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
					numbersActive: numbersActive.value,
					customSleepPhrases: parseCustomPhrases(settings.sleepPhrases),
					customSendPhrases: parseCustomPhrases(settings.sendPhrases),
				});
				const { kind, ...args } = cmd;
				const dictated = cmd.kind === 'dictate' ? cmd.text : '';
				outcome.value = {
					matched: kind !== 'dictate',
					kind,
					args:
						kind === 'dictate'
							? dictated
							: Object.keys(args).length
								? JSON.stringify(args)
								: '',
					llmMayResolve:
						settings.llm.enabled &&
						settings.llm.resolveCommands &&
						(kind === 'room-not-found' ||
							(cmd.kind === 'dictate' && looksShortOrCommandLike(cmd.text))),
				};
			};
			return { phrase, numbersActive, outcome, run };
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
