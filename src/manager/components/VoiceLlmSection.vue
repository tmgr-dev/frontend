<template>
	<div class="vs-sx vt-llm-section">
		<VoiceSwitch
			class="vt-llm-enabled"
			:model-value="llmOn"
			:label="$t('manager.voice.sx.llmSwitch')"
			:hint="$t('manager.voice.sx.llmSwitchHint')"
			@change="onEnable"
		/>
		<p v-if="errors.enable" class="vs-error" role="alert">
			{{ errors.enable }}
		</p>
		<small v-if="!llmOn" class="vt-llm-off-note">{{
			$t('manager.voice.sx.llmOffNote')
		}}</small>
		<template v-else>
			<LocalLlmPanel v-model:mode="mode" />

			<div v-if="effectiveMode === 'custom'" class="vs-draft vt-llm-custom">
				<label class="vs-fld">
					<span class="vs-lbl">{{ $t('manager.voice.llmBaseUrl') }}</span>
					<input
						v-model="draft.baseUrl"
						class="vt-llm-url"
						type="url"
						spellcheck="false"
						placeholder="http://127.0.0.1:11434/v1"
					/>
				</label>
				<label class="vs-fld">
					<span class="vs-lbl">{{ $t('manager.voice.llmModel') }}</span>
					<input
						v-model="draft.model"
						class="vt-llm-model"
						type="text"
						spellcheck="false"
						placeholder="qwen2.5:7b"
					/>
				</label>
				<div v-if="store.hasLlmApiKey && !replacingKey" class="vs-fld">
					<span class="vs-lbl">{{ $t('manager.voice.llmApiKey') }}</span>
					<div class="vs-krow vt-llm-key-saved">
						<span class="vs-tag ok vs-ktag">{{
							$t('manager.voice.sx.keySaved')
						}}</span>
						<button
							type="button"
							class="btn sm vt-llm-key-replace"
							@click="replacingKey = true"
						>
							{{ $t('manager.voice.sx.replace') }}
						</button>
						<button
							type="button"
							class="btn sm vt-llm-clear-key"
							:disabled="store.saving"
							@click="onClearKey"
						>
							{{ $t('manager.voice.sx.clear') }}
						</button>
					</div>
					<p v-if="errors.key" class="vs-error" role="alert">
						{{ errors.key }}
					</p>
				</div>
				<label v-else class="vs-fld">
					<span class="vs-lbl">{{ $t('manager.voice.llmApiKey') }}</span>
					<input
						v-model="apiKeyInput"
						class="vt-llm-key"
						type="password"
						autocomplete="off"
						:placeholder="$t('manager.voice.sx.keyOptional')"
					/>
					<small>{{ $t('manager.voice.sx.keyHelp') }}</small>
				</label>
				<VoiceSwitch
					v-model="draft.allowRemote"
					class="vt-llm-remote"
					:label="$t('manager.voice.sx.allowRemote')"
					:hint="$t('manager.voice.sx.allowRemoteHint')"
				/>
				<p v-if="remoteBlockedNow" class="vs-warn vt-llm-remote-blocked">
					{{ $t('manager.voice.sx.remoteBlocked') }}
				</p>
				<p v-else-if="draft.allowRemote" class="vs-warn vt-llm-remote-warn">
					{{ $t('manager.voice.sx.textSentTo', { host: customHost }) }}
				</p>
				<ApplyStrip
					:dirty="dirty"
					:saving="store.saving"
					:blocked="applyBlocked"
					:blocked-reason="applyBlockedReason"
					:error="errors.custom"
					@apply="applyCustom"
					@cancel="cancelCustom"
				/>
			</div>

			<div class="vs-grp">{{ $t('manager.voice.sx.useTo') }}</div>
			<VoiceSwitch
				class="vt-llm-resolve"
				:model-value="saved.llm.resolveCommands"
				:label="$t('manager.voice.llmResolveCommands')"
				:hint="$t('manager.voice.sx.resolveHint')"
				@change="
					(c: boolean, el: HTMLInputElement) => onFlag('resolveCommands', c, el)
				"
			/>
			<VoiceSwitch
				class="vt-llm-polish"
				:model-value="saved.llm.polishDictation"
				:label="$t('manager.voice.llmPolishDictation')"
				:hint="$t('manager.voice.sx.polishHint')"
				@change="
					(c: boolean, el: HTMLInputElement) => onFlag('polishDictation', c, el)
				"
			/>
			<p v-if="errors.flag" class="vs-error" role="alert">{{ errors.flag }}</p>
			<VoiceSwitch
				class="vt-llm-suggest"
				:model-value="saved.llm.suggestCommands"
				:label="$t('manager.voice.sx.suggest')"
				:hint="$t('manager.voice.sx.suggestHint')"
				:disabled="suggestEndpoint === null"
				:disabled-reason="$t('manager.voice.sx.suggestNeeds')"
				@change="onSuggestToggle"
			/>
			<p v-if="errors.suggest" class="vs-error" role="alert">
				{{ errors.suggest }}
			</p>
			<p v-if="suggestOffNote" class="vs-warn vt-llm-suggest-off">
				{{ $t('manager.voice.sx.suggestOff') }}
			</p>
			<div
				v-if="confirmRemote"
				class="vs-warn vt-llm-suggest-confirm"
				role="alert"
			>
				<span>{{
					$t('manager.voice.sx.suggestConfirm', { host: suggestHost })
				}}</span>
				<button
					type="button"
					class="btn sm vt-llm-suggest-ok"
					@click="confirmSuggest"
				>
					{{ $t('manager.voice.sx.allow') }}
				</button>
				<button
					type="button"
					class="btn sm vt-llm-suggest-no"
					@click="confirmRemote = false"
				>
					{{ $t('manager.voice.cancel') }}
				</button>
			</div>
			<details class="vs-more vt-llm-suggest-note">
				<summary>{{ $t('manager.voice.sx.sentTitle') }}</summary>
				<small>{{ $t('manager.voice.llmSuggestCommandsNote') }}</small>
			</details>
		</template>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { localLlm } from '../stt/localLlm';
	import { sttSettings } from '../stt/talkMode';
	import {
		endpointOrigin,
		hostOf,
		isLoopback,
		remoteBlocked,
	} from '../stt/voiceEndpoint';
	import type { VoiceLlmSettings } from '../stt/voiceLlm';
	import ApplyStrip from './ApplyStrip.vue';
	import LocalLlmPanel from './LocalLlmPanel.vue';
	import VoiceSwitch from './VoiceSwitch.vue';

	type Mode = 'builtin' | 'custom';

	const initialMode = (llm: VoiceLlmSettings): Mode => {
		if (llm.builtinModel) return 'builtin';
		return llm.enabled && llm.baseUrl.trim() ? 'custom' : 'builtin';
	};

	const pickCustom = (llm: VoiceLlmSettings) => ({
		baseUrl: llm.baseUrl,
		model: llm.model,
		allowRemote: llm.allowRemote,
	});

	export default defineComponent({
		name: 'VoiceLlmSection',
		components: { ApplyStrip, LocalLlmPanel, VoiceSwitch },
		data() {
			const llm = sttSettings.settings.llm;
			return {
				store: sttSettings,
				llmStore: localLlm,
				llmOn: llm.enabled,
				mode: initialMode(llm) as Mode,
				draft: pickCustom(llm),
				apiKeyInput: '',
				replacingKey: false,
				errors: {} as Record<string, string>,
				confirmRemote: false,
				suggestOffNote: false,
			};
		},
		computed: {
			saved() {
				return sttSettings.settings;
			},
			effectiveMode(): Mode {
				return localLlm.status.supported ? this.mode : 'custom';
			},
			remoteBlockedNow(): boolean {
				return remoteBlocked(this.draft.baseUrl, this.draft.allowRemote);
			},
			customHost(): string {
				return hostOf(this.draft.baseUrl);
			},
			dirty(): boolean {
				if (this.effectiveMode !== 'custom') return false;
				const s = this.saved.llm;
				return (
					!s.enabled ||
					!!s.builtinModel ||
					this.draft.baseUrl !== s.baseUrl ||
					this.draft.model !== s.model ||
					this.draft.allowRemote !== s.allowRemote ||
					this.apiKeyInput.trim() !== ''
				);
			},
			applyBlocked(): boolean {
				return !this.draft.baseUrl.trim() || this.remoteBlockedNow;
			},
			applyBlockedReason(): string {
				return this.$t(
					this.draft.baseUrl.trim()
						? 'manager.voice.sx.remoteBlockedShort'
						: 'manager.voice.sx.needUrl',
				) as string;
			},
			suggestEndpoint(): string | null {
				const llm = this.saved.llm;
				if (!llm.enabled) return null;
				if (llm.builtinModel) return 'builtin';
				return endpointOrigin(llm.baseUrl);
			},
			suggestHost(): string {
				return hostOf(this.saved.llm.baseUrl);
			},
		},
		watch: {
			'store.loaded'(loaded: boolean) {
				if (loaded) this.mode = initialMode(this.saved.llm);
			},
			'saved.llm.enabled'(next: boolean) {
				this.llmOn = next;
			},
			'saved.llm.builtinModel'(next: string) {
				if (next) this.mode = 'builtin';
			},
			'saved.llm'(next: VoiceLlmSettings, prev: VoiceLlmSettings) {
				const untouched =
					this.draft.baseUrl === prev.baseUrl &&
					this.draft.model === prev.model &&
					this.draft.allowRemote === prev.allowRemote;
				if (untouched) this.draft = pickCustom(next);
				if (
					prev.suggestCommands &&
					!next.suggestCommands &&
					(next.baseUrl !== prev.baseUrl ||
						(next.builtinModel ?? '') !== (prev.builtinModel ?? ''))
				) {
					this.suggestOffNote = true;
				}
			},
			'store.hasLlmApiKey'(has: boolean) {
				if (!has) this.replacingKey = false;
			},
		},
		methods: {
			async commit(
				area: string,
				partial: Partial<VoiceLlmSettings>,
				keys?: { llmApiKey?: string },
			): Promise<boolean> {
				this.errors[area] = '';
				const ok = await sttSettings.patch({ llm: partial }, keys);
				if (!ok) this.errors[area] = sttSettings.saveError ?? '';
				return ok;
			},
			resetDraft() {
				this.draft = pickCustom(this.saved.llm);
				this.apiKeyInput = '';
				this.replacingKey = false;
			},
			async onEnable(checked: boolean, el: HTMLInputElement) {
				this.llmOn = checked;
				const s = this.saved.llm;
				if (checked && s.enabled) return;
				if (!checked && !s.enabled) return;
				if (checked && !s.builtinModel && !s.baseUrl.trim()) return;
				const ok = await this.commit('enable', { enabled: checked });
				if (!ok) {
					this.llmOn = s.enabled;
					el.checked = s.enabled;
				}
			},
			async onFlag(
				key: 'resolveCommands' | 'polishDictation',
				checked: boolean,
				el: HTMLInputElement,
			) {
				const ok = await this.commit('flag', { [key]: checked });
				if (!ok) el.checked = this.saved.llm[key];
			},
			async onClearKey() {
				this.errors.key = '';
				const ok = await sttSettings.clearLlmApiKey();
				if (!ok) this.errors.key = sttSettings.saveError ?? '';
			},
			async applyCustom() {
				const key = this.apiKeyInput.trim();
				const ok = await this.commit(
					'custom',
					{
						enabled: true,
						builtinModel: '',
						baseUrl: this.draft.baseUrl.trim(),
						model: this.draft.model.trim(),
						allowRemote: this.draft.allowRemote,
					},
					key ? { llmApiKey: key } : undefined,
				);
				if (!ok) return;
				this.resetDraft();
				const state = localLlm.status.state;
				if (state === 'running' || state === 'starting') {
					void localLlm.stop();
				}
			},
			cancelCustom() {
				this.errors.custom = '';
				this.llmOn = this.saved.llm.enabled;
				this.mode = initialMode(this.saved.llm);
				this.resetDraft();
			},
			async onSuggestToggle(checked: boolean, el: HTMLInputElement) {
				this.suggestOffNote = false;
				this.confirmRemote = false;
				if (!checked) {
					const ok = await this.commit('suggest', {
						suggestCommands: false,
						suggestCommandsOrigin: '',
					});
					if (!ok) el.checked = true;
					return;
				}
				const endpoint = this.suggestEndpoint;
				if (endpoint === null) {
					el.checked = false;
					return;
				}
				if (endpoint !== 'builtin' && !isLoopback(this.saved.llm.baseUrl)) {
					el.checked = false;
					this.confirmRemote = true;
					return;
				}
				const ok = await this.commit('suggest', {
					suggestCommands: true,
					suggestCommandsOrigin: endpoint,
				});
				if (!ok) el.checked = false;
			},
			async confirmSuggest() {
				const endpoint = this.suggestEndpoint;
				this.confirmRemote = false;
				if (endpoint === null) return;
				await this.commit('suggest', {
					suggestCommands: true,
					suggestCommandsOrigin: endpoint,
				});
			},
		},
	});
</script>
