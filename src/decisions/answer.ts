import { t } from '@/i18n';
import type {
	ActionDecision,
	Answer,
	AnswerChoice,
	CardDelivery,
	CardView,
	LineComment,
} from './types';

export interface AnswerDraft {
	action?: ActionDecision;
	choice?: string | null;
	choices?: AnswerChoice[];
	note?: string;
	freeText?: string;
	lineComments?: LineComment[];
	deferred?: boolean;
	dismissed?: boolean;
}

export const STILL_RELEVANT_PROMPT =
	'Is this card still relevant? If it is already done or obsolete, withdraw/close the card (or update it with "Done — safe to close"). If still relevant, update the card with the current status.';

const clean = (value: string | undefined): string | undefined => {
	const trimmed = (value ?? '').trim();
	return trimmed === '' ? undefined : trimmed;
};

export const buildAnswer = (draft: AnswerDraft): Answer => {
	const answer: Answer = {
		line_comments: (draft.lineComments ?? [])
			.map((comment) => ({ ...comment, text: comment.text.trim() }))
			.filter((comment) => comment.text !== ''),
		deferred: Boolean(draft.deferred),
		dismissed: Boolean(draft.dismissed),
	};
	const choices = (draft.choices ?? [])
		.map((item): AnswerChoice | null => {
			const id = clean(item.id);
			if (!id) return null;
			const label = clean(item.label) ?? id;
			const itemNote = clean(item.note);
			return itemNote ? { id, label, note: itemNote } : { id, label };
		})
		.filter((item): item is AnswerChoice => item !== null);
	if (choices.length > 0) {
		answer.choices = choices;
		answer.choice = choices[0].id;
	} else if (draft.choice) {
		answer.choice = draft.choice;
	}
	if (draft.action) answer.action = draft.action;
	const note = clean(draft.note);
	if (note && answer.choice && !answer.choices?.length) answer.note = note;
	const free = clean(draft.freeText);
	if (free) answer.free_text = free;
	return answer;
};

export const isEmptyAnswer = (answer: Answer): boolean =>
	!answer.choice &&
	!(answer.choices && answer.choices.length > 0) &&
	!answer.free_text &&
	!answer.deferred &&
	!answer.dismissed &&
	answer.line_comments.length === 0;

export type CardMode = 'answer' | 'dismiss-only' | 'final';

export const isFinal = (card: CardView): boolean =>
	card.state === 'answered' ||
	card.state === 'closed' ||
	card.state === 'dismissed';

export const cardMode = (card: CardView): CardMode => {
	if (isFinal(card)) return 'final';
	if (
		card.reply_via === 'hook' &&
		!card.source.runner_session &&
		card.push !== true
	) {
		return 'dismiss-only';
	}
	return 'answer';
};

export const canCheckCardStatus = (card: CardView): boolean =>
	cardMode(card) === 'answer' && card.can_reply && !card.session_gone;

export const answerSummary = (card: CardView, answer: Answer): string => {
	if (answer.dismissed) return t('decisions.answer.dismissed');
	if (answer.deferred) return t('decisions.answer.deferred');
	if (answer.choices?.length) {
		const labels = answer.choices.map((c) => c.label).join(', ');
		return answer.choices.some((c) => c.note)
			? t('decisions.answer.withNote', { text: labels })
			: labels;
	}
	const option = card.options.find((o) => o.id === answer.choice);
	const text =
		option?.label ?? answer.free_text ?? t('decisions.answer.answered');
	return answer.note && option
		? t('decisions.answer.withNote', { text })
		: text;
};

export const answerChoices = (card: CardView): AnswerChoice[] =>
	card.withdrawn ? [] : (card.answer?.choices ?? []);

export const answerDetail = (card: CardView): string => {
	const { answer, options } = card;
	if (!answer) return '';
	if (answer.choices?.length) return answer.free_text ?? '';
	const option = options.find((o) => o.id === answer.choice);
	return [option?.label, answer.note, answer.free_text]
		.filter(Boolean)
		.join(' — ');
};

export const answerToast = (card: CardView, answer: Answer): string => {
	const title =
		card.title.length > 48 ? `${card.title.slice(0, 47)}…` : card.title;
	return t('decisions.answer.toast', {
		title,
		summary: card.session_gone
			? t('decisions.answer.sessionGone')
			: answerSummary(card, answer),
	});
};

export const RUNNER_QUEUE_DETAIL = "Waiting for the agent's prompt";

export const deliveryLabel = (
	delivery: CardDelivery | null | undefined,
): string | null => {
	if (!delivery) return null;
	switch (delivery.state) {
		case 'sent':
			return t('decisions.delivery.sent');
		case 'delivered':
			return delivery.via === 'runner'
				? t('decisions.delivery.deliveredRunner')
				: t('decisions.delivery.delivered');
		case 'queued':
			return delivery.detail ?? t('decisions.delivery.queued');
		case 'undelivered':
			return t('decisions.delivery.undelivered', {
				reason: delivery.detail ?? t('decisions.delivery.sessionClosed'),
			});
		default:
			return null;
	}
};

export const isTypedQueue = (
	delivery: CardDelivery | null | undefined,
): boolean =>
	delivery?.state === 'queued' &&
	delivery.via === 'runner' &&
	delivery.detail === RUNNER_QUEUE_DETAIL;

export const isTypedDelivered = (
	delivery: CardDelivery | null | undefined,
): boolean => delivery?.state === 'delivered' && delivery.via === 'runner';

export const unpickedLabel = (card: CardView): string | null =>
	card.unpicked ? t('decisions.unpicked') : null;

export const reopenedNotice = (card: CardView): string | null => {
	if (!card.reopened) return null;
	const { previous } = card.reopened;
	const head = t('decisions.reopened.notice');
	return previous
		? `${head} ${t('decisions.reopened.previous', { answer: answerSummary(card, previous) })}`
		: head;
};

export type ListenState = 'on' | 'online' | 'off';

export const listenState = (card: CardView): ListenState | null => {
	if (
		(card.state !== 'open' && card.state !== 'deferred') ||
		(card.reply_via !== 'mcp' && card.reply_via !== 'cli')
	) {
		return null;
	}
	if (card.listening) return 'on';
	return card.push === true && !card.session_gone ? 'online' : 'off';
};

export const listenLabel = (card: CardView): string | null => {
	const state = listenState(card);
	return state ? t(`decisions.listen.${state}`) : null;
};

export const listenHint = (card: CardView): string | null =>
	listenState(card) === 'online' ? t('decisions.listen.onlineHint') : null;
