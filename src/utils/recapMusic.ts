const MASTER_GAIN = 0.16;
const STEP_SECONDS = 60 / 92 / 2; // 8th note at 92 BPM (~0.326s)
const STEPS_PER_BAR = 8;
const LOOKAHEAD_MS = 120;
const SCHEDULE_AHEAD_SEC = 0.28;

interface ChordDef {
	bass: number;
	pad: number[];
	arp: number[];
}

// Am9 -> Fmaj7 -> Cmaj7 -> G6
const PROGRESSION: ChordDef[] = [
	{
		bass: 110.0, // A2
		pad: [220.0, 261.63, 329.63, 392.0, 493.88],
		arp: [440.0, 523.25, 659.25, 783.99, 987.77, 783.99, 659.25, 523.25],
	},
	{
		bass: 87.31, // F2
		pad: [174.61, 220.0, 261.63, 329.63],
		arp: [349.23, 440.0, 523.25, 659.25, 783.99, 659.25, 523.25, 440.0],
	},
	{
		bass: 130.81, // C3
		pad: [196.0, 246.94, 261.63, 329.63],
		arp: [523.25, 659.25, 783.99, 987.77, 1046.5, 987.77, 783.99, 659.25],
	},
	{
		bass: 98.0, // G2
		pad: [196.0, 246.94, 293.66, 329.63],
		arp: [392.0, 493.88, 587.33, 659.25, 783.99, 659.25, 587.33, 493.88],
	},
];

type AudioContextCtor = typeof AudioContext;

const getAudioContextCtor = (): AudioContextCtor | null => {
	if (typeof window === 'undefined') return null;
	const win = window as unknown as {
		AudioContext?: AudioContextCtor;
		webkitAudioContext?: AudioContextCtor;
	};
	return win.AudioContext ?? win.webkitAudioContext ?? null;
};

export const isWebAudioSupported = (): boolean =>
	getAudioContextCtor() !== null;

const schedulePadChord = (
	ctx: AudioContext,
	dest: AudioNode,
	freqs: number[],
	startTime: number,
	duration: number,
) => {
	const perVoiceGain = 0.14 / Math.max(1, freqs.length);
	for (let i = 0; i < freqs.length; i++) {
		const osc = ctx.createOscillator();
		const gain = ctx.createGain();
		osc.type = 'triangle';
		osc.frequency.setValueAtTime(freqs[i], startTime);
		osc.detune.setValueAtTime(i % 2 === 0 ? -4 : 4, startTime);

		gain.gain.setValueAtTime(0.0001, startTime);
		gain.gain.linearRampToValueAtTime(perVoiceGain, startTime + 0.35);
		gain.gain.setValueAtTime(perVoiceGain, startTime + duration - 0.45);
		gain.gain.exponentialRampToValueAtTime(0.0001, startTime + duration);

		osc.connect(gain);
		gain.connect(dest);
		osc.start(startTime);
		osc.stop(startTime + duration + 0.05);
	}
};

const scheduleArpNote = (
	ctx: AudioContext,
	dest: AudioNode,
	freq: number,
	startTime: number,
	stepIndex: number,
) => {
	const osc = ctx.createOscillator();
	const gain = ctx.createGain();
	osc.type = stepIndex % 2 === 0 ? 'square' : 'triangle';
	osc.frequency.setValueAtTime(freq, startTime);

	const peak = stepIndex % 2 === 0 ? 0.055 : 0.09;
	gain.gain.setValueAtTime(0.0001, startTime);
	gain.gain.linearRampToValueAtTime(peak, startTime + 0.015);
	gain.gain.exponentialRampToValueAtTime(0.0001, startTime + 0.24);

	osc.connect(gain);
	gain.connect(dest);
	osc.start(startTime);
	osc.stop(startTime + 0.26);
};

const scheduleBassPulse = (
	ctx: AudioContext,
	dest: AudioNode,
	freq: number,
	startTime: number,
	duration: number,
) => {
	const osc = ctx.createOscillator();
	const gain = ctx.createGain();
	osc.type = 'triangle';
	osc.frequency.setValueAtTime(freq, startTime);

	gain.gain.setValueAtTime(0.0001, startTime);
	gain.gain.linearRampToValueAtTime(0.22, startTime + 0.02);
	gain.gain.exponentialRampToValueAtTime(0.0001, startTime + duration);

	osc.connect(gain);
	gain.connect(dest);
	osc.start(startTime);
	osc.stop(startTime + duration + 0.04);
};

class SynthLoopEngine {
	private ctx: AudioContext;
	private masterGain: GainNode;
	private filter: BiquadFilterNode;
	private timer: ReturnType<typeof setInterval> | null = null;
	private nextStepTime = 0;
	private step = 0;
	private disposed = false;

	constructor(
		ctx: AudioContext,
		destination: AudioNode,
		initialGain: number = MASTER_GAIN,
	) {
		this.ctx = ctx;
		this.filter = ctx.createBiquadFilter();
		this.filter.type = 'lowpass';
		this.filter.frequency.setValueAtTime(2100, ctx.currentTime);
		this.filter.Q.setValueAtTime(0.7, ctx.currentTime);

		this.masterGain = ctx.createGain();
		this.masterGain.gain.setValueAtTime(initialGain, ctx.currentTime);

		this.filter.connect(this.masterGain);
		this.masterGain.connect(destination);
	}

