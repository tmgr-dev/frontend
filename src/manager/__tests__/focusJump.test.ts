import { readFileSync } from 'fs';
import { join } from 'path';
import {
	DEFAULT_FOCUS_WINDOW_MS,
	findMessageForCard,
	normalizeFocusTarget,
	shouldCancelFocusJumpOnRoomChange,
	shouldCancelFocusJumpOnUserSelect,
	type PendingFocusJump,
} from '../focusJump';
import type { ChatMessage } from '../types';

const msg = (
	id: string,
	ts_ms: number,
	over: Partial<ChatMessage> = {},
): ChatMessage => ({
	v: 1,
	id,
	room: { kind: 'session', machine: 'mx_local', session: 's_abcdefghij' },
	author: { kind: 'session', id: 's_abcdefghij' },
	ts_ms,
	kind: 'text',
	body_md: `Message ${id}`,
	...over,
});

describe('normalizeFocusTarget', () => {
	it('accepts legacy session string and structured FocusRoomTarget payloads', () => {
		expect(normalizeFocusTarget('s_abcdefghij')).toEqual({
			session: 's_abcdefghij',
		});
		expect(
			normalizeFocusTarget({
				session: 's_abcdefghij',
				card_id: 'c_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
				created_at_ms: 1_700_000_000_000,
			}),
		).toEqual({
			session: 's_abcdefghij',
			card_id: 'c_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
			created_at_ms: 1_700_000_000_000,
		});
		expect(normalizeFocusTarget(null)).toBeNull();
		expect(normalizeFocusTarget({ session: '  ' })).toBeNull();
	});
});

describe('findMessageForCard', () => {
	const cardId = 'c_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa';
	const t0 = 1_700_000_000_000;

	it('prefers exact decision.card_id metadata match over body text and timestamp', () => {
		const messages = [
			msg('m1', t0 - 1000, { body_md: `Mentioned ${cardId}` }),
			msg('m2', t0 - 500, {
				kind: 'decision',
				decision: { card_id: cardId },
			}),
			msg('m3', t0, { body_md: 'right at creation time' }),
		];
		expect(findMessageForCard(messages, { cardId, createdAtMs: t0 })?.id).toBe(
			'm2',
		);
	});

	it('falls back to matching cardId inside message body_md', () => {
		const messages = [
			msg('m1', t0 - 60_000, { body_md: `Created card ${cardId} for review` }),
			msg('m2', t0, { body_md: 'later message' }),
		];
		expect(findMessageForCard(messages, { cardId, createdAtMs: t0 })?.id).toBe(
			'm1',
		);
	});

	it('matches shortened card prefix in body_md (bare and inline code) above timestamp fallback', () => {
		const fullId = 'c_01a2969704abcdef0123456789abcdef';
		const messages = [
			msg('m1', t0 - 120_000, {
				body_md: 'Ответь на карточку `c_01a2969704` пожалуйста',
			}),
			msg('m2', t0, { body_md: 'right at creation time' }),
		];
		expect(
			findMessageForCard(messages, { cardId: fullId, createdAtMs: t0 })?.id,
		).toBe('m1');

		const bareMessages = [
			msg('m1', t0 - 120_000, {
				body_md: 'Ответь на карточку c_01a2969704.',
			}),
			msg('m2', t0, { body_md: 'right at creation time' }),
		];
		expect(
			findMessageForCard(bareMessages, { cardId: fullId, createdAtMs: t0 })?.id,
		).toBe('m1');
	});

	it('prefers exact metadata and full cardId in body_md over short-prefix body_md match', () => {
		const fullId = 'c_01a2969704abcdef0123456789abcdef';
		const withFull = [
			msg('m1', t0 - 60_000, { body_md: 'Short ref c_01a2969704' }),
			msg('m2', t0 - 30_000, { body_md: `Full ref ${fullId}` }),
		];
		expect(
			findMessageForCard(withFull, { cardId: fullId, createdAtMs: t0 })?.id,
		).toBe('m2');

		const withMeta = [
			msg('m1', t0 - 60_000, { body_md: 'Short ref c_01a2969704' }),
			msg('m2', t0 - 30_000, { body_md: `Full ref ${fullId}` }),
			msg('m3', t0 - 10_000, {
				kind: 'decision',
				decision: { card_id: fullId },
			}),
		];
		expect(
			findMessageForCard(withMeta, { cardId: fullId, createdAtMs: t0 })?.id,
		).toBe('m3');
	});

	it('ignores too-short, word-embedded, or non-matching prefixes in body_md', () => {
		const fullId = 'c_01a2969704abcdef0123456789abcdef';
		const messages = [
			msg('m1', t0 - 120_000, {
				body_md:
					'Too short c_01a296, embedded foo_c_01a2969704, wrong c_01a2969705',
			}),
			msg('m2', t0 - 5_000, { body_md: 'fallback by timestamp' }),
		];
		expect(
			findMessageForCard(messages, { cardId: fullId, createdAtMs: t0 })?.id,
		).toBe('m2');
	});

	it('falls back to nearest message at or right before createdAtMs within the window', () => {
		const messages = [
			msg('m1', t0 - 5 * 60_000),
			msg('m2', t0 - 30_000),
			msg('m3', t0 + 10_000),
		];
		expect(
			findMessageForCard(messages, {
				cardId: 'c_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb',
				createdAtMs: t0,
			})?.id,
		).toBe('m2');
	});

	it('picks nearest message after createdAtMs when none exists before within the window', () => {
		const messages = [
			msg('m1', t0 - DEFAULT_FOCUS_WINDOW_MS - 5000),
			msg('m2', t0 + 45_000),
			msg('m3', t0 + 120_000),
		];
		expect(findMessageForCard(messages, { createdAtMs: t0 })?.id).toBe('m2');
	});

	it('returns null gracefully when no message is within window or history is empty', () => {
		const far = [
			msg('m1', t0 - DEFAULT_FOCUS_WINDOW_MS - 1000),
			msg('m2', t0 + DEFAULT_FOCUS_WINDOW_MS + 1000),
		];
		expect(findMessageForCard(far, { cardId, createdAtMs: t0 })).toBeNull();
		expect(findMessageForCard([], { cardId, createdAtMs: t0 })).toBeNull();
	});
});

