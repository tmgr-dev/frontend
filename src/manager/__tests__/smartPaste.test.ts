/** @jest-environment jsdom */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { TextEncoder } from 'util';
import {
	createApp,
	defineComponent,
	h,
	nextTick,
	ref,
	type Component,
} from 'vue';
import { createI18n } from 'vue-i18n';
import managerEn from '../../locales/en/manager.json';
import managerRu from '../../locales/ru/manager.json';
import {
	SMART_PASTE_CHAR_THRESHOLD,
	SMART_PASTE_LINE_THRESHOLD,
	combineMessageWithPastedBlocks,
	countLines,
	countWords,
	createPastedBlock,
	formatPastedRefToken,
	mergePastedBlocks,
	normalizePastedText,
	numberPastedBlocks,
	rewriteRefsOnPastedRemoval,
	samePastedBlocks,
	shouldCollapsePastedText,
	type PastedBlock,
} from '../smartPaste';
import { createManagerStore, type ManagerApi } from '../store';
import {
	roomKey,
	type ChatMessage,
	type RoomInfo,
	type RoomRef,
	type SendParams,
} from '../types';

if (typeof globalThis.TextEncoder === 'undefined') {
	Object.defineProperty(globalThis, 'TextEncoder', {
		value: TextEncoder,
		configurable: true,
	});
}

const ROOM_A: RoomRef = { kind: 'manager', machine: 'mac' };
const ROOM_B: RoomRef = { kind: 'session', machine: 'mac', session: 's1' };
const KEY_A = roomKey(ROOM_A);
const KEY_B = roomKey(ROOM_B);

const sentRow = (p: SendParams): ChatMessage => ({
	v: 1,
	id: p.id ?? 'm1',
	room: p.room,
	author: { kind: 'owner', id: 'owner' },
	ts_ms: p.ts_ms ?? 1,
	kind: 'text',
	body_md: p.body_md,
	attachments: p.attachments,
});

const setupStore = () => {
	const rooms: RoomInfo[] = [
		{ room: ROOM_A, title: 'Manager' },
		{ room: ROOM_B, title: 'Session 1' },
	];
	const send = jest.fn(async (p: SendParams) => sentRow(p));
	const api: ManagerApi = {
		rooms: jest.fn(async () => rooms),
		history: jest.fn(async () => []),
		send,
		commands: jest.fn(async () => []),
		search: jest.fn(async () => []),
		queued: jest.fn(async () => []),
		cancel: jest.fn(async () => true),
		agentModels: jest.fn(async () => []),
		audit: jest.fn(async () => []),
		spawn: jest.fn(async () => undefined),
		switchAgent: jest.fn(async () => ({ new_session: { id: 's2' } })),
		stop: jest.fn(async () => ({ exited: true })),
		remove: jest.fn(async () => undefined),
		onMessage: jest.fn(async () => () => {}),
		onActivity: jest.fn(async () => () => {}),
		caps: jest.fn(async () => ['chat.v1']),
	};
	return { store: createManagerStore(api), send };
};

