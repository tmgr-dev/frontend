export type OutboxChannel =
	'telegram' | 'jira' | 'gitlab' | 'rocketchat' | 'slack' | 'email' | 'other';

export type OutboxUrgency = 'urgent' | 'promise' | 'normal';

export type OutboxState = 'pending' | 'done' | 'snoozed';

export interface OutboxLastTopic {
	topic: string;
	status: string;
	waitingFor: string;
}

export interface OutboxReplyTarget {
	author: string;
	time: string;
	text: string;
}

export interface OutboxContextMessage {
	author: string;
	time: string;
	text: string;
	isTarget?: boolean;
}

export interface OutboxVariant {
	label: string;
	text: string;
}

export interface OutboxItem {
	id: string;
	channel: OutboxChannel;
	who: string;
	where: string;
	deepLink?: string;
	urgency: OutboxUrgency;
	promiseLabel?: string;
	lastTopic?: OutboxLastTopic;
	replyTarget?: OutboxReplyTarget;
	contextMessages: OutboxContextMessage[];
	contextSummary?: string;
	variants: OutboxVariant[];
	activeVariantIndex: number;
	draftText: string;
	state: OutboxState;
	snoozedUntil?: number;
	createdAt: number;
	updatedAt: number;
}

export interface OutboxCreateInput {
	channel: OutboxChannel;
	who: string;
	where: string;
	deepLink?: string;
	urgency?: OutboxUrgency;
	promiseLabel?: string;
	lastTopic?: OutboxLastTopic;
	replyTarget?: OutboxReplyTarget;
	contextMessages?: OutboxContextMessage[];
	contextSummary?: string;
	variants?: OutboxVariant[];
	activeVariantIndex?: number;
	draftText: string;
	state?: 'pending' | 'done';
}
