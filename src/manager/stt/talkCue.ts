let sharedAudioCtx: AudioContext | null = null;

const getAudioContext = (): AudioContext | null => {
	if (typeof window === 'undefined') return null;
	const Ctor =
		window.AudioContext ??
		(window as unknown as { webkitAudioContext?: typeof AudioContext })
			.webkitAudioContext;
	if (!Ctor) return null;
	if (!sharedAudioCtx || sharedAudioCtx.state === 'closed') {
		sharedAudioCtx = new Ctor();
	}
	return sharedAudioCtx;
};

export type TalkCueKind =
	| 'sleep'
	| 'wake'
	| 'pending'
	| 'confirm'
	| 'cancel'
	| 'thud'
	| 'walk-on'
	| 'walk-off';

const CUE_NOTES: Record<TalkCueKind, { freqs: number[]; gain: number }> = {
	wake: { freqs: [523.25, 659.25], gain: 0.06 },
	sleep: { freqs: [587.33, 440], gain: 0.06 },
	pending: { freqs: [698.46], gain: 0.035 },
	confirm: { freqs: [587.33, 783.99], gain: 0.045 },
	cancel: { freqs: [440, 349.23], gain: 0.045 },
	thud: { freqs: [130.81], gain: 0.05 },
	'walk-on': { freqs: [523.25, 659.25, 783.99], gain: 0.06 },
	'walk-off': { freqs: [783.99, 523.25, 392], gain: 0.06 },
};

export const playTalkCue = (kind: TalkCueKind): void => {
	try {
		const ctx = getAudioContext();
		if (!ctx) return;
		if (ctx.state === 'suspended') {
			void ctx.resume().catch(() => undefined);
		}
		const now = ctx.currentTime;
		const { freqs, gain: peakGain } = CUE_NOTES[kind];
		freqs.forEach((freq, idx) => {
			const osc = ctx.createOscillator();
			const gain = ctx.createGain();
			const start = now + idx * 0.085;
			const end = start + 0.11;
			osc.type = 'sine';
			osc.frequency.setValueAtTime(freq, start);
			gain.gain.setValueAtTime(0.0001, start);
			gain.gain.exponentialRampToValueAtTime(peakGain, start + 0.015);
			gain.gain.exponentialRampToValueAtTime(0.0001, end);
			osc.connect(gain);
			gain.connect(ctx.destination);
			osc.start(start);
			osc.stop(end + 0.01);
		});
	} catch {
		// Audio playback is best-effort and may be unavailable in headless/restricted environments
	}
};
