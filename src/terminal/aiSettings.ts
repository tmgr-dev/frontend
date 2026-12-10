import { invoke } from '@tauri-apps/api/core';

export type AiBackend = 'auto' | 'llm' | 'claude' | 'codex';

export interface AiGenerateRequest {
	handle?: string | null;
	requestId?: string | null;
	prompt: string;
	cwd?: string;
	recent: string[];
	lastExit: number | null;
	backend?: AiBackend;
}

export interface AiGenerateResult {
	command: string;
	provider: string;
}

export interface LlmProviderSummary {
	llmEnabled: boolean;
	suggestCommands: boolean;
	configured: boolean;
	label: string;
	detail: string;
}

const BACKEND_KEY = 'tmgr.terminal.aiBackend';
export const AI_BACKEND_EVENT = 'tmgr-terminal-ai-backend';

const VALID_BACKENDS: readonly AiBackend[] = ['auto', 'llm', 'claude', 'codex'];

export const loadAiBackend = (): AiBackend => {
	try {
		const raw = globalThis.localStorage?.getItem(BACKEND_KEY);
		if (raw && (VALID_BACKENDS as readonly string[]).includes(raw)) {
			return raw as AiBackend;
		}
	} catch {}
	return 'auto';
};

export const saveAiBackend = (backend: AiBackend): void => {
	try {
		globalThis.localStorage?.setItem(BACKEND_KEY, backend);
	} catch {}
	try {
		globalThis.dispatchEvent?.(new Event(AI_BACKEND_EVENT));
	} catch {}
};

export const terminalAiGenerate = (
	req: AiGenerateRequest,
): Promise<AiGenerateResult> =>
	invoke<AiGenerateResult>('terminal_ai_generate', {
		handle: req.handle ?? null,
		requestId: req.requestId ?? null,
		prompt: req.prompt,
		cwd: req.cwd ?? null,
		recent: req.recent,
		lastExit: req.lastExit,
		backend: req.backend ?? loadAiBackend(),
		cancelOnly: false,
	});

export const cancelTerminalAiGenerate = (
	handle?: string | null,
	requestId?: string | null,
): Promise<void> =>
	invoke<AiGenerateResult>('terminal_ai_generate', {
		handle: handle ?? null,
		requestId: requestId ?? null,
		prompt: '',
		cwd: null,
		recent: [],
		lastExit: null,
		backend: null,
		cancelOnly: true,
	}).then(() => undefined);

interface SttLlmSettingsView {
	llm?: {
		enabled?: boolean;
		suggestCommands?: boolean;
		builtinModel?: string;
		model?: string;
		baseUrl?: string;
	};
}

const hostFromUrl = (raw: string | undefined): string => {
	if (!raw) return '';
	try {
		return new URL(raw).host;
	} catch {
		return raw;
	}
};

export const loadLlmProviderSummary = async (): Promise<LlmProviderSummary> => {
	try {
		const view = await invoke<SttLlmSettingsView>('manager_stt_settings_get');
		const llm = view?.llm;
		const llmEnabled = llm?.enabled === true;
		const suggestCommands = llm?.suggestCommands === true;
		const configured = llmEnabled && suggestCommands;
		if (llm?.builtinModel) {
			return {
				llmEnabled,
				suggestCommands,
				configured,
				label: `Built-in LLM (${llm.builtinModel})`,
				detail: configured
					? 'Active for pause predictions and # / Cmd+K'
					: 'Enable "Suggest terminal commands" in Manager → Voice & LLM settings',
			};
		}
		if (llm?.baseUrl) {
			const host = hostFromUrl(llm.baseUrl);
			const model = llm.model ? `${llm.model} @ ` : '';
			return {
				llmEnabled,
				suggestCommands,
				configured,
				label: `OpenAI-compatible (${model}${host})`,
				detail: configured
					? 'Active for pause predictions and # / Cmd+K'
					: 'Enable LLM and "Suggest terminal commands" in Manager → Voice & LLM settings',
			};
		}
		return {
			llmEnabled,
			suggestCommands,
			configured: false,
			label: 'No LLM configured',
			detail:
				'Configure built-in llama-server, Ollama, LM Studio, or an OpenAI-compatible API in Manager → Voice & LLM settings',
		};
	} catch {
		return {
			llmEnabled: false,
			suggestCommands: false,
			configured: false,
			label: 'Settings unavailable',
			detail: 'Open Manager → Voice & LLM settings to configure a provider',
		};
	}
};

export const providerDisplayName = (provider: string): string => {
	switch (provider) {
		case 'builtin-llm':
			return 'Built-in LLM';
		case 'openai-compat':
			return 'OpenAI-compatible LLM';
		case 'claude-haiku':
			return 'Claude CLI (haiku)';
		case 'codex':
			return 'Codex CLI';
		default:
			return provider;
	}
};
