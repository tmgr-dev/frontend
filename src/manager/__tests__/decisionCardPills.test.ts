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
	isDecisionCardId,
	renderBody,
} from '../format';

const CARD_A = 'c_0123456789abcdef0123456789abcdef';
const CARD_B = 'c_fedcba9876543210fedcba9876543210';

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
		expect(bubble).toContain('clickedDecisionCard(');
		expect(bubble).toContain("'open-decision'");

		const list = read('../components/MessageList.vue');
		expect(list).toContain('@open-decision="$emit(\'open-decision\', $event)"');

		const reader = read('../components/MessageReaderDialog.vue');
		expect(reader).toContain('addDecisionCardPills(');
		expect(reader).toContain('clickedDecisionCard(');
		expect(reader).toContain("'open-decision'");

		const app = read('../App.vue');
		expect(app).toContain('@open-decision="openDecisionCard"');
		expect(app).toContain('openDecisionCard(id: string)');
	});
});