describe('focus jump room-switch guards', () => {
	const loading: PendingFocusJump = {
		requestedKey: 'session:mx_local:s_b',
		roomKey: null,
		cardId: 'c_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
		createdAtMs: 1_700_000_000_000,
		token: 1,
		historyLoaded: false,
	};

	it('does not cancel while room A -> B selection is still in flight', () => {
		expect(
			shouldCancelFocusJumpOnRoomChange(loading, 'session:mx_local:s_b'),
		).toBe(false);
		expect(
			shouldCancelFocusJumpOnRoomChange(loading, 'session:mx_local:s_a'),
		).toBe(false);
	});

	it('cancels immediately if user manually selects a different room during load', () => {
		expect(
			shouldCancelFocusJumpOnUserSelect(loading, 'session:mx_local:s_other'),
		).toBe(true);
		expect(
			shouldCancelFocusJumpOnUserSelect(loading, 'session:mx_local:s_b'),
		).toBe(false);
	});

	it('cancels when activeKey changes away after history loaded', () => {
		const loaded: PendingFocusJump = {
			...loading,
			roomKey: 'session:mx_local:s_b_succ',
			historyLoaded: true,
		};
		expect(
			shouldCancelFocusJumpOnRoomChange(loaded, 'session:mx_local:s_b_succ'),
		).toBe(false);
		expect(
			shouldCancelFocusJumpOnRoomChange(loaded, 'session:mx_local:s_other'),
		).toBe(true);
	});
});

describe('manager App.vue focus-jump wiring', () => {
	const app = readFileSync(join(__dirname, '../App.vue'), 'utf8');

	it('wires room-switch guards, reactive shownMessages retry, and jumpToMessage result check', () => {
		expect(app).toContain('findMessageForCard(this.shownMessages,');
		expect(app).toContain(
			'const jumped = list?.jumpToMessage?.(match.id) ?? false;',
		);
		expect(app).toContain(
			'shouldCancelFocusJumpOnRoomChange(this.pendingFocusJump, next)',
		);
		expect(app).toContain(
			'shouldCancelFocusJumpOnUserSelect(this.pendingFocusJump, key)',
		);
	});
});
