import { invoke } from '@tauri-apps/api/core';
import type { RoomMatchCandidate, VoiceCommand } from './commandRouter';

export interface VoiceLlmSettings {
	enabled: boolean;
	baseUrl: string;
	model: string;
	allowRemote: boolean;
	resolveCommands: boolean;
	polishDictation: boolean;
	builtinModel?: string;
}

export const defaultVoiceLlmSettings = (): VoiceLlmSettings => ({
	enabled: false,
	baseUrl: '',
	model: 'qwen2.5:7b',
	allowRemote: false,
	resolveCommands: true,
	polishDictation: true,
	builtinModel: '',
});

export type LlmChatTransport = (
	systemPrompt: string,
	userPrompt: string,
	timeoutMs: number,
) => Promise<string>;

const RESOLVE_TIMEOUT_MS = 2500;
const POLISH_TIMEOUT_MS = 3000;

export const defaultLlmChatTransport: LlmChatTransport = async (
	systemPrompt,
	userPrompt,
	timeoutMs,
) =>
	invoke<string>('manager_stt_llm_chat', {
		systemPrompt,
		userPrompt,
		timeoutMs,
	});

export const looksShortOrCommandLike = (text: string): boolean => {
	const trimmed = text.trim();
	if (!trimmed || trimmed.length > 60) return false;
	const words = trimmed.split(/\s+/).filter(Boolean);
	return words.length > 0 && words.length <= 8;
};

const stripJsonFences = (raw: string): string =>
	raw
		.trim()
		.replace(/^```(?:json)?\s*/i, '')
		.replace(/\s*```$/i, '')
		.trim();

const SIMPLE_KINDS = new Set([
	'polish-draft',
	'undo-last',
	'scroll-up',
	'scroll-down',
	'scroll-top',
	'scroll-bottom',
	'expand-last',
	'close-modal',
	'next-chat',
	'prev-chat',
	'next-unread',
	'next-questions',
	'read-aloud',
	'show-questions',
	'open-artifacts',
	'sleep',
]);

export const resolveAmbiguousCommand = async (
	utterance: string,
	rooms: RoomMatchCandidate[],
	llm: VoiceLlmSettings,
	transport: LlmChatTransport = defaultLlmChatTransport,
): Promise<VoiceCommand | null> => {
	if (
		!llm.enabled ||
		!llm.resolveCommands ||
		!(llm.baseUrl.trim() || llm.builtinModel)
	) {
		return null;
	}
	const trimmed = utterance.trim();
	if (!trimmed) return null;

	const roomList = rooms
		.slice(0, 30)
		.map((r) => `${r.key}: ${r.title}`)
		.join('\n');

	const systemPrompt =
		'You are a strict voice command router. Reply ONLY with a single JSON object, no markdown. ' +
		'Allowed kinds: "polish-draft", "undo-last", ' +
		'"scroll-up", "scroll-down", "scroll-top", "scroll-bottom", "expand-last", "close-modal", ' +
		'"next-chat", "prev-chat", "next-unread", "next-questions", "read-aloud", "show-questions", ' +
		'"open-artifacts", "sleep", "switch-room", "dictate". ' +
		'For "switch-room", include "roomKey" matching one of the provided rooms. ' +
		'If the utterance is normal dictation and not a command, return {"kind":"dictate"}.';

	const userPrompt = `Utterance: ${JSON.stringify(trimmed)}\nRooms:\n${
		roomList || '(none)'
	}`;

	try {
		const raw = await Promise.race([
			transport(systemPrompt, userPrompt, RESOLVE_TIMEOUT_MS),
			new Promise<never>((_, reject) =>
				setTimeout(
					() => reject(new Error('timeout')),
					RESOLVE_TIMEOUT_MS + 100,
				),
			),
		]);
		const parsed = JSON.parse(stripJsonFences(raw)) as {
			kind?: unknown;
			roomKey?: unknown;
		};
		if (!parsed || typeof parsed.kind !== 'string') return null;
		if (parsed.kind === 'dictate') return null;
		if (parsed.kind === 'switch-room' && typeof parsed.roomKey === 'string') {
			const match = rooms.find((r) => r.key === parsed.roomKey);
			if (match) {
				return {
					kind: 'switch-room',
					roomKey: match.key,
					roomTitle: match.title,
				};
			}
			return null;
		}
		if (SIMPLE_KINDS.has(parsed.kind)) {
			return { kind: parsed.kind } as VoiceCommand;
		}
		return null;
	} catch {
		return null;
	}
};

export const polishDictatedText = async (
	text: string,
	llm: VoiceLlmSettings,
	transport: LlmChatTransport = defaultLlmChatTransport,
): Promise<string> => {
	if (
		!llm.enabled ||
		!llm.polishDictation ||
		!(llm.baseUrl.trim() || llm.builtinModel)
	) {
		return text;
	}
	const trimmed = text.trim();
	if (!trimmed) return text;

	const systemPrompt =
		'Polish the dictated text: fix punctuation, capitalization, Whisper transcription typos, and filler words. ' +
		'Strictly preserve all technical terms, identifiers, commands, URLs, and original meaning. ' +
		'Reply ONLY with the polished text, no quotes or explanations.';

	try {
		const raw = await Promise.race([
			transport(systemPrompt, trimmed, POLISH_TIMEOUT_MS),
			new Promise<never>((_, reject) =>
				setTimeout(() => reject(new Error('timeout')), POLISH_TIMEOUT_MS + 100),
			),
		]);
		const polished = raw.trim();
		return polished || text;
	} catch {
		return text;
	}
};
