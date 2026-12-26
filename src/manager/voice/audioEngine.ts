import type { AudioDeviceOption } from './types';

export const TARGET_SAMPLE_RATE = 24_000;
export const CHUNK_SAMPLES_20MS = 480;
const BARGE_IN_RMS_THRESHOLD = 0.045;
const BARGE_IN_CONSECUTIVE_CHUNKS = 8;
const BARGE_IN_COOLDOWN_MS = 600;
const SPEECH_START_RMS_THRESHOLD = 0.03;
const SPEECH_START_CONSECUTIVE_CHUNKS = 2;
const SPEECH_START_COOLDOWN_MS = 1200;
const SPEECH_SILENCE_RESET_MS = 700;

const WORKLET_CODE = `
class PcmCaptureProcessor extends AudioWorkletProcessor {
  process(inputs) {
    const input = inputs[0];
    if (input && input[0] && input[0].length > 0) {
      this.port.postMessage(new Float32Array(input[0]));
    }
    return true;
  }
}
registerProcessor('tmgr-pcm-capture', PcmCaptureProcessor);
`;

export function resampleLinear(
	input: Float32Array,
	fromRate: number,
	toRate: number,
): Float32Array {
	if (input.length === 0 || fromRate <= 0 || toRate <= 0) {
		return new Float32Array(0);
	}
	if (fromRate === toRate) {
		return new Float32Array(input);
	}
	const ratio = fromRate / toRate;
	const outLength = Math.max(1, Math.floor(input.length / ratio));
	const out = new Float32Array(outLength);
	for (let i = 0; i < outLength; i++) {
		const srcPos = i * ratio;
		const idx = Math.floor(srcPos);
		const frac = srcPos - idx;
		const a = input[idx] ?? 0;
		const b = input[Math.min(idx + 1, input.length - 1)] ?? a;
		out[i] = a + (b - a) * frac;
	}
	return out;
}

export function float32ToPcm16(samples: Float32Array): Int16Array {
	const out = new Int16Array(samples.length);
	for (let i = 0; i < samples.length; i++) {
		const s = Math.max(-1, Math.min(1, samples[i]));
		out[i] = s < 0 ? Math.round(s * 0x8000) : Math.round(s * 0x7fff);
	}
	return out;
}

export function pcm16ToFloat32(pcm: Int16Array): Float32Array {
	const out = new Float32Array(pcm.length);
	for (let i = 0; i < pcm.length; i++) {
		out[i] = pcm[i] / 0x8000;
	}
	return out;
}

export function pcm16ToBase64(pcm: Int16Array): string {
	const bytes = new Uint8Array(pcm.buffer, pcm.byteOffset, pcm.byteLength);
	if (typeof Buffer !== 'undefined') {
		return Buffer.from(bytes).toString('base64');
	}
	let binary = '';
	const step = 0x8000;
	for (let i = 0; i < bytes.length; i += step) {
		binary += String.fromCharCode(...bytes.subarray(i, i + step));
	}
	return btoa(binary);
}

export function base64ToPcm16(b64: string): Int16Array {
	if (!b64) return new Int16Array(0);
	let bytes: Uint8Array;
	if (typeof Buffer !== 'undefined') {
		const buf = Buffer.from(b64, 'base64');
		bytes = new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
	} else {
		const binary = atob(b64);
		bytes = new Uint8Array(binary.length);
		for (let i = 0; i < binary.length; i++) {
			bytes[i] = binary.charCodeAt(i);
		}
	}
	const evenLen = bytes.byteLength - (bytes.byteLength % 2);
	const copy = new Uint8Array(evenLen);
	copy.set(bytes.subarray(0, evenLen));
	return new Int16Array(copy.buffer);
}

export function rmsLevel(samples: Float32Array): number {
	if (samples.length === 0) return 0;
	let sum = 0;
	for (let i = 0; i < samples.length; i++) {
		sum += samples[i] * samples[i];
	}
	return Math.sqrt(sum / samples.length);
}

export interface AudioEngineCallbacks {
	onAudioChunk: (pcm16Base64: string) => void;
	onBargeIn: () => void;
	onSpeechStart?: () => void;
	onInputLevel?: (level: number) => void;
}

