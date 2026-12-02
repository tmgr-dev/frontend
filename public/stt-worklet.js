class SttCaptureProcessor extends AudioWorkletProcessor {
	process(inputs) {
		const input = inputs[0];
		if (!input || input.length === 0) return true;
		const ch0 = input[0];
		if (!ch0 || ch0.length === 0) return true;
		const len = ch0.length;
		const mono = new Float32Array(len);
		if (input.length === 1) {
			mono.set(ch0);
		} else {
			const count = input.length;
			for (let i = 0; i < len; i++) {
				let sum = 0;
				for (let c = 0; c < count; c++) {
					sum += input[c][i] || 0;
				}
				mono[i] = sum / count;
			}
		}
		this.port.postMessage(mono, [mono.buffer]);
		return true;
	}
}

registerProcessor('stt-capture-processor', SttCaptureProcessor);
