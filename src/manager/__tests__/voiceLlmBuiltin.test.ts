import {
	defaultVoiceLlmSettings,
	polishDictatedText,
	resolveAmbiguousCommand,
} from '../stt/voiceLlm';

const builtin = () => ({
	...defaultVoiceLlmSettings(),
	enabled: true,
	baseUrl: '',
	builtinModel: 'qwen-3.5-4b',
});

describe('voice LLM in built-in mode', () => {
	it('routes commands through the transport with an empty base URL', async () => {
		const transport = jest.fn().mockResolvedValue('{"kind":"scroll-down"}');
		const out = await resolveAmbiguousCommand(
			'go lower',
			[],
			builtin(),
			transport,
		);
		expect(transport).toHaveBeenCalledTimes(1);
		expect(out).toEqual({ kind: 'scroll-down' });
	});

	it('polishes dictation through the transport with an empty base URL', async () => {
		const transport = jest.fn().mockResolvedValue('Hello world.');
		const out = await polishDictatedText('hello world', builtin(), transport);
		expect(transport).toHaveBeenCalledTimes(1);
		expect(out).toBe('Hello world.');
	});

	it('stays off when neither a base URL nor a built-in model is set', async () => {
		const transport = jest.fn();
		const llm = { ...builtin(), builtinModel: '' };
		expect(await resolveAmbiguousCommand('go lower', [], llm, transport)).toBe(
			null,
		);
		expect(await polishDictatedText('hello', llm, transport)).toBe('hello');
		expect(transport).not.toHaveBeenCalled();
	});
});