describe('smartPaste helpers', () => {
	it('exports expected thresholds', () => {
		expect(SMART_PASTE_CHAR_THRESHOLD).toBe(600);
		expect(SMART_PASTE_LINE_THRESHOLD).toBe(10);
	});

	it('normalizes CRLF and CR line endings to LF', () => {
		expect(normalizePastedText('a\r\nb\rc')).toBe('a\nb\nc');
	});

	it('counts words and lines accurately', () => {
		expect(countWords('')).toBe(0);
		expect(countWords('   \n\t  ')).toBe(0);
		expect(countWords('one two\nthree   four')).toBe(4);
		expect(countLines('')).toBe(0);
		expect(countLines('single line')).toBe(1);
		expect(countLines('a\r\nb\nc')).toBe(3);
	});

	it('collapses text exceeding char or line threshold, ignoring short or blank text', () => {
		expect(shouldCollapsePastedText('')).toBe(false);
		expect(shouldCollapsePastedText(' '.repeat(700))).toBe(false);
		expect(shouldCollapsePastedText('a'.repeat(600))).toBe(false);
		expect(shouldCollapsePastedText('a'.repeat(601))).toBe(true);

		const tenLines = Array.from({ length: 10 }, (_, i) => `line ${i}`).join(
			'\n',
		);
		const elevenLines = Array.from({ length: 11 }, (_, i) => `line ${i}`).join(
			'\n',
		);
		expect(shouldCollapsePastedText(tenLines)).toBe(false);
		expect(shouldCollapsePastedText(elevenLines)).toBe(true);
	});

	it('combines typed text and pasted blocks cleanly', () => {
		const b1 = createPastedBlock('first block');
		const b2 = createPastedBlock('second block');

		expect(combineMessageWithPastedBlocks('hello', [])).toBe('hello');
		expect(combineMessageWithPastedBlocks('', [b1])).toBe('first block');
		expect(combineMessageWithPastedBlocks('   ', [b1, b2])).toBe(
			'first block\n\nsecond block',
		);
		expect(combineMessageWithPastedBlocks('Please check:', [b1])).toBe(
			'Please check:\n\nfirst block',
		);
		expect(combineMessageWithPastedBlocks('Look:\n\n', [b1, b2])).toBe(
			'Look:\n\nfirst block\n\nsecond block',
		);
	});

	it('numbers pasted blocks with 1-based canonical tokens', () => {
		const b1 = createPastedBlock('first block');
		const b2 = createPastedBlock('second block');
		expect(formatPastedRefToken(1)).toBe('[Pasted #1]');
		expect(formatPastedRefToken(2)).toBe('[Pasted #2]');
		expect(
			numberPastedBlocks([b1, b2]).map((item) => ({
				id: item.block.id,
				index: item.index,
				number: item.number,
				token: item.token,
			})),
		).toEqual([
			{ id: b1.id, index: 0, number: 1, token: '[Pasted #1]' },
			{ id: b2.id, index: 1, number: 2, token: '[Pasted #2]' },
		]);
	});

	it('expands [Pasted #N] inline at exact positions while keeping unreferenced blocks backward compatible', () => {
		const b1 = createPastedBlock('FIRST_BLOCK');
		const b2 = createPastedBlock('SECOND_BLOCK');
		const b3 = createPastedBlock('THIRD_BLOCK');

		expect(
			combineMessageWithPastedBlocks(
				'Before [Pasted #1] middle [Pasted #2] after',
				[b1, b2],
			),
		).toBe('Before FIRST_BLOCK middle SECOND_BLOCK after');

		expect(
			combineMessageWithPastedBlocks('Only [Pasted #2] inline', [b1, b2, b3]),
		).toBe('Only SECOND_BLOCK inline\n\nFIRST_BLOCK\n\nTHIRD_BLOCK');

		expect(
			combineMessageWithPastedBlocks('Twice: [Pasted #1] and [pasted #1]', [
				b1,
			]),
		).toBe('Twice: FIRST_BLOCK and FIRST_BLOCK');

		expect(
			combineMessageWithPastedBlocks('Ignore [Pasted #9], keep [Pasted #1]', [
				b1,
			]),
		).toBe('Ignore [Pasted #9], keep FIRST_BLOCK');

		const dollarBlock = createPastedBlock('cost is $& and $1 and $$');
		expect(
			combineMessageWithPastedBlocks('Price: [Pasted #1]!', [dollarBlock]),
		).toBe('Price: cost is $& and $1 and $$!');

		const nestedRefBlock = createPastedBlock('literal [Pasted #2] text');
		expect(
			combineMessageWithPastedBlocks('Check [Pasted #1]', [nestedRefBlock, b2]),
		).toBe('Check literal [Pasted #2] text\n\nSECOND_BLOCK');

		expect(
			combineMessageWithPastedBlocks('Log:\n```\n[Pasted #1]\n```', [b1]),
		).toBe('Log:\n```\nFIRST_BLOCK\n```');
	});

	it('rewrites and cleans up [Pasted #N] references on chip removal', () => {
		const b1 = createPastedBlock('one');
		const b2 = createPastedBlock('two');
		const b3 = createPastedBlock('three');
		const blocks = [b1, b2, b3];

		expect(
			rewriteRefsOnPastedRemoval(
				'Compare [Pasted #1] and [Pasted #2] with [Pasted #3]',
				blocks,
				0,
			),
		).toBe('Compare and [Pasted #1] with [Pasted #2]');

		expect(
			rewriteRefsOnPastedRemoval(
				'See [Pasted #1], then [Pasted #2].',
				blocks,
				0,
			),
		).toBe('See, then [Pasted #1].');

		expect(rewriteRefsOnPastedRemoval('[Pasted #1] intro', blocks, 0)).toBe(
			'intro',
		);
		expect(rewriteRefsOnPastedRemoval('outro [Pasted #1]', blocks, 0)).toBe(
			'outro',
		);
		expect(rewriteRefsOnPastedRemoval('No refs here', blocks, 0)).toBe(
			'No refs here',
		);

		const withCode = [
			'    indented [Pasted #1] and [Pasted #2]',
			'',
			'Keep literal [Pasted #9], `[Pasted #1]`, remove [Pasted #1] and shift [Pasted #2]',
			'```txt',
			'[Pasted #1] and [Pasted #2]',
			'```',
			'After fence: [Pasted #3]',
		].join('\n');
		expect(rewriteRefsOnPastedRemoval(withCode, blocks, 0)).toBe(
			[
				'    indented [Pasted #1] and [Pasted #2]',
				'',
				'Keep literal [Pasted #9], `[Pasted #1]`, remove and shift [Pasted #1]',
				'```txt',
				'[Pasted #1] and [Pasted #2]',
				'```',
				'After fence: [Pasted #2]',
			].join('\n'),
		);
	});

	it('compares and merges pasted block lists by id with precedence', () => {
		const a = createPastedBlock('alpha');
		const b = createPastedBlock('beta');
		const aEdited = { ...a, text: 'alpha edited' };
		expect(samePastedBlocks([a], [{ ...a }])).toBe(true);
		expect(samePastedBlocks([a], [aEdited])).toBe(false);
		expect(mergePastedBlocks([a], [aEdited, b])).toEqual([aEdited, b]);
		expect(mergePastedBlocks([a], [aEdited, b], 'existing')).toEqual([a, b]);
	});
});

