import $axios from '@/plugins/axios';

export interface GithubPrWatcherDelivery {
	id: number;
	repo_full_name: string;
	pr_number: number;
	head_sha: string;
	event_kind: string;
	task_id: number | null;
	chat_message_id: number | null;
	pr_author: string | null;
	pr_title: string | null;
	pr_url: string | null;
	delivered_at: string;
}

export interface GithubPrWatcherConfig {
	workspace_id: number;
	enabled: boolean;
	repo_filter_mode: 'connected' | 'allowlist';
	repo_allowlist: string[];
	ignored_authors: string[];
	include_bots: boolean;
	skip_drafts: boolean;
	label_filter: string[];
	watch_check_suite_failures: boolean;
	target_category_id: number | null;
	target_persona_uuid: string | null;
	target_chat_id: number | null;
	poll_interval_minutes: number;
	last_polled_at: string | null;
	recent_deliveries: GithubPrWatcherDelivery[];
}

export interface GithubPrWatcherUpdatePayload {
	enabled: boolean;
	repo_filter_mode: 'connected' | 'allowlist';
	repo_allowlist: string[];
	ignored_authors: string[];
	include_bots: boolean;
	skip_drafts: boolean;
	label_filter: string[];
	watch_check_suite_failures: boolean;
	target_category_id: number | null;
	target_persona_uuid: string | null;
	target_chat_id: number | null;
	poll_interval_minutes: number;
}

export interface GithubPrWatcherPollResult {
	workspace_id: number;
	repos_checked: number;
	prs_delivered: number;
	polled_at: string;
}

export async function getGithubPrWatcherConfig(): Promise<GithubPrWatcherConfig> {
	const response = await $axios.get('/github/pr-watcher');
	return response.data;
}

export async function updateGithubPrWatcherConfig(
	payload: GithubPrWatcherUpdatePayload,
): Promise<GithubPrWatcherConfig> {
	const response = await $axios.put('/github/pr-watcher', payload);
	return response.data;
}

export async function pollGithubPrWatcherNow(): Promise<GithubPrWatcherPollResult> {
	const response = await $axios.post('/github/pr-watcher/poll');
	return response.data;
}
