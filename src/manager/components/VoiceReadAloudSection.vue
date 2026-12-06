<template>
	<div class="vs-stack">
		<p v-if="error" class="vs-error" role="alert">{{ error }}</p>
		<VoiceSwitch
			class="vt-stt-autoread"
			:model-value="sttSettings.settings.autoReadReplies"
			:label="$t('manager.voice.sy.tts.autoRead')"
			:hint="$t('manager.voice.sy.tts.autoReadHint')"
			@change="onAutoRead"
		/>
		<div v-if="packs.length" class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.onDeviceTitle') }}</span>
			<div
				v-for="p in packs"
				:key="p.lang"
				:class="['vs-mrow', `vt-pack-${p.lang}`]"
			>
				<span class="nm">
					<b>{{ languageName(p.lang) }}</b>
					<span v-if="p.installed && !p.installing" class="vs-tag">
						{{ $t('manager.voice.packInstalled') }}
					</span>
				</span>
				<template v-if="p.installing">
					<span class="vs-hint">
						{{
							$t('manager.messages.voiceDownloading', {
								percent: Math.round(p.progress * 100),
							})
						}}
					</span>
					<button type="button" class="btn sm" @click="p.cancel()">
						{{ $t('manager.messages.cancelVoiceDownload') }}
					</button>
					<progress class="vs-prog" :value="p.progress" max="1"></progress>
				</template>
				<template v-else-if="p.installed">
					<button type="button" class="btn sm" @click="onRemovePack(p)">
						{{
							$t('manager.messages.removeVoice', {
								language: languageName(p.lang),
							})
						}}
					</button>
				</template>
				<template v-else>
					<span v-if="p.error" class="vs-error">
						{{
							$t('manager.messages.voiceDownloadFailed', {
								language: languageName(p.lang),
							})
						}}
					</span>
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
		<div class="vs-grp">{{ $t('manager.voice.sy.tts.externalGroup') }}</div>
		<div class="vs-fld">
			<span class="vs-lbl">{{ $t('manager.voice.sy.tts.useLabel') }}</span>
			<VoiceSegmented
				:model-value="draft.mode"
				:options="modeOptions"
				:label="$t('manager.voice.sy.tts.useLabel')"
				@update:model-value="setMode"
			/>
			<small>{{ $t('manager.voice.sy.tts.useHint') }}</small>
		</div>
		<template v-if="draft.mode === 'http'">
			<div class="vs-stack vs-group">
				<label class="vs-fld">
					<span class="vs-lbl">{{ $t('manager.voice.baseUrl') }}</span>
					<input
						v-model="draft.http.baseUrl"
						class="vt-url"
						type="text"
						placeholder="http://127.0.0.1:8000"
					/>
				</label>
				<div class="vs-row2">
					<label class="vs-fld vs-grow">
						<span class="vs-lbl">{{ $t('manager.voice.model') }}</span>
						<input
							v-model="draft.http.model"
							class="vt-model"
							type="text"
							placeholder="v4_ru"
						/>
					</label>
					<label class="vs-fld vs-grow">
						<span class="vs-lbl">{{ $t('manager.voice.voice') }}</span>
						<input
							v-model="draft.http.voice"
							class="vt-voice"
							type="text"
							placeholder="xenia"
						/>
					</label>
				</div>
				<label class="vs-switch-row">
					<span class="vs-switch-text">
						<b>{{ $t('manager.voice.allowRemote') }}</b>
						<small>{{ $t('manager.voice.sy.tts.remoteHint') }}</small>
					</span>
					<input
						v-model="draft.http.allowRemote"
						class="vt-remote vs-switch"
						type="checkbox"
						role="switch"
					/>
				</label>
				<p v-if="showRemoteWarning" class="vs-warn vt-warn">
					{{ $t('manager.voice.remoteWarning') }}
				</p>
			</div>
		</template>
		<template v-else-if="draft.mode === 'command'">
			<fieldset class="vs-stack vs-group vt-argv">
				<legend class="vs-lbl">{{ $t('manager.voice.arguments') }}</legend>
				<span class="vs-hint">{{ $t('manager.voice.argv') }}</span>
				<div v-for="(_, i) in draft.command.argv" :key="i" class="vs-argr">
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
				<small class="vt-empty-note">
					{{ $t('manager.voice.emptyArgumentsNote') }}
				</small>
			</fieldset>
			<label class="vs-fld">
				<span class="vs-lbl">{{ $t('manager.voice.timeout') }}</span>
				<span class="vs-row2">
					<input
						v-model.number="draft.command.timeoutSecs"
						class="vt-timeout vs-num"
						type="number"
						min="1"
						max="120"
						step="1"
						:aria-label="$t('manager.voice.timeout')"
					/>
					<small>{{ $t('manager.voice.sy.tts.timeoutUnit') }}</small>
				</span>
			</label>
			<p v-if="timeoutInvalid" class="vs-error vt-timeout-error">
				{{ $t('manager.voice.timeoutInvalid') }}
			</p>
			<small class="vt-note">{{ $t('manager.voice.commandNote') }}</small>
		</template>
		<ApplyStrip
			:dirty="dirty"
			:saving="store.saving"
			:blocked="applyBlocked"
			:blocked-reason="applyBlockedReason"
			:error="store.saveError ?? ''"
			@apply="onApply"
			@cancel="onCancel"
		/>
		<template v-if="draft.mode !== 'off'">
			<div class="vs-grp">{{ $t('manager.voice.sy.tts.testGroup') }}</div>
			<label class="vs-fld">
				<span class="vs-lbl">{{ $t('manager.voice.testPhrase') }}</span>
				<input v-model="phrase" class="vt-phrase" type="text" />
			</label>
			<div class="vs-row2">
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
			<small :class="['vs-why', 'vt-test-note']">
				{{
					dirty
						? $t('manager.voice.sy.tts.testBlocked')
						: $t('manager.voice.sy.tts.testNote')
				}}
			</small>
			<p v-if="store.testError" class="vs-error vt-test-error" role="alert">
				{{ store.testError }}
			</p>
			<p class="vs-hint vt-status" aria-live="polite">
				<b>{{ $t('manager.voice.status') }}:</b> {{ statusText }}
			</p>
			<p
				v-if="store.health?.lastError"
				class="vs-error vt-last-error"
				aria-live="polite"
			>
				{{ $t('manager.voice.lastError', { error: store.health.lastError }) }}
			</p>
		</template>
		<details class="vs-more vt-silero-wrap">
			<summary class="vt-silero">{{ $t('manager.voice.silero') }}</summary>
			<div class="vs-stack vt-hint">
				<small>{{ $t('manager.voice.sileroHint') }}</small>
				<small class="vt-guide-links">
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
				</small>
				<div class="vs-code">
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
				<small>{{ $t('manager.voice.sileroStep2Hint') }}</small>
				<small>{{ $t('manager.voice.sileroVoicesHint') }}</small>
				<small>{{ $t('manager.voice.sileroFieldsHint') }}</small>
				<button
					type="button"
					class="btn sm vt-silero-fill"
					@click="onFillSileroDefaults"
				>
					{{ $t('manager.voice.fillSileroDefaults') }}
				</button>
			</div>
		</details>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { copyText } from '../format';
	import { sttSettings } from '../stt/talkMode';
	import {
		externalVoice,
		type ExternalMode,
		type ExternalSettings,
	} from '../tts/externalVoice';
	import { speaker } from '../tts/speaker';
	import { voicePacks, type PackLang } from '../tts/voicePack';
	import ApplyStrip from './ApplyStrip.vue';
	import VoiceSegmented from './VoiceSegmented.vue';
	import VoiceSwitch from './VoiceSwitch.vue';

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
	const remoteBlocked = (url: string, allowRemote: boolean): boolean => {
		if (!url.trim() || allowRemote) return false;
		try {
			return !LOOPBACK.test(new URL(url.trim()).hostname);
		} catch {
			return false;
		}
	};
	const timeoutValue = (v: unknown): number | null | 'empty' => {
		if (v === '' || v === null || v === undefined) return 'empty';
		return Number.isInteger(v) && (v as number) >= 1 && (v as number) <= 120
			? (v as number)
			: null;
	};

	export default defineComponent({
		name: 'VoiceReadAloudSection',
		components: { ApplyStrip, VoiceSegmented, VoiceSwitch },
		data() {
			return {
				store: externalVoice,
				sttSettings,
				draft: clone(externalVoice.settings),
				error: '',
				phrase: this.$t('manager.voice.testPhraseDefault') as string,
				sileroCommand: SILERO_CMD,
				sileroCopied: false,
			};
		},
		computed: {
			packs() {
				return [voicePacks.en, voicePacks.ru].filter((p) => p.supported);
			},
			modeOptions(): Array<{ value: string; label: string }> {
				return [
					{ value: 'off', label: this.$t('manager.voice.sy.tts.modeOff') },
					{ value: 'http', label: this.$t('manager.voice.sy.tts.modeServer') },
					{
						value: 'command',
						label: this.$t('manager.voice.sy.tts.modeCommand'),
					},
				];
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
			applyBlocked(): boolean {
				return (
					this.timeoutInvalid ||
					(this.draft.mode === 'http' &&
						remoteBlocked(this.draft.http.baseUrl, this.draft.http.allowRemote))
				);
			},
			applyBlockedReason(): string {
				if (this.timeoutInvalid)
					return this.$t('manager.voice.timeoutInvalid') as string;
				return this.$t('manager.voice.sy.tts.blockedRemote') as string;
			},
			statusText(): string {
				const h = this.store.health;
				if (!h || h.mode === 'off')
					return this.$t('manager.voice.statusOff') as string;
				if (!h.configured)
					return this.$t('manager.voice.statusNotConfigured') as string;
				return h.healthy
					? (this.$t('manager.voice.statusReady') as string)
					: (this.$t('manager.voice.statusFailing') as string);
			},
		},
		watch: {
			'store.settings'(next: ExternalSettings, prev: ExternalSettings) {
				if (same(this.draft, prev)) this.draft = clone(next);
			},
		},
		methods: {
			async onAutoRead(on: boolean, el: HTMLInputElement) {
				this.error = '';
				const ok = await sttSettings.patch({ autoReadReplies: on });
				if (ok) return;
				el.checked = sttSettings.settings.autoReadReplies;
				this.error = sttSettings.saveError ?? '';
			},
			languageName(lang: PackLang): string {
				return this.$t(`manager.messages.languageName.${lang}`) as string;
			},
			onRemovePack(p: (typeof voicePacks)[PackLang]) {
				speaker.stop();
				void p.remove();
			},
			setMode(value: string) {
				this.draft.mode = value as ExternalMode;
			},
			async onApply() {
				const d = clone(this.draft);
				d.command.argv = d.command.argv
					.map((a) => a.trim())
					.filter((a) => a.length > 0);
				const timeout = timeoutValue(d.command.timeoutSecs);
				d.command.timeoutSecs =
					typeof timeout === 'number' ? timeout : DEFAULT_TIMEOUT;
				if (await this.store.save(d)) this.draft = clone(this.store.settings);
			},
			onCancel() {
				this.draft = clone(this.store.settings);
			},
			onTest() {
				void this.store.test(this.phrase.trim() || undefined);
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
