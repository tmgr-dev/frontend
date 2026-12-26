import {
	base64ToPcm16,
	CHUNK_SAMPLES_20MS,
	float32ToPcm16,
	pcm16ToBase64,
	pcm16ToFloat32,
	resampleLinear,
	rmsLevel,
	TARGET_SAMPLE_RATE,
	VoiceAudioEngine,
} from '../audioEngine';

function createFakeAudioEnv(sampleRate = 48_000) {
	const tracks = [
		{ enabled: true, stop: jest.fn() },
		{ enabled: true, stop: jest.fn() },
	];
	const stream = {
		getAudioTracks: () => tracks,
		getTracks: () => tracks,
	} as unknown as MediaStream;

	const scheduledSources: Array<{
		buffer: unknown;
		connect: jest.Mock;
		disconnect: jest.Mock;
		start: jest.Mock;
		stop: jest.Mock;
		onended: (() => void) | null;
	}> = [];

	const processor = {
		connect: jest.fn(),
		disconnect: jest.fn(),
		onaudioprocess: null as ((e: AudioProcessingEvent) => void) | null,
	};
	const sourceNode = { connect: jest.fn(), disconnect: jest.fn() };
	const gainNode = {
		gain: { value: 1 },
		connect: jest.fn(),
		disconnect: jest.fn(),
	};

	const ctx = {
		sampleRate,
		state: 'running',
		currentTime: 10,
		destination: {},
		resume: jest.fn().mockResolvedValue(undefined),
		close: jest.fn().mockImplementation(async () => {
			ctx.state = 'closed';
		}),
		setSinkId: jest.fn().mockResolvedValue(undefined),
		createMediaStreamSource: jest.fn().mockReturnValue(sourceNode),
		createGain: jest.fn().mockReturnValue(gainNode),
		createScriptProcessor: jest.fn().mockReturnValue(processor),
		createBuffer: jest
			.fn()
			.mockImplementation((_ch: number, len: number, rate: number) => ({
				duration: len / rate,
				copyToChannel: jest.fn(),
				getChannelData: () => new Float32Array(len),
			})),
		createBufferSource: jest.fn().mockImplementation(() => {
			const src = {
				buffer: null as unknown,
				connect: jest.fn(),
				disconnect: jest.fn(),
				start: jest.fn(),
				stop: jest.fn(),
				onended: null as (() => void) | null,
			};
			scheduledSources.push(src);
			return src;
		}),
	};

	const getUserMedia = jest.fn().mockResolvedValue(stream);
	const enumerateDevices = jest.fn().mockResolvedValue([
		{ deviceId: 'mic-1', kind: 'audioinput', label: 'MacBook Pro Mic' },
		{ deviceId: 'spk-1', kind: 'audiooutput', label: 'MacBook Pro Speakers' },
		{ deviceId: 'cam-1', kind: 'videoinput', label: 'FaceTime Camera' },
	]);

	return {
		tracks,
		ctx,
		processor,
		sourceNode,
		gainNode,
		scheduledSources,
		getUserMedia,
		enumerateDevices,
	};
}

describe('audioEngine DSP helpers', () => {
	it('resamples 48kHz to 24kHz cleanly', () => {
		const input = new Float32Array(960);
		for (let i = 0; i < input.length; i++) input[i] = Math.sin(i / 20);
		const out = resampleLinear(input, 48_000, TARGET_SAMPLE_RATE);
		expect(out.length).toBe(480);
	});

	it('round-trips PCM16 <-> base64 and float32', () => {
		const floats = new Float32Array([0, 0.5, -0.5, 1, -1]);
		const pcm = float32ToPcm16(floats);
		const b64 = pcm16ToBase64(pcm);
		const decoded = base64ToPcm16(b64);
		expect(Array.from(decoded)).toEqual(Array.from(pcm));
		const back = pcm16ToFloat32(decoded);
		expect(back[1]).toBeCloseTo(0.5, 2);
		expect(back[2]).toBeCloseTo(-0.5, 2);
	});

	it('computes RMS level', () => {
		expect(rmsLevel(new Float32Array([0, 0, 0]))).toBe(0);
		expect(rmsLevel(new Float32Array([0.5, -0.5, 0.5, -0.5]))).toBeCloseTo(
			0.5,
			4,
		);
	});
});