export interface AudioPreprocessor {
	process(pcm16: Int16Array, sampleRate: number): Int16Array;
	reset?(): void;
}

export interface AudioEngineEnv {
	getUserMedia?: (constraints: MediaStreamConstraints) => Promise<MediaStream>;
	enumerateDevices?: () => Promise<MediaDeviceInfo[]>;
	createAudioContext?: (opts?: AudioContextOptions) => AudioContext;
	now?: () => number;
	preprocessor?: AudioPreprocessor;
}

type SinkCapableContext = AudioContext & {
	setSinkId?: (sinkId: string) => Promise<void>;
};

export class VoiceAudioEngine {
	private callbacks: AudioEngineCallbacks;
	private env: AudioEngineEnv;

	private stream: MediaStream | null = null;
	private ctx: SinkCapableContext | null = null;
	private sourceNode: MediaStreamAudioSourceNode | null = null;
	private captureNode: AudioNode | null = null;
	private silentGain: GainNode | null = null;
	private workletUrl: string | null = null;

	private activeSources = new Set<AudioBufferSourceNode>();
	private nextPlaybackTime = 0;
	private pcmRemainder: number[] = [];
	private startSeq = 0;

	private running = false;
	private muted = false;
	private assistantSpeaking = false;
	private bargeInHits = 0;
	private lastBargeInMs = 0;
	private speechHits = 0;
	private inSpeech = false;
	private lastSpeechActivityMs = 0;
	private lastSpeechStartMs = 0;
	private inputDeviceId = '';
	private outputDeviceId = '';

	constructor(callbacks: AudioEngineCallbacks, env: AudioEngineEnv = {}) {
		this.callbacks = callbacks;
		this.env = env;
	}

	isRunning(): boolean {
		return this.running;
	}

	isMuted(): boolean {
		return this.muted;
	}

	setMuted(muted: boolean): void {
		this.muted = muted;
		if (muted) {
			this.bargeInHits = 0;
			this.speechHits = 0;
			this.inSpeech = false;
			this.pcmRemainder = [];
		}
		if (this.stream) {
			for (const track of this.stream.getAudioTracks()) {
				track.enabled = !muted;
			}
		}
	}

	setAssistantSpeaking(speaking: boolean): void {
		this.assistantSpeaking = speaking;
		if (!speaking) {
			this.bargeInHits = 0;
		}
	}

	async listDevices(): Promise<{
		inputs: AudioDeviceOption[];
		outputs: AudioDeviceOption[];
	}> {
		const enumerate =
			this.env.enumerateDevices ??
			(() => navigator.mediaDevices.enumerateDevices());
		try {
			const devices = await enumerate();
			const inputs: AudioDeviceOption[] = [];
			const outputs: AudioDeviceOption[] = [];
			for (const d of devices) {
				if (d.kind === 'audioinput') {
					inputs.push({
						deviceId: d.deviceId,
						label: d.label || `Microphone ${inputs.length + 1}`,
						kind: 'audioinput',
					});
				} else if (d.kind === 'audiooutput') {
					outputs.push({
						deviceId: d.deviceId,
						label: d.label || `Speaker ${outputs.length + 1}`,
						kind: 'audiooutput',
					});
				}
			}
			return { inputs, outputs };
		} catch {
			return { inputs: [], outputs: [] };
		}
	}

