export type VoiceCallPhase =
	'idle' | 'connecting' | 'connected' | 'reconnecting' | 'ending' | 'error';

export type VoiceAgentState =
	'listening' | 'thinking' | 'speaking' | 'tool_call';

export type VoiceToolName =
	| 'list_sessions'
	| 'read_session_status'
	| 'spawn_session'
	| 'send_to_session'
	| 'post_to_chat';

export type SessionEventKind = 'completed' | 'error' | 'needs_answer';

export interface VoiceActionRef {
	kind: 'session' | 'task' | 'promise';
	id: string;
	url?: string;
}

export type VoiceActionStatus =
	'pending_confirm' | 'running' | 'done' | 'denied' | 'error';

export interface VoiceActionCard {
	action_id: string;
	tool: string;
	status: VoiceActionStatus;
	title: string;
	detail?: string;
	ref?: VoiceActionRef;
}

export interface VoiceConfirmRequest {
	confirm_id: string;
	tool: string;
	summary: string;
	args: Record<string, unknown>;
}

export interface VoiceTranscriptItem {
	item_id: string;
	role: 'user' | 'assistant';
	text: string;
	final: boolean;
	ts_ms: number;
}

export interface VoiceCallSummary {
	call_id: string;
	duration_sec: number;
	transcript: Array<{ role: string; text: string }>;
	actions: VoiceActionCard[];
	summary_md: string;
	headline?: string;
	bullets?: string[];
	next_steps?: string[];
}

export interface VoiceCallContextMessage {
	role: 'user' | 'assistant';
	text: string;
}

export interface VoiceCallContextSession {
	id: string;
	name: string;
	machine: string;
	agent: string;
	status: string;
}

export interface VoiceCallContext {
	room_name?: string;
	room_kind?: string;
	agent?: string;
	status?: string;
	recent_messages?: VoiceCallContextMessage[];
	sessions?: VoiceCallContextSession[];
}

export interface AudioDeviceOption {
	deviceId: string;
	label: string;
	kind: 'audioinput' | 'audiooutput';
}

export type ClientWireMessage =
	| {
			type: 'call.start';
			call_id: string;
			workspace_id?: number;
			room_id?: string;
			machine?: string;
			language?: string;
			voice?: string;
			context?: VoiceCallContext;
	  }
	| { type: 'audio.append'; pcm16_b64: string }
	| { type: 'audio.commit' }
	| { type: 'barge_in' }
	| { type: 'mute'; muted: boolean }
	| {
			type: 'tool.result';
			tool_call_id: string;
			ok: boolean;
			data?: unknown;
			error?: string;
	  }
	| { type: 'confirm.response'; confirm_id: string; approved: boolean }
	| {
			type: 'session.event';
			session_id: string;
			name: string;
			event: SessionEventKind;
			summary: string;
	  }
	| { type: 'call.hangup' };

export type ServerWireMessage =
	| {
			type: 'call.ready';
			call_id: string;
			provider: 'openai' | 'gemini' | string;
			sample_rate: number;
			server_time_ms: number;
	  }
	| { type: 'state'; state: VoiceAgentState }
	| { type: 'audio.delta'; pcm16_b64: string }
	| { type: 'audio.clear' }
	| {
			type: 'transcript.delta';
			role: 'user' | 'assistant';
			item_id: string;
			text: string;
			final: boolean;
	  }
	| {
			type: 'tool.request';
			tool_call_id: string;
			name: VoiceToolName | string;
			args: Record<string, unknown>;
	  }
	| ({ type: 'confirm.request' } & VoiceConfirmRequest)
	| ({ type: 'action.card' } & VoiceActionCard)
	| ({ type: 'call.summary' } & VoiceCallSummary)
	| { type: 'error'; code: string; message: string };
