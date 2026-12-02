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

export const playTalkCue = (kind: 'sleep' | 'wake'): void => {
	try {
		const ctx = getAudioContext();
		if (!ctx) return;
		if (ctx.state === 'suspended') {
			void ctx.resume().catch(() => undefined);
		}
		const now = ctx.currentTime;
		const notes = kind === 'wake' ? [523.25, 659.25] : [587.33, 440];
		notes.forEach((freq, idx) => {
			const osc = ctx.createOscillator();
			const gain = ctx.createGain();
			const start = now + idx * 0.085;
			const end = start + 0.11;
			osc.type = 'sine';
			osc.frequency.setValueAtTime(freq, start);
			gain.gain.setValueAtTime(0.0001, start);
			gain.gain.exponentialRampToValueAtTime(0.06, start + 0.015);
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
