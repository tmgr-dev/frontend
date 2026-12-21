/**
 * @jest-environment jsdom
 */
import { readFileSync } from 'fs';
import { join } from 'path';
import {
	addCopyButtons,
	addDecisionCardPills,
	addLinkCopyButtons,
	clickedDecisionCard,
	copyBlockText,
	DECISION_CARD_TITLE_MAX_LEN,
	extractDecisionCardIds,
	extractDecisionCardPrefixes,
	isDecisionCardId,
	isDecisionCardPrefix,
	renderBody,
	truncateDecisionCardTitle,
} from '../format';

const CARD_A = 'c_0123456789abcdef0123456789abcdef';
const CARD_B = 'c_fedcba9876543210fedcba9876543210';
const CARD_SHORT_A = 'c_01a2969704aaaaaaaaaaaaaaaaaaaaaa';
const CARD_SHORT_B = 'c_01a2969704bbbbbbbbbbbbbbbbbbbbbb';
const CARD_UNIQUE = 'c_01a2969704';
const CARD_UNIQUE_PREFIX = 'c_0123456789';

const parseFragment = (html: string): HTMLDivElement => {
	const root = document.createElement('div');
	root.innerHTML = html;
	return root;
};

describe('isDecisionCardId', () => {
	it('accepts c_ followed by 32 lowercase hex characters', () => {
		expect(isDecisionCardId(CARD_A)).toBe(true);
		expect(isDecisionCardId(CARD_B)).toBe(true);
	});

	it('rejects malformed, uppercase, or wrong-length ids', () => {
		expect(isDecisionCardId(CARD_A.toUpperCase())).toBe(false);
		expect(isDecisionCardId(CARD_A.slice(0, -1))).toBe(false);
		expect(isDecisionCardId(`${CARD_A}0`)).toBe(false);
		expect(isDecisionCardId(`x_${CARD_A.slice(2)}`)).toBe(false);
		expect(isDecisionCardId(`c_${'g'.repeat(32)}`)).toBe(false);
		expect(isDecisionCardId('')).toBe(false);
	});
});

