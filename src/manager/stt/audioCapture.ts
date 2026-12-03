export const TARGET_SAMPLE_RATE = 16_000;
const PRE_ROLL_MS = 300;
const MIN_SPEECH_MS = 240;
const SILENCE_HANGOVER_MS = 850;
const MAX_UTTERANCE_MS = 25_000;
const LEVEL_THROTTLE_MS = 40;
const BARGE_PRE_ROLL_MS = 600;
const BARGE_GAP_TOLERANCE_MS = 120;

export interface VadConfig {
	speechStartRms: number;
	speechContinueRms: number;
	gain: number;
}

export type VadPresetName = 'normal' | 'whisper';

export const VAD_PRESETS: Record<VadPresetName, VadConfig> = {
	normal: { speechStartRms: 0.018, speechContinueRms: 0.011, gain: 1 },
	whisper: { speechStartRms: 0.006, speechContinueRms: 0.004, gain: 3 },
};

export interface AudioInputDeviceInfo {
	deviceId: string;
	label: string;
}

export const enumerateAudioInputs = async (): Promise<
	AudioInputDeviceInfo[]
> => {
	if (
		typeof navigator === 'undefined' ||
		!navigator.mediaDevices?.enumerateDevices
	) {
		return [];
	}
	try {
		const devices = await navigator.mediaDevices.enumerateDevices();
		const seen = new Set<string>();
		const out: AudioInputDeviceInfo[] = [];
		let unnamedIdx = 1;
		for (const d of devices) {
			if (d.kind !== 'audioinput') continue;
			if (!d.deviceId || d.deviceId === 'default' || seen.has(d.deviceId)) {
				continue;
			}
			seen.add(d.deviceId);
			const label = d.label?.trim() || `Microphone ${unnamedIdx++}`;
			out.push({ deviceId: d.deviceId, label });
		}
		return out;
	} catch {
		return [];
	}
};

export interface CaptureSegment {
	pcm16Base64: string;
	sampleRate: number;
	durationMs: number;
}

export interface AudioCaptureCallbacks {
	onLevel: (level: number, speaking: boolean) => void;
	onSegment: (segment: CaptureSegment) => void;
	onError: (reason: string) => void;
	onBargeIn?: () => void;
}

export const resampleToTarget = (
	input: Float32Array,
	inputRate: number,
	targetRate = TARGET_SAMPLE_RATE,
): Float32Array => {
	if (inputRate === targetRate || input.length === 0) return input;
	const ratio = inputRate / targetRate;
	const outLen = Math.max(1, Math.round(input.length / ratio));
	const out = new Float32Array(outLen);
	for (let i = 0; i < outLen; i++) {
		const srcPos = i * ratio;
		const idx = Math.floor(srcPos);
		const frac = srcPos - idx;
		const a = input[idx] ?? 0;
		const b = input[Math.min(idx + 1, input.length - 1)] ?? a;
		out[i] = a + (b - a) * frac;
	}
	return out;
};

export const float32ToPcm16Base64 = (samples: Float32Array): string => {
	const bytes = new Uint8Array(samples.length * 2);
	const view = new DataView(bytes.buffer);
	for (let i = 0; i < samples.length; i++) {
		const clamped = Math.max(-1, Math.min(1, samples[i]));
		const val =
			clamped < 0 ? Math.round(clamped * 32768) : Math.round(clamped * 32767);
		view.setInt16(i * 2, val, true);
	}
	let binary = '';
	const chunk = 0x8000;
	for (let i = 0; i < bytes.length; i += chunk) {
		binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
	}
	return btoa(binary);
};

export const computeRms = (samples: Float32Array): number => {
	if (samples.length === 0) return 0;
	let sum = 0;
	for (let i = 0; i < samples.length; i++) {
		sum += samples[i] * samples[i];
	}
	return Math.sqrt(sum / samples.length);
};

