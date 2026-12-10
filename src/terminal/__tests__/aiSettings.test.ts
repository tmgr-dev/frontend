/** @jest-environment jsdom */
import { invoke } from '@tauri-apps/api/core';
import {
	loadAiBackend,
	loadLlmProviderSummary,
	providerDisplayName,
	saveAiBackend,
	terminalAiGenerate,
} from '../aiSettings';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
const mockInvoke = invoke as jest.MockedFunction<typeof invoke>;

describe('aiSettings', () => {
	beforeEach(() => {
		mockInvoke.mockReset();
		window.localStorage.clear();
	});

	it('defaults backend to auto and persists valid choices', () => {
		expect(loadAiBackend()).toBe('auto');
		saveAiBackend('claude');
		expect(loadAiBackend()).toBe('claude');
		window.localStorage.setItem('tmgr.terminal.aiBackend', 'bogus');
		expect(loadAiBackend()).toBe('auto');
	});

	it('invokes terminal_ai_generate with saved backend by default', async () => {
		saveAiBackend('codex');
		mockInvoke.mockResolvedValueOnce({
			command: 'find . -size +50M',
			provider: 'codex',
		});
		const res = await terminalAiGenerate({
			prompt: 'find files over 50MB',
			cwd: '/work',
			recent: ['ls'],
			lastExit: 0,
		});
		expect(res).toEqual({ command: 'find . -size +50M', provider: 'codex' });
		expect(mockInvoke).toHaveBeenCalledWith('terminal_ai_generate', {
			handle: null,
			requestId: null,
			prompt: 'find files over 50MB',
			cwd: '/work',
			recent: ['ls'],
			lastExit: 0,
			backend: 'codex',
			cancelOnly: false,
		});
	});

	it('summarizes builtin, openai-compat, and unconfigured LLM settings', async () => {
		mockInvoke.mockResolvedValueOnce({
			llm: {
				enabled: true,
				suggestCommands: true,
				builtinModel: 'qwen2.5-coder',
			},
		});
		const builtin = await loadLlmProviderSummary();
		expect(builtin.configured).toBe(true);
		expect(builtin.label).toContain('qwen2.5-coder');

		mockInvoke.mockResolvedValueOnce({
			llm: {
				enabled: true,
				suggestCommands: false,
				baseUrl: 'http://127.0.0.1:11434/v1',
				model: 'llama3',
			},
		});
		const ollama = await loadLlmProviderSummary();
		expect(ollama.configured).toBe(false);
		expect(ollama.label).toContain('127.0.0.1:11434');
	});

	it('formats provider display names', () => {
		expect(providerDisplayName('builtin-llm')).toBe('Built-in LLM');
		expect(providerDisplayName('claude-haiku')).toBe('Claude CLI (haiku)');
		expect(providerDisplayName('codex')).toBe('Codex CLI');
	});
});