	start() {
		if (this.disposed || this.timer !== null) return;
		this.nextStepTime = this.ctx.currentTime + 0.04;
		this.schedule();
		this.timer = setInterval(() => this.schedule(), LOOKAHEAD_MS);
	}

	stopScheduler() {
		if (this.timer !== null) {
			clearInterval(this.timer);
			this.timer = null;
		}
	}

	setGain(value: number) {
		if (this.disposed) return;
		const now = this.ctx.currentTime;
		this.masterGain.gain.cancelScheduledValues(now);
		this.masterGain.gain.setTargetAtTime(value, now, 0.04);
	}

	dispose() {
		if (this.disposed) return;
		this.disposed = true;
		this.stopScheduler();
		try {
			this.filter.disconnect();
			this.masterGain.disconnect();
		} catch {
			// ignore already disconnected nodes
		}
		void this.ctx.close().catch(() => undefined);
	}

	private schedule() {
		if (this.disposed) return;
		if (this.ctx.state === 'suspended') return;
		const horizon = this.ctx.currentTime + SCHEDULE_AHEAD_SEC;
		if (this.nextStepTime < this.ctx.currentTime - 0.5) {
			this.nextStepTime = this.ctx.currentTime + 0.04;
		}
		while (this.nextStepTime < horizon) {
			this.scheduleStep(this.step, this.nextStepTime);
			this.nextStepTime += STEP_SECONDS;
			this.step = (this.step + 1) % (PROGRESSION.length * STEPS_PER_BAR);
		}
	}

	private scheduleStep(globalStep: number, time: number) {
		const barIndex =
			Math.floor(globalStep / STEPS_PER_BAR) % PROGRESSION.length;
		const stepInBar = globalStep % STEPS_PER_BAR;
		const chord = PROGRESSION[barIndex];

		if (stepInBar === 0) {
			schedulePadChord(
				this.ctx,
				this.filter,
				chord.pad,
				time,
				STEP_SECONDS * STEPS_PER_BAR,
			);
		}

		scheduleArpNote(
			this.ctx,
			this.filter,
			chord.arp[stepInBar % chord.arp.length],
			time,
			stepInBar,
		);

		if (stepInBar === 0 || stepInBar === 4) {
			scheduleBassPulse(this.ctx, this.filter, chord.bass, time, 0.55);
		} else if (stepInBar === 7) {
			scheduleBassPulse(this.ctx, this.filter, chord.bass * 2, time, 0.24);
		}
	}
}

export interface RecapMusicController {
	start: () => void;
	resume: () => void;
	pause: () => void;
	setMuted: (muted: boolean) => void;
	isMuted: () => boolean;
	stop: () => void;
}

export const createRecapMusicPlayer = (
	options: { muted?: boolean } = {},
): RecapMusicController => {
	let muted = Boolean(options.muted);
	let ctx: AudioContext | null = null;
	let engine: SynthLoopEngine | null = null;

	const ensureEngine = (): boolean => {
		if (engine) return true;
		const Ctor = getAudioContextCtor();
		if (!Ctor) return false;
		try {
			ctx = new Ctor();
			engine = new SynthLoopEngine(
				ctx,
				ctx.destination,
				muted ? 0 : MASTER_GAIN,
			);
			return true;
		} catch {
			ctx = null;
			engine = null;
			return false;
		}
	};

	return {
		start() {
			if (!ensureEngine() || !ctx || !engine) return;
			if (ctx.state === 'suspended') {
				void ctx.resume().catch(() => undefined);
			}
			engine.start();
		},
		resume() {
			if (!ctx || !engine) {
				this.start();
				return;
			}
			if (ctx.state === 'suspended') {
				void ctx.resume().catch(() => undefined);
			}
			engine.start();
		},
		pause() {
			if (!ctx || !engine) return;
			engine.stopScheduler();
			if (ctx.state === 'running') {
				void ctx.suspend().catch(() => undefined);
			}
		},
		setMuted(nextMuted: boolean) {
			muted = nextMuted;
			engine?.setGain(muted ? 0 : MASTER_GAIN);
		},
		isMuted() {
			return muted;
		},
		stop() {
			engine?.dispose();
			engine = null;
			ctx = null;
		},
	};
};

export interface RecapExportAudioHandle {
	stream: MediaStream;
	stop: () => void;
}

export const createRecapExportAudioStream = (
	options: { muted?: boolean } = {},
): RecapExportAudioHandle | null => {
	if (options.muted) return null;
	const Ctor = getAudioContextCtor();
	if (!Ctor) return null;
	try {
		const ctx = new Ctor();
		if (typeof ctx.createMediaStreamDestination !== 'function') {
			void ctx.close().catch(() => undefined);
			return null;
		}
		const dest = ctx.createMediaStreamDestination();
		const engine = new SynthLoopEngine(ctx, dest, MASTER_GAIN);
		if (ctx.state === 'suspended') {
			void ctx.resume().catch(() => undefined);
		}
		engine.start();
		return {
			stream: dest.stream,
			stop: () => {
				engine.dispose();
				dest.stream.getTracks().forEach((track) => track.stop());
			},
		};
	} catch {
		return null;
	}
};