export class SttAudioCapture {
	private stream: MediaStream | null = null;
	private ctx: AudioContext | null = null;
	private source: MediaStreamAudioSourceNode | null = null;
	private worklet: AudioWorkletNode | null = null;
	private processor: ScriptProcessorNode | null = null;
	private silentGain: GainNode | null = null;
	private paused = false;
	private pttMode = false;
	private stopped = false;

	private preRollChunks: Float32Array[] = [];
	private preRollSamples = 0;
	private speechChunks: Float32Array[] = [];
	private speechSamples = 0;
	private inSpeech = false;
	private silenceSamples = 0;
	private lastLevelAt = 0;
	private vad: VadConfig = VAD_PRESETS.normal;
	private bargeIn: { thresholdRms: number; sustainMs: number } | null = null;
	private bargeArmed = false;
	private bargeAdopted = false;
	private bargePre: Float32Array[] = [];
	private bargePreSamples = 0;
	private bargeRunMs = 0;
	private bargeBelowMs = 0;

	constructor(private readonly callbacks: AudioCaptureCallbacks) {}

	activeDeviceId(): string | null {
		const track = this.stream?.getAudioTracks()[0];
		return track?.getSettings().deviceId ?? null;
	}

	async start(pttMode = false, deviceId?: string): Promise<void> {
		this.stopped = false;
		this.pttMode = pttMode;
		this.paused = false;
		this.resetBuffers();

		if (!navigator.mediaDevices?.getUserMedia) {
			throw new Error('microphone capture is not supported in this browser');
		}
		const baseAudio: MediaTrackConstraints = {
			echoCancellation: true,
			noiseSuppression: true,
			autoGainControl: true,
			channelCount: 1,
		};
		const trimmedId = deviceId?.trim();
		let stream: MediaStream;
		if (trimmedId) {
			try {
				stream = await navigator.mediaDevices.getUserMedia({
					audio: { ...baseAudio, deviceId: { ideal: trimmedId } },
				});
			} catch {
				stream = await navigator.mediaDevices.getUserMedia({
					audio: baseAudio,
				});
			}
		} else {
			stream = await navigator.mediaDevices.getUserMedia({ audio: baseAudio });
		}
		if (this.stopped) {
			stream.getTracks().forEach((t) => t.stop());
			return;
		}
		this.stream = stream;
		for (const track of stream.getAudioTracks()) {
			track.addEventListener('ended', () => {
				if (!this.stopped) {
					this.callbacks.onError('microphone disconnected');
				}
			});
		}

		const AudioCtx =
			window.AudioContext ||
			(window as unknown as { webkitAudioContext: typeof AudioContext })
				.webkitAudioContext;
		const ctx = new AudioCtx();
		this.ctx = ctx;
		if (ctx.state === 'suspended') {
			await ctx.resume();
		}
		const source = ctx.createMediaStreamSource(stream);
		this.source = source;
		const silent = ctx.createGain();
		silent.gain.value = 0;
		this.silentGain = silent;

		let attachedWorklet = false;
		if (ctx.audioWorklet) {
			try {
				await ctx.audioWorklet.addModule('/stt-worklet.js');
				if (this.stopped) return;
				const node = new AudioWorkletNode(ctx, 'stt-capture-processor');
				node.port.onmessage = (event: MessageEvent<Float32Array>) => {
					if (event.data instanceof Float32Array) {
						this.onPcmFrame(event.data, ctx.sampleRate);
					}
				};
				source.connect(node);
				node.connect(silent);
				silent.connect(ctx.destination);
				this.worklet = node;
				attachedWorklet = true;
			} catch {
				attachedWorklet = false;
			}
		}

		if (!attachedWorklet && !this.stopped) {
			const proc = ctx.createScriptProcessor(4096, 1, 1);
			proc.onaudioprocess = (ev) => {
				const ch = ev.inputBuffer.getChannelData(0);
				this.onPcmFrame(new Float32Array(ch), ctx.sampleRate);
			};
			source.connect(proc);
			proc.connect(silent);
			silent.connect(ctx.destination);
			this.processor = proc;
		}
	}