describe('manager store smart paste integration', () => {
	it('sends pasted-only messages without requiring typed text', async () => {
		const { store, send } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		const longText = 'word '.repeat(150).trim();
		store.addPastedBlock(longText);
		expect(store.draft.pastedBlocks).toHaveLength(1);

		await store.send();
		expect(send).toHaveBeenCalledTimes(1);
		expect(send.mock.calls[0][0].body_md).toBe(longText);
		expect(store.draft.pastedBlocks).toHaveLength(0);
	});

	it('combines typed text with multiple edited pasted blocks on send', async () => {
		const { store, send } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		store.draft.text = 'Review these two logs:';
		const b1 = store.addPastedBlock('log one\r\nline two')!;
		const b2 = store.addPastedBlock('log two')!;
		store.updatePastedBlock(b1.id, 'edited log one');
		store.removePastedBlock('nonexistent');
		expect(store.draft.pastedBlocks).toHaveLength(2);

		await store.send();
		expect(send).toHaveBeenCalledTimes(1);
		expect(send.mock.calls[0][0].body_md).toBe(
			'Review these two logs:\n\nedited log one\n\nlog two',
		);
		expect(store.draft.text).toBe('');
		expect(store.draft.pastedBlocks).toHaveLength(0);
		expect(b2.id).toBeTruthy();
	});

	it('removes a pasted block when updated to blank text', async () => {
		const { store } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		const b = store.addPastedBlock('some pasted text')!;
		store.updatePastedBlock(b.id, '   \n ');
		expect(store.draft.pastedBlocks).toHaveLength(0);
	});

	it('preserves pasted blocks per room across room switches', async () => {
		const { store } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		store.addPastedBlock('room A pasted');
		await store.select(KEY_B);
		expect(store.draft.pastedBlocks).toHaveLength(0);

		store.addPastedBlock('room B pasted');
		await store.select(KEY_A);
		expect(store.draft.pastedBlocks.map((b) => b.text)).toEqual([
			'room A pasted',
		]);

		await store.select(KEY_B);
		expect(store.draft.pastedBlocks.map((b) => b.text)).toEqual([
			'room B pasted',
		]);
	});

	it('restores pasted blocks if send fails', async () => {
		const { store, send } = setupStore();
		send.mockRejectedValueOnce(new Error('network down'));
		await store.loadRooms();
		await store.select(KEY_A);

		store.draft.text = 'intro';
		store.addPastedBlock('pasted payload');

		await store.send();
		expect(store.draft.text).toBe('intro');
		expect(store.draft.pastedBlocks.map((b) => b.text)).toEqual([
			'pasted payload',
		]);
	});

	it('expands edited pasted blocks inline at [Pasted #N] positions on send', async () => {
		const { store, send } = setupStore();
		await store.loadRooms();
		await store.select(KEY_A);

		const b1 = store.addPastedBlock('original block one')!;
		store.addPastedBlock('block two payload');
		store.addPastedBlock('unreferenced tail');

		store.draft.text = 'Start [Pasted #1] vs [Pasted #2] end.';
		store.updatePastedBlock(b1.id, 'edited block one');

		await store.send();
		expect(send).toHaveBeenCalledTimes(1);
		expect(send.mock.calls[0][0].body_md).toBe(
			'Start edited block one vs block two payload end.\n\nunreferenced tail',
		);
		expect(store.draft.text).toBe('');
		expect(store.draft.pastedBlocks).toHaveLength(0);
	});
});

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

