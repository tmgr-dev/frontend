import {
	emphasizeMentions,
	findMentionQuery,
	insertMention,
	mentionsInBody,
} from '../chatMentions';

const members = [
	{ id: 1, name: 'Ann' },
	{ id: 2, name: 'Ann Lee' },
	{ id: 3, name: 'Bob' },
];

describe('mentionsInBody', () => {
	it('finds every member whose @name the text contains, the longest name first', () => {
		expect(mentionsInBody(members, 'ping @Ann Lee and @Bob')).toEqual([
			{ kind: 'user', id: 2 },
			{ kind: 'user', id: 3 },
		]);
		expect(mentionsInBody(members, '@Ann and @Ann Lee')).toEqual([
			{ kind: 'user', id: 2 },
			{ kind: 'user', id: 1 },
		]);
	});

	it('ignores plain names and blank members', () => {
		expect(
			mentionsInBody([...members, { id: 9, name: ' ' }], 'Bob, Ann'),
		).toEqual([]);
	});
});

describe('mentionsInBody edge cases', () => {
	it('needs a whole @name token', () => {
		expect(mentionsInBody(members, 'cc @Annabel and mail@Bob')).toEqual([]);
		expect(mentionsInBody(members, '(@Bob), @Ann.')).toEqual([
			{ kind: 'user', id: 1 },
			{ kind: 'user', id: 3 },
		]);
	});

	it('skips code, links and URLs', () => {
		expect(
			mentionsInBody(
				members,
				'`@Bob` [see](https://x.io/@Ann) https://x.io/@Ann ```\n@Bob\n```',
			),
		).toEqual([]);
	});

	it('counts a picked member by id when two people share a name', () => {
		const twins = [
			{ id: 7, name: 'Alex' },
			{ id: 8, name: 'Alex' },
		];
		expect(mentionsInBody(twins, 'hi @Alex')).toEqual([]);
		expect(
			mentionsInBody(twins, 'hi @Alex', [{ id: 8, name: 'Alex' }]),
		).toEqual([{ kind: 'user', id: 8 }]);
	});

	it('reads the longest name first, even when nobody can own it', () => {
		const people = [
			{ id: 1, name: 'Ann' },
			{ id: 2, name: 'Ann Lee' },
			{ id: 3, name: 'Ann Lee' },
		];
		expect(mentionsInBody(people, 'hi @Ann Lee')).toEqual([]);
		expect(mentionsInBody(people, '@Ann`x`Lee')).toEqual([
			{ kind: 'user', id: 1 },
		]);
	});

	it('counts every picked member who shares the name', () => {
		const twins = [
			{ id: 7, name: 'Alex' },
			{ id: 8, name: 'Alex' },
		];
		expect(mentionsInBody(twins, '@Alex and @Alex', twins)).toEqual([
			{ kind: 'user', id: 7 },
			{ kind: 'user', id: 8 },
		]);
	});

	it('skips double-backtick code, tilde fences and links with parentheses', () => {
		expect(
			mentionsInBody(
				members,
				'``@Bob`` ~~~\n@Bob\n~~~ [x](https://e.com/a(b)/@Ann) [y][@Bob]',
			),
		).toEqual([]);
	});

	it('does not read a name followed by a combining mark as that name', () => {
		expect(mentionsInBody([{ id: 4, name: 'Jose' }], '@Jose\u0301')).toEqual(
			[],
		);
	});

	it('stays fast on malformed markdown', () => {
		const started = Date.now();
		mentionsInBody(members, '['.repeat(20000) + '<'.repeat(20000) + ' @Bob');
		expect(Date.now() - started).toBeLessThan(500);
	});

	it('drops a picked member whose name was edited away', () => {
		expect(
			mentionsInBody(members, 'hi @Annie', [{ id: 1, name: 'Ann' }]),
		).toEqual([]);
	});
});

describe('emphasizeMentions', () => {
	it('bolds each mention once, never a shorter name inside a longer one', () => {
		expect(emphasizeMentions('@Ann Lee and @Ann', ['Ann', 'Ann Lee'])).toBe(
			'**@Ann Lee** and **@Ann**',
		);
	});

	it('keeps a link with parentheses and double-backtick code as they are', () => {
		expect(
			emphasizeMentions('[l](https://e.com/a(b)/@Bob) ``@Bob`` @Bob', ['Bob']),
		).toBe('[l](https://e.com/a(b)/@Bob) ``@Bob`` **@Bob**');
	});

	it('keeps code, links and longer words as they are', () => {
		expect(
			emphasizeMentions('`@Ann` [x](https://x.io/@Ann) @Annabel @Ann', ['Ann']),
		).toBe('`@Ann` [x](https://x.io/@Ann) @Annabel **@Ann**');
	});

	it('leaves names with markdown characters as typed', () => {
		expect(emphasizeMentions('@a*b hi', ['a*b'])).toBe('@a*b hi');
		expect(emphasizeMentions('hello', [])).toBe('hello');
	});
});

describe('mention query and insert', () => {
	it('inserts the picked name at the query', () => {
		const query = findMentionQuery('hi @An', 6)!;
		expect(insertMention('hi @An', 6, query, 'Ann Lee')).toEqual({
			text: 'hi @Ann Lee ',
			caret: 12,
		});
	});
});