	setPaused(paused: boolean): void {
		if (this.paused === paused) return;
		this.paused = paused;
		this.resetBargeState();
		if (!paused) {
			if (!this.bargeAdopted) this.resetBuffers();
			this.bargeAdopted = false;
		}
		if (paused) {
			this.bargeArmed = this.bargeIn !== null;
			this.discardPending();
		}
	}

	setVadPreset(name: VadPresetName): void {
		this.vad = VAD_PRESETS[name];
	}

	setBargeInMonitor(
		opts: { thresholdRms: number; sustainMs: number } | null,
	): void {
		this.bargeIn = opts;
		this.bargeArmed = opts !== null;
		this.resetBargeState();
	}

	discardPending(): void {
		this.bargeAdopted = false;
		this.resetBuffers();
		this.callbacks.onLevel(0, false);
	}

	setPttMode(ptt: boolean): void {
		if (this.pttMode === ptt) return;
		if (this.pttMode && !ptt) {
			this.flushSpeech(true);
		}
		this.pttMode = ptt;
		if (ptt) {
			this.resetBuffers();
			this.inSpeech = true;
		}
	}

	flushPtt(): void {
		if (this.pttMode) {
			this.flushSpeech(true);
		}
	}

	stop(): void {
		this.stopped = true;
		this.resetBuffers();
		if (this.worklet) {
			this.worklet.port.onmessage = null;
			try {
				this.worklet.disconnect();
			} catch {}
			this.worklet = null;
		}
		if (this.processor) {
			this.processor.onaudioprocess = null;
			try {
				this.processor.disconnect();
			} catch {}
			this.processor = null;
		}
		if (this.source) {
			try {
				this.source.disconnect();
			} catch {}
			this.source = null;
		}
		if (this.silentGain) {
			try {
				this.silentGain.disconnect();
			} catch {}
			this.silentGain = null;
		}
		if (this.ctx) {
			void this.ctx.close().catch(() => undefined);
			this.ctx = null;
		}
		if (this.stream) {
			this.stream.getTracks().forEach((t) => t.stop());
			this.stream = null;
		}
		this.callbacks.onLevel(0, false);
	}

	private resetBuffers(): void {
		this.preRollChunks = [];
		this.preRollSamples = 0;
		this.speechChunks = [];
		this.speechSamples = 0;
		this.inSpeech = false;
		this.silenceSamples = 0;
	}

	private resetBargeState(): void {
		this.bargePre = [];
		this.bargePreSamples = 0;
		this.bargeRunMs = 0;
		this.bargeBelowMs = 0;
	}

	private monitorBargeIn(frame: Float32Array, rms: number): void {
		const cfg = this.bargeIn;
		if (!cfg) return;
		this.bargePre.push(frame);
		this.bargePreSamples += frame.length;
		const preMax = Math.round((TARGET_SAMPLE_RATE * BARGE_PRE_ROLL_MS) / 1000);
		while (this.bargePreSamples > preMax && this.bargePre.length > 1) {
			const dropped = this.bargePre.shift();
			if (dropped) this.bargePreSamples -= dropped.length;
		}
		const frameMs = (frame.length * 1000) / TARGET_SAMPLE_RATE;
		if (rms >= cfg.thresholdRms) {
			this.bargeRunMs += frameMs;
			this.bargeBelowMs = 0;
		} else {
			this.bargeBelowMs += frameMs;
			if (this.bargeBelowMs >= BARGE_GAP_TOLERANCE_MS) this.bargeRunMs = 0;
		}
		if (this.bargeRunMs < cfg.sustainMs) return;
		this.speechChunks = this.bargePre;
		this.speechSamples = this.bargePreSamples;
		this.inSpeech = true;
		this.silenceSamples = 0;
		this.bargeArmed = false;
		this.bargeAdopted = true;
		this.bargePre = [];
		this.bargePreSamples = 0;
		this.bargeRunMs = 0;
		this.bargeBelowMs = 0;
		this.callbacks.onBargeIn?.();
	}

