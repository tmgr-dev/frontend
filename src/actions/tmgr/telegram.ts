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