const runCjs = (code: string, requireFn: (id: string) => unknown) => {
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
	const scriptExports = runCjs(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: name,
		compilerOptions: { mode: 'module' },
	});
	comp.render = runCjs(toCjs(tpl.code), localRequire).render;
	sfcCache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue')) {
		return loadComponent(id.replace(/^.*\//, '').replace('.vue', ''));
	}
	if (id.startsWith('./')) return require(`../components/${id.slice(2)}`);
	if (id.startsWith('../')) return require(`../${id.slice(3)}`);
	return require(id);
};

const mountComposer = (opts: {
	text?: string;
	blocks?: PastedBlock[];
	locale?: 'en' | 'ru';
}) => {
	const Composer = loadComponent('Composer');
	const text = ref(opts.text ?? '');
	const blocks = ref<PastedBlock[]>(opts.blocks ?? []);
	const host = document.createElement('div');
	document.body.appendChild(host);

	const i18n = createI18n({
		legacy: true,
		locale: opts.locale ?? 'en',
		fallbackLocale: 'en',
		silentTranslationWarn: true,
		silentFallbackWarn: true,
		messages: {
			en: { manager: managerEn },
			ru: { manager: managerRu },
		},
	});

	const Root = defineComponent({
		setup() {
			return () =>
				h(Composer, {
					modelValue: text.value,
					pastedBlocks: blocks.value,
					'onUpdate:modelValue': (v: string) => {
						text.value = v;
					},
					'onUpdate-pasted-block': ({
						id,
						text: nextText,
					}: {
						id: string;
						text: string;
					}) => {
						blocks.value = blocks.value.map((b) =>
							b.id === id ? { ...b, text: nextText } : b,
						);
					},
					'onRemove-pasted-block': (id: string) => {
						blocks.value = blocks.value.filter((b) => b.id !== id);
					},
				});
		},
	});

	const app = createApp(Root);
	app.use(i18n);
	app.mount(host);

	return {
		host,
		text,
		blocks,
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
};

describe('Composer numbered pasted chips UI', () => {
	afterEach(() => {
		document.body.innerHTML = '';
	});

	it('renders numbered Pasted #1 / #2 badges, word counts, and insert buttons in en and ru', async () => {
		const b1 = createPastedBlock('one two three');
		const b2 = createPastedBlock('four five');

		const en = mountComposer({ blocks: [b1, b2], locale: 'en' });
		const badgesEn = Array.from(
			en.host.querySelectorAll('.pasted-chip-badge'),
		).map((el) => el.textContent?.trim());
		const textsEn = Array.from(
			en.host.querySelectorAll('.pasted-chip-text'),
		).map((el) => el.textContent?.replace(/\s+/g, ' ').trim());
		const insertBtnsEn = Array.from(
			en.host.querySelectorAll('.pasted-chip-insert'),
		);

		expect(badgesEn).toEqual(['Pasted #1', 'Pasted #2']);
		expect(textsEn).toEqual(['· 3 words', '· 2 words']);
		expect(insertBtnsEn).toHaveLength(2);
		expect(insertBtnsEn[0].getAttribute('aria-label')).toBe(
			'Insert [Pasted #1] at cursor',
		);
		expect(insertBtnsEn[1].getAttribute('aria-label')).toBe(
			'Insert [Pasted #2] at cursor',
		);
		en.unmount();

		const ru = mountComposer({ blocks: [b1, b2], locale: 'ru' });
		const badgesRu = Array.from(
			ru.host.querySelectorAll('.pasted-chip-badge'),
		).map((el) => el.textContent?.trim());
		const insertBtnsRu = Array.from(
			ru.host.querySelectorAll('.pasted-chip-insert'),
		);
		expect(badgesRu).toEqual(['Вставка #1', 'Вставка #2']);
		expect(insertBtnsRu[0].getAttribute('aria-label')).toBe(
			'Вставить [Pasted #1] в текст',
		);
		ru.unmount();
	});

	it('inserts [Pasted #N] at cursor position (including selection replacement) and refocuses composer', async () => {
		const b1 = createPastedBlock('first payload');
		const b2 = createPastedBlock('second payload');
		const mounted = mountComposer({
			text: 'Compare THIS with that',
			blocks: [b1, b2],
		});

		const textarea = mounted.host.querySelector(
			'textarea',
		) as HTMLTextAreaElement;
		textarea.focus();
		textarea.setSelectionRange(8, 12);

		const insertBtns = mounted.host.querySelectorAll(
			'.pasted-chip-insert',
		) as NodeListOf<HTMLButtonElement>;
		insertBtns[0].click();
		await nextTick();

		expect(mounted.text.value).toBe('Compare [Pasted #1] with that');
		expect(document.activeElement).toBe(textarea);
		expect(textarea.selectionStart).toBe(19);
		expect(textarea.selectionEnd).toBe(19);

		textarea.setSelectionRange(
			mounted.text.value.length,
			mounted.text.value.length,
		);
		insertBtns[1].click();
		await nextTick();

		expect(mounted.text.value).toBe(
			'Compare [Pasted #1] with that [Pasted #2] ',
		);
		expect(document.activeElement).toBe(textarea);
		expect(textarea.selectionStart).toBe(mounted.text.value.length);
		mounted.unmount();
	});

	it('opens edit dialog on chip body click and updates expanded text on send', async () => {
		const b1 = createPastedBlock('initial pasted content');
		const mounted = mountComposer({
			text: 'Review [Pasted #1] please',
			blocks: [b1],
		});

		const mainBtn = mounted.host.querySelector(
			'.pasted-chip-main',
		) as HTMLButtonElement;
		mainBtn.click();
		await nextTick();

		const dialogTextarea = mounted.host.querySelector(
			'.pasted-dialog-textarea',
		) as HTMLTextAreaElement;
		expect(dialogTextarea).not.toBeNull();
		dialogTextarea.value = 'updated pasted content';
		dialogTextarea.dispatchEvent(new Event('input'));
		await nextTick();

		const saveBtn = mounted.host.querySelector(
			'.pasted-dialog .btn.primary',
		) as HTMLButtonElement;
		saveBtn.click();
		await nextTick();

		expect(mounted.blocks.value[0].text).toBe('updated pasted content');
		expect(
			combineMessageWithPastedBlocks(mounted.text.value, mounted.blocks.value),
		).toBe('Review updated pasted content please');
		mounted.unmount();
	});

	it('cleans up removed [Pasted #N] tokens and shifts higher numbers on chip removal', async () => {
		const b1 = createPastedBlock('first block');
		const b2 = createPastedBlock('second block');
		const mounted = mountComposer({
			text: 'Compare [Pasted #1] and [Pasted #2] carefully',
			blocks: [b1, b2],
		});

		const removeBtns = mounted.host.querySelectorAll(
			'.pasted-chip-remove',
		) as NodeListOf<HTMLButtonElement>;
		removeBtns[0].click();
		await nextTick();

		expect(mounted.blocks.value).toHaveLength(1);
		expect(mounted.blocks.value[0].id).toBe(b2.id);
		expect(mounted.text.value).toBe('Compare and [Pasted #1] carefully');
		expect(
			combineMessageWithPastedBlocks(mounted.text.value, mounted.blocks.value),
		).toBe('Compare and second block carefully');
		mounted.unmount();
	});
});