	private onPcmFrame(raw: Float32Array, inputRate: number): void {
		if (this.stopped) return;
		if (this.paused && (this.pttMode || !this.bargeArmed)) return;
		let frame = resampleToTarget(raw, inputRate, TARGET_SAMPLE_RATE);
		if (!this.pttMode && this.vad.gain !== 1) {
			const gain = this.vad.gain;
			const amplified = new Float32Array(frame.length);
			for (let i = 0; i < frame.length; i++) {
				amplified[i] = Math.max(-1, Math.min(1, frame[i] * gain));
			}
			frame = amplified;
		}
		const rms = computeRms(frame);
		if (this.paused) {
			this.monitorBargeIn(frame, rms / this.vad.gain);
			return;
		}
		const now = Date.now();
		const normalizedLevel = Math.min(1, rms * 10);
		if (now - this.lastLevelAt >= LEVEL_THROTTLE_MS) {
			this.lastLevelAt = now;
			this.callbacks.onLevel(normalizedLevel, this.inSpeech || this.pttMode);
		}

		const maxSamples = Math.round(
			(TARGET_SAMPLE_RATE * MAX_UTTERANCE_MS) / 1000,
		);
		if (this.pttMode) {
			this.speechChunks.push(frame);
			this.speechSamples += frame.length;
			if (this.speechSamples >= maxSamples) {
				this.flushSpeech(true);
				this.inSpeech = true;
			}
			return;
		}

		const preRollMax = Math.round((TARGET_SAMPLE_RATE * PRE_ROLL_MS) / 1000);
		const silenceMax = Math.round(
			(TARGET_SAMPLE_RATE * SILENCE_HANGOVER_MS) / 1000,
		);

		if (!this.inSpeech) {
			this.preRollChunks.push(frame);
			this.preRollSamples += frame.length;
			while (
				this.preRollSamples > preRollMax &&
				this.preRollChunks.length > 1
			) {
				const dropped = this.preRollChunks.shift();
				if (dropped) this.preRollSamples -= dropped.length;
			}
			if (rms >= this.vad.speechStartRms) {
				this.inSpeech = true;
				this.silenceSamples = 0;
				this.speechChunks = [...this.preRollChunks];
				this.speechSamples = this.preRollSamples;
				this.preRollChunks = [];
				this.preRollSamples = 0;
				this.callbacks.onLevel(normalizedLevel, true);
			}
			return;
		}

		this.speechChunks.push(frame);
		this.speechSamples += frame.length;
		if (rms >= this.vad.speechContinueRms) {
			this.silenceSamples = 0;
		} else {
			this.silenceSamples += frame.length;
		}

		if (this.silenceSamples >= silenceMax || this.speechSamples >= maxSamples) {
			this.flushSpeech(false);
		}
	}

	private flushSpeech(fromPtt: boolean): void {
		const minSamples = Math.round((TARGET_SAMPLE_RATE * MIN_SPEECH_MS) / 1000);
		const total = this.speechSamples;
		const chunks = this.speechChunks;
		this.speechChunks = [];
		this.speechSamples = 0;
		this.inSpeech = false;
		this.silenceSamples = 0;
		if (total < minSamples) return;
		const merged = new Float32Array(total);
		let offset = 0;
		for (const chunk of chunks) {
			merged.set(chunk, offset);
			offset += chunk.length;
		}
		if (!fromPtt && computeRms(merged) < this.vad.speechContinueRms * 0.7) {
			return;
		}
		const durationMs = Math.round((total / TARGET_SAMPLE_RATE) * 1000);
		this.callbacks.onSegment({
			pcm16Base64: float32ToPcm16Base64(merged),
			sampleRate: TARGET_SAMPLE_RATE,
			durationMs,
		});
	}
}
