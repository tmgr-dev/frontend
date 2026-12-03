import {
	defaultVoiceLlmSettings,
	polishDictatedTextDetailed,
	resetLlmWarmupForTest,
	resolveAmbiguousCommandDetailed,
	warmUpLlm,
} from '../stt/voiceLlm';

const llm = () => ({
	...defaultVoiceLlmSettings(),
	enabled: true,
	baseUrl: 'http://127.0.0.1:1/v1',
});

describe('voice LLM call outcomes', () => {
	beforeEach(() => resetLlmWarmupForTest());

	it('reports ok with latency and raw output', async () => {
		const transport = jest.fn().mockResolvedValue('Hello.');
		const r = await polishDictatedTextDetailed('hello', llm(), transport);
		expect(r).toMatchObject({ outcome: 'ok', text: 'Hello.', raw: 'Hello.' });
		expect(r.ms).toBeGreaterThanOrEqual(0);
	});

	it('maps timeout-like failures to timeout and others to error', async () => {
		const slow = jest.fn().mockRejectedValue(new Error('operation timed out'));
		expect(
			(await polishDictatedTextDetailed('hello', llm(), slow)).outcome,
		).toBe('timeout');
		const bad = jest.fn().mockRejectedValue(new Error('500'));
		const r = await resolveAmbiguousCommandDetailed('x y', [], llm(), bad);
		expect(r).toMatchObject({ outcome: 'error', command: null, error: '500' });
	});

	it('is skipped when polish is off or the LLM is not configured', async () => {
		const transport = jest.fn();
		const off = { ...llm(), polishDictation: false };
		expect(
			(await polishDictatedTextDetailed('hello', off, transport)).outcome,
		).toBe('skipped');
		const none = { ...llm(), baseUrl: '' };
		expect(
			(await resolveAmbiguousCommandDetailed('x', [], none, transport)).outcome,
		).toBe('skipped');
		expect(transport).not.toHaveBeenCalled();
	});

	it('gives the first calls a longer timeout, then the normal one', async () => {
		const timeouts: number[] = [];
		const transport = jest.fn(async (_s: string, _u: string, t: number) => {
			timeouts.push(t);
			return 'ok';
		});
		await polishDictatedTextDetailed('a', llm(), transport);
		await polishDictatedTextDetailed('b', llm(), transport);
		expect(timeouts).toEqual([10_000, 3000]);
	});

	it('warm-up sends one small request and uses the long timeout', async () => {
		const transport = jest.fn().mockResolvedValue('OK');
		await warmUpLlm(transport);
		expect(transport).toHaveBeenCalledWith(expect.any(String), 'OK', 10_000);
		await warmUpLlm(transport);
		expect(transport).toHaveBeenCalledTimes(1);
	});
});

describe('cold-start allowance', () => {
	beforeEach(() => resetLlmWarmupForTest());

	it('reports a Rust-side timeout without a timeout message as timeout', async () => {
		const transport = jest.fn(async (_s: string, _u: string, t: number) => {
			await new Promise((r) => setTimeout(r, t - 20));
			throw new Error('Voice LLM request failed: error sending request');
		});
		jest.useFakeTimers();
		const p = polishDictatedTextDetailed('a', llm(), transport);
		await jest.advanceTimersByTimeAsync(10_000);
		expect((await p).outcome).toBe('timeout');
		jest.useRealTimers();
	});

	it('does not spend the cold allowance on fast errors', async () => {
		const timeouts: number[] = [];
		const transport = jest.fn(async (_s: string, _u: string, t: number) => {
			timeouts.push(t);
			throw new Error('the built-in Voice LLM is not running yet');
		});
		for (let i = 0; i < 3; i += 1) {
			await polishDictatedTextDetailed('a', llm(), transport);
		}
		expect(timeouts).toEqual([10_000, 10_000, 10_000]);
	});
});
