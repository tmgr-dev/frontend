import {
	extractCodeBlocks,
	findMessageByFragment,
	pickCodeBlock,
	pickMessage,
	stripMarkdown,
} from '../stt/copyTargets';
import { insertAfterWord, insertAtCaret } from '../stt/draftEdit';

describe('insertAfterWord', () => {
	it('inserts after the last whole-word match', () => {
		expect(
			insertAfterWord('сделай тест и ещё тест', 'тест', 'быстрый'),
		).toEqual({
			text: 'сделай тест и ещё тест быстрый',
			caret: 30,
		});
	});
	it('matches case-insensitively and keeps the tail', () => {
		const r = insertAfterWord('Deploy to stage now', 'stage', 'quickly');
		expect(r?.text).toBe('Deploy to stage quickly now');
	});
	it('ignores partial words', () => {
		expect(insertAfterWord('тестирование', 'тест', 'x')).toBeNull();
	});
	it('returns null when the word is missing or text empty', () => {
		expect(insertAfterWord('abc', 'zzz', 'x')).toBeNull();
		expect(insertAfterWord('abc', 'abc', '  ')).toBeNull();
	});
	it('does not add a space before punctuation', () => {
		expect(insertAfterWord('привет мир', 'привет', ', друг')?.text).toBe(
			'привет, друг мир',
		);
	});
});

describe('insertAtCaret', () => {
	it('appends at the end when caret is null', () => {
		expect(insertAtCaret('hello', null, 'world')).toEqual({
			text: 'hello world',
			caret: 11,
		});
	});
	it('inserts at the start with a trailing space', () => {
		expect(insertAtCaret('world', 0, 'hello')).toEqual({
			text: 'hello world',
			caret: 5,
		});
	});
	it('raw newline gets no separators', () => {
		expect(insertAtCaret('a b', 1, '\n', true).text).toBe('a\n b');
	});
	it('clamps an out-of-range caret', () => {
		expect(insertAtCaret('ab', 99, 'c').text).toBe('ab c');
	});
});

describe('copy targets', () => {
	const md = 'Intro\n```js\nconst a = 1;\n```\ntext\n```\nsecond\n```\n';
	it('extracts fenced blocks', () => {
		expect(extractCodeBlocks(md)).toEqual(['const a = 1;', 'second']);
	});
	it('strips markdown to plain text', () => {
		expect(
			stripMarkdown('# Title\n**bold** and `code` and [link](http://x.y)'),
		).toBe('Title\nbold and code and link');
	});
	it('picks last and previous messages skipping empty', () => {
		const list = [
			{ id: '1', body: 'a' },
			{ id: '2', body: ' ' },
			{ id: '3', body: 'b' },
			{ id: '4', body: 'c' },
		];
		expect(pickMessage(list, 'last')?.id).toBe('4');
		expect(pickMessage(list, 'previous')?.id).toBe('3');
		expect(pickMessage(list.slice(0, 1), 'previous')).toBeNull();
	});
	it('picks code blocks from the newest message that has any', () => {
		const list = [
			{ id: '1', body: '```\nold\n```' },
			{ id: '2', body: md },
			{ id: '3', body: 'no code here' },
		];
		expect(pickCodeBlock(list, 'first')).toBe('const a = 1;');
		expect(pickCodeBlock(list, 'last')).toBe('second');
		expect(pickCodeBlock(list, 2)).toBe('second');
		expect(pickCodeBlock(list, 5)).toBeNull();
		expect(pickCodeBlock([{ id: '1', body: 'x' }], 'last')).toBeNull();
	});
});

describe('findMessageByFragment', () => {
	const list = [
		{ id: '1', body: 'Деплой на прод завершён успешно' },
		{ id: '2', body: 'Миграция базы данных откладывается' },
		{ id: '3', body: 'Деплой на стейдж упал с ошибкой' },
	];
	it('prefers the newest full match and tolerates word endings', () => {
		expect(findMessageByFragment(list, 'про деплой')?.id).toBe('3');
		expect(findMessageByFragment(list, 'про миграции базы')?.id).toBe('2');
	});
	it('matches ё as е and ignores case', () => {
		expect(
			findMessageByFragment([{ id: 'a', body: 'Всё готово' }], 'ВСЕ готово')
				?.id,
		).toBe('a');
	});
	it('returns null when nothing is close', () => {
		expect(findMessageByFragment(list, 'погода завтра')).toBeNull();
		expect(findMessageByFragment(list, 'на')).toBeNull();
	});
});
