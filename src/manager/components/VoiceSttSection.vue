<template>
	<div class="vs-sx vt-stt">
		<div class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sx.recognition') }}</span>
			<VoiceSegmented
				class="vt-stt-engine"
				:model-value="serverMode ? 'cloud' : 'local'"
				:options="engineOptions"
				:label="$t('manager.voice.sx.recognition')"
				@update:model-value="onEngine"
			/>
			<small>{{
				$t(
					desktop
						? 'manager.voice.sx.recognitionHint'
						: 'manager.voice.sx.recognitionWeb',
				)
			}}</small>
			<p v-if="errors.engine" class="vs-error" role="alert">
				{{ errors.engine }}
			</p>
		</div>
		<label class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sttLanguage') }}</span>
			<select class="vt-stt-lang" :value="saved.language" @change="onLanguage">
				<option value="auto">{{ $t('manager.voice.sttLangAuto') }}</option>
				<option value="ru">{{ $t('manager.voice.sttLangRu') }}</option>
				<option value="en">{{ $t('manager.voice.sttLangEn') }}</option>
			</select>
			<p v-if="errors.lang" class="vs-error" role="alert">{{ errors.lang }}</p>
		</label>

		<div v-if="!serverMode && desktop" class="vs-fld vt-stt-packs">
			<span class="vs-lbl">{{ $t('manager.voice.sx.whisperModel') }}</span>
			<div
				:key="rev"
				class="vs-mlist"
				role="radiogroup"
				:aria-label="$t('manager.voice.sx.whisperModel')"
			>
				<div
					v-for="m in models"
					:key="m.model"
					:class="[
						'vs-mrow',
						`vt-stt-pack-${m.model}`,
						{ sel: m.model === saved.localModel },
					]"
					:data-model="m.model"
				>
					<input
						type="radio"
						name="vt-stt-model"
						class="vs-rd vt-stt-model"
						:value="m.model"
						:checked="m.model === saved.localModel"
						:disabled="pickBlocked"
						:aria-label="$t('manager.voice.sx.useModel', { model: m.label })"
						@change="onPick(m.model)"
					/>
					<div class="nm">
						<b
							>{{ m.label }}
							<span v-if="m.installed" class="vs-tag">{{
								sizeLabel(m.sizeBytes)
							}}</span></b
						>
						<small
							>{{ $t(`manager.voice.sx.modelHint.${m.model}`)
							}}<template v-if="!m.installed">
								· {{ sizeLabel(m.sizeBytes) }}</template
							></small
						>
						<span
							v-if="selectedMissing(m)"
							class="vs-tag need vt-stt-missing"
							>{{ $t('manager.voice.sx.selectedMissing') }}</span
						>
					</div>
					<div class="ac">
						<template v-if="m.installing">
							<button
								type="button"
								class="btn sm vt-stt-cancel"
								@click="sttModels.cancel(m.model)"
							>
								{{ $t('manager.messages.cancelVoiceDownload') }}
							</button>
						</template>
						<template v-else-if="m.installed">
							<button
								type="button"
								class="btn sm vt-stt-delete"
								:aria-label="
									$t('manager.voice.sx.deleteModel', { model: m.label })
								"
								@click="sttModels.remove(m.model)"
							>
								{{ $t('manager.voice.sttRemoveModel') }}
							</button>
						</template>
						<template v-else-if="m.error">
							<button
								type="button"
								class="btn sm vt-stt-retry"
								@click="sttModels.install(m.model)"
							>
								{{ $t('manager.voice.sx.retry') }}
							</button>
						</template>
						<template v-else>
							<button
								type="button"
								class="btn sm vt-stt-download"
								:disabled="!m.supported"
								@click="sttModels.install(m.model)"
							>
								{{
									$t('manager.voice.sx.download', {
										size: sizeLabel(m.sizeBytes),
									})
								}}
							</button>
						</template>
					</div>
					<div v-if="m.installing" class="full">
						<progress
							class="vs-prog vt-stt-bar"
							max="1"
							:value="m.progress"
						></progress>
						<small class="vt-stt-percent">{{
							$t('manager.messages.voiceDownloading', {
								percent: Math.round(m.progress * 100),
							})
						}}</small>
					</div>
					<p v-if="m.error && !m.installed" class="vs-warn vt-stt-error full">
						{{ m.error }}
					</p>
				</div>
			</div>
			<small>{{ $t('manager.voice.sx.whisperHint') }}</small>
		</div>
		<p v-else-if="!serverMode" class="vs-warn vt-stt-web-note">
			{{ $t('manager.voice.sx.recognitionWeb') }}
		</p>
		<p v-if="errors.model" class="vs-error" role="alert">{{ errors.model }}</p>

		<div v-if="serverMode" class="vs-draft vt-stt-server">
			<label class="vs-fld">
				<span class="vs-lbl">{{ $t('manager.voice.baseUrl') }}</span>
				<input
					v-model="draft.baseUrl"
					class="vt-stt-url"
					type="text"
					spellcheck="false"
					:placeholder="$t('manager.voice.sx.serverUrlPlaceholder')"
				/>
				<small>{{ $t('manager.voice.sttCloudHint') }}</small>
			</label>
			<label class="vs-fld">
				<span class="vs-lbl">{{ $t('manager.voice.model') }}</span>
				<input
					v-model="draft.model"
					class="vt-stt-cloud-model"
					type="text"
					spellcheck="false"
					placeholder="whisper-1"
				/>
				<small>{{ $t('manager.voice.sx.serverModelHint') }}</small>
			</label>
			<div
				v-if="store.hasApiKey && !replacingKey"
				class="vs-fld vt-stt-key-saved"
			>
				<span class="vs-lbl">{{ $t('manager.voice.sttApiKey') }}</span>
				<div class="vs-krow">
					<span class="vs-tag ok vs-ktag">{{
						$t('manager.voice.sx.keySaved')
					}}</span>
					<button
						type="button"
						class="btn sm vt-stt-key-replace"
						@click="replacingKey = true"
					>
						{{ $t('manager.voice.sx.replace') }}
					</button>
					<button
						type="button"
						class="btn sm vt-stt-key-clear"
						:disabled="store.saving"
						@click="onClearKey"
					>
						{{ $t('manager.voice.sx.clear') }}
					</button>
				</div>
				<p v-if="errors.key" class="vs-error" role="alert">{{ errors.key }}</p>
			</div>
			<label v-else class="vs-fld">
				<span class="vs-lbl">{{ $t('manager.voice.sttApiKey') }}</span>
				<input
					v-model="apiKeyInput"
					class="vt-stt-apikey"
					type="password"
					autocomplete="off"
					:placeholder="$t('manager.voice.sx.keyOptional')"
				/>
				<small>{{ $t('manager.voice.sx.keyHelp') }}</small>
			</label>
			<VoiceSwitch
				v-model="draft.allowRemote"
				class="vt-stt-remote"
				:label="$t('manager.voice.sx.allowRemote')"
				:hint="$t('manager.voice.sx.allowRemoteHint')"
			/>
			<p v-if="remoteBlockedNow" class="vs-warn vt-stt-remote-blocked">
				{{ $t('manager.voice.sx.remoteBlocked') }}
			</p>
			<p v-else-if="draft.allowRemote" class="vs-warn vt-stt-remote-warn">
				{{ $t('manager.voice.sx.audioSentTo', { host: serverHost }) }}
			</p>
			<p class="vt-stt-cloud-links">
				<small>
					{{ $t('manager.voice.sttCloudServers') }}
					<a
						href="https://github.com/speaches-ai/speaches"
						target="_blank"
						rel="noopener noreferrer"
						>faster-whisper / speaches</a
					>
					·
					<a
						href="https://github.com/ggml-org/whisper.cpp/tree/master/examples/server"
						target="_blank"
						rel="noopener noreferrer"
						>whisper.cpp server</a
					>
					·
					<a
						href="https://console.groq.com/docs/speech-to-text"
						target="_blank"
						rel="noopener noreferrer"
						>Groq</a
					>
					·
					<a
						href="https://platform.openai.com/docs/guides/speech-to-text"
						target="_blank"
						rel="noopener noreferrer"
						>OpenAI</a
					>
				</small>
			</p>
			<ApplyStrip
				:dirty="dirty"
				:saving="store.saving"
				:blocked="applyBlocked"
				:blocked-reason="applyBlockedReason"
				:error="errors.server"
				@apply="applyServer"
				@cancel="cancelServer"
			/>
		</div>

		<div class="vs-grp">{{ $t('manager.voice.sx.microphone') }}</div>
		<label class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sttInputDevice') }}</span>
			<select
				class="vt-stt-device"
				:value="saved.inputDeviceId"
				@change="onDevice"
			>
				<option value="">{{ $t('manager.voice.sttDeviceDefault') }}</option>
				<option
					v-for="dev in audioInputDevices"
					:key="dev.deviceId"
					:value="dev.deviceId"
				>
					{{ dev.label }}
				</option>
				<option v-if="missingSelectedDevice" :value="saved.inputDeviceId">
					{{ $t('manager.voice.sttDeviceUnavailable') }}
				</option>
			</select>
			<small>{{ $t('manager.voice.sx.deviceHint') }}</small>
			<p v-if="errors.device" class="vs-error" role="alert">
				{{ errors.device }}
			</p>
		</label>
		<p v-if="missingSelectedDevice" class="vs-warn vt-stt-device-missing">
			{{ $t('manager.voice.sx.deviceMissing') }}
		</p>
		<VoiceSwitch
			class="tv4-quiet-whisper"
			:model-value="talkV4.settings.quietWhisper"
			:label="$t('manager.voice.sx.quiet')"
			:hint="$t('manager.voice.sx.quietHint')"
			@change="(c: boolean) => talkV4.update({ quietWhisper: c })"
		/>
		<template v-if="desktop">
			<VoiceSwitch
				class="vt-stt-denoise"
				:model-value="saved.denoiseEnabled"
				:label="$t('manager.voice.sx.denoise')"
				:hint="$t('manager.voice.sx.denoiseHint')"
				@change="onDenoise"
			/>
			<p v-if="errors.denoise" class="vs-error" role="alert">
				{{ errors.denoise }}
			</p>
			<div class="vs-mlist vt-stt-denoiser-pack">
				<div class="vs-mrow">
					<div class="nm">
						<b
							>{{ $t('manager.voice.sx.denoiseModelLabel') }}
							<span v-if="denoiser.installed" class="vs-tag">{{
								sizeLabel(denoiser.sizeBytes)
							}}</span></b
						>
						<small
							>{{ $t('manager.voice.sx.denoiseModelHint')
							}}<template v-if="!denoiser.installed">
								· {{ sizeLabel(denoiser.sizeBytes) }}</template
							></small
						>
						<span
							v-if="
								saved.denoiseEnabled &&
								!denoiser.installed &&
								!denoiser.installing &&
								!denoiser.error
							"
							class="vs-tag need vt-stt-denoiser-missing"
							>{{ $t('manager.voice.sx.denoiseNeedDownload') }}</span
						>
					</div>
					<div class="ac">
						<template v-if="denoiser.installing">
							<button
								type="button"
								class="btn sm vt-stt-denoiser-cancel"
								@click="sttDenoiser.cancel()"
							>
								{{ $t('manager.messages.cancelVoiceDownload') }}
							</button>
						</template>
						<template v-else-if="denoiser.installed">
							<button
								type="button"
								class="btn sm vt-stt-denoiser-delete"
								@click="sttDenoiser.remove()"
							>
								{{ $t('manager.voice.sttRemoveModel') }}
							</button>
						</template>
						<template v-else-if="denoiser.error">
							<button
								type="button"
								class="btn sm vt-stt-denoiser-retry"
								@click="sttDenoiser.install()"
							>
								{{ $t('manager.voice.sx.retry') }}
							</button>
						</template>
						<template v-else>
							<button
								type="button"
								class="btn sm vt-stt-denoiser-download"
								:disabled="!denoiser.supported"
								@click="sttDenoiser.install()"
							>
								{{
									$t('manager.voice.sx.download', {
										size: sizeLabel(denoiser.sizeBytes),
									})
								}}
							</button>
						</template>
					</div>
					<div v-if="denoiser.installing" class="full">
						<progress
							class="vs-prog vt-stt-denoiser-bar"
							max="1"
							:value="denoiser.progress"
						></progress>
						<small class="vt-stt-denoiser-percent">{{
							$t('manager.messages.voiceDownloading', {
								percent: Math.round(denoiser.progress * 100),
							})
						}}</small>
					</div>
					<p
						v-if="denoiser.error && !denoiser.installed"
						class="vs-warn vt-stt-denoiser-error full"
					>
						{{ denoiser.error }}
					</p>
				</div>
			</div>
		</template>

		<div class="vs-grp">{{ $t('manager.voice.sx.cleanup') }}</div>
		<VoiceSwitch
			class="vt-stt-technorm"
			:model-value="saved.techNormalize"
			:label="$t('manager.voice.sx.techNormalize')"
			:hint="$t('manager.voice.sx.techNormalizeHint')"
			@change="onTech"
		/>
		<p v-if="errors.tech" class="vs-error" role="alert">{{ errors.tech }}</p>
		<VoiceSwitch
			class="tv4-self-correction"
			:model-value="talkV4.settings.selfCorrection"
			:label="$t('manager.voice.sx.selfCorrection')"
			:hint="$t('manager.voice.sx.selfCorrectionHint')"
			@change="(c: boolean) => talkV4.update({ selfCorrection: c })"
		/>
		<VoiceSwitch
			class="tv4-smart-format"
			:model-value="talkV4.settings.smartFormat"
			:label="$t('manager.voice.sx.smartFormat')"
			:hint="$t('manager.voice.sx.smartFormatHint')"
			@change="(c: boolean) => talkV4.update({ smartFormat: c })"
		/>
		<details class="vs-more vt-stt-dictionary">
			<summary>
				{{ $t('manager.voice.sx.dictionary', { count: dictionaryRules }) }}
			</summary>
			<div class="vs-fld">
				<textarea
					class="tv4-dictionary"
					rows="4"
					spellcheck="false"
					:value="talkV4.settings.dictionary"
					:placeholder="$t('manager.voice.sx.dictionaryPlaceholder')"
					@input="onDictionary"
				></textarea>
				<small>{{ $t('manager.voice.sx.dictionaryHint') }}</small>
			</div>
		</details>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { isDesktopApp } from '../../utils/desktop';
	import {
		enumerateAudioInputs,
		type AudioInputDeviceInfo,
	} from '../stt/audioCapture';
	import {
		sttDenoiser,
		sttModels,
		sttSettings,
		type SttLanguage,
		type SttModelId,
		type SttSettingsPatch,
	} from '../stt/talkMode';
	import { talkV4 } from '../stt/talkV4Settings';
	import { hostOf, remoteBlocked } from '../stt/voiceEndpoint';
	import ApplyStrip from './ApplyStrip.vue';
	import VoiceSegmented from './VoiceSegmented.vue';
	import VoiceSwitch from './VoiceSwitch.vue';

	const MODEL_IDS: SttModelId[] = [
		'tiny',
		'base',
		'small',
		'medium',
		'turbo',
		'gigaam',
	];
	const FALLBACK_BYTES: Record<SttModelId, number> = {
		tiny: 103_609_903,
		base: 160_609_290,
		small: 375_485_327,
		medium: 946_072_270,
		turbo: 1_036_613_791,
		gigaam: 247_400_177,
	};
	const MB = 1024 * 1024;

	interface ModelRow {
		model: SttModelId;
		label: string;
		supported: boolean;
		installed: boolean;
		installing: boolean;
		progress: number;
		error: string | null;
		sizeBytes: number;
	}

	export default defineComponent({
		name: 'VoiceSttSection',
		components: { ApplyStrip, VoiceSegmented, VoiceSwitch },
		data() {
			const s = sttSettings.settings;
			return {
				store: sttSettings,
				sttDenoiser,
				sttModels,
				talkV4,
				desktop: isDesktopApp(),
				serverMode: s.engine === 'cloud',
				draft: { ...s.cloud },
				apiKeyInput: '',
				replacingKey: false,
				errors: {} as Record<string, string>,
				rev: 0,
				audioInputDevices: [] as AudioInputDeviceInfo[],
				deviceChangeHandler: null as (() => void) | null,
			};
		},
		computed: {
			saved() {
				return sttSettings.settings;
			},
			denoiser() {
				return sttDenoiser.info;
			},
			engineOptions(): Array<{ value: string; label: string }> {
				return [
					{
						value: 'local',
						label: this.$t('manager.voice.sx.engineLocal') as string,
					},
					{
						value: 'cloud',
						label: this.$t('manager.voice.sx.engineServer') as string,
					},
				];
			},
			models(): ModelRow[] {
				return MODEL_IDS.map((id) => {
					const it = sttModels.items.find((m) => m.model === id);
					return {
						model: id,
						label:
							it?.label ??
							(this.$t(`manager.voice.sx.modelName.${id}`) as string),
						supported: it ? it.supported : true,
						installed: it?.installed ?? false,
						installing: it?.installing ?? false,
						progress: it?.progress ?? 0,
						error: it?.error ?? null,
						sizeBytes: it?.sizeBytes || FALLBACK_BYTES[id],
					};
				});
			},
			pickBlocked(): boolean {
				return this.models.some((m) => m.installing);
			},
			missingSelectedDevice(): boolean {
				const id = this.saved.inputDeviceId;
				if (!id) return false;
				return !this.audioInputDevices.some((d) => d.deviceId === id);
			},
			dictionaryRules(): number {
				return talkV4.settings.dictionary.split('\n').filter((x) => x.trim())
					.length;
			},
			serverHost(): string {
				return hostOf(this.draft.baseUrl);
			},
			remoteBlockedNow(): boolean {
				return remoteBlocked(this.draft.baseUrl, this.draft.allowRemote);
			},
			dirty(): boolean {
				if (!this.serverMode) return false;
				const s = this.saved;
				return (
					s.engine !== 'cloud' ||
					this.draft.baseUrl !== s.cloud.baseUrl ||
					this.draft.model !== s.cloud.model ||
					this.draft.allowRemote !== s.cloud.allowRemote ||
					this.apiKeyInput.trim() !== ''
				);
			},
			applyBlocked(): boolean {
				return !this.draft.baseUrl.trim() || this.remoteBlockedNow;
			},
			applyBlockedReason(): string {
				if (!this.draft.baseUrl.trim()) {
					return this.$t('manager.voice.sx.needUrl') as string;
				}
				return this.$t('manager.voice.sx.remoteBlockedShort') as string;
			},
		},
		watch: {
			'saved.engine'(next: string) {
				this.serverMode = next === 'cloud';
			},
			'saved.cloud'(next: typeof this.draft, prev: typeof this.draft) {
				const untouched =
					this.draft.baseUrl === prev.baseUrl &&
					this.draft.model === prev.model &&
					this.draft.allowRemote === prev.allowRemote;
				if (untouched) this.draft = { ...next };
			},
			'store.hasApiKey'(has: boolean) {
				if (!has) this.replacingKey = false;
			},
		},
		mounted() {
			void this.refreshAudioInputs();
			if (this.desktop) {
				void sttDenoiser.refresh();
			}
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
			sizeLabel(bytes: number): string {
				const mb = Math.round(bytes / MB);
				return mb >= 1000
					? (this.$t('manager.voice.sx.sizeGb', {
							n: (bytes / (MB * 1024)).toFixed(2),
						}) as string)
					: (this.$t('manager.voice.sx.sizeMb', { n: mb }) as string);
			},
			selectedMissing(m: ModelRow): boolean {
				return (
					m.model === this.saved.localModel &&
					!m.installed &&
					!m.installing &&
					!m.error
				);
			},
			async commit(
				area: string,
				partial: SttSettingsPatch,
				keys?: { apiKey?: string },
			): Promise<boolean> {
				this.errors[area] = '';
				const ok = await sttSettings.patch(partial, keys);
				if (!ok) this.errors[area] = sttSettings.saveError ?? '';
				return ok;
			},
			resetDraft() {
				this.draft = { ...this.saved.cloud };
				this.apiKeyInput = '';
				this.replacingKey = false;
			},
			async onEngine(value: string) {
				if (value === 'cloud') {
					this.serverMode = true;
					return;
				}
				this.serverMode = false;
				this.resetDraft();
				this.errors.server = '';
				if (this.saved.engine === 'local') return;
				if (!(await this.commit('engine', { engine: 'local' }))) {
					this.serverMode = this.saved.engine === 'cloud';
				}
			},
			async onLanguage(e: Event) {
				const el = e.target as HTMLSelectElement;
				const ok = await this.commit('lang', {
					language: el.value as SttLanguage,
				});
				if (!ok) el.value = this.saved.language;
			},
			async onPick(model: SttModelId) {
				if (this.pickBlocked) return;
				const ok = await this.commit('model', { localModel: model });
				if (!ok) this.rev++;
			},
			async onDevice(e: Event) {
				const el = e.target as HTMLSelectElement;
				const ok = await this.commit('device', { inputDeviceId: el.value });
				if (!ok) el.value = this.saved.inputDeviceId;
			},
			async onTech(checked: boolean, el: HTMLInputElement) {
				const ok = await this.commit('tech', { techNormalize: checked });
				if (!ok) el.checked = this.saved.techNormalize;
			},
			async onDenoise(checked: boolean, el: HTMLInputElement) {
				const ok = await this.commit('denoise', { denoiseEnabled: checked });
				if (!ok) el.checked = this.saved.denoiseEnabled;
			},
			onDictionary(e: Event) {
				talkV4.update({
					dictionary: (e.target as HTMLTextAreaElement).value,
				});
			},
			async onClearKey() {
				this.errors.key = '';
				const ok = await sttSettings.clearApiKey();
				if (!ok) this.errors.key = sttSettings.saveError ?? '';
			},
			async applyServer() {
				const key = this.apiKeyInput.trim();
				const ok = await this.commit(
					'server',
					{
						engine: 'cloud',
						cloud: {
							baseUrl: this.draft.baseUrl.trim(),
							model: this.draft.model.trim(),
							allowRemote: this.draft.allowRemote,
						},
					},
					key ? { apiKey: key } : undefined,
				);
				if (!ok) return;
				this.serverMode = this.saved.engine === 'cloud';
				this.resetDraft();
			},
			cancelServer() {
				this.errors.server = '';
				this.serverMode = this.saved.engine === 'cloud';
				this.resetDraft();
			},
		},
	});
</script>