describe('addDecisionCardPills', () => {
	it('wraps decision card IDs in clickable pill buttons with accessible labels', () => {
		const html = addDecisionCardPills(
			renderBody(`Please review (${CARD_A}) and ${CARD_B}.`),
			'Open in Decisions',
		);
		const root = parseFragment(html);
		const pills = Array.from(
			root.querySelectorAll<HTMLButtonElement>('button.decision-card-pill'),
		);
		expect(pills).toHaveLength(2);
		expect(pills[0].type).toBe('button');
		expect(pills[0].textContent).toBe(CARD_A);
		expect(pills[0].dataset.decisionCard).toBe(CARD_A);
		expect(pills[0].title).toBe('Open in Decisions');
		expect(pills[0].getAttribute('aria-label')).toBe(
			`Open in Decisions: ${CARD_A}`,
		);
		expect(pills[1].textContent).toBe(CARD_B);
		expect(pills[1].dataset.decisionCard).toBe(CARD_B);
		expect(root.textContent?.trim()).toBe(
			`Please review (${CARD_A}) and ${CARD_B}.`,
		);
	});

	it('works inside bold, lists, and blockquotes while preserving quote copy text', () => {
		const md = `> Check **${CARD_A}** now`;
		const html = addDecisionCardPills(
			addCopyButtons(renderBody(md), { copy: 'Copy', copied: 'Copied' }),
			'Open in Decisions',
		);
		const root = parseFragment(html);
		const pill = root.querySelector('strong button.decision-card-pill');
		expect(pill?.textContent).toBe(CARD_A);
		expect(copyBlockText(root.querySelector('.blk'))).toBe(
			`Check ${CARD_A} now`,
		);
	});

	it('skips inline code, fenced code blocks, and anchor links', () => {
		const md = [
			`Inline: \`${CARD_A}\``,
			'',
			'```',
			CARD_A,
			'```',
			'',
			`Link: [${CARD_A}](https://example.com/${CARD_A})`,
			'',
			`Bare URL: https://example.com/${CARD_B}`,
		].join('\n');
		const html = addDecisionCardPills(
			addLinkCopyButtons(renderBody(md), {
				copy: 'Copy link',
				copied: 'Copied',
			}),
			'Open in Decisions',
		);
		const root = parseFragment(html);
		expect(root.querySelectorAll('.decision-card-pill')).toHaveLength(0);
	});

	it('ignores word-embedded or wrong-length tokens', () => {
		const md = `foo_${CARD_A} ${CARD_A}_bar ${CARD_A}a ${CARD_A.slice(0, -1)}`;
		const html = addDecisionCardPills(renderBody(md), 'Open in Decisions');
		const root = parseFragment(html);
		expect(root.querySelectorAll('.decision-card-pill')).toHaveLength(0);
	});

	it('strips forged decision-card attributes and classes from untrusted HTML', () => {
		const forged =
			'<p><span class="decision-card-pill" data-decision-card="javascript:alert(1)">click me</span>' +
			'<b data-decision-card="c_0123456789abcdef0123456789abcdef">forged</b></p>';
		const html = addDecisionCardPills(forged, 'Open in Decisions');
		const root = parseFragment(html);
		expect(root.querySelectorAll('.decision-card-pill')).toHaveLength(0);
		expect(root.querySelectorAll('[data-decision-card]')).toHaveLength(0);
		expect(root.textContent).toBe('click meforged');
	});

	it('renders resolved human-readable card title with tooltip and keeps data-decision-card clickable', () => {
		const html = addDecisionCardPills(
			renderBody(`Approve ${CARD_A} and check ${CARD_B}.`),
			'Open in Decisions',
			(id) => (id === CARD_A ? 'Deploy backend v1.2' : undefined),
		);
		const root = parseFragment(html);
		const pills = Array.from(
			root.querySelectorAll<HTMLButtonElement>('button.decision-card-pill'),
		);
		expect(pills).toHaveLength(2);

		expect(pills[0].textContent).toBe('Deploy backend v1.2');
		expect(pills[0].classList.contains('has-title')).toBe(true);
		expect(pills[0].dataset.decisionCard).toBe(CARD_A);
		expect(pills[0].title).toBe(`Deploy backend v1.2 (${CARD_A})`);
		expect(pills[0].getAttribute('aria-label')).toBe(
			`Open in Decisions: Deploy backend v1.2 (${CARD_A})`,
		);

		expect(pills[1].textContent).toBe(CARD_B);
		expect(pills[1].classList.contains('has-title')).toBe(false);
		expect(pills[1].dataset.decisionCard).toBe(CARD_B);
		expect(pills[1].title).toBe('Open in Decisions');
	});

	it('escapes HTML and XSS payloads in resolved card titles', () => {
		const xssTitle = '<img src=x onerror="alert(1)"> & "quoted"';
		const html = addDecisionCardPills(
			renderBody(`Review ${CARD_A}`),
			'Open in Decisions',
			() => xssTitle,
		);
		expect(html).toContain('&lt;img');
		const root = parseFragment(html);
		expect(root.querySelectorAll('img')).toHaveLength(0);
		expect(root.querySelectorAll('[onerror]')).toHaveLength(0);
		const pill = root.querySelector<HTMLButtonElement>(
			'button.decision-card-pill',
		)!;
		expect(pill.textContent).toBe(xssTitle);
		expect(pill.title).toBe(`${xssTitle} (${CARD_A})`);
		expect(pill.dataset.decisionCard).toBe(CARD_A);
	});

	it('truncates long titles cleanly while keeping full title and card ID in tooltip', () => {
		const longTitle =
			'Ship production database migration with zero-downtime dual-write rollout';
		expect(longTitle.length).toBeGreaterThan(DECISION_CARD_TITLE_MAX_LEN);
		const html = addDecisionCardPills(
			renderBody(`See ${CARD_A}`),
			'Open in Decisions',
			() => longTitle,
		);
		const root = parseFragment(html);
		const pill = root.querySelector<HTMLButtonElement>(
			'button.decision-card-pill',
		)!;
		expect(pill.textContent).toBe(truncateDecisionCardTitle(longTitle));
		expect(Array.from(pill.textContent ?? '').length).toBeLessThanOrEqual(
			DECISION_CARD_TITLE_MAX_LEN,
		);
		expect(pill.textContent?.endsWith('…')).toBe(true);
		expect(pill.title).toBe(`${longTitle} (${CARD_A})`);
		expect(pill.dataset.decisionCard).toBe(CARD_A);

		const event = new MouseEvent('click', { bubbles: true, cancelable: true });
		Object.defineProperty(event, 'target', { value: pill });
		expect(clickedDecisionCard(event)).toBe(CARD_A);
	});

	it('falls back to raw card ID when resolved title is empty or whitespace', () => {
		const html = addDecisionCardPills(
			renderBody(`Card ${CARD_A}`),
			'Open in Decisions',
			() => '   \n\t  ',
		);
		const root = parseFragment(html);
		const pill = root.querySelector<HTMLButtonElement>(
			'button.decision-card-pill',
		)!;
		expect(pill.textContent).toBe(CARD_A);
		expect(pill.classList.contains('has-title')).toBe(false);
		expect(pill.title).toBe('Open in Decisions');
	});

	it('resolves unique short prefixes in both inline code and bare text to clickable titled pills', () => {
		const cards = new Map<string, string>([
			[CARD_A, 'Deploy backend v1.2'],
			[CARD_B, 'Approve release'],
		]);
		const resolvePrefix = (prefix: string) => {
			const matches = Array.from(cards.keys()).filter((id) =>
				id.startsWith(prefix),
			);
			return matches.length === 1 ? matches[0] : undefined;
		};
		const md = `Inline \`${CARD_UNIQUE_PREFIX}\` and bare c_fedcba9876!`;
		const html = addDecisionCardPills(
			renderBody(md),
			'Open in Decisions',
			(id) => cards.get(id),
			resolvePrefix,
		);
		const root = parseFragment(html);
		const pills = Array.from(
			root.querySelectorAll<HTMLButtonElement>('button.decision-card-pill'),
		);
		expect(pills).toHaveLength(2);
		expect(root.querySelectorAll('code')).toHaveLength(0);

		expect(pills[0].dataset.decisionCard).toBe(CARD_A);
		expect(pills[0].textContent).toBe('Deploy backend v1.2');
		expect(pills[0].title).toBe(`Deploy backend v1.2 (${CARD_A})`);

		expect(pills[1].dataset.decisionCard).toBe(CARD_B);
		expect(pills[1].textContent).toBe('Approve release');
		expect(pills[1].title).toBe(`Approve release (${CARD_B})`);

		const event = new MouseEvent('click', { bubbles: true, cancelable: true });
		Object.defineProperty(event, 'target', { value: pills[0] });
		expect(clickedDecisionCard(event)).toBe(CARD_A);
	});

	it('leaves unmatched, ambiguous, and too-short prefixes as plain inline code or text', () => {
		const cards = new Map<string, string>([
			[CARD_SHORT_A, 'First ambiguous card'],
			[CARD_SHORT_B, 'Second ambiguous card'],
		]);
		const resolvePrefix = (prefix: string) => {
			const matches = Array.from(cards.keys()).filter((id) =>
				id.startsWith(prefix),
			);
			return matches.length === 1 ? matches[0] : undefined;
		};
		const md = [
			`Unmatched: \`c_deadbeef12\` and c_deadbeef12.`,
			`Ambiguous: \`${CARD_UNIQUE}\` and ${CARD_UNIQUE}.`,
			`Too short: \`c_01a296\` and c_01a296.`,
			`Command snippet: \`tmgr decisions get ${CARD_SHORT_A.slice(0, 14)}\`.`,
		].join('\n\n');
		const html = addDecisionCardPills(
			renderBody(md),
			'Open in Decisions',
			(id) => cards.get(id),
			resolvePrefix,
		);
		const root = parseFragment(html);
		expect(root.querySelectorAll('.decision-card-pill')).toHaveLength(0);
		expect(root.querySelectorAll('code')).toHaveLength(4);
	});

	it('skips short prefixes inside fenced code blocks and anchor links', () => {
		const cards = new Map<string, string>([[CARD_A, 'Deploy backend v1.2']]);
		const resolvePrefix = (prefix: string) =>
			CARD_A.startsWith(prefix) ? CARD_A : undefined;
		const md = [
			'```',
			CARD_UNIQUE_PREFIX,
			'```',
			'',
			`Link: [${CARD_UNIQUE_PREFIX}](https://example.com/${CARD_UNIQUE_PREFIX})`,
			'',
			`Code link: [\`${CARD_UNIQUE_PREFIX}\`](https://example.com)`,
		].join('\n');
		const html = addDecisionCardPills(
			renderBody(md),
			'Open in Decisions',
			(id) => cards.get(id),
			resolvePrefix,
		);
		const root = parseFragment(html);
		expect(root.querySelectorAll('.decision-card-pill')).toHaveLength(0);
	});
});

