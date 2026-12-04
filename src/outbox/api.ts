import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { isSafeDeepLink } from './logic';
import { OUTBOX_HEADER_ACTION_EVENT } from './titlebarHeader';
import type { OutboxCreateInput, OutboxItem } from './types';

export const outboxList = () => invoke<OutboxItem[]>('outbox_list');

export const outboxPendingCount = () => invoke<number>('outbox_pending_count');

export const outboxCreate = (input: OutboxCreateInput) =>
	invoke<OutboxItem>('outbox_create', { input });

export const outboxUpdateDraft = (
	id: string,
	draftText: string,
	activeVariantIndex?: number,
) =>
	invoke<OutboxItem>('outbox_update_draft', {
		id,
		draftText,
		activeVariantIndex,
	});

export const outboxMarkDone = (id: string) =>
	invoke<OutboxItem>('outbox_mark_done', { id });

export const outboxSnooze = (id: string, snoozedUntil: number) =>
	invoke<OutboxItem>('outbox_snooze', { id, snoozedUntil });

export const outboxRestore = (id: string) =>
	invoke<OutboxItem>('outbox_restore', { id });

export const outboxDelete = (id: string) =>
	invoke<boolean>('outbox_delete', { id });

export const outboxOpenLink = (url: string) => {
	if (!isSafeDeepLink(url)) {
		return Promise.reject(new Error('Unsafe deep link'));
	}
	return invoke<void>('outbox_open_link', { url: url.trim() });
};

export const copyTextToClipboard = async (text: string): Promise<boolean> => {
	if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
		try {
			await navigator.clipboard.writeText(text);
			return true;
		} catch {
			return false;
		}
	}
	return false;
};

export const copyAndOpenOutboxDraft = async (
	draftText: string,
	deepLink?: string,
): Promise<{ copied: boolean; opened: boolean; unsafeLink: boolean }> => {
	const copied = await copyTextToClipboard(draftText);
	if (!copied) {
		return { copied: false, opened: false, unsafeLink: false };
	}
	if (!deepLink?.trim()) {
		return { copied: true, opened: false, unsafeLink: false };
	}
	if (!isSafeDeepLink(deepLink)) {
		return { copied: true, opened: false, unsafeLink: true };
	}
	await outboxOpenLink(deepLink);
	return { copied: true, opened: true, unsafeLink: false };
};

export const onOutboxChanged = (
	handler: (count?: number) => void,
): Promise<UnlistenFn> =>
	listen<{ count?: number }>('outbox://changed', (event) =>
		handler(event.payload?.count),
	);

export const onOutboxHeaderAction = (
	handler: (payload: unknown) => void,
): Promise<UnlistenFn> =>
	listen(OUTBOX_HEADER_ACTION_EVENT, (event) => handler(event.payload));
