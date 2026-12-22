/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, ref, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import decisionsEn from '../../locales/en/decisions.json';
import decisionsRu from '../../locales/ru/decisions.json';
import { buildAnswer, type AnswerDraft } from '../answer';
import {
	UNDO_DELAY_MS,
	createPendingSendQueue,
	type PendingDecisionPayload,
} from '../pendingSend';
import type { Answer, CardAction, CardView } from '../types';
import { makeCard } from './fixtures';

const componentsDir = join(__dirname, '..', 'components');
const sfcCache = new Map<string, Component>();

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const run = (code: string, requireFn: (id: string) => unknown) => {
	const module = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', code)(
		module,
		module.exports,
		requireFn,
	);
	return module.exports;
};

const loadComponent = (name: string): Component => {
	const hit = sfcCache.get(name);
	if (hit) return hit;
	const filename = join(componentsDir, `${name}.vue`);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: name });
	const scriptExports = run(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: name,
		compilerOptions: { mode: 'module' },
	});
	comp.render = run(toCjs(tpl.code), localRequire).render;
	sfcCache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id === '../api') {
		return {
			decisionsMessage: jest.fn().mockResolvedValue(undefined),
			managerFocusRoom: jest.fn().mockResolvedValue(undefined),
		};
	}
	if (id.endsWith('.vue')) {
		return loadComponent(id.replace(/^.*\//, '').replace('.vue', ''));
	}
	if (id.startsWith('./')) return require(`../components/${id.slice(2)}`);
	if (id.startsWith('../')) return require(`../${id.slice(3)}`);
	if (id === '@/i18n') return require('../../i18n');
	if (id === '@/utils/commentComposer') {
		return { autosizeTextarea: () => undefined };
	}
	return require(id);
};

const makeDecisionCard = (id: string, over: Partial<CardView> = {}): CardView =>
	makeCard({
		id,
		title: `Card ${id}`,
		created_ms: 1_700_000_000_000,
		options: [
			{ id: 'approve', label: 'Approve', recommended: true },
			{ id: 'hold', label: 'Hold', recommended: false },
		],
		...over,
	});

const makeActionCard = (id: string): CardView => {
	const action: CardAction = {
		kind: 'comment',
		sha256: 'abc123',
		editable: ['text'],
		payload: { task_id: 42, task_label: 'TM-42', text: 'Initial comment' },
	};
	return makeCard({
		id,
		title: `Action ${id}`,
		created_ms: 1_700_000_000_000,
		action,
	});
};

describe('createPendingSendQueue (4-second undo delay)', () => {
	beforeEach(() => {
		jest.useFakeTimers();
		jest.setSystemTime(new Date('2026-01-01T00:00:00Z'));
	});

	afterEach(() => {
		jest.useRealTimers();
	});

	it('does not call IPC before 4000ms and ticks countdown 4 -> 3 -> 2 -> 1', () => {
		const ipc = jest.fn();
		const queue = createPendingSendQueue<{ answer: Answer }>();
		const answer = buildAnswer({ choice: 'approve' });

		expect(
			queue.schedule('card-1', { answer }, (p) => ipc('card-1', p.answer)),
		).toBe(true);
		expect(queue.get('card-1')?.remainingSeconds).toBe(4);
		expect(ipc).not.toHaveBeenCalled();

		jest.advanceTimersByTime(1000);
		expect(queue.get('card-1')?.remainingSeconds).toBe(3);
		expect(ipc).not.toHaveBeenCalled();

		jest.advanceTimersByTime(1000);
		expect(queue.get('card-1')?.remainingSeconds).toBe(2);
		expect(ipc).not.toHaveBeenCalled();

		jest.advanceTimersByTime(1000);
		expect(queue.get('card-1')?.remainingSeconds).toBe(1);
		expect(ipc).not.toHaveBeenCalled();

		jest.advanceTimersByTime(999);
		expect(ipc).not.toHaveBeenCalled();

		jest.advanceTimersByTime(1);
		expect(ipc).toHaveBeenCalledTimes(1);
		expect(ipc).toHaveBeenCalledWith('card-1', answer);
		expect(queue.has('card-1')).toBe(false);
		expect(queue.get('card-1')).toBeNull();
	});

	it('cancels timer on Undo at 2000ms and never invokes IPC even after 10s', () => {
		const ipc = jest.fn();
		const onCancel = jest.fn();
		const queue = createPendingSendQueue<{ answer: Answer }>();
		const answer = buildAnswer({ choice: 'approve', note: 'looks good' });

		queue.schedule(
			'card-1',
			{ answer },
			(p) => ipc('card-1', p.answer),
			onCancel,
		);

		jest.advanceTimersByTime(2000);
		expect(queue.get('card-1')?.remainingSeconds).toBe(2);
		expect(ipc).not.toHaveBeenCalled();

		const cancelled = queue.cancel('card-1');
		expect(cancelled).toEqual({ answer });
		expect(onCancel).toHaveBeenCalledWith({ answer });
		expect(queue.has('card-1')).toBe(false);

		jest.advanceTimersByTime(10_000);
		expect(ipc).not.toHaveBeenCalled();
	});

	it('prevents duplicate submits for a card with an active pending timer', () => {
		const ipc = jest.fn();
		const queue = createPendingSendQueue<{ choice: string }>();

		expect(queue.schedule('card-1', { choice: 'a' }, (p) => ipc(p))).toBe(true);
		expect(queue.schedule('card-1', { choice: 'b' }, (p) => ipc(p))).toBe(
			false,
		);

		jest.advanceTimersByTime(UNDO_DELAY_MS);
		expect(ipc).toHaveBeenCalledTimes(1);
		expect(ipc).toHaveBeenCalledWith({ choice: 'a' });
	});

	it('handles rapid-fire approval of two cards independently', () => {
		const ipc = jest.fn();
		const queue = createPendingSendQueue<{ answer: Answer }>();
		const ansA = buildAnswer({ choice: 'approve' });
		const ansB = buildAnswer({ choice: 'hold' });

		queue.schedule('card-a', { answer: ansA }, (p) => ipc('card-a', p.answer));
		jest.advanceTimersByTime(1500);

		queue.schedule('card-b', { answer: ansB }, (p) => ipc('card-b', p.answer));
		expect(queue.get('card-a')?.remainingSeconds).toBe(3);
		expect(queue.get('card-b')?.remainingSeconds).toBe(4);
		expect(ipc).not.toHaveBeenCalled();

		// Undo card A at t=2500ms; card B should still commit at t=5500ms
		jest.advanceTimersByTime(1000);
		queue.cancel('card-a');
		expect(queue.has('card-a')).toBe(false);
		expect(queue.has('card-b')).toBe(true);

		jest.advanceTimersByTime(2999);
		expect(ipc).not.toHaveBeenCalled();

		jest.advanceTimersByTime(1);
		expect(ipc).toHaveBeenCalledTimes(1);
		expect(ipc).toHaveBeenCalledWith('card-b', ansB);

		jest.advanceTimersByTime(10_000);
		expect(ipc).toHaveBeenCalledTimes(1);
	});

	it('cancels pending timers gracefully when cards close externally', () => {
		const ipc = jest.fn();
		const queue = createPendingSendQueue<{ choice: string }>();

		queue.schedule('card-open', { choice: 'a' }, (p) => ipc('card-open', p));
		queue.schedule('card-closed', { choice: 'b' }, (p) =>
			ipc('card-closed', p),
		);

		jest.advanceTimersByTime(1000);
		queue.pruneClosed((id) => id === 'card-open');

		expect(queue.has('card-closed')).toBe(false);
		expect(queue.has('card-open')).toBe(true);

		jest.advanceTimersByTime(UNDO_DELAY_MS);
		expect(ipc).toHaveBeenCalledTimes(1);
		expect(ipc).toHaveBeenCalledWith('card-open', { choice: 'a' });
	});
});

describe('CardPane & ActionPanel inline Undo countdown UI', () => {
	beforeEach(() => {
		jest.useFakeTimers();
		jest.setSystemTime(new Date('2026-01-01T00:00:00Z'));
	});

	afterEach(() => {
		jest.useRealTimers();
	});

	it('shows countdown on CardPane, preserves multi-select choices & notes on Undo, and commits after 4s', async () => {
		const CardPane = loadComponent('CardPane');
		const ipc = jest.fn();
		const queue = createPendingSendQueue<PendingDecisionPayload>();
		const cardA = makeDecisionCard('card-a');
		const cardB = makeDecisionCard('card-b');
		const activeCard = ref<CardView>(cardA);

		const container = document.createElement('div');
		document.body.appendChild(container);
		const i18n = createI18n({
			legacy: false,
			locale: 'en',
			messages: {
				en: { decisions: decisionsEn },
				ru: { decisions: decisionsRu },
			},
		});

		const app = createApp({
			render() {
				const card = activeCard.value;
				return h(CardPane, {
					key: card.id,
					card,
					position: 1,
					total: 2,
					pending: queue.get(card.id),
					onAnswer: (draft: AnswerDraft) => {
						const answer = buildAnswer(draft);
						queue.schedule(card.id, { card, draft, answer }, (p) =>
							ipc(p.card.id, p.answer),
						);
					},
					onUndo: () => {
						queue.cancel(card.id);
					},
				});
			},
		});
		app.use(i18n);
		app.mount(container);

		try {
			// Enter multi-select, select both options, type a note, and submit
			container
				.querySelector<HTMLButtonElement>('[data-multi-toggle]')!
				.click();
			await nextTick();
			const opts = container.querySelectorAll<HTMLElement>('.opt');
			opts[0].click();
			opts[1].click();
			await nextTick();

			const noteInput = container.querySelector<HTMLInputElement>(
				'input[data-multi-note="approve"]',
			)!;
			noteInput.value = 'ship after checks';
			noteInput.dispatchEvent(new Event('input'));
			await nextTick();

			container
				.querySelector<HTMLButtonElement>('[data-multi-submit]')!
				.click();
			await nextTick();

			// Pending bar is visible with 4s countdown; IPC not called
			expect(ipc).not.toHaveBeenCalled();
			expect(
				container.querySelector('[data-pending-bar]')?.textContent,
			).toContain('Sending in 4s…');

			// Switch to Card B immediately and approve Card B too
			jest.advanceTimersByTime(1000);
			activeCard.value = cardB;
			await nextTick();
			expect(container.querySelector('[data-pending-bar]')).toBeNull();

			container.querySelectorAll<HTMLElement>('.opt')[0].click();
			jest.advanceTimersByTime(200);
			await nextTick();
			expect(
				container.querySelector('[data-pending-bar]')?.textContent,
			).toContain('Sending in 4s…');

			// Switch back to Card A within 4s — countdown still visible!
			jest.advanceTimersByTime(800);
			activeCard.value = cardA;
			await nextTick();
			expect(
				container.querySelector('[data-pending-bar]')?.textContent,
			).toContain('Sending in 2s…');

			// Click Undo on Card A — restores editable state with choices & note preserved!
			container.querySelector<HTMLButtonElement>('[data-undo-btn]')!.click();
			await nextTick();
			expect(container.querySelector('[data-pending-bar]')).toBeNull();
			const restoredNote = container.querySelector<HTMLInputElement>(
				'input[data-multi-note="approve"]',
			);
			expect(restoredNote?.value).toBe('ship after checks');
			expect(restoredNote?.disabled).toBe(false);

			// Advance past 4s: Card B commits once, Card A is NEVER sent
			jest.advanceTimersByTime(10_000);
			await nextTick();
			expect(ipc).toHaveBeenCalledTimes(1);
			expect(ipc).toHaveBeenCalledWith(
				'card-b',
				expect.objectContaining({ choice: 'approve' }),
			);
		} finally {
			queue.clearAll();
			app.unmount();
			container.remove();
		}
	});

	it('delays ActionPanel approval by 4s and preserves edited fields on Undo', async () => {
		const CardPane = loadComponent('CardPane');
		const ipc = jest.fn();
		const queue = createPendingSendQueue<PendingDecisionPayload>();
		const card = makeActionCard('act-1');

		const container = document.createElement('div');
		document.body.appendChild(container);
		const i18n = createI18n({
			legacy: false,
			locale: 'en',
			messages: { en: { decisions: decisionsEn } },
		});

		const app = createApp({
			render() {
				return h(CardPane, {
					card,
					position: 1,
					total: 1,
					pending: queue.get(card.id),
					onAnswer: (draft: AnswerDraft) => {
						const answer = buildAnswer(draft);
						queue.schedule(card.id, { card, draft, answer }, (p) =>
							ipc(p.card.id, p.answer),
						);
					},
					onUndo: () => {
						queue.cancel(card.id);
					},
				});
			},
		});
		app.use(i18n);
		app.mount(container);

		try {
			const textarea = container.querySelector<HTMLTextAreaElement>(
				'textarea[data-field="text"]',
			)!;
			textarea.value = 'Edited comment text';
			textarea.dispatchEvent(new Event('input'));
			await nextTick();

			container.querySelector<HTMLButtonElement>('[data-approve]')!.click();
			await nextTick();

			expect(ipc).not.toHaveBeenCalled();
			expect(
				container.querySelector('[data-pending-bar]')?.textContent,
			).toContain('Sending in 4s…');
			expect(textarea.disabled).toBe(true);

			jest.advanceTimersByTime(2000);
			await nextTick();
			expect(
				container.querySelector('[data-pending-bar]')?.textContent,
			).toContain('Sending in 2s…');

			// Undo restores editable textarea with edited value intact
			container.querySelector<HTMLButtonElement>('[data-undo-btn]')!.click();
			await nextTick();
			expect(container.querySelector('[data-pending-bar]')).toBeNull();
			expect(textarea.disabled).toBe(false);
			expect(textarea.value).toBe('Edited comment text');

			jest.advanceTimersByTime(10_000);
			expect(ipc).not.toHaveBeenCalled();

			// Approve again and let 4000ms elapse -> fires IPC exactly once with edited payload
			container.querySelector<HTMLButtonElement>('[data-approve]')!.click();
			await nextTick();
			jest.advanceTimersByTime(4000);
			expect(ipc).toHaveBeenCalledTimes(1);
			expect(ipc).toHaveBeenCalledWith(
				'act-1',
				expect.objectContaining({
					choice: 'approve',
					action: { sha256: 'abc123', edit: { text: 'Edited comment text' } },
				}),
			);
		} finally {
			queue.clearAll();
			app.unmount();
			container.remove();
		}
	});
});