describe('isDecisionCardPrefix', () => {
	it('accepts c_ followed by 8 to 31 lowercase hex characters', () => {
		expect(isDecisionCardPrefix('c_01234567')).toBe(true);
		expect(isDecisionCardPrefix(CARD_UNIQUE)).toBe(true);
		expect(isDecisionCardPrefix(CARD_A.slice(0, -1))).toBe(true);
	});

	it('rejects too-short, full 32-char, uppercase, or non-hex prefixes', () => {
		expect(isDecisionCardPrefix('c_0123456')).toBe(false);
		expect(isDecisionCardPrefix('c_01a296')).toBe(false);
		expect(isDecisionCardPrefix(CARD_A)).toBe(false);
		expect(isDecisionCardPrefix('c_01A2969704')).toBe(false);
		expect(isDecisionCardPrefix('c_01a296970g')).toBe(false);
		expect(isDecisionCardPrefix('')).toBe(false);
	});
});

describe('truncateDecisionCardTitle', () => {
	it('normalizes whitespace, preserves short titles, and avoids splitting surrogate pairs', () => {
		expect(truncateDecisionCardTitle('  Hello\n  world  ')).toBe('Hello world');
		expect(truncateDecisionCardTitle('   ')).toBe('');
		const emojiTitle = '🚀'.repeat(60);
		const truncated = truncateDecisionCardTitle(emojiTitle, 10);
		expect(Array.from(truncated)).toHaveLength(10);
		expect(truncated.endsWith('…')).toBe(true);
	});
});