describe('VoiceAudioEngine', () => {
	it('requests echo-cancelled mono mic, resamples to 24kHz chunks, and releases all tracks on stop', async () => {
		const env = createFakeAudioEnv(48_000);
		const chunks: string[] = [];
		const engine = new VoiceAudioEngine(
			{
				onAudioChunk: (b64) => chunks.push(b64),
				onBargeIn: jest.fn(),
			},
			{
				getUserMedia: env.getUserMedia,
				enumerateDevices: env.enumerateDevices,
				createAudioContext: () => env.ctx as unknown as AudioContext,
			},
		);

		await engine.start({ inputDeviceId: 'mic-1', outputDeviceId: 'spk-1' });
		expect(env.getUserMedia).toHaveBeenCalledWith({
			audio: expect.objectContaining({
				echoCancellation: true,
				noiseSuppression: true,
				autoGainControl: true,
				channelCount: 1,
				deviceId: { ideal: 'mic-1' },
			}),
		});
		expect(env.ctx.setSinkId).toHaveBeenCalledWith('spk-1');

		// 960 samples at 48kHz -> 480 samples at 24kHz (exact 20ms chunk)
		engine.processInputFrame(new Float32Array(960).fill(0.1));
		expect(chunks).toHaveLength(1);
		expect(base64ToPcm16(chunks[0]).length).toBe(CHUNK_SAMPLES_20MS);

		await engine.stop();
		expect(engine.isRunning()).toBe(false);
		expect(env.tracks[0].stop).toHaveBeenCalledTimes(1);
		expect(env.tracks[1].stop).toHaveBeenCalledTimes(1);
		expect(env.sourceNode.disconnect).toHaveBeenCalledTimes(1);
		expect(env.processor.disconnect).toHaveBeenCalledTimes(1);
		expect(env.gainNode.disconnect).toHaveBeenCalledTimes(1);
		expect(env.ctx.close).toHaveBeenCalledTimes(1);
	});

	it('schedules gapless playback and stops all active sources immediately on clearPlayback', async () => {
		const env = createFakeAudioEnv(24_000);
		const engine = new VoiceAudioEngine(
			{ onAudioChunk: jest.fn(), onBargeIn: jest.fn() },
			{
				getUserMedia: env.getUserMedia,
				createAudioContext: () => env.ctx as unknown as AudioContext,
			},
		);
		await engine.start();

		const chunk = pcm16ToBase64(new Int16Array(480).fill(1000));
		engine.enqueuePlayback(chunk);
		engine.enqueuePlayback(chunk);

		expect(env.scheduledSources).toHaveLength(2);
		const t0 = env.scheduledSources[0].start.mock.calls[0][0] as number;
		const t1 = env.scheduledSources[1].start.mock.calls[0][0] as number;
		expect(t1).toBeCloseTo(t0 + 0.02, 4);

		engine.clearPlayback();
		expect(env.scheduledSources[0].stop).toHaveBeenCalledTimes(1);
		expect(env.scheduledSources[1].stop).toHaveBeenCalledTimes(1);
		expect(env.scheduledSources[0].disconnect).toHaveBeenCalledTimes(1);
		expect(env.scheduledSources[1].disconnect).toHaveBeenCalledTimes(1);

		await engine.stop();
	});

	it('triggers local barge-in when speaking over assistant and respects mute', async () => {
		const env = createFakeAudioEnv(24_000);
		let now = 1000;
		const onBargeIn = jest.fn();
		const engine = new VoiceAudioEngine(
			{ onAudioChunk: jest.fn(), onBargeIn },
			{
				getUserMedia: env.getUserMedia,
				createAudioContext: () => env.ctx as unknown as AudioContext,
				now: () => now,
			},
		);
		await engine.start();
		engine.enqueuePlayback(pcm16ToBase64(new Int16Array(480).fill(500)));

		const loud = new Float32Array(480).fill(0.2);

		// Not speaking -> no barge-in
		engine.setAssistantSpeaking(false);
		engine.processInputFrame(loud);
		engine.processInputFrame(loud);
		expect(onBargeIn).not.toHaveBeenCalled();

		// Muted while speaking -> no barge-in
		engine.setAssistantSpeaking(true);
		engine.setMuted(true);
		engine.processInputFrame(loud);
		engine.processInputFrame(loud);
		expect(onBargeIn).not.toHaveBeenCalled();

		// Unmuted while speaking -> 2 loud frames (40ms) do NOT trigger barge-in; 8 consecutive loud frames (160ms) do
		engine.setMuted(false);
		for (let i = 0; i < 7; i++) {
			now += 20;
			engine.processInputFrame(loud);
		}
		expect(onBargeIn).not.toHaveBeenCalled();
		now += 20;
		engine.processInputFrame(loud);
		expect(onBargeIn).toHaveBeenCalledTimes(1);
		expect(env.scheduledSources[0].stop).toHaveBeenCalledTimes(1);

		await engine.stop();
	});

	it('resets muted state on stop() and falls back to default mic on OverconstrainedError', async () => {
		const env = createFakeAudioEnv(24_000);
		const overconstrained = Object.assign(new Error('Device unplugged'), {
			name: 'OverconstrainedError',
		});
		const stream = {
			getAudioTracks: () => env.tracks,
			getTracks: () => env.tracks,
		} as unknown as MediaStream;
		const getUserMedia = jest
			.fn()
			.mockRejectedValueOnce(overconstrained)
			.mockResolvedValueOnce(stream);

		const engine = new VoiceAudioEngine(
			{ onAudioChunk: jest.fn(), onBargeIn: jest.fn() },
			{
				getUserMedia,
				createAudioContext: () => env.ctx as unknown as AudioContext,
			},
		);

		await engine.start({ inputDeviceId: 'unplugged-airpods' });
		expect(getUserMedia).toHaveBeenCalledTimes(2);
		expect(getUserMedia).toHaveBeenNthCalledWith(1, {
			audio: expect.objectContaining({
				deviceId: { ideal: 'unplugged-airpods' },
			}),
		});
		expect(getUserMedia).toHaveBeenNthCalledWith(2, {
			audio: expect.not.objectContaining({ deviceId: expect.anything() }),
		});

		engine.setMuted(true);
		expect(engine.isMuted()).toBe(true);
		await engine.stop();
		expect(engine.isMuted()).toBe(false);
	});

	it('enumerates input and output devices', async () => {
		const env = createFakeAudioEnv(24_000);
		const engine = new VoiceAudioEngine(
			{ onAudioChunk: jest.fn(), onBargeIn: jest.fn() },
			{ enumerateDevices: env.enumerateDevices },
		);
		const { inputs, outputs } = await engine.listDevices();
		expect(inputs).toEqual([
			{ deviceId: 'mic-1', label: 'MacBook Pro Mic', kind: 'audioinput' },
		]);
		expect(outputs).toEqual([
			{
				deviceId: 'spk-1',
				label: 'MacBook Pro Speakers',
				kind: 'audiooutput',
			},
		]);
	});

	it('stops late-acquired tracks if stop() is called while getUserMedia is pending', async () => {
		const env = createFakeAudioEnv(24_000);
		let resolveGum!: (s: MediaStream) => void;
		const pendingGum = new Promise<MediaStream>((resolve) => {
			resolveGum = resolve;
		});
		const stream = {
			getAudioTracks: () => env.tracks,
			getTracks: () => env.tracks,
		} as unknown as MediaStream;

		const engine = new VoiceAudioEngine(
			{ onAudioChunk: jest.fn(), onBargeIn: jest.fn() },
			{
				getUserMedia: () => pendingGum,
				createAudioContext: () => env.ctx as unknown as AudioContext,
			},
		);

		const startPromise = engine.start();
		await engine.stop();
		resolveGum(stream);
		await startPromise;

		expect(engine.isRunning()).toBe(false);
		expect(env.tracks[0].stop).toHaveBeenCalledTimes(1);
		expect(env.tracks[1].stop).toHaveBeenCalledTimes(1);
	});
});
