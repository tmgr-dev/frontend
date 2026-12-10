<template>
	<div
		class="ai-bar-wrap"
		data-testid="ai-command-bar"
		@mousedown.stop
		@keydown.stop="onKeyDown"
	>
		<div class="ai-bar">
			<div class="ai-bar-head">
				<span class="ai-bar-badge">AI</span>
				<span class="ai-bar-title">Generate Shell Command</span>
				<select
					v-model="backend"
					class="ai-bar-select"
					aria-label="AI backend"
					@change="onBackendChange"
				>
					<option value="auto">Auto (LLM → Claude → Codex)</option>
					<option value="llm">Local / OpenAI LLM</option>
					<option value="claude">Claude CLI (haiku)</option>
					<option value="codex">Codex CLI</option>
				</select>
				<button
					type="button"
					class="ai-bar-close"
					title="Close (Esc)"
					@click="cancel"
				>
					×
				</button>
			</div>

			<div class="ai-bar-row">
				<span class="ai-bar-hash">#</span>
				<input
					ref="inputEl"
					v-model="prompt"
					type="text"
					class="ai-bar-input"
					placeholder="Describe the command you want to run..."
					:disabled="busy"
					autocomplete="off"
					spellcheck="false"
				/>
				<button
					type="button"
					class="ai-bar-btn primary"
					:disabled="busy || !prompt.trim()"
					@click="generate"
				>
					{{ busy ? 'Generating…' : 'Generate' }}
				</button>
			</div>

			<div v-if="error" class="ai-bar-error" role="alert">
				{{ error }}
			</div>

			<div v-if="result" class="ai-bar-result">
				<div class="ai-bar-result-head">
					<span class="ai-bar-provider">{{ providerLabel }}</span>
					<span class="ai-bar-safe">Inserts into prompt for review</span>
				</div>
				<pre class="ai-bar-cmd">{{ result.command }}</pre>
				<div class="ai-bar-actions">
					<button
						type="button"
						class="ai-bar-btn primary"
						@click="acceptResult"
					>
						Insert into prompt (Enter)
					</button>
					<button
						type="button"
						class="ai-bar-btn"
						:disabled="busy"
						@click="generate"
					>
						Regenerate
					</button>
					<button type="button" class="ai-bar-btn" @click="copyResult">
						Copy
					</button>
				</div>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import {
		computed,
		defineComponent,
		nextTick,
		onBeforeUnmount,
		onMounted,
		ref,
		type PropType,
	} from 'vue';
	import {
		cancelTerminalAiGenerate,
		loadAiBackend,
		providerDisplayName,
		saveAiBackend,
		terminalAiGenerate,
		type AiBackend,
		type AiGenerateResult,
	} from './aiSettings';

	export default defineComponent({
		name: 'AiCommandBar',
		props: {
			handle: {
				type: String as PropType<string | null>,
				default: null,
			},
			initialPrompt: { type: String, default: '' },
			autoRun: { type: Boolean, default: false },
			cwd: { type: String, default: '' },
			recent: {
				type: Array as PropType<string[]>,
				default: () => [],
			},
			lastExit: {
				type: Number as PropType<number | null>,
				default: null,
			},
		},
		emits: {
			close: () => true,
			insert: (_command: string) => true,
			copied: () => true,
		},
		setup(props, { emit }) {
			const inputEl = ref<HTMLInputElement | null>(null);
			const prompt = ref(props.initialPrompt.replace(/^#\s*/, ''));
			const backend = ref<AiBackend>(loadAiBackend());
			const busy = ref(false);
			const error = ref<string | null>(null);
			const result = ref<AiGenerateResult | null>(null);
			let reqSeq = 0;
			let activeRequestId: string | null = null;
			const instanceTag = Math.random().toString(36).slice(2, 10);

			const providerLabel = computed(() =>
				result.value ? providerDisplayName(result.value.provider) : '',
			);

			const onBackendChange = () => {
				saveAiBackend(backend.value);
			};

			const generate = async () => {
				const text = prompt.value.trim();
				if (!text || busy.value) return;
				const mine = ++reqSeq;
				const requestId = `${instanceTag}-${mine}`;
				activeRequestId = requestId;
				busy.value = true;
				error.value = null;
				result.value = null;
				try {
					const res = await terminalAiGenerate({
						handle: props.handle,
						requestId,
						prompt: text,
						cwd: props.cwd || undefined,
						recent: props.recent.slice(-5),
						lastExit: props.lastExit,
						backend: backend.value,
					});
					if (mine !== reqSeq) return;
					result.value = res;
				} catch (err) {
					if (mine !== reqSeq) return;
					error.value = String(err);
				} finally {
					if (mine === reqSeq) {
						busy.value = false;
						activeRequestId = null;
					}
				}
			};

			const acceptResult = () => {
				if (!result.value) return;
				emit('insert', result.value.command);
			};

			const copyResult = async () => {
				if (!result.value) return;
				try {
					await navigator.clipboard.writeText(result.value.command);
					emit('copied');
				} catch {}
			};

			const cancelActive = () => {
				const id = activeRequestId;
				activeRequestId = null;
				if (busy.value && id) {
					void cancelTerminalAiGenerate(props.handle, id).catch(() => {});
				}
				busy.value = false;
			};

			const cancel = () => {
				reqSeq += 1;
				cancelActive();
				emit('close');
			};

			const onKeyDown = (event: KeyboardEvent) => {
				if (event.isComposing) return;
				if (event.key === 'Escape') {
					event.preventDefault();
					cancel();
					return;
				}
				if (event.key === 'Enter' && !event.shiftKey) {
					event.preventDefault();
					if (result.value && !busy.value) {
						acceptResult();
					} else if (!busy.value) {
						void generate();
					}
				}
			};

			onMounted(() => {
				void nextTick(() => inputEl.value?.focus());
				if (props.autoRun && prompt.value.trim()) {
					void generate();
				}
			});

			onBeforeUnmount(() => {
				reqSeq += 1;
				cancelActive();
			});

			return {
				inputEl,
				prompt,
				backend,
				busy,
				error,
				result,
				providerLabel,
				onBackendChange,
				generate,
				acceptResult,
				copyResult,
				cancel,
				onKeyDown,
			};
		},
	});
</script>