describe('extractDecisionCardIds', () => {
	it('extracts unique inline card IDs while skipping code, pre, and anchor links', () => {
		const md = [
			`Review ${CARD_A}, ${CARD_B}, and ${CARD_A} again.`,
			`Inline: \`c_11111111111111111111111111111111\``,
			`Link: [c_22222222222222222222222222222222](https://example.com)`,
		].join('\n\n');
		expect(extractDecisionCardIds(renderBody(md))).toEqual([CARD_A, CARD_B]);
		expect(extractDecisionCardIds('<p>no cards here</p>')).toEqual([]);
	});
});

describe('extractDecisionCardPrefixes', () => {
	it('extracts unique 8..31-char prefixes from inline code and bare text while skipping full IDs, pre, and links', () => {
		const md = [
			`Check \`${CARD_UNIQUE}\`, bare ${CARD_UNIQUE_PREFIX}, and ${CARD_UNIQUE} again.`,
			`Full ID: ${CARD_A} and too short c_01a296.`,
			'```',
			'c_9999999999',
			'```',
			`Link: [c_8888888888](https://example.com)`,
		].join('\n\n');
		expect(extractDecisionCardPrefixes(renderBody(md))).toEqual([
			CARD_UNIQUE,
			CARD_UNIQUE_PREFIX,
		]);
		expect(extractDecisionCardPrefixes('<p>no prefixes</p>')).toEqual([]);
	});
});

describe('clickedDecisionCard', () => {
	it('returns the card id and cancels default/propagation on pill click', () => {
		document.body.innerHTML = addDecisionCardPills(
			`<p>Card ${CARD_A}</p>`,
			'Open in Decisions',
		);
		const pill = document.querySelector<HTMLElement>('.decision-card-pill')!;
		const event = new MouseEvent('click', { bubbles: true, cancelable: true });
		const stopSpy = jest.spyOn(event, 'stopPropagation');
		Object.defineProperty(event, 'target', { value: pill });

		expect(clickedDecisionCard(event)).toBe(CARD_A);
		expect(event.defaultPrevented).toBe(true);
		expect(stopSpy).toHaveBeenCalled();
	});

	it('returns null for non-pill clicks or invalid data-decision-card values', () => {
		document.body.innerHTML =
			'<p>plain</p><button class="decision-card-pill" data-decision-card="c_bad">c_bad</button>';
		const plain = document.querySelector('p')!;
		const bad = document.querySelector('button')!;

		const e1 = new MouseEvent('click', { bubbles: true, cancelable: true });
		Object.defineProperty(e1, 'target', { value: plain });
		expect(clickedDecisionCard(e1)).toBeNull();

		const e2 = new MouseEvent('click', { bubbles: true, cancelable: true });
		Object.defineProperty(e2, 'target', { value: bad });
		expect(clickedDecisionCard(e2)).toBeNull();
	});
});

describe('Manager Chat <-> Decisions pill wiring', () => {
	const read = (p: string) => readFileSync(join(__dirname, p), 'utf8');

	it('wires MessageBubble, MessageList, MessageReaderDialog, and App to decisionsFocusCard', () => {
		const bubble = read('../components/MessageBubble.vue');
		expect(bubble).toContain('addDecisionCardPills(');
		expect(bubble).toContain('peekDecisionCardTitle');
		expect(bubble).toContain('resolveDecisionCardPrefix');
		expect(bubble).toContain('prefetchDecisionCardTitlesFromHtml');
		expect(bubble).toContain('clickedDecisionCard(');
		expect(bubble).toContain("'open-decision'");

		const list = read('../components/MessageList.vue');
		expect(list).toContain('@open-decision="$emit(\'open-decision\', $event)"');

		const reader = read('../components/MessageReaderDialog.vue');
		expect(reader).toContain('addDecisionCardPills(');
		expect(reader).toContain('peekDecisionCardTitle');
		expect(reader).toContain('resolveDecisionCardPrefix');
		expect(reader).toContain('prefetchDecisionCardTitlesFromHtml');
		expect(reader).toContain('clickedDecisionCard(');
		expect(reader).toContain("'open-decision'");

		const app = read('../App.vue');
		expect(app).toContain('@open-decision="openDecisionCard"');
		expect(app).toContain('openDecisionCard(id: string)');
		expect(app).toContain('refreshDecisionCardIndex()');
	});
});
