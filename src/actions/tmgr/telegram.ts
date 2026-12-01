import $axios from '@/plugins/axios';

export const generateLink = async (): Promise<string> => {
	try {
		// Java API wraps every /api response in a {data: ...} envelope
		const response = (await $axios.post(`telegram/link/generate`)) as {
			data: { data: { link: string } };
		};
		return response.data.data.link;
	} catch (error) {
		console.error('Failed to create the Telegram link:', error);
		throw error;
	}
};

export const unlink = async (): Promise<void> => {
	try {
		await $axios.post(`telegram/unlink`);
	} catch (error) {
		console.error('Failed to unlink Telegram:', error);
		throw error;
	}
};

/** TM-1133: a Telegram group linked to a workspace. */
export interface TelegramChat {
	id: number;
	chat_id: number;
	title: string | null;
	type: string;
	is_forum: boolean;
	language: string;
	active: boolean;
	linked_at: string | null;
	linked_by_user_id: number | null;
	feed_enabled: boolean;
	feed_enabled_at: string | null;
	topics: { id: number; message_thread_id: number; name: string | null }[];
}

export interface TelegramChatLinkCode {
	code: string;
	link: string | null;
	command: string;
	expires_at: string;
}

export const getTelegramChats = async (
	workspaceId: number,
): Promise<TelegramChat[]> => {
	const response = (await $axios.get(
		`/workspaces/${workspaceId}/telegram/chats`,
	)) as { data: { data: TelegramChat[] } };
	return response.data.data;
};

export const createTelegramChatLinkCode = async (
	workspaceId: number,
): Promise<TelegramChatLinkCode> => {
	const response = (await $axios.post(
		`/workspaces/${workspaceId}/telegram/chats/link-code`,
	)) as { data: { data: TelegramChatLinkCode } };
	return response.data.data;
};

export const unlinkTelegramChat = async (
	workspaceId: number,
	id: number,
): Promise<void> => {
	await $axios.delete(`/workspaces/${workspaceId}/telegram/chats/${id}`);
};

/** TM-1133: what a linked group's feed posts; the same events as the Slack feed. */
export type TelegramFeedEvent =
	'task_created' | 'task_status_changed' | 'task_assigned' | 'comment_created';

export type TelegramFeedLanguage = 'en' | 'ru';

export interface TelegramChatSubscriptionInput {
	/** A registered forum topic, or null for the group itself. */
	message_thread_id: number | null;
	project_category_id: number | null;
	events: TelegramFeedEvent[];
	min_priority: 'low' | 'medium' | 'high' | 'urgent' | null;
	/** Status moves are posted only into these statuses; empty means any. */
	status_ids: number[];
}

export interface TelegramChatSubscription extends TelegramChatSubscriptionInput {
	id: number;
}

/** Turns the feed on or off (a separate consent) and/or sets its language. */
export const updateTelegramChat = async (
	workspaceId: number,
	id: number,
	patch: { feed_enabled?: boolean; language?: TelegramFeedLanguage },
): Promise<TelegramChat> => {
	const response = (await $axios.patch(
		`/workspaces/${workspaceId}/telegram/chats/${id}`,
		patch,
	)) as { data: { data: TelegramChat } };
	return response.data.data;
};

export const getTelegramChatSubscriptions = async (
	workspaceId: number,
	id: number,
): Promise<TelegramChatSubscription[]> => {
	const response = (await $axios.get(
		`/workspaces/${workspaceId}/telegram/chats/${id}/subscriptions`,
	)) as { data: { data: TelegramChatSubscription[] } };
	return response.data.data;
};

export const createTelegramChatSubscription = async (
	workspaceId: number,
	id: number,
	input: TelegramChatSubscriptionInput,
): Promise<TelegramChatSubscription> => {
	const response = (await $axios.post(
		`/workspaces/${workspaceId}/telegram/chats/${id}/subscriptions`,
		input,
	)) as { data: { data: TelegramChatSubscription } };
	return response.data.data;
};

export const deleteTelegramChatSubscription = async (
	workspaceId: number,
	id: number,
	subscriptionId: number,
): Promise<void> => {
	await $axios.delete(
		`/workspaces/${workspaceId}/telegram/chats/${id}/subscriptions/${subscriptionId}`,
	);
};
