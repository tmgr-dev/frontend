<template>
	<div class="vct vs-stack">
		<span class="vs-lbl">{{ $t('manager.voiceTest.title') }}</span>
		<small class="vs-hint">{{ $t('manager.voiceTest.hint') }}</small>
		<form class="vs-row2" @submit.prevent="run">
			<input
				v-model="phrase"
				@input="invalidate"
				class="vct-input vs-grow"
				type="text"
				:placeholder="$t('manager.voiceTest.placeholder')"
				:aria-label="$t('manager.voiceTest.title')"
			/>
			<button type="submit" class="btn sm">
				{{ $t('manager.voiceTest.run') }}
			</button>
			<button
				type="button"
				class="btn sm vct-polish-btn"
				:disabled="busy"
				@click="runPolish"
			>
				{{ $t('manager.voiceTest.polishRun') }}
			</button>
		</form>
		<label class="vs-switch-row">
			<span class="vs-switch-text">
				<b>{{ $t('manager.voiceTest.numbersActive') }}</b>
			</span>
			<input
				v-model="numbersActive"
				class="vct-numbers vs-switch"
				type="checkbox"
				role="switch"
				@change="invalidate"
			/>
		</label>
		<p v-if="outcome" class="vct-result vs-res" role="status">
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
		<p v-if="outcome && outcome.llmMayResolve" class="vs-hint vct-llm">
			{{ $t('manager.voiceTest.llmMayResolve') }}
		</p>
		<p v-if="busy" class="vs-hint vct-llm-busy" role="status">
			{{ $t('manager.voiceTest.llmChecking') }}
		</p>
		<div v-if="llmResult" class="vct-llm-result vs-res" role="status">
			<p v-if="llmResult.outcome === 'skipped'">
				{{ $t('manager.voiceTest.polishSkipped') }}
			</p>
			<p v-else-if="llmResult.outcome === 'timeout'" class="vct-llm-fail">
				{{ $t('manager.voiceTest.llmTimeout', { ms: llmResult.ms }) }}
			</p>
			<p v-else-if="llmResult.outcome === 'error'" class="vct-llm-fail">
				{{ $t('manager.voiceTest.llmError', { error: llmResult.error }) }}
			</p>
			<template v-else>
				<p v-if="llmResult.kind === 'polish'">
					{{ $t('manager.voiceTest.polishResult') }}
					<code class="vct-polished">{{ llmResult.text }}</code>
				</p>
				<p v-else-if="llmResult.command">
					{{ $t('manager.voiceTest.llmResolved') }}
					<code class="vct-llm-command">{{ llmResult.command }}</code>
				</p>
				<p v-else>{{ $t('manager.voiceTest.llmNoCommand') }}</p>
				<p>
					{{ $t('manager.voiceTest.llmRaw') }}
					<code class="vct-llm-raw">{{ llmResult.raw }}</code>
				</p>
				<p class="vs-hint vct-llm-latency">
					{{ $t('manager.voiceTest.llmLatency', { ms: llmResult.ms }) }}
				</p>
			</template>
			<p v-if="llmResult.noRooms" class="vs-hint vct-llm-norooms">
				{{ $t('manager.voiceTest.llmNoRooms') }}
			</p>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, ref } from 'vue';
	import { parseCustomPhrases, routeVoiceInput } from '../stt/commandRouter';
	import { sttSettings, talkMode } from '../stt/talkMode';
	import {
		looksShortOrCommandLike,
		polishDictatedTextDetailed,
		resolveAmbiguousCommandDetailed,
	} from '../stt/voiceLlm';

	interface Outcome {
		matched: boolean;
		kind: string;
		args: string;
		llmMayResolve: boolean;
	}

	interface LlmResult {
		kind: 'resolve' | 'polish';
		outcome: 'ok' | 'timeout' | 'error' | 'skipped';
		ms: number;
		raw: string;
		text: string;
		command: string;
		error: string;
		noRooms: boolean;
	}

	const commandSummary = (cmd: { kind: string }): string => {
		const { kind, ...args } = cmd as Record<string, unknown> & {
			kind: string;
		};
		return Object.keys(args).length ? `${kind} ${JSON.stringify(args)}` : kind;
	};

	export default defineComponent({
		name: 'VoiceCommandTest',
		setup() {
			const phrase = ref('');
			const numbersActive = ref(false);
			const outcome = ref<Outcome | null>(null);
			const llmResult = ref<LlmResult | null>(null);
			const busy = ref(false);
			let token = 0;
			const invalidate = (): void => {
				token += 1;
				busy.value = false;
				outcome.value = null;
				llmResult.value = null;
			};
			const run = async (): Promise<void> => {
				token += 1;
				const mine = token;
				llmResult.value = null;
				busy.value = false;
				if (!phrase.value.trim()) {
					outcome.value = null;
					return;
				}
				const { settings } = sttSettings;
				const rooms = talkMode.getRooms();
				const cmd = routeVoiceInput(phrase.value, {
					rooms,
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
				if (!outcome.value.llmMayResolve) return;
				busy.value = true;
				const result = await resolveAmbiguousCommandDetailed(
					phrase.value,
					rooms,
					settings.llm,
				);
				if (mine !== token) return;
				busy.value = false;
				llmResult.value = {
					kind: 'resolve',
					outcome: result.outcome,
					ms: result.ms,
					raw: result.raw,
					text: '',
					command: result.command ? commandSummary(result.command) : '',
					error: result.error ?? '',
					noRooms: rooms.length === 0,
				};
			};
			const runPolish = async (): Promise<void> => {
				const text = phrase.value.trim();
				if (!text) return;
				token += 1;
				const mine = token;
				outcome.value = null;
				llmResult.value = null;
				busy.value = true;
				const result = await polishDictatedTextDetailed(text, {
					...sttSettings.settings.llm,
					polishDictation: true,
				});
				if (mine !== token) return;
				busy.value = false;
				llmResult.value = {
					kind: 'polish',
					outcome: result.outcome,
					ms: result.ms,
					raw: result.raw,
					text: result.text,
					command: '',
					error: result.error ?? '',
					noRooms: false,
				};
			};
			return {
				phrase,
				numbersActive,
				outcome,
				llmResult,
				busy,
				run,
				runPolish,
				invalidate,
			};
		},
	});
</script>