	async start(options?: {
		inputDeviceId?: string;
		outputDeviceId?: string;
	}): Promise<void> {
		if (this.running) {
			await this.stop();
		}
		const seq = ++this.startSeq;
		this.inputDeviceId = options?.inputDeviceId ?? this.inputDeviceId;
		this.outputDeviceId = options?.outputDeviceId ?? this.outputDeviceId;

		const getUserMedia =
			this.env.getUserMedia ?? ((c) => navigator.mediaDevices.getUserMedia(c));
		const createCtx =
			this.env.createAudioContext ??
			((opts) => {
				const Ctor =
					window.AudioContext ||
					(window as unknown as { webkitAudioContext: typeof AudioContext })
						.webkitAudioContext;
				return new Ctor(opts);
			});

		const baseAudioConstraints: MediaTrackConstraints = {
			echoCancellation: true,
			noiseSuppression: true,
			autoGainControl: true,
			channelCount: 1,
		};
		const audioConstraints: MediaTrackConstraints = this.inputDeviceId
			? { ...baseAudioConstraints, deviceId: { ideal: this.inputDeviceId } }
			: baseAudioConstraints;

		let acquiredStream: MediaStream | null = null;
		let acquiredCtx: SinkCapableContext | null = null;
		let acquiredSource: MediaStreamAudioSourceNode | null = null;
		let acquiredGain: GainNode | null = null;
		let acquiredCapture: AudioNode | null = null;
		let acquiredWorkletUrl: string | null = null;

		const isCancelled = () => seq !== this.startSeq;
		const cleanupLocal = async () => {
			if (acquiredCapture) {
				try {
					if ('port' in acquiredCapture) {
						(acquiredCapture as AudioWorkletNode).port.onmessage = null;
					}
					if ('onaudioprocess' in acquiredCapture) {
						(acquiredCapture as ScriptProcessorNode).onaudioprocess = null;
					}
					acquiredCapture.disconnect();
				} catch {
					// Ignore teardown errors.
				}
				acquiredCapture = null;
			}
			if (acquiredSource) {
				try {
					acquiredSource.disconnect();
				} catch {
					// Ignore teardown errors.
				}
				acquiredSource = null;
			}
			if (acquiredGain) {
				try {
					acquiredGain.disconnect();
				} catch {
					// Ignore teardown errors.
				}
				acquiredGain = null;
			}
			if (acquiredWorkletUrl && typeof URL !== 'undefined') {
				try {
					URL.revokeObjectURL(acquiredWorkletUrl);
				} catch {
					// Ignore revoke errors.
				}
				acquiredWorkletUrl = null;
			}
			if (acquiredStream) {
				for (const track of acquiredStream.getTracks()) {
					try {
						track.stop();
					} catch {
						// Continue stopping remaining tracks.
					}
				}
				acquiredStream = null;
			}
			if (acquiredCtx) {
				const c = acquiredCtx;
				acquiredCtx = null;
				try {
					if (c.state !== 'closed') await c.close();
				} catch {
					// Ignore close errors.
				}
			}
		};

		try {
			try {
				acquiredStream = await getUserMedia({ audio: audioConstraints });
			} catch (gumErr) {
				const errName =
					gumErr && typeof gumErr === 'object' && 'name' in gumErr
						? String((gumErr as { name?: unknown }).name)
						: '';
				if (this.inputDeviceId && errName === 'OverconstrainedError') {
					acquiredStream = await getUserMedia({ audio: baseAudioConstraints });
				} else {
					throw gumErr;
				}
			}
			if (isCancelled()) {
				await cleanupLocal();
				return;
			}

			acquiredCtx = createCtx({
				sampleRate: TARGET_SAMPLE_RATE,
			}) as SinkCapableContext;
			if (acquiredCtx.state === 'suspended') {
				await acquiredCtx.resume();
			}
			if (isCancelled()) {
				await cleanupLocal();
				return;
			}

			if (this.outputDeviceId && typeof acquiredCtx.setSinkId === 'function') {
				try {
					await acquiredCtx.setSinkId(this.outputDeviceId);
				} catch {
					// Fall back to default output.
				}
				if (isCancelled()) {
					await cleanupLocal();
					return;
				}
			}

			for (const track of acquiredStream.getAudioTracks()) {
				track.enabled = !this.muted;
			}

			acquiredSource = acquiredCtx.createMediaStreamSource(acquiredStream);
			acquiredGain = acquiredCtx.createGain();
			acquiredGain.gain.value = 0;

			const attached = await this.createCapturePipeline(
				acquiredCtx,
				acquiredSource,
				acquiredGain,
			);
			acquiredCapture = attached.captureNode;
			acquiredWorkletUrl = attached.workletUrl;

			if (isCancelled()) {
				await cleanupLocal();
				return;
			}

			this.stream = acquiredStream;
			this.ctx = acquiredCtx;
			this.sourceNode = acquiredSource;
			this.silentGain = acquiredGain;
			this.captureNode = acquiredCapture;
			this.workletUrl = acquiredWorkletUrl;
			acquiredStream = null;
			acquiredCtx = null;
			acquiredSource = null;
			acquiredGain = null;
			acquiredCapture = null;
			acquiredWorkletUrl = null;
			this.running = true;
		} catch (err) {
			await cleanupLocal();
			throw err;
		}
	}

