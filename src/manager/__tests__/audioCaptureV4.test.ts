import {
	SttAudioCapture,
	VAD_PRESETS,
	type CaptureSegment,
} from '../stt/audioCapture';

const FRAME = 320;

const tone = (rms: number, samples = FRAME): Float32Array => {
	const out = new Float32Array(samples);
	const amp = rms * Math.SQRT2;
	for (let i = 0; i < samples; i++) {
		out[i] = amp * Math.sin((2 * Math.PI * i) / 16);
	}
	return out;
};

const silence = (): Float32Array => new Float32Array(FRAME);

const decode = (seg: CaptureSegment): Int16Array => {
	const buf = Buffer.from(seg.pcm16Base64, 'base64');
	return new Int16Array(buf.buffer, buf.byteOffset, buf.length / 2);
};

const peak = (pcm: Int16Array): number => {
	let p = 0;
	for (const v of pcm) p = Math.max(p, Math.abs(v));
	return p;
};

const setup = () => {
	const segments: CaptureSegment[] = [];
	const onLevel = jest.fn();
	const onBargeIn = jest.fn();
	const capture = new SttAudioCapture({
		onSegment: (s) => segments.push(s),
		onLevel,
		onError: jest.fn(),
		onBargeIn,
	});
	const feed = (frame: Float32Array, times = 1) => {
		for (let i = 0; i < times; i++) {
			(
				capture as unknown as {
					onPcmFrame: (f: Float32Array, r: number) => void;
				}
			).onPcmFrame(frame, 16_000);
		}
	};
	return { capture, segments, onLevel, onBargeIn, feed };
};

describe('VAD presets', () => {
	it('exposes the documented preset values', () => {
		expect(VAD_PRESETS.normal).toEqual({
			speechStartRms: 0.018,
			speechContinueRms: 0.011,
			gain: 1,
		});
		expect(VAD_PRESETS.whisper).toEqual({
			speechStartRms: 0.006,
			speechContinueRms: 0.004,
			gain: 3,
		});
	});

	it('normal: quiet tone never starts speech', () => {
		const { segments, feed } = setup();
		feed(tone(0.008), 60);
		feed(silence(), 60);
		expect(segments).toHaveLength(0);
	});

	it('normal: loud tone yields a segment after the hangover', () => {
		const { segments, feed } = setup();
		feed(tone(0.03), 20);
		expect(segments).toHaveLength(0);
		feed(silence(), 50);
		expect(segments).toHaveLength(1);
		expect(segments[0].durationMs).toBeGreaterThanOrEqual(400);
	});

	it('whisper: quiet tone starts speech and yields a segment', () => {
		const { capture, segments, feed } = setup();
		capture.setVadPreset('whisper');
		feed(tone(0.008), 20);
		feed(silence(), 50);
		expect(segments).toHaveLength(1);
	});

	it('whisper: emitted PCM is amplified', () => {
		const { capture, segments, feed } = setup();
		capture.setVadPreset('whisper');
		const input = tone(0.008);
		feed(input, 20);
		feed(silence(), 50);
		const inputPeak = Math.round(Math.max(...input) * 32767);
		expect(peak(decode(segments[0]))).toBeGreaterThan(inputPeak * 2.5);
	});

	it('whisper: gain is clamped to full scale', () => {
		const { capture, segments, feed } = setup();
		capture.setVadPreset('whisper');
		feed(tone(0.5), 20);
		feed(silence(), 50);
		expect(peak(decode(segments[0]))).toBeGreaterThanOrEqual(32767);
		expect(peak(decode(segments[0]))).toBeLessThanOrEqual(32768);
	});

	it('setVadPreset switches live without restarting', () => {
		const { capture, segments, feed } = setup();
		feed(tone(0.008), 20);
		feed(silence(), 50);
		expect(segments).toHaveLength(0);
		capture.setVadPreset('whisper');
		feed(tone(0.008), 20);
		feed(silence(), 50);
		expect(segments).toHaveLength(1);
		capture.setVadPreset('normal');
		feed(tone(0.008), 20);
		feed(silence(), 50);
		expect(segments).toHaveLength(1);
	});

	it('push-to-talk path is not amplified', () => {
		const { capture, segments, feed } = setup();
		capture.setVadPreset('whisper');
		capture.setPttMode(true);
		const input = tone(0.01);
		feed(input, 20);
		capture.flushPtt();
		expect(segments).toHaveLength(1);
		const inputPeak = Math.round(Math.max(...input) * 32767);
		expect(Math.abs(peak(decode(segments[0])) - inputPeak)).toBeLessThanOrEqual(
			2,
		);
	});
});

