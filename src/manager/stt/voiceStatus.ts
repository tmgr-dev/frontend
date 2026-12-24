export type VoiceSectionId = 'stt' | 'llm' | 'talk' | 'tts' | 'cmd';
export type StatusTone =
	'done' | 'working' | 'needs' | 'failed' | 'idle' | 'off';

export interface SectionStatus {
	tone: StatusTone | null;
	key: string;
	params: Record<string, string | number>;
}

export interface VoiceBanner {
	section: VoiceSectionId;
	title: string;
	hint: string;
}

export interface VoiceStatusInput {
	stt: {
		engine: 'local' | 'cloud';
		localModel: string;
		localModelId?: string;
		cloudUrl: string;
		cloudModel: string;
		cloudRemoteBlocked: boolean;
		modelInstalled: boolean;
		modelProgress: number | null;
		micDenied: boolean;
	};
	llm: {
		enabled: boolean;
		builtin: boolean;
		builtinModel: string;
		customUrl: string;
		customModel: string;
		customRemoteBlocked: boolean;
		modelLabel: string;
		downloadPercent: number | null;
		serverState: 'running' | 'starting' | 'stopped' | 'error';
	};
	tts: {
		mode: 'off' | 'http' | 'command';
		httpUrl: string;
		httpVoice: string;
		healthy: boolean;
		failing: boolean;
		installedPack: 'ru' | 'en' | null;
	};
	talk: { sendMode: 'auto' | 'explicit'; hotkey: string; bargeIn: boolean };
	customPhrases: number;
}

const st = (
	tone: StatusTone | null,
	key: string,
	params: Record<string, string | number> = {},
): SectionStatus => ({ tone, key, params });

export const sttStatus = (i: VoiceStatusInput): SectionStatus => {
	const s = i.stt;
	if (s.engine === 'local') {
		const isGigaam =
			s.localModelId === 'gigaam' || /^gigaam\b/i.test(s.localModel.trim());
		if (s.modelProgress !== null)
			return st('working', isGigaam ? 'downloadingModel' : 'downloading', {
				name: s.localModel,
				percent: s.modelProgress,
			});
		if (s.modelInstalled)
			return st('done', isGigaam ? 'readyModel' : 'ready', {
				name: s.localModel,
			});
		return st('needs', isGigaam ? 'downloadNeededModel' : 'downloadNeeded', {
			name: s.localModel,
		});
	}
	if (s.cloudRemoteBlocked) return st('needs', 'remoteBlocked');
	if (!s.cloudUrl) return st('needs', 'urlNeeded');
	return st('idle', 'server', { model: s.cloudModel });
};

export const llmStatus = (i: VoiceStatusInput): SectionStatus => {
	const l = i.llm;
	if (!l.enabled) return st('off', 'off');
	if (!l.builtin) {
		if (l.customRemoteBlocked) return st('needs', 'remoteBlocked');
		if (!l.customUrl) return st('needs', 'urlNeeded');
		return st('idle', 'custom', { model: l.customModel });
	}
	if (!l.builtinModel) {
		return l.downloadPercent !== null
			? st('working', 'downloadingModel', { percent: l.downloadPercent })
			: st('needs', 'downloadModel');
	}
	switch (l.serverState) {
		case 'running':
			return st('done', 'running', { name: l.modelLabel });
		case 'starting':
			return st('working', 'starting');
		case 'error':
			return st('failed', 'failed');
		default:
			return st('idle', 'stopped', { name: l.modelLabel });
	}
};

export const ttsStatus = (i: VoiceStatusInput): SectionStatus => {
	const t = i.tts;
	if (t.mode === 'http' && !t.httpUrl) return st('needs', 'notConfigured');
	if (t.mode === 'http' || t.mode === 'command') {
		if (t.failing) return st('failed', 'failed');
		return t.mode === 'http'
			? st('done', 'readyServer', { voice: t.httpVoice })
			: st('done', 'readyCommand');
	}
	if (t.installedPack)
		return st('done', 'readyDevice', { lang: t.installedPack });
	return st('needs', 'downloadVoice');
};

export const talkStatus = (i: VoiceStatusInput): SectionStatus =>
	st(null, i.talk.bargeIn ? 'summaryBarge' : 'summary', {
		mode: i.talk.sendMode,
		hotkey: i.talk.hotkey,
	});

export const commandsStatus = (i: VoiceStatusInput): SectionStatus =>
	st(null, i.customPhrases ? 'custom' : 'builtinOnly', {
		count: i.customPhrases,
	});

export const sectionStatuses = (
	i: VoiceStatusInput,
): Record<VoiceSectionId, SectionStatus> => ({
	stt: sttStatus(i),
	llm: llmStatus(i),
	talk: talkStatus(i),
	tts: ttsStatus(i),
	cmd: commandsStatus(i),
});

export const problemBanners = (
	i: VoiceStatusInput,
	t: (key: string) => string,
): VoiceBanner[] => {
	const out: VoiceBanner[] = [];
	const s = sectionStatuses(i);
	if (i.stt.micDenied)
		out.push({
			section: 'stt',
			title: t('manager.voice.banner.micTitle'),
			hint: t('manager.voice.banner.micHint'),
		});
	if (s.stt.tone === 'failed')
		out.push({
			section: 'stt',
			title: t('manager.voice.banner.sttTitle'),
			hint: '',
		});
	if (s.llm.tone === 'failed')
		out.push({
			section: 'llm',
			title: t('manager.voice.banner.llmTitle'),
			hint: t('manager.voice.banner.llmHint'),
		});
	if (s.tts.tone === 'failed')
		out.push({
			section: 'tts',
			title: t('manager.voice.banner.ttsTitle'),
			hint: t('manager.voice.banner.ttsHint'),
		});
	return out;
};