	async setInputDevice(deviceId: string): Promise<void> {
		this.inputDeviceId = deviceId;
		if (this.running) {
			await this.start({
				inputDeviceId: deviceId,
				outputDeviceId: this.outputDeviceId,
			});
		}
	}

	async setOutputDevice(deviceId: string): Promise<void> {
		this.outputDeviceId = deviceId;
		if (this.ctx) {
			await this.applyOutputDevice(deviceId);
		}
	}

	enqueuePlayback(pcm16Base64: string): void {
		if (!this.ctx || !this.running) return;
		const pcm = base64ToPcm16(pcm16Base64);
		if (pcm.length === 0) return;

		const floats = pcm16ToFloat32(pcm);
		const buffer = this.ctx.createBuffer(1, floats.length, TARGET_SAMPLE_RATE);
		if (typeof buffer.copyToChannel === 'function') {
			buffer.copyToChannel(floats, 0);
		} else {
			buffer.getChannelData(0).set(floats);
		}

		const source = this.ctx.createBufferSource();
		source.buffer = buffer;
		source.connect(this.ctx.destination);

		const now = this.ctx.currentTime;
		const startAt = Math.max(now + 0.005, this.nextPlaybackTime);
		this.nextPlaybackTime = startAt + buffer.duration;

		this.activeSources.add(source);
		source.onended = () => {
			this.activeSources.delete(source);
		};
		source.start(startAt);
	}

	clearPlayback(): void {
		for (const source of this.activeSources) {
			try {
				source.onended = null;
				source.stop();
			} catch {
				// Already stopped or ended.
			}
			try {
				source.disconnect();
			} catch {
				// Ignore disconnect errors on finished nodes.
			}
		}
		this.activeSources.clear();
		this.nextPlaybackTime = 0;
	}

	async stop(): Promise<void> {
		this.startSeq += 1;
		this.running = false;
		this.muted = false;
		this.assistantSpeaking = false;
		this.bargeInHits = 0;
		this.speechHits = 0;
		this.inSpeech = false;
		this.pcmRemainder = [];
		this.clearPlayback();

		if (this.captureNode) {
			try {
				if ('port' in this.captureNode) {
					(this.captureNode as AudioWorkletNode).port.onmessage = null;
				}
				if ('onaudioprocess' in this.captureNode) {
					(this.captureNode as ScriptProcessorNode).onaudioprocess = null;
				}
				this.captureNode.disconnect();
			} catch {
				// Ignore teardown errors.
			}
			this.captureNode = null;
		}
		if (this.sourceNode) {
			try {
				this.sourceNode.disconnect();
			} catch {
				// Ignore teardown errors.
			}
			this.sourceNode = null;
		}
		if (this.silentGain) {
			try {
				this.silentGain.disconnect();
			} catch {
				// Ignore teardown errors.
			}
			this.silentGain = null;
		}
		if (this.workletUrl && typeof URL !== 'undefined') {
			try {
				URL.revokeObjectURL(this.workletUrl);
			} catch {
				// Ignore revoke errors.
			}
			this.workletUrl = null;
		}
		if (this.stream) {
			for (const track of this.stream.getTracks()) {
				try {
					track.stop();
				} catch {
					// Always continue stopping remaining tracks.
				}
			}
			this.stream = null;
		}
		if (this.ctx) {
			const ctx = this.ctx;
			this.ctx = null;
			try {
				if (ctx.state !== 'closed') {
					await ctx.close();
				}
			} catch {
				// Ignore close errors.
			}
		}
	}