describe('barge-in monitor', () => {
	const monitor = { thresholdRms: 0.05, sustainMs: 200 };

	it('fires after sustainMs of loud frames while paused', () => {
		const { capture, onBargeIn, feed } = setup();
		capture.setBargeInMonitor(monitor);
		capture.setPaused(true);
		feed(tone(0.1), 9);
		expect(onBargeIn).not.toHaveBeenCalled();
		feed(tone(0.1), 1);
		expect(onBargeIn).toHaveBeenCalledTimes(1);
	});

	it('does not fire on bursts shorter than sustainMs', () => {
		const { capture, onBargeIn, feed } = setup();
		capture.setBargeInMonitor(monitor);
		capture.setPaused(true);
		feed(tone(0.1), 5);
		feed(silence(), 10);
		feed(tone(0.1), 5);
		expect(onBargeIn).not.toHaveBeenCalled();
	});

	it('tolerates a gap shorter than 120 ms', () => {
		const { capture, onBargeIn, feed } = setup();
		capture.setBargeInMonitor(monitor);
		capture.setPaused(true);
		feed(tone(0.1), 6);
		feed(silence(), 3);
		feed(tone(0.1), 5);
		expect(onBargeIn).toHaveBeenCalledTimes(1);
	});

	it('does nothing without a monitor and drops frames', () => {
		const { capture, segments, onBargeIn, feed } = setup();
		capture.setPaused(true);
		feed(tone(0.1), 40);
		capture.setPaused(false);
		feed(silence(), 60);
		expect(onBargeIn).not.toHaveBeenCalled();
		expect(segments).toHaveLength(0);
	});

	it('fires once until re-paused', () => {
		const { capture, onBargeIn, feed } = setup();
		capture.setBargeInMonitor(monitor);
		capture.setPaused(true);
		feed(tone(0.1), 40);
		expect(onBargeIn).toHaveBeenCalledTimes(1);
		capture.setPaused(false);
		capture.setPaused(true);
		feed(tone(0.1), 15);
		expect(onBargeIn).toHaveBeenCalledTimes(2);
	});

	it('does not fire when the monitor is cleared', () => {
		const { capture, onBargeIn, feed } = setup();
		capture.setBargeInMonitor(monitor);
		capture.setBargeInMonitor(null);
		capture.setPaused(true);
		feed(tone(0.1), 40);
		expect(onBargeIn).not.toHaveBeenCalled();
	});

	it('does not report levels while only monitoring', () => {
		const { capture, onLevel, feed } = setup();
		capture.setBargeInMonitor(monitor);
		capture.setPaused(true);
		const before = onLevel.mock.calls.length;
		feed(tone(0.1), 15);
		expect(onLevel.mock.calls.length).toBe(before);
	});

	it('adopts the pre-roll so the utterance survives setPaused(false)', () => {
		const { capture, segments, onBargeIn, feed } = setup();
		capture.setBargeInMonitor(monitor);
		capture.setPaused(true);
		feed(silence(), 20);
		feed(tone(0.1), 10);
		expect(onBargeIn).toHaveBeenCalledTimes(1);
		capture.setPaused(false);
		feed(tone(0.1), 20);
		feed(silence(), 50);
		expect(segments).toHaveLength(1);
		expect(segments[0].durationMs).toBeGreaterThanOrEqual(1000);
		const pcm = decode(segments[0]);
		expect(pcm[0]).toBe(0);
		expect(peak(pcm)).toBeGreaterThan(1000);
	});

	it('plain setPaused(true) still discards a partial segment', () => {
		const { capture, segments, feed } = setup();
		feed(tone(0.03), 20);
		capture.setPaused(true);
		capture.setPaused(false);
		feed(silence(), 60);
		expect(segments).toHaveLength(0);
	});
});

describe('barge-in safety', () => {
	const monitor = { thresholdRms: 0.05, sustainMs: 100 };

	it('does not keep a monitor armed after it is cleared, so muted speech is dropped', () => {
		const { capture, segments, feed } = setup();
		capture.setBargeInMonitor(monitor);
		capture.setPaused(true);
		capture.setBargeInMonitor(null);
		feed(tone(0.1), 20);
		capture.setPaused(false);
		feed(silence(), 60);
		expect(segments).toHaveLength(0);
	});

	it('discards an adopted barge-in buffer when nothing unpauses it', () => {
		const { capture, segments, feed } = setup();
		capture.setBargeInMonitor(monitor);
		capture.setPaused(true);
		feed(tone(0.1), 20);
		capture.discardPending();
		capture.setPaused(false);
		feed(silence(), 60);
		expect(segments).toHaveLength(0);
	});

	it('compares the barge-in threshold before gain in whisper mode', () => {
		const { capture, onBargeIn, feed } = setup();
		capture.setVadPreset('whisper');
		capture.setBargeInMonitor(monitor);
		capture.setPaused(true);
		feed(tone(0.02), 40);
		expect(onBargeIn).not.toHaveBeenCalled();
		feed(tone(0.08), 20);
		expect(onBargeIn).toHaveBeenCalledTimes(1);
	});
});
