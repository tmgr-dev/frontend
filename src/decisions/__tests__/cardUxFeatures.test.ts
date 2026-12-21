/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import decisionsEn from '../../locales/en/decisions.json';
import type { AnswerDraft } from '../answer';
import {
	STILL_RELEVANT_PROMPT,
	buildAnswer,
	canCheckCardStatus,
	isEmptyAnswer,
} from '../answer';
import { mapKey, type KeyContext } from '../keys';
import type { CardView } from '../types';
import { makeCard } from './fixtures';

const mockDecisionsMessage = jest.fn();
const mockManagerFocusRoom = jest.fn();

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
			decisionsMessage: (...args: unknown[]) => mockDecisionsMessage(...args),
			managerFocusRoom: (...args: unknown[]) => mockManagerFocusRoom(...args),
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

const mountCardPane = (card: CardView, opts: { submitting?: boolean } = {}) => {
	const CardPane = loadComponent('CardPane');
	const emittedAnswers: AnswerDraft[] = [];
	const statusChecked: number[] = [];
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
				total: 3,
				submitting: opts.submitting ?? false,
				onAnswer: (payload: AnswerDraft) => emittedAnswers.push(payload),
				onStatusChecked: () => statusChecked.push(Date.now()),
			});
		},
	});
	app.use(i18n);
	app.mount(container);
	return {
		container,
		emittedAnswers,
		statusChecked,
		unmount: () => {
			app.unmount();
			container.remove();
		},
	};
};

const multiOptionsCard = (over: Partial<CardView> = {}): CardView =>
	makeCard({
		id: 'c_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
		created_ms: 1_700_000_000_000,
		source: { agent: 'claude-code', runner_session: 's_abcdefghij' },
		options: [
			{ id: 'a', label: 'Ship now', recommended: true },
			{ id: 'b', label: 'Add tests', recommended: false },
			{ id: 'c', label: 'Hold release', recommended: false },
		],
		...over,
	});

beforeEach(() => {
	mockDecisionsMessage.mockReset();
	mockManagerFocusRoom.mockReset();
	mockDecisionsMessage.mockResolvedValue(undefined);
	mockManagerFocusRoom.mockResolvedValue(undefined);
});

describe('multi-select answers + per-option comments', () => {
	it('builds and validates multi-choice answers cleanly', () => {
		const built = buildAnswer({
			choices: [
				{ id: 'a', label: 'Ship now', note: '  after smoke  ' },
				{ id: 'b', label: 'Add tests', note: '   ' },
			],
			freeText: '  overall note  ',
		});
		expect(built).toEqual({
			choice: 'a',
			choices: [
				{ id: 'a', label: 'Ship now', note: 'after smoke' },
				{ id: 'b', label: 'Add tests' },
			],
			free_text: 'overall note',
			line_comments: [],
			deferred: false,
			dismissed: false,
		});
		expect(isEmptyAnswer(built)).toBe(false);
	});

	it('keeps single-choice click workflow intact when multi-select is off', async () => {
		jest.useFakeTimers();
		const { container, emittedAnswers, unmount } =
			mountCardPane(multiOptionsCard());
		try {
			const opts = container.querySelectorAll<HTMLElement>('.opt');
			expect(opts).toHaveLength(3);
			opts[1].click();
			jest.advanceTimersByTime(200);
			await nextTick();
			expect(emittedAnswers).toEqual([{ choice: 'b' }]);
		} finally {
			unmount();
			jest.useRealTimers();
		}
	});

	it('toggles multi-select mode, collects per-option comments, and submits choices', async () => {
		const { container, emittedAnswers, unmount } =
			mountCardPane(multiOptionsCard());
		try {
			const toggle = container.querySelector<HTMLButtonElement>(
				'[data-multi-toggle]',
			);
			expect(toggle).not.toBeNull();
			toggle!.click();
			await nextTick();

			const submitBtn = () =>
				container.querySelector<HTMLButtonElement>('[data-multi-submit]');
			expect(submitBtn()?.disabled).toBe(true);

			const opts = container.querySelectorAll<HTMLElement>('.opt');
			opts[0].click();
			opts[2].click();
			await nextTick();

			expect(emittedAnswers).toHaveLength(0);
			expect(submitBtn()?.disabled).toBe(false);
			expect(submitBtn()?.textContent).toContain('2');

			const noteA = container.querySelector<HTMLInputElement>(
				'input[data-multi-note="a"]',
			);
			const noteC = container.querySelector<HTMLInputElement>(
				'input[data-multi-note="c"]',
			);
			expect(noteA).not.toBeNull();
			expect(noteC).not.toBeNull();
			expect(container.querySelector('input[data-multi-note="b"]')).toBeNull();

			noteA!.value = 'after QA';
			noteA!.dispatchEvent(new Event('input'));
			noteC!.value = 'wait for infra';
			noteC!.dispatchEvent(new Event('input'));
			await nextTick();

			submitBtn()!.click();
			await nextTick();

			expect(emittedAnswers).toEqual([
				{
					choices: [
						{ id: 'a', label: 'Ship now', note: 'after QA' },
						{ id: 'c', label: 'Hold release', note: 'wait for infra' },
					],
					freeText: '',
				},
			]);
		} finally {
			unmount();
		}
	});

	it('blocks multi-select toggles and submit while parent submission is in flight', async () => {
		const { container, emittedAnswers, unmount } = mountCardPane(
			multiOptionsCard(),
			{ submitting: true },
		);
		try {
			const toggle = container.querySelector<HTMLButtonElement>(
				'[data-multi-toggle]',
			)!;
			toggle.click();
			await nextTick();
			expect(container.querySelector('[data-multi-submit]')).toBeNull();
			expect(emittedAnswers).toHaveLength(0);
		} finally {
			unmount();
		}
	});

	it('enters multi-select automatically on Cmd/Ctrl+Click and submits on Cmd/Ctrl+Enter', async () => {
		const { container, emittedAnswers, unmount } =
			mountCardPane(multiOptionsCard());
		try {
			const opts = container.querySelectorAll<HTMLElement>('.opt');
			opts[1].dispatchEvent(
				new MouseEvent('click', { bubbles: true, metaKey: true }),
			);
			await nextTick();

			expect(emittedAnswers).toHaveLength(0);
			const noteB = container.querySelector<HTMLInputElement>(
				'input[data-multi-note="b"]',
			);
			expect(noteB).not.toBeNull();
			noteB!.value = 'unit + e2e';
			noteB!.dispatchEvent(new Event('input'));
			await nextTick();

			noteB!.dispatchEvent(
				new KeyboardEvent('keydown', {
					key: 'Enter',
					metaKey: true,
					bubbles: true,
				}),
			);
			await nextTick();

			expect(emittedAnswers).toEqual([
				{
					choices: [{ id: 'b', label: 'Add tests', note: 'unit + e2e' }],
					freeText: '',
				},
			]);
		} finally {
			unmount();
		}
	});

	it('renders answered multi-choice cards with all options and per-option notes', () => {
		const answered = multiOptionsCard({
			state: 'answered',
			answer: {
				choice: 'a',
				choices: [
					{ id: 'a', label: 'Ship now', note: 'after QA' },
					{ id: 'b', label: 'Add tests' },
				],
				free_text: 'looks good',
				line_comments: [],
				deferred: false,
				dismissed: false,
			},
		});
		const { container, unmount } = mountCardPane(answered);
		try {
			const items = container.querySelectorAll('.final-choices li');
			expect(items).toHaveLength(2);
			expect(items[0].textContent).toContain('Ship now');
			expect(items[0].textContent).toContain('after QA');
			expect(items[1].textContent).toContain('Add tests');
		} finally {
			unmount();
		}
	});
});

