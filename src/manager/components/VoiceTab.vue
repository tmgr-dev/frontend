<template>
	<div class="e2e vt">
		<div class="blk">
			<h4>{{ $t('manager.voice.title') }}</h4>
			<p>{{ $t('manager.voice.intro') }}</p>
			<label class="vt-row">
				<span>{{ $t('manager.voice.mode') }}</span>
				<select v-model="draft.mode" class="vt-mode">
					<option value="off">{{ $t('manager.voice.modeOff') }}</option>
					<option value="http">{{ $t('manager.voice.modeHttp') }}</option>
					<option value="command">{{ $t('manager.voice.modeCommand') }}</option>
				</select>
			</label>
			<template v-if="draft.mode === 'http'">
				<label class="vt-row">
					<span>{{ $t('manager.voice.baseUrl') }}</span>
					<input v-model="draft.http.baseUrl" class="vt-url" type="text" />
				</label>
				<label class="vt-row">
					<span>{{ $t('manager.voice.model') }}</span>
					<input v-model="draft.http.model" class="vt-model" type="text" />
				</label>
				<label class="vt-row">
					<span>{{ $t('manager.voice.voice') }}</span>
					<input v-model="draft.http.voice" class="vt-voice" type="text" />
				</label>
				<label class="vt-row">
					<input
						v-model="draft.http.allowRemote"
						class="vt-remote"
						type="checkbox"
					/>
					<span>{{ $t('manager.voice.allowRemote') }}</span>
				</label>
				<p v-if="showRemoteWarning" class="vt-warn">
					{{ $t('manager.voice.remoteWarning') }}
				</p>
			</template>
			<template v-else-if="draft.mode === 'command'">
				<fieldset class="vt-argv">
					<legend>{{ $t('manager.voice.arguments') }}</legend>
					<span>{{ $t('manager.voice.argv') }}</span>
					<div v-for="(_, i) in draft.command.argv" :key="i" class="vt-row">
						<input
							v-model="draft.command.argv[i]"
							class="vt-arg"
							type="text"
							:aria-label="$t('manager.voice.argument', { n: i + 1 })"
						/>
						<button
							type="button"
							class="btn sm vt-remove"
							:aria-label="$t('manager.voice.removeArgument', { n: i + 1 })"
							@click="draft.command.argv.splice(i, 1)"
						>
							&times;
						</button>
					</div>
					<button
						type="button"
						class="btn sm vt-add"
						@click="draft.command.argv.push('')"
					>
						{{ $t('manager.voice.addArgument') }}
					</button>
				</fieldset>
				<p class="hint vt-empty-note">
					{{ $t('manager.voice.emptyArgumentsNote') }}
				</p>
				<label class="vt-row">
					<span>{{ $t('manager.voice.timeout') }}</span>
					<input
						v-model.number="draft.command.timeoutSecs"
						class="vt-timeout"
						type="number"
						min="1"
						max="120"
						step="1"
					/>
				</label>
				<p v-if="timeoutInvalid" class="mgr-error vt-timeout-error">
					{{ $t('manager.voice.timeoutInvalid') }}
				</p>
				<p class="hint vt-note">{{ $t('manager.voice.commandNote') }}</p>
			</template>
			<div class="vt-actions">
				<button
					type="button"
					class="btn sm vt-save"
					:disabled="store.saving || timeoutInvalid"
					@click="onSave"
				>
					{{ $t(store.saving ? 'manager.voice.saving' : 'manager.voice.save') }}
				</button>
				<button
					type="button"
					class="btn sm vt-test"
					:disabled="store.testing || dirty"
					@click="onTest"
				>
					{{
						$t(store.testing ? 'manager.voice.testing' : 'manager.voice.test')
					}}
				</button>
			</div>
			<label class="vt-row">
				<span>{{ $t('manager.voice.testPhrase') }}</span>
				<input v-model="phrase" class="vt-phrase" type="text" />
			</label>
			<p class="hint vt-test-note">{{ $t('manager.voice.testNote') }}</p>
			<p v-if="store.saveError" class="mgr-error vt-save-error" role="alert">
				{{ store.saveError }}
			</p>
			<p v-if="store.testError" class="mgr-error vt-test-error" role="alert">
				{{ store.testError }}
			</p>
			<p class="vt-status" aria-live="polite">
				<b>{{ $t('manager.voice.status') }}:</b> {{ statusText }}
			</p>
			<p
				v-if="store.health?.lastError"
				class="mgr-error vt-last-error"
				aria-live="polite"
			>
				{{ $t('manager.voice.lastError', { error: store.health.lastError }) }}
			</p>
			<button type="button" class="linklike vt-silero" @click="hint = !hint">
				{{ $t('manager.voice.silero') }}
			</button>
			<div v-if="hint" class="hint vt-hint">
				<p>{{ $t('manager.voice.sileroHint') }}</p>
				<p class="vt-guide-links">
					<a
						href="https://github.com/snakers4/silero-models"
						target="_blank"
						rel="noopener noreferrer"
					>
						Silero Models
					</a>
					·
					<a
						href="https://github.com/tmgr-dev/frontend/blob/master/docs/tts-external.md"
						target="_blank"
						rel="noopener noreferrer"
					>
						docs/tts-external.md
					</a>
				</p>
				<div class="vt-guide-cmd">
					<code>{{ sileroCommand }}</code>
					<button
						type="button"
						class="btn sm vt-silero-copy"
						@click="onCopySileroCmd"
					>
						{{
							$t(
								sileroCopied
									? 'manager.voice.copied'
									: 'manager.voice.copyCommand',
							)
						}}
					</button>
				</div>
				<p class="vt-guide-meta">
					{{ $t('manager.voice.sileroStep2Hint') }}
				</p>
				<p class="vt-guide-meta">
					{{ $t('manager.voice.sileroVoicesHint') }}
				</p>
				<p class="vt-guide-meta">
					{{ $t('manager.voice.sileroFieldsHint') }}
				</p>
				<button
					type="button"
					class="btn sm vt-silero-fill"
					@click="onFillSileroDefaults"
				>
					{{ $t('manager.voice.fillSileroDefaults') }}
				</button>
			</div>
		</div>
		<div v-if="packs.length" class="blk vt-packs">
			<h4>{{ $t('manager.voice.onDeviceTitle') }}</h4>
			<div
				v-for="p in packs"
				:key="p.lang"
				:class="['vt-row', `vt-pack-${p.lang}`]"
			>
				<span>{{ languageName(p.lang) }}</span>
				<template v-if="p.installing">
					<span>{{
						$t('manager.messages.voiceDownloading', {
							percent: Math.round(p.progress * 100),
						})
					}}</span>
					<button type="button" class="btn sm" @click="p.cancel()">
						{{ $t('manager.messages.cancelVoiceDownload') }}
					</button>
				</template>
				<template v-else-if="p.installed">
					<span>{{ $t('manager.voice.packInstalled') }}</span>
					<button type="button" class="btn sm" @click="onRemovePack(p)">
						{{
							$t('manager.messages.removeVoice', {
								language: languageName(p.lang),
							})
						}}
					</button>
				</template>
				<template v-else>
					<span v-if="p.error" class="mgr-error">{{
						$t('manager.messages.voiceDownloadFailed', {
							language: languageName(p.lang),
						})
					}}</span>
					<button type="button" class="btn sm" @click="p.install()">
						{{
							$t('manager.messages.downloadVoice', {
								language: languageName(p.lang),
								size: Math.round(p.sizeBytes / 1024 / 1024),
							})
						}}
					</button>
				</template>
			</div>
		</div>
		<div class="blk vt-stt">
			<h4>{{ $t('manager.voice.sttTitle') }}</h4>
			<p>{{ $t('manager.voice.sttIntro') }}</p>
			<label class="vt-row">
				<span>{{ $t('manager.voice.sttEngine') }}</span>
				<select v-model="sttDraft.engine" class="vt-stt-engine">
					<option value="local">
						{{ $t('manager.voice.sttEngineLocal') }}
					</option>
					<option value="cloud">
						{{ $t('manager.voice.sttEngineCloud') }}
					</option>
				</select>
			</label>
			<label class="vt-row">
				<span>{{ $t('manager.voice.sttLanguage') }}</span>
				<select v-model="sttDraft.language" class="vt-stt-lang">
					<option value="auto">{{ $t('manager.voice.sttLangAuto') }}</option>
					<option value="ru">{{ $t('manager.voice.sttLangRu') }}</option>
					<option value="en">{{ $t('manager.voice.sttLangEn') }}</option>
				</select>
			</label>
			<label class="vt-row">
				<span>{{ $t('manager.voice.sttSendMode') }}</span>
				<select v-model="sttDraft.sendMode" class="vt-stt-send">
					<option value="explicit">
						{{ $t('manager.voice.sttSendExplicit') }}
					</option>
					<option value="auto">{{ $t('manager.voice.sttSendAuto') }}</option>
				</select>
			</label>
			<label class="vt-row">
				<span>{{ $t('manager.voice.sttPttHotkey') }}</span>
				<select v-model="sttDraft.pttHotkey" class="vt-stt-hotkey">
					<option value="Alt+Space">Alt + Space</option>
					<option value="Ctrl+Shift+Space">Ctrl + Shift + Space</option>
					<option value="F9">F9</option>
				</select>
			</label>
			<label class="vt-row">
				<span>{{ $t('manager.voice.sttInputDevice') }}</span>
				<select v-model="sttDraft.inputDeviceId" class="vt-stt-device">
					<option value="">{{ $t('manager.voice.sttDeviceDefault') }}</option>
					<option
						v-for="dev in audioInputDevices"
						:key="dev.deviceId"
						:value="dev.deviceId"
					>
						{{ dev.label }}
					</option>
					<option v-if="missingSelectedDevice" :value="sttDraft.inputDeviceId">
						{{ $t('manager.voice.sttDeviceUnavailable') }}
					</option>
				</select>
			</label>
			<label class="vt-row">
				<input
					v-model="sttDraft.autoReadReplies"
					class="vt-stt-autoread"
					type="checkbox"
				/>
				<span>{{ $t('manager.voice.sttAutoRead') }}</span>
			</label>
			<label class="vt-row">
				<input
					v-model="sttDraft.techNormalize"
					class="vt-stt-technorm"
					type="checkbox"
				/>
				<span>{{ $t('manager.voice.sttTechNormalize') }}</span>
			</label>
			<label class="vt-row">
				<span>{{ $t('manager.voice.sttWakePhrases') }}</span>
				<input
					v-model="sttDraft.wakePhrases"
					class="vt-stt-wake"
					type="text"
					:placeholder="$t('manager.voice.sttWakePhrasesPlaceholder')"
				/>
			</label>
			<label class="vt-row">
				<span>{{ $t('manager.voice.sttSleepPhrases') }}</span>
				<input
					v-model="sttDraft.sleepPhrases"
					class="vt-stt-sleep"
					type="text"
					:placeholder="$t('manager.voice.sttSleepPhrasesPlaceholder')"
				/>
			</label>
			<label class="vt-row">
				<span>{{ $t('manager.voice.sttSendPhrases') }}</span>
				<input
					v-model="sttDraft.sendPhrases"
					class="vt-stt-send-phrases"
					type="text"
					:placeholder="$t('manager.voice.sttSendPhrasesPlaceholder')"
				/>
			</label>
			<label class="vt-row">
				<input
					v-model="sttDraft.allowBackgroundFocus"
					class="vt-stt-bg-focus"
					type="checkbox"
				/>
				<span>{{ $t('manager.voice.sttAllowBackgroundFocus') }}</span>
			</label>
			<label v-if="sttDraft.allowBackgroundFocus" class="vt-row">
				<span>{{ $t('manager.voice.sttFocusPhrases') }}</span>
				<input
					v-model="sttDraft.focusPhrases"
					class="vt-stt-focus-phrases"
					type="text"
					:placeholder="$t('manager.voice.sttFocusPhrasesPlaceholder')"
				/>
			</label>
			<p class="hint vt-stt-wake-hint">
				{{ $t('manager.voice.sttWakeSleepHint') }}
			</p>
			<template v-if="sttDraft.engine === 'local'">
				<label class="vt-row">
					<span>{{ $t('manager.voice.sttLocalModel') }}</span>
					<select v-model="sttDraft.localModel" class="vt-stt-model">
						<option value="tiny">{{ $t('manager.voice.sttModelTiny') }}</option>
						<option value="base">{{ $t('manager.voice.sttModelBase') }}</option>
						<option value="small">
							{{ $t('manager.voice.sttModelSmall') }}
						</option>
						<option value="medium">
							{{ $t('manager.voice.sttModelMedium') }}
						</option>
						<option value="turbo">
							{{ $t('manager.voice.sttModelTurbo') }}
						</option>
					</select>
				</label>
			</template>
			<template v-else>
				<label class="vt-row">
					<span>{{ $t('manager.voice.baseUrl') }}</span>
					<input
						v-model="sttDraft.cloud.baseUrl"
						class="vt-stt-url"
						type="text"
						placeholder="http://spark:8000 or https://api.openai.com"
					/>
				</label>
				<label class="vt-row">
					<span>{{ $t('manager.voice.model') }}</span>
					<input
						v-model="sttDraft.cloud.model"
						class="vt-stt-cloud-model"
						type="text"
						placeholder="whisper-1"
					/>
				</label>
				<label class="vt-row">
					<span>{{ $t('manager.voice.sttApiKey') }}</span>
					<input
						v-model="sttApiKeyInput"
						class="vt-stt-apikey"
						type="password"
						autocomplete="off"
						:placeholder="
							sttStore.hasApiKey
								? $t('manager.voice.sttApiKeySaved')
								: $t('manager.voice.sttApiKeyOptional')
						"
					/>
				</label>
				<label class="vt-row">
					<input
						v-model="sttDraft.cloud.allowRemote"
						class="vt-stt-remote"
						type="checkbox"
					/>
					<span>{{ $t('manager.voice.sttAllowRemote') }}</span>
				</label>
				<p class="hint">{{ $t('manager.voice.sttCloudHint') }}</p>
				<p class="hint vt-stt-cloud-links">
					{{ $t('manager.voice.sttCloudServers') }}
					<a
						href="https://github.com/speaches-ai/speaches"
						target="_blank"
						rel="noopener noreferrer"
					>
						faster-whisper / speaches
					</a>
					·
					<a
						href="https://github.com/ggml-org/whisper.cpp/tree/master/examples/server"
						target="_blank"
						rel="noopener noreferrer"
					>
						whisper.cpp server
					</a>
					·
					<a
						href="https://console.groq.com/docs/speech-to-text"
						target="_blank"
						rel="noopener noreferrer"
					>
						Groq
					</a>
					·
					<a
						href="https://platform.openai.com/docs/guides/speech-to-text"
						target="_blank"
						rel="noopener noreferrer"
					>
						OpenAI
					</a>
				</p>
			</template>
			<div class="vt-llm-section">
				<h5>{{ $t('manager.voice.llmTitle') }}</h5>
				<p class="hint">{{ $t('manager.voice.llmHint') }}</p>
				<label class="vt-row">
					<input
						v-model="sttDraft.llm.enabled"
						class="vt-llm-enabled"
						type="checkbox"
					/>
					<span>{{ $t('manager.voice.llmEnable') }}</span>
				</label>
				<LocalLlmPanel
					v-if="sttDraft.llm.enabled && llmPanelShown"
					v-model:mode="llmMode"
					:llm="sttDraft.llm"
					:save-settings="onSaveStt"
				/>
				<template v-if="sttDraft.llm.enabled">
					<template v-if="!llmBuiltin">
						<label class="vt-row">
							<span>{{ $t('manager.voice.llmBaseUrl') }}</span>
							<input
								v-model="sttDraft.llm.baseUrl"
								class="vt-llm-url"
								type="url"
								placeholder="http://127.0.0.1:11434/v1"
							/>
						</label>
						<label class="vt-row">
							<span>{{ $t('manager.voice.llmModel') }}</span>
							<input
								v-model="sttDraft.llm.model"
								class="vt-llm-model"
								type="text"
								placeholder="qwen2.5:7b"
							/>
						</label>
						<label class="vt-row">
							<span>{{ $t('manager.voice.llmApiKey') }}</span>
							<input
								v-model="llmApiKeyInput"
								class="vt-llm-key"
								type="password"
								autocomplete="off"
								:placeholder="
									sttStore.hasLlmApiKey
										? $t('manager.voice.sttApiKeySaved')
										: $t('manager.voice.sttApiKeyOptional')
								"
							/>
						</label>
						<label class="vt-row">
							<input
								v-model="sttDraft.llm.allowRemote"
								class="vt-llm-remote"
								type="checkbox"
							/>
							<span>{{ $t('manager.voice.sttAllowRemote') }}</span>
						</label>
					</template>
					<label class="vt-row">
						<input
							v-model="sttDraft.llm.resolveCommands"
							class="vt-llm-resolve"
							type="checkbox"
						/>
						<span>{{ $t('manager.voice.llmResolveCommands') }}</span>
					</label>
					<label class="vt-row">
						<input
							v-model="sttDraft.llm.polishDictation"
							class="vt-llm-polish"
							type="checkbox"
						/>
						<span>{{ $t('manager.voice.llmPolishDictation') }}</span>
					</label>
					<label class="vt-row">
						<input
							:checked="sttDraft.llm.suggestCommands"
							class="vt-llm-suggest"
							type="checkbox"
							:disabled="!suggestAvailable"
							@change="onSuggestToggle"
						/>
						<span>{{ $t('manager.voice.llmSuggestCommands') }}</span>
					</label>
					<p class="hint vt-llm-suggest-note">
						{{ $t('manager.voice.llmSuggestCommandsNote') }}
					</p>
				</template>
			</div>
			<div class="vt-actions">
				<button
					type="button"
					class="btn sm vt-stt-save"
					:disabled="sttStore.saving"
					@click="onSaveStt"
				>
					{{
						$t(sttStore.saving ? 'manager.voice.saving' : 'manager.voice.save')
					}}
				</button>
				<button
					v-if="sttDraft.engine === 'cloud' && sttStore.hasApiKey"
					type="button"
					class="btn sm"
					:disabled="sttStore.saving"
					@click="onClearSttApiKey"
				>
					{{ $t('manager.voice.sttClearApiKey') }}
				</button>
				<button
					v-if="sttDraft.llm.enabled && sttStore.hasLlmApiKey"
					type="button"
					class="btn sm vt-llm-clear-key"
					:disabled="sttStore.saving"
					@click="onClearLlmApiKey"
				>
					{{ $t('manager.voice.llmClearApiKey') }}
				</button>
			</div>
			<p v-if="sttStore.saveError" class="mgr-error" role="alert">
				{{ sttStore.saveError }}
			</p>
			<TalkV4Settings />
			<VoiceCommandTest />
			<div v-if="sttPackList.length" class="vt-stt-packs">
				<h5>{{ $t('manager.voice.sttOnDeviceTitle') }}</h5>
				<div
					v-for="m in sttPackList"
					:key="m.model"
					:class="['vt-row', `vt-stt-pack-${m.model}`]"
				>
					<span>{{ m.label }}</span>
					<template v-if="m.installing">
						<span>{{
							$t('manager.messages.voiceDownloading', {
								percent: Math.round(m.progress * 100),
							})
						}}</span>
						<button
							type="button"
							class="btn sm"
							@click="sttModels.cancel(m.model)"
						>
							{{ $t('manager.messages.cancelVoiceDownload') }}
						</button>
					</template>
					<template v-else-if="m.installed">
						<span>{{ $t('manager.voice.packInstalled') }}</span>
						<button
							type="button"
							class="btn sm"
							@click="sttModels.remove(m.model)"
						>
							{{ $t('manager.voice.sttRemoveModel') }}
						</button>
					</template>
					<template v-else>
						<span v-if="m.error" class="mgr-error">{{ m.error }}</span>
						<button
							type="button"
							class="btn sm"
							@click="sttModels.install(m.model)"
						>
							{{
								$t('manager.voice.sttDownloadModel', {
									size: Math.round(m.sizeBytes / 1024 / 1024),
								})
							}}
						</button>
					</template>
				</div>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { isDesktopApp } from '../../utils/desktop';
	import { copyText } from '../format';
	import {
		enumerateAudioInputs,
		type AudioInputDeviceInfo,
	} from '../stt/audioCapture';
	import { localLlm } from '../stt/localLlm';
	import { sttModels, sttSettings, type SttSettings } from '../stt/talkMode';
	import { externalVoice, type ExternalSettings } from '../tts/externalVoice';
	import { speaker } from '../tts/speaker';
	import { voicePacks, type PackLang } from '../tts/voicePack';
	import LocalLlmPanel from './LocalLlmPanel.vue';
	import TalkV4Settings from './TalkV4Settings.vue';
	import VoiceCommandTest from './VoiceCommandTest.vue';

	const DEFAULT_TIMEOUT = 30;
	const SILERO_CMD =
		'python3 -m venv ~/silero-venv && ~/silero-venv/bin/pip install torch';
	const LOOPBACK = /^(localhost|127(\.\d{1,3}){3}|\[::1\]|::1)$/i;

	const clone = <T,>(s: T): T => JSON.parse(JSON.stringify(s));

	const same = (a: unknown, b: unknown): boolean =>
		JSON.stringify(a) === JSON.stringify(b);

	const isLoopback = (baseUrl: string): boolean => {
		try {
			return LOOPBACK.test(new URL(baseUrl).hostname);
		} catch {
			return false;
		}
	};

	const DEFAULT_PORTS: Record<string, string> = {
		'http:': '80',
		'https:': '443',
	};

	const endpointOrigin = (baseUrl: string): string | null => {
		try {
			const url = new URL(baseUrl.trim());
			const port = DEFAULT_PORTS[url.protocol];
			if (!port || !url.hostname) return null;
			return `${url.protocol}//${url.hostname.toLowerCase()}:${url.port || port}`;
		} catch {
			return null;
		}
	};

	const timeoutValue = (v: unknown): number | null | 'empty' => {
		if (v === '' || v === null || v === undefined) return 'empty';
		return Number.isInteger(v) && (v as number) >= 1 && (v as number) <= 120
			? (v as number)
			: null;
	};

	export default defineComponent({
		name: 'ManagerVoiceTab',
		components: { TalkV4Settings, LocalLlmPanel, VoiceCommandTest },
		data() {
			return {
				store: externalVoice,
				draft: clone(externalVoice.settings),
				sttStore: sttSettings,
				sttModels,
				localLlm,
				llmMode: 'custom' as 'builtin' | 'custom',
				sttDraft: clone(sttSettings.settings),
				sttApiKeyInput: '',
				llmApiKeyInput: '',
				hint: false,
				sileroCommand: SILERO_CMD,
				sileroCopied: false,
				phrase: this.$t('manager.voice.testPhraseDefault') as string,
				audioInputDevices: [] as AudioInputDeviceInfo[],
				deviceChangeHandler: null as (() => void) | null,
			};
		},
		computed: {
			missingSelectedDevice(): boolean {
				const id = this.sttDraft.inputDeviceId;
				if (!id) return false;
				return !this.audioInputDevices.some((d) => d.deviceId === id);
			},
			packs() {
				return [voicePacks.en, voicePacks.ru].filter((p) => p.supported);
			},
			llmEndpoint(): string | null {
				const llm = this.sttDraft.llm;
				if (!llm.enabled) return null;
				if (llm.builtinModel) return 'builtin';
				return endpointOrigin(llm.baseUrl);
			},
			suggestAvailable(): boolean {
				return this.llmEndpoint !== null;
			},
			llmPanelShown(): boolean {
				return isDesktopApp();
			},
			llmBuiltin(): boolean {
				return (
					this.llmPanelShown &&
					this.localLlm.status.supported &&
					this.llmMode === 'builtin'
				);
			},
			sttPackList() {
				return this.sttModels.items.filter((m) => m.supported);
			},
			dirty(): boolean {
				return !same(this.draft, this.store.settings);
			},
			showRemoteWarning(): boolean {
				const http = this.draft.http;
				if (http.allowRemote) return true;
				return http.baseUrl.trim() !== '' && !isLoopback(http.baseUrl.trim());
			},
			timeoutInvalid(): boolean {
				return (
					this.draft.mode === 'command' &&
					timeoutValue(this.draft.command.timeoutSecs) === null
				);
			},
			statusText(): string {
				const h = this.store.health;
				if (!h || h.mode === 'off') return this.$t('manager.voice.statusOff');
				if (!h.configured) return this.$t('manager.voice.statusNotConfigured');
				return h.healthy
					? this.$t('manager.voice.statusReady')
					: this.$t('manager.voice.statusFailing');
			},
		},
		watch: {
			'store.settings'(next: ExternalSettings, prev: ExternalSettings) {
				if (same(this.draft, prev)) this.draft = clone(next);
			},
			'sttStore.settings'(next: SttSettings, prev: SttSettings) {
				if (same(this.sttDraft, prev)) this.sttDraft = clone(next);
			},
			'sttDraft.llm.builtinModel': {
				immediate: true,
				handler(id: string) {
					if (id) this.llmMode = 'builtin';
				},
			},
			llmEndpoint(next: string | null) {
				const llm = this.sttDraft.llm;
				if (llm.suggestCommands && next !== llm.suggestCommandsOrigin) {
					llm.suggestCommands = false;
					llm.suggestCommandsOrigin = '';
				}
			},
		},
		mounted() {
			void this.store.load();
			void this.sttStore.load();
			void this.sttModels.refresh();
			void this.refreshAudioInputs();
			if (
				typeof navigator !== 'undefined' &&
				navigator.mediaDevices?.addEventListener
			) {
				this.deviceChangeHandler = () => {
					void this.refreshAudioInputs();
				};
				navigator.mediaDevices.addEventListener(
					'devicechange',
					this.deviceChangeHandler,
				);
			}
			for (const p of [voicePacks.en, voicePacks.ru]) {
				if (p.statusRequested) continue;
				p.statusRequested = true;
				void p.refresh();
			}
		},
		beforeUnmount() {
			if (
				this.deviceChangeHandler &&
				typeof navigator !== 'undefined' &&
				navigator.mediaDevices?.removeEventListener
			) {
				navigator.mediaDevices.removeEventListener(
					'devicechange',
					this.deviceChangeHandler,
				);
			}
		},
		methods: {
			async refreshAudioInputs() {
				this.audioInputDevices = await enumerateAudioInputs();
			},
			async onSaveStt() {
				const key = this.sttApiKeyInput.trim();
				const llmKey = this.llmApiKeyInput.trim();
				const ok = await this.sttStore.save(
					clone(this.sttDraft),
					key ? key : undefined,
					llmKey ? llmKey : undefined,
				);
				if (ok) {
					this.sttDraft = clone(this.sttStore.settings);
					this.sttApiKeyInput = '';
					this.llmApiKeyInput = '';
				}
				return ok;
			},
			async onClearSttApiKey() {
				const ok = await this.sttStore.save(clone(this.sttDraft), '');
				if (ok) {
					this.sttDraft = clone(this.sttStore.settings);
					this.sttApiKeyInput = '';
				}
			},
			async onClearLlmApiKey() {
				const ok = await this.sttStore.save(
					clone(this.sttDraft),
					undefined,
					'',
				);
				if (ok) {
					this.sttDraft = clone(this.sttStore.settings);
					this.llmApiKeyInput = '';
				}
			},
			onSuggestToggle(e: Event) {
				const input = e.target as HTMLInputElement;
				const llm = this.sttDraft.llm;
				if (!input.checked) {
					llm.suggestCommands = false;
					llm.suggestCommandsOrigin = '';
					return;
				}
				const endpoint = this.llmEndpoint;
				if (endpoint === null) {
					input.checked = false;
					return;
				}
				if (
					endpoint !== 'builtin' &&
					!isLoopback(llm.baseUrl) &&
					!window.confirm(
						this.$t('manager.voice.llmSuggestRemoteConfirm', {
							host: new URL(endpoint).host,
						}) as string,
					)
				) {
					input.checked = false;
					return;
				}
				llm.suggestCommands = true;
				llm.suggestCommandsOrigin = endpoint;
			},
			languageName(lang: PackLang): string {
				return this.$t(`manager.messages.languageName.${lang}`);
			},
			onRemovePack(p: (typeof voicePacks)[PackLang]) {
				speaker.stop();
				void p.remove();
			},
			async onSave() {
				const d = clone(this.draft);
				d.command.argv = d.command.argv
					.map((a) => a.trim())
					.filter((a) => a.length > 0);
				const timeout = timeoutValue(d.command.timeoutSecs);
				d.command.timeoutSecs =
					typeof timeout === 'number' ? timeout : DEFAULT_TIMEOUT;
				if (await this.store.save(d)) this.draft = clone(this.store.settings);
			},
			onTest() {
				const text = this.phrase.trim();
				void this.store.test(text || undefined);
			},
			async onCopySileroCmd() {
				if (await copyText(this.sileroCommand)) {
					this.sileroCopied = true;
					window.setTimeout(() => {
						this.sileroCopied = false;
					}, 1500);
				}
			},
			onFillSileroDefaults() {
				this.draft.mode = 'http';
				this.draft.http.baseUrl = 'http://127.0.0.1:8000';
				this.draft.http.model = 'v4_ru';
				this.draft.http.voice = 'xenia';
				this.draft.http.allowRemote = false;
			},
		},
	});
</script>
