import {
	problemBanners,
	sectionStatuses,
	type VoiceStatusInput,
} from '../stt/voiceStatus';

const base = (): VoiceStatusInput => ({
	stt: {
		engine: 'local',
		localModel: 'small',
		cloudUrl: '',
		cloudModel: '',
		cloudRemoteBlocked: false,
		modelInstalled: true,
		modelProgress: null,
		micDenied: false,
	},
	llm: {
		enabled: true,
		builtin: true,
		builtinModel: 'qwen',
		customUrl: '',
		customModel: '',
		customRemoteBlocked: false,
		modelLabel: 'Qwen',
		downloadPercent: null,
		serverState: 'running',
	},
	tts: {
		mode: 'off',
		httpUrl: '',
		httpVoice: '',
		healthy: true,
		failing: false,
		installedPack: 'ru',
	},
	talk: { sendMode: 'explicit', hotkey: 'Alt+Space', bargeIn: false },
	customPhrases: 0,
});

const tone = (
	i: VoiceStatusInput,
	k: keyof ReturnType<typeof sectionStatuses>,
) => sectionStatuses(i)[k];

describe('voiceStatus', () => {
	it('stt: ready, downloading, download needed', () => {
		const i = base();
		expect(tone(i, 'stt')).toMatchObject({ tone: 'done', key: 'ready' });
		i.stt.modelProgress = 40;
		expect(tone(i, 'stt')).toMatchObject({
			tone: 'working',
			key: 'downloading',
		});
		i.stt.modelProgress = null;
		i.stt.modelInstalled = false;
		expect(tone(i, 'stt')).toMatchObject({
			tone: 'needs',
			key: 'downloadNeeded',
		});
	});

	it('stt: drops Whisper prefix keys when GigaAM v4 is selected', () => {
		const i = base();
		i.stt.localModelId = 'gigaam';
		i.stt.localModel = 'GigaAM v4 (Russian + IT, offline)';
		expect(tone(i, 'stt')).toMatchObject({
			tone: 'done',
			key: 'readyModel',
			params: { name: 'GigaAM v4 (Russian + IT, offline)' },
		});
		i.stt.modelProgress = 50;
		expect(tone(i, 'stt')).toMatchObject({
			tone: 'working',
			key: 'downloadingModel',
		});
		i.stt.modelProgress = null;
		i.stt.modelInstalled = false;
		expect(tone(i, 'stt')).toMatchObject({
			tone: 'needs',
			key: 'downloadNeededModel',
		});
	});

	it('stt server: url needed, blocked, configured', () => {
		const i = base();
		i.stt.engine = 'cloud';
		expect(tone(i, 'stt').key).toBe('urlNeeded');
		i.stt.cloudUrl = 'http://x:1';
		expect(tone(i, 'stt')).toMatchObject({ tone: 'idle', key: 'server' });
		i.stt.cloudRemoteBlocked = true;
		expect(tone(i, 'stt').key).toBe('remoteBlocked');
	});

	it('llm: off, running, starting, stopped, failed, no model, custom', () => {
		const i = base();
		expect(tone(i, 'llm').tone).toBe('done');
		i.llm.serverState = 'starting';
		expect(tone(i, 'llm').tone).toBe('working');
		i.llm.serverState = 'stopped';
		expect(tone(i, 'llm')).toMatchObject({ tone: 'idle', key: 'stopped' });
		i.llm.serverState = 'error';
		expect(tone(i, 'llm').tone).toBe('failed');
		i.llm.builtinModel = '';
		i.llm.downloadPercent = 12;
		expect(tone(i, 'llm').key).toBe('downloadingModel');
		i.llm.downloadPercent = null;
		expect(tone(i, 'llm').key).toBe('downloadModel');
		i.llm.builtin = false;
		expect(tone(i, 'llm').key).toBe('urlNeeded');
		i.llm.customUrl = 'http://a';
		expect(tone(i, 'llm').key).toBe('custom');
		i.llm.enabled = false;
		expect(tone(i, 'llm').tone).toBe('off');
	});

	it('tts: device, server, command, failing, not configured, none', () => {
		const i = base();
		expect(tone(i, 'tts').key).toBe('readyDevice');
		i.tts.installedPack = null;
		expect(tone(i, 'tts').key).toBe('downloadVoice');
		i.tts.mode = 'http';
		expect(tone(i, 'tts').key).toBe('notConfigured');
		i.tts.httpUrl = 'http://v';
		expect(tone(i, 'tts').key).toBe('readyServer');
		i.tts.mode = 'command';
		expect(tone(i, 'tts').key).toBe('readyCommand');
		i.tts.failing = true;
		expect(tone(i, 'tts').tone).toBe('failed');
	});

	it('talk and commands have no tone', () => {
		const i = base();
		expect(tone(i, 'talk')).toMatchObject({ tone: null, key: 'summary' });
		i.talk.bargeIn = true;
		expect(tone(i, 'talk').key).toBe('summaryBarge');
		expect(tone(i, 'cmd').key).toBe('builtinOnly');
		i.customPhrases = 3;
		expect(tone(i, 'cmd')).toMatchObject({ key: 'custom' });
	});

	it('banners list each failure and denied microphone', () => {
		const i = base();
		expect(problemBanners(i, (k) => k)).toEqual([]);
		i.llm.serverState = 'error';
		i.tts.mode = 'command';
		i.tts.failing = true;
		i.stt.micDenied = true;
		const b = problemBanners(i, (k) => k).map((x) => x.section);
		expect(b).toEqual(['stt', 'llm', 'tts']);
	});
});
