jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

import { defaultSttSettings, sttSettings } from '../stt/talkMode';

const { invoke } = require('@tauri-apps/api/core') as { invoke: jest.Mock };

let saved = defaultSttSettings();

const backend = (delayMs = 0) => {
	invoke.mockImplementation(
		async (cmd: string, args?: { input?: Record<string, unknown> }) => {
			if (cmd === 'manager_stt_settings_get') {
				return { ...saved, hasApiKey: false, hasLlmApiKey: false };
			}
			if (cmd === 'manager_stt_settings_set') {
				await new Promise((r) => setTimeout(r, delayMs));
				const { apiKey, llmApiKey, ...rest } = args!.input!;
				void apiKey;
				void llmApiKey;
				saved = rest as unknown as typeof saved;
				return { ...saved, hasApiKey: false, hasLlmApiKey: false };
			}
			return undefined;
		},
	);
};

const sets = () =>
	invoke.mock.calls.filter((c) => c[0] === 'manager_stt_settings_set');

describe('sttSettings.patch', () => {
	beforeEach(async () => {
		invoke.mockReset();
		saved = defaultSttSettings();
		saved.cloud.baseUrl = 'http://saved:8000';
		saved.language = 'ru';
		backend();
		sttSettings.loaded = false;
		await sttSettings.load();
		invoke.mockClear();
	});

	it('Clear key saves the stored settings and only blanks the key', async () => {
		await sttSettings.clearApiKey();
		const input = sets()[0][1].input;
		expect(input.apiKey).toBe('');
		expect(input.llmApiKey).toBeUndefined();
		expect(input.cloud.baseUrl).toBe('http://saved:8000');
		expect(input.language).toBe('ru');
	});

	it('Clear LLM key does not touch the STT key', async () => {
		await sttSettings.clearLlmApiKey();
		const input = sets()[0][1].input;
		expect(input.llmApiKey).toBe('');
		expect(input.apiKey).toBeUndefined();
	});

	it('picking a built-in model persists only the model fields', async () => {
		await sttSettings.patch({
			llm: { enabled: true, builtinModel: 'qwen-3.5-4b', baseUrl: 'http://x' },
		});
		const input = sets()[0][1].input;
		expect(input.llm.builtinModel).toBe('qwen-3.5-4b');
		expect(input.cloud.baseUrl).toBe('http://saved:8000');
		expect(input.engine).toBe('local');
	});

	it('moving the LLM endpoint turns suggest commands off', async () => {
		saved.llm.enabled = true;
		saved.llm.baseUrl = 'http://a/v1';
		saved.llm.suggestCommands = true;
		saved.llm.suggestCommandsOrigin = 'http://a:80';
		sttSettings.loaded = false;
		await sttSettings.load();
		await sttSettings.patch({ llm: { baseUrl: 'http://b/v1' } });
		const llm = sets()[0][1].input.llm;
		expect(llm.suggestCommands).toBe(false);
		expect(llm.suggestCommandsOrigin).toBe('');
	});

	it('switching between built-in models keeps suggest commands on', async () => {
		saved.llm.enabled = true;
		saved.llm.builtinModel = 'a';
		saved.llm.suggestCommands = true;
		saved.llm.suggestCommandsOrigin = 'builtin';
		sttSettings.loaded = false;
		await sttSettings.load();
		await sttSettings.patch({ llm: { builtinModel: 'b' } });
		const llm = sets()[0][1].input.llm;
		expect(llm.suggestCommands).toBe(true);
		expect(llm.suggestCommandsOrigin).toBe('builtin');
	});

	it('two quick patches both land', async () => {
		backend(5);
		await Promise.all([
			sttSettings.patch({ language: 'en' }),
			sttSettings.patch({ techNormalize: false }),
		]);
		expect(saved.language).toBe('en');
		expect(saved.techNormalize).toBe(false);
	});

	it('a failed patch reports the error and the queue keeps working', async () => {
		invoke.mockImplementationOnce(async () => {
			throw new Error('boom');
		});
		const failed = await sttSettings.patch({ language: 'en' });
		expect(failed).toBe(false);
		expect(sttSettings.saveError).toContain('boom');
		backend();
		expect(await sttSettings.patch({ language: 'en' })).toBe(true);
		expect(sttSettings.saveError).toBeNull();
	});
});