describe('Still relevant? (check status) button', () => {
	it('sends the standardized prompt once and prevents accidental double-clicks', async () => {
		let resolveMsg!: () => void;
		mockDecisionsMessage.mockImplementationOnce(
			() =>
				new Promise<void>((resolve) => {
					resolveMsg = resolve;
				}),
		);
		const card = multiOptionsCard();
		const { container, statusChecked, unmount } = mountCardPane(card);
		try {
			const btn = container.querySelector<HTMLButtonElement>(
				'[data-check-status]',
			)!;
			expect(btn.disabled).toBe(false);
			expect(btn.textContent).toContain('Still relevant?');

			btn.click();
			await nextTick();
			expect(btn.disabled).toBe(true);
			expect(btn.textContent).toContain('Checking…');

			btn.click();
			expect(mockDecisionsMessage).toHaveBeenCalledTimes(1);
			expect(mockDecisionsMessage).toHaveBeenCalledWith(card.id, {
				text: STILL_RELEVANT_PROMPT,
				action: 'reply',
			});

			resolveMsg();
			await nextTick();
			await nextTick();
			expect(btn.textContent).toContain('Asked agent');
			expect(btn.disabled).toBe(true);
			expect(statusChecked).toHaveLength(1);
		} finally {
			unmount();
		}
	});

	it('disables Check status with clear tooltip when card is final or session ended', () => {
		const finalCard = multiOptionsCard({ state: 'answered' });
		expect(canCheckCardStatus(finalCard)).toBe(false);
		const m1 = mountCardPane(finalCard);
		try {
			const btn = m1.container.querySelector<HTMLButtonElement>(
				'[data-check-status]',
			)!;
			expect(btn.disabled).toBe(true);
			expect(btn.title).toContain('closed');
		} finally {
			m1.unmount();
		}

		const goneCard = multiOptionsCard({ session_gone: true });
		expect(canCheckCardStatus(goneCard)).toBe(false);
		const m2 = mountCardPane(goneCard);
		try {
			const btn = m2.container.querySelector<HTMLButtonElement>(
				'[data-check-status]',
			)!;
			expect(btn.disabled).toBe(true);
			expect(btn.title).toContain('session has ended');
		} finally {
			m2.unmount();
		}
	});

	it('maps R to checkStatus and Cmd/Ctrl+Enter to submitMulti only when enabled', () => {
		const base: KeyContext = {
			typing: false,
			nativeEnter: false,
			optionCount: 2,
			hasRecommended: true,
			canAnswer: true,
			canDismiss: true,
		};
		expect(mapKey({ key: 'r' }, base)).toBeNull();
		expect(mapKey({ key: 'r' }, { ...base, canCheckStatus: true })).toEqual({
			type: 'checkStatus',
		});
		expect(mapKey({ key: 'Enter', metaKey: true }, base)).toBeNull();
		expect(
			mapKey(
				{ key: 'Enter', metaKey: true },
				{ ...base, canSubmitMulti: true },
			),
		).toEqual({ type: 'submitMulti' });
	});
});

describe('Open chat passes cardId and createdAtMs', () => {
	it('forwards card.id and card.created_ms to managerFocusRoom', async () => {
		const card = multiOptionsCard();
		const { container, unmount } = mountCardPane(card);
		try {
			const btn =
				container.querySelector<HTMLButtonElement>('[data-open-chat]')!;
			btn.click();
			await nextTick();
			expect(mockManagerFocusRoom).toHaveBeenCalledWith('s_abcdefghij', {
				cardId: card.id,
				createdAtMs: card.created_ms,
			});
		} finally {
			unmount();
		}
	});
});
