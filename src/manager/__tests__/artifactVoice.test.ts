import { routeVoiceInput } from '../stt/commandRouter';
import {
	defaultVoiceLlmSettings,
	resolveAmbiguousCommand,
} from '../stt/voiceLlm';

const llm = () => ({
	...defaultVoiceLlmSettings(),
	enabled: true,
	baseUrl: '',
	builtinModel: 'qwen-3.5-4b',
});

describe('artifact voice phrases', () => {
	it.each([
		'открой артефакты',
		'покажи артефакты',
		'артефакты',
		'открой артефакт',
		'open artifacts',
		'покажи артефакты пожалуйста',
		'открой вкладку артефакты',
		'open the artifacts',
	])('opens the tab for the standalone command "%s"', (text) => {
		expect(routeVoiceInput(text, { rooms: [] })).toEqual({
			kind: 'open-artifacts',
		});
	});

	it.each([
		'сделай артефакт с планом',
		'обнови артефакт',
		'положи это в артефакт',
		'запиши в артефакт что мы решили',
		'покажи артефакт с планом',
	])('dictates the sentence to the agent "%s"', async (text) => {
		const routed = routeVoiceInput(text, { rooms: [] });
		expect(routed).toEqual({ kind: 'dictate', text });
		const transport = jest.fn().mockResolvedValue('{"kind":"open-artifacts"}');
		expect(
			await resolveAmbiguousCommand(text, [], llm(), transport),
		).toBeNull();
		expect(transport).not.toHaveBeenCalled();
	});

	it('never accepts open-artifacts from the LLM resolver', async () => {
		const transport = jest.fn().mockResolvedValue('{"kind":"open-artifacts"}');
		expect(
			await resolveAmbiguousCommand('сделай план', [], llm(), transport),
		).toBeNull();
		expect(transport).toHaveBeenCalledTimes(1);
	});
});
