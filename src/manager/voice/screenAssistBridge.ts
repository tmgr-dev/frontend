import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
	CapturedScreenFrame,
	LocalFastCommandOutcome,
	ScreenAssistActionResult,
	ScreenAssistStatus,
	ScreenFrameTrigger,
	ScreenShareMode,
} from './types';

export const SCREEN_ASSIST_KILLED_EVENT = 'screen-assist:killed';

export interface ScreenHighlightParams {
	x: number;
	y: number;
	w: number;
	h: number;
	label: string;
	elementId?: string;
}

export interface ScreenAssistBridge {
	setMode(mode: ScreenShareMode): Promise<ScreenAssistStatus>;
	captureFrame(trigger: ScreenFrameTrigger): Promise<CapturedScreenFrame>;
	highlight(params: ScreenHighlightParams): Promise<void>;
	executeAction(
		req: Record<string, unknown>,
	): Promise<ScreenAssistActionResult>;
	cancel(revision?: number): Promise<ScreenAssistStatus>;
	kill(): Promise<ScreenAssistStatus>;
	tryLocalCommand(transcript: string): Promise<LocalFastCommandOutcome>;
	onKilled(cb: (payload: { revision: number }) => void): Promise<() => void>;
}

export function createTauriScreenAssistBridge(): ScreenAssistBridge {
	return {
		async setMode(mode) {
			return invoke<ScreenAssistStatus>('screen_assist_set_mode', { mode });
		},
		async captureFrame(trigger) {
			return invoke<CapturedScreenFrame>('screen_assist_capture_frame', {
				trigger,
			});
		},
		async highlight(params) {
			await invoke('screen_assist_highlight', {
				x: params.x,
				y: params.y,
				w: params.w,
				h: params.h,
				label: params.label,
				elementId: params.elementId ?? null,
			});
		},
		async executeAction(req) {
			return invoke<ScreenAssistActionResult>('screen_assist_execute_action', {
				req,
			});
		},
		async cancel(revision) {
			return invoke<ScreenAssistStatus>('screen_assist_cancel', {
				revision: revision ?? null,
			});
		},
		async kill() {
			return invoke<ScreenAssistStatus>('screen_assist_kill');
		},
		async tryLocalCommand(transcript) {
			return invoke<LocalFastCommandOutcome>(
				'screen_assist_try_local_command',
				{ transcript },
			);
		},
		async onKilled(cb) {
			try {
				const unlisten = await listen<{ revision: number }>(
					SCREEN_ASSIST_KILLED_EVENT,
					(event) => {
						cb({ revision: event.payload?.revision ?? 0 });
					},
				);
				return () => {
					unlisten();
				};
			} catch {
				return () => undefined;
			}
		},
	};
}
