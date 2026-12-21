import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { DECISIONS_TAB_SELECT_EVENT } from './titlebarTabs';
import type { Answer, CardView, DiffGroups, OutgoingMessage } from './types';

export const decisionsList = () => invoke<CardView[]>('decisions_list');

export const decisionsGet = (id: string) =>
	invoke<CardView>('decisions_get', { id });

export const decisionsAnswer = (id: string, answer: Answer) =>
	invoke<void>('decisions_answer', { id, answer });

export const decisionsDismissAll = (ids: string[]) =>
	invoke<number>('decisions_dismiss_all', { ids });

export const decisionsMoveCard = (
	id: string,
	position: 'top' | 'bottom' | 'auto',
) => invoke<void>('decisions_move_card', { id, position });

export const decisionsMessage = (id: string, message: OutgoingMessage) =>
	invoke<void>('decisions_message', { id, message });

export const decisionsDiff = (id: string) =>
	invoke<DiffGroups>('decisions_diff', { id });

export interface FocusRoomOptions {
	cardId?: string;
	createdAtMs?: number;
}

export const managerFocusRoom = (session: string, options?: FocusRoomOptions) =>
	invoke<void>('manager_focus_room', {
		session,
		...(options?.cardId ? { cardId: options.cardId } : {}),
		...(options?.createdAtMs !== undefined
			? { createdAtMs: options.createdAtMs }
			: {}),
	});

export const decisionsOpenLink = (url: string) =>
	invoke<void>('decisions_open_link', { url });

export const onDecisionsChanged = (handler: () => void): Promise<UnlistenFn> =>
	listen('decisions://changed', () => handler());

export const onDecisionsFocus = (
	handler: (payload: unknown) => void,
): Promise<UnlistenFn> =>
	listen('decisions://focus', (event) => handler(event.payload));

export const onDecisionsTabSelect = (
	handler: (payload: unknown) => void,
): Promise<UnlistenFn> =>
	listen(DECISIONS_TAB_SELECT_EVENT, (event) => handler(event.payload));
