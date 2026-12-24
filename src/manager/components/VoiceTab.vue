<template>
	<div class="e2e vt vs">
		<div v-for="b in banners" :key="b.section" class="vs-ban" role="status">
			<Icon name="alert" />
			<div class="tx">
				<b>{{ b.title }}</b>
				<span v-if="b.hint">{{ b.hint }}</span>
			</div>
			<button type="button" class="btn sm vs-fix" @click="goto(b.section)">
				{{ $t('manager.voice.fix') }}
			</button>
			<button
				v-if="b.section === 'stt' && micDenied"
				type="button"
				class="btn sm vs-recheck"
				@click="checkMic"
			>
				{{ $t('manager.voice.checkAgain') }}
			</button>
		</div>
		<VoiceSection
			v-for="s in sections"
			:key="s.id"
			:id="s.id"
			:title="$t(`manager.voice.sections.${s.id}`)"
			:status="statusText(s.id)"
			:tone="statuses[s.id].tone"
			:open="open[s.id]"
			@toggle="open[s.id] = !open[s.id]"
		>
			<template #icon><Icon :name="s.icon" /></template>
			<component :is="s.comp" />
		</VoiceSection>
		<template v-if="isMacDesktop">
			<VoiceSection
				id="sysVoice"
				:title="$t('manager.systemVoice.title')"
				:status="sysVoiceSummary"
				:tone="systemVoice.settings.enabled ? 'done' : 'off'"
				:open="openSys.sysVoice"
				@toggle="openSys.sysVoice = !openSys.sysVoice"
			>
				<template #icon><Icon name="mic" /></template>
				<SystemVoiceCard />
			</VoiceSection>
			<VoiceSection
				id="sysPower"
				:title="$t('manager.systemVoice.power.title')"
				:status="sysPowerSummary"
				:tone="null"
				:open="openSys.sysPower"
				@toggle="openSys.sysPower = !openSys.sysPower"
			>
				<template #icon><Icon name="bolt" /></template>
				<SystemVoicePowerFeatures />
			</VoiceSection>
			<VoiceSection
				id="sysStats"
				:title="$t('manager.systemVoiceStats.title')"
				:status="sysStatsSummary"
				:tone="null"
				:open="openSys.sysStats"
				@toggle="openSys.sysStats = !openSys.sysStats"
			>
				<template #icon><Icon name="file" /></template>
				<SystemVoiceStats />
			</VoiceSection>
		</template>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { desktopPlatform, isDesktopApp } from '../../utils/desktop';
	import { localLlm } from '../stt/localLlm';
	import { systemVoice } from '../stt/systemVoice';
	import {
		fetchSystemVoiceStats,
		formatTimeSaved,
		type DictationStats,
	} from '../stt/systemVoiceStats';
	import { sttModels, sttSettings } from '../stt/talkMode';
	import { talkV4 } from '../stt/talkV4Settings';
	import {
		problemBanners,
		sectionStatuses,
		type VoiceSectionId,
		type VoiceStatusInput,
	} from '../stt/voiceStatus';
	import { externalVoice } from '../tts/externalVoice';
	import { voicePacks } from '../tts/voicePack';
	import Icon from './Icon.vue';
	import SystemVoiceCard from './SystemVoiceCard.vue';
	import SystemVoicePowerFeatures from './SystemVoicePowerFeatures.vue';
	import SystemVoiceStats from './SystemVoiceStats.vue';
	import VoiceCommandsSection from './VoiceCommandsSection.vue';
	import VoiceLlmSection from './VoiceLlmSection.vue';
	import VoiceReadAloudSection from './VoiceReadAloudSection.vue';
	import VoiceSection from './VoiceSection.vue';
	import VoiceSttSection from './VoiceSttSection.vue';
	import VoiceTalkSection from './VoiceTalkSection.vue';

	const LOOPBACK = /^(localhost|127(\.\d{1,3}){3}|\[::1\]|::1)$/i;

	const remoteBlocked = (url: string, allowRemote: boolean): boolean => {
		if (!url.trim() || allowRemote) return false;
		try {
			return !LOOPBACK.test(new URL(url.trim()).hostname);
		} catch {
			return false;
		}
	};

	const phraseCount = (...lists: string[]): number =>
		lists.reduce((n, s) => n + s.split(',').filter((x) => x.trim()).length, 0);

	export default defineComponent({
		name: 'ManagerVoiceTab',
		components: {
			Icon,
			VoiceSection,
			SystemVoiceCard,
			SystemVoicePowerFeatures,
			SystemVoiceStats,
		},
		data() {
			return {
				sections: [
					{ id: 'stt', icon: 'mic', comp: VoiceSttSection },
					{ id: 'llm', icon: 'bolt', comp: VoiceLlmSection },
					{ id: 'talk', icon: 'wave', comp: VoiceTalkSection },
					{ id: 'tts', icon: 'speak', comp: VoiceReadAloudSection },
					{ id: 'cmd', icon: 'term', comp: VoiceCommandsSection },
				] as Array<{ id: VoiceSectionId; icon: string; comp: object }>,
				open: {
					stt: false,
					llm: false,
					talk: false,
					tts: false,
					cmd: false,
				} as Record<VoiceSectionId, boolean>,
				openSys: {
					sysVoice: false,
					sysPower: false,
					sysStats: false,
				},
				systemVoice,
				sysStats: null as DictationStats | null,
				micDenied: false,
			};
		},
		computed: {
			isMacDesktop(): boolean {
				return isDesktopApp() && desktopPlatform() === 'macos';
			},
			sysVoiceSummary(): string {
				if (this.systemVoice.settings.enabled) {
					return this.$t('manager.voice.st.sysVoice.ready', {
						hotkey: this.systemVoice.settings.hotkey,
					}) as string;
				}
				return this.$t('manager.voice.st.sysVoice.off') as string;
			},
			sysPowerSummary(): string {
				const modes = this.$t(
					this.systemVoice.settings.autoModesEnabled
						? 'manager.voice.st.sysPower.modesOn'
						: 'manager.voice.st.sysPower.modesOff',
				) as string;
				const terms = this.systemVoice.settings.dictionaryTerms.length;
				if (terms > 0) {
					return this.$t('manager.voice.st.sysPower.summary', {
						terms,
						modes,
					}) as string;
				}
				return modes;
			},
			sysStatsSummary(): string {
				if (this.sysStats && this.sysStats.totalWords > 0) {
					return this.$t('manager.voice.st.sysStats.summary', {
						words: this.sysStats.totalWords,
						saved: formatTimeSaved(this.sysStats.timeSavedMs),
					}) as string;
				}
				return this.$t('manager.voice.st.sysStats.localHistory') as string;
			},
			statusInput(): VoiceStatusInput {
				const s = sttSettings.settings;
				const m = sttModels.items.find((x) => x.model === s.localModel);
				const llm = s.llm;
				const catalog = localLlm.items.find((x) => x.id === llm.builtinModel);
				const downloadKey = Object.keys(localLlm.progress)[0];
				const ext = externalVoice.settings;
				const h = externalVoice.health;
				const pack = voicePacks.ru.installed
					? 'ru'
					: voicePacks.en.installed
						? 'en'
						: null;
				const builtin =
					!!llm.builtinModel ||
					(localLlm.status.supported && !llm.baseUrl.trim());
				return {
					stt: {
						engine: s.engine,
						localModel: m?.label ?? s.localModel,
						localModelId: s.localModel,
						cloudUrl: s.cloud.baseUrl.trim(),
						cloudModel: s.cloud.model || 'whisper-1',
						cloudRemoteBlocked: remoteBlocked(
							s.cloud.baseUrl,
							s.cloud.allowRemote,
						),
						modelInstalled: m ? m.installed : false,
						modelProgress: m?.installing ? Math.round(m.progress * 100) : null,
						micDenied: this.micDenied,
					},
					llm: {
						enabled: llm.enabled,
						builtin,
						builtinModel: llm.builtinModel ?? '',
						customUrl: llm.baseUrl.trim(),
						customModel: llm.model,
						customRemoteBlocked: remoteBlocked(llm.baseUrl, llm.allowRemote),
						modelLabel:
							catalog?.label ?? localLlm.status.activeModelLabel ?? '',
						downloadPercent:
							localLlm.downloading && downloadKey
								? Math.round((localLlm.progress[downloadKey] ?? 0) * 100)
								: null,
						serverState: localLlm.status.state,
					},
					tts: {
						mode: ext.mode,
						httpUrl: ext.http.baseUrl.trim(),
						httpVoice: ext.http.voice,
						healthy: h?.healthy ?? true,
						failing: ext.mode !== 'off' && !!h && h.configured && !h.healthy,
						installedPack: pack,
					},
					talk: {
						sendMode: s.sendMode,
						hotkey: s.pttHotkey.replace(/\+/g, ' + '),
						bargeIn: talkV4.settings.bargeIn,
					},
					customPhrases: phraseCount(
						s.wakePhrases,
						s.sleepPhrases,
						s.sendPhrases,
						s.allowBackgroundFocus ? s.focusPhrases : '',
					),
				};
			},
			statuses() {
				return sectionStatuses(this.statusInput);
			},
			banners() {
				return problemBanners(this.statusInput, (k) => this.$t(k) as string);
			},
		},
		mounted() {
			void sttSettings.load();
			void sttModels.refresh();
			void externalVoice.load();
			if (!localLlm.loaded) void localLlm.refresh();
			for (const p of [voicePacks.en, voicePacks.ru]) {
				if (p.statusRequested) continue;
				p.statusRequested = true;
				void p.refresh();
			}
			void this.checkMic();
			if (this.isMacDesktop) {
				void fetchSystemVoiceStats('all')
					.then((stats) => {
						this.sysStats = stats;
					})
					.catch(() => null);
			}
		},
		methods: {
			statusText(id: VoiceSectionId): string {
				const st = this.statuses[id];
				const params: Record<string, string | number> = { ...st.params };
				if (id === 'talk') {
					params.mode = this.$t(
						params.mode === 'auto'
							? 'manager.voice.st.talk.modeAuto'
							: 'manager.voice.st.talk.modeConfirm',
					) as string;
				}
				if (id === 'tts' && params.lang) {
					params.lang = this.$t(
						`manager.messages.languageName.${params.lang}`,
					) as string;
				}
				return this.$t(`manager.voice.st.${id}.${st.key}`, params) as string;
			},
			goto(id: VoiceSectionId) {
				this.open[id] = true;
				void this.$nextTick(() => {
					document
						.getElementById(`vs-${id}`)
						?.scrollIntoView?.({ block: 'start', behavior: 'smooth' });
				});
			},
			async checkMic() {
				try {
					const res = await navigator.permissions?.query({
						name: 'microphone' as PermissionName,
					});
					this.micDenied = res?.state === 'denied';
				} catch {
					this.micDenied = false;
				}
			},
		},
	});
</script>