	processInputFrame(frame: Float32Array): void {
		if (!this.running || this.muted || !this.ctx) return;

		const level = rmsLevel(frame);
		this.callbacks.onInputLevel?.(level);

		const now = (this.env.now ?? Date.now)();
		if (level >= SPEECH_START_RMS_THRESHOLD) {
			this.lastSpeechActivityMs = now;
			this.speechHits += 1;
			if (
				!this.inSpeech &&
				this.speechHits >= SPEECH_START_CONSECUTIVE_CHUNKS &&
				now - this.lastSpeechStartMs >= SPEECH_START_COOLDOWN_MS
			) {
				this.inSpeech = true;
				this.lastSpeechStartMs = now;
				this.callbacks.onSpeechStart?.();
			}
		} else {
			this.speechHits = 0;
			if (
				this.inSpeech &&
				now - this.lastSpeechActivityMs >= SPEECH_SILENCE_RESET_MS
			) {
				this.inSpeech = false;
			}
		}

		if (this.assistantSpeaking) {
			if (level >= BARGE_IN_RMS_THRESHOLD) {
				this.bargeInHits += 1;
				if (
					this.bargeInHits >= BARGE_IN_CONSECUTIVE_CHUNKS &&
					now - this.lastBargeInMs >= BARGE_IN_COOLDOWN_MS
				) {
					this.lastBargeInMs = now;
					this.bargeInHits = 0;
					this.clearPlayback();
					this.callbacks.onBargeIn();
				}
			} else {
				this.bargeInHits = 0;
			}
		}

		const resampled = resampleLinear(
			frame,
			this.ctx.sampleRate,
			TARGET_SAMPLE_RATE,
		);
		for (let i = 0; i < resampled.length; i++) {
			this.pcmRemainder.push(resampled[i]);
		}

		while (this.pcmRemainder.length >= CHUNK_SAMPLES_20MS) {
			const chunkFloats = new Float32Array(
				this.pcmRemainder.splice(0, CHUNK_SAMPLES_20MS),
			);
			const rawPcm16 = float32ToPcm16(chunkFloats);
			const pcm16 = this.env.preprocessor
				? this.env.preprocessor.process(rawPcm16, TARGET_SAMPLE_RATE)
				: rawPcm16;
			this.callbacks.onAudioChunk(pcm16ToBase64(pcm16));
		}
	}

	private async applyOutputDevice(deviceId: string): Promise<void> {
		if (!this.ctx || typeof this.ctx.setSinkId !== 'function') return;
		try {
			await this.ctx.setSinkId(deviceId);
		} catch {
			// Browser/WKWebView may reject sink switching; fall back to default output.
		}
	}

	private async createCapturePipeline(
		ctx: SinkCapableContext,
		sourceNode: MediaStreamAudioSourceNode,
		silentGain: GainNode,
	): Promise<{ captureNode: AudioNode; workletUrl: string | null }> {
		const canWorklet =
			typeof AudioWorkletNode !== 'undefined' &&
			!!ctx.audioWorklet &&
			typeof Blob !== 'undefined' &&
			typeof URL !== 'undefined' &&
			typeof URL.createObjectURL === 'function';

		if (canWorklet) {
			let workletUrl: string | null = null;
			try {
				const blob = new Blob([WORKLET_CODE], {
					type: 'application/javascript',
				});
				workletUrl = URL.createObjectURL(blob);
				await ctx.audioWorklet.addModule(workletUrl);
				const worklet = new AudioWorkletNode(ctx, 'tmgr-pcm-capture');
				worklet.port.onmessage = (event: MessageEvent<Float32Array>) => {
					if (event.data instanceof Float32Array) {
						this.processInputFrame(event.data);
					}
				};
				sourceNode.connect(worklet);
				worklet.connect(silentGain);
				silentGain.connect(ctx.destination);
				return { captureNode: worklet, workletUrl };
			} catch {
				if (workletUrl && typeof URL !== 'undefined') {
					try {
						URL.revokeObjectURL(workletUrl);
					} catch {
						// Ignore revoke errors.
					}
				}
			}
		}

		const processor = ctx.createScriptProcessor(1024, 1, 1);
		processor.onaudioprocess = (event: AudioProcessingEvent) => {
			const channel = event.inputBuffer.getChannelData(0);
			this.processInputFrame(new Float32Array(channel));
		};
		sourceNode.connect(processor);
		processor.connect(silentGain);
		silentGain.connect(ctx.destination);
		return { captureNode: processor, workletUrl: null };
	}
}
