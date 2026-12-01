/** @jest-environment jsdom */
import {
	appendAutoQuote,
	quoteBlock,
	readMessageSelection,
	removeAllAutoQuotes,
	removeAutoQuote,
	syncAutoQuotes,
} from '../quoteSelection';

const select = (
	start: Node,
	startOffset: number,
	end: Node,
	endOffset: number,
): Selection => {
	const range = document.createRange();
	range.setStart(start, startOffset);
	range.setEnd(end, endOffset);
	const selection = window.getSelection()!;
	selection.removeAllRanges();
	selection.addRange(range);
	return selection;
};

describe('desktop Manager message selection', () => {
	beforeEach(() => {
		document.body.innerHTML = '';
	});

	it('reads text only from one bubble and excludes injected copy controls', () => {
		document.body.innerHTML =
			'<div class="msgs"><div class="mw" data-mid="m_123"><div class="txt">Hello <button class="blk-copy">Copy</button><strong>world</strong></div></div></div>';
		const root = document.querySelector<HTMLElement>('.msgs')!;
		const txt = document.querySelector<HTMLElement>('.txt')!;
		const s = select(
			txt.firstChild!,
			0,
			txt.querySelector('strong')!.firstChild!,
			5,
		);
		expect(readMessageSelection(root, s, 'room-a')).toEqual({
			messageId: 'm_123',
			roomKey: 'room-a',
			text: 'Hello world',
		});
	});

	it('preserves visible line breaks across rendered paragraphs', () => {
		document.body.innerHTML =
			'<div class="msgs"><div data-mid="m_123"><div class="txt"><p>First</p><p>Second<br>line</p></div></div></div>';
		const root = document.querySelector<HTMLElement>('.msgs')!;
		const txt = document.querySelector<HTMLElement>('.txt')!;
		const s = select(
			txt.querySelector('p')!.firstChild!,
			0,
			txt.querySelectorAll('p')[1].lastChild!,
			4,
		);
		expect(readMessageSelection(root, s, 'room-a')?.text).toBe(
			'First\nSecond\nline',
		);
	});

	it('rejects cross-bubble, whitespace, and collapsed selections', () => {
		document.body.innerHTML =
			'<div class="msgs"><div class="mw" data-mid="one"><div class="txt">   abc</div></div><div class="mw" data-mid="two"><div class="txt">xyz</div></div></div>';
		const root = document.querySelector<HTMLElement>('.msgs')!;
		const nodes = document.querySelectorAll<HTMLElement>('.txt');
		expect(
			readMessageSelection(
				root,
				select(nodes[0].firstChild!, 0, nodes[1].firstChild!, 2),
				'a',
			),
		).toBeNull();
		expect(
			readMessageSelection(
				root,
				select(nodes[0].firstChild!, 0, nodes[0].firstChild!, 3),
				'a',
			),
		).toBeNull();
		expect(
			readMessageSelection(
				root,
				select(nodes[0].firstChild!, 4, nodes[0].firstChild!, 4),
				'a',
			),
		).toBeNull();
	});

	it('escapes Markdown, prepends validated messageId header, and clips the formatted block to 2048 UTF-8 bytes', () => {
		const mid = 'm_0123456789abcdef0123456789abcdef';
		expect(quoteBlock('> heading\n1. *bold*')).toBe(
			'> \\> heading\n> 1\\. \\*bold\\*\n\n',
		);
		expect(quoteBlock('> heading\n1. *bold*', mid)).toBe(
			`[msg:${mid}]\n> \\> heading\n> 1\\. \\*bold\\*\n\n`,
		);
		expect(quoteBlock('text', 'not-a-valid-id')).toBe('');
		const long = quoteBlock('😀'.repeat(1000), mid);
		expect(long.startsWith(`[msg:${mid}]\n> `)).toBe(true);
		expect(new Blob([long]).size).toBeLessThanOrEqual(2048);
		expect(long.endsWith('…\n\n')).toBe(true);
	});

	it('appends quotes while preserving existing text and enforces the body cap', () => {
		expect(appendAutoQuote('', '> first\n\n')).toEqual({
			next: '> first\n\n',
			prefix: '',
			start: 0,
		});
		expect(appendAutoQuote('> first\n\n', '> second\n\n')).toEqual({
			next: '> first\n\n> second\n\n',
			prefix: '',
			start: 9,
		});
		expect(appendAutoQuote('note', '> first\n\n')).toEqual({
			next: 'note\n\n> first\n\n',
			prefix: '\n\n',
			start: 6,
		});
		expect(appendAutoQuote('note\n', '> first\n\n')).toEqual({
			next: 'note\n\n> first\n\n',
			prefix: '\n',
			start: 6,
		});
		expect(appendAutoQuote('x'.repeat(65536), '> a\n\n')).toBeNull();
	});

	it('removes individual or all auto quotes without deleting user edits', () => {
		const q1 = { block: '> first\n\n', prefix: '\n\n', start: 6 };
		const q2 = { block: '> second\n\n', prefix: '', start: 15 };
		const draft = 'keep\n\n> first\n\n> second\n\n';
		const afterFirst = removeAutoQuote(draft, [q1, q2], 0);
		expect(afterFirst.next).toBe('keep\n\n> second\n\n');
		expect(afterFirst.quotes).toEqual([
			{ block: '> second\n\n', prefix: '\n\n', start: 6 },
		]);
		const afterBoth = removeAutoQuote(afterFirst.next, afterFirst.quotes, 0);
		expect(afterBoth.next).toBe('keep');
		expect(afterBoth.quotes).toEqual([]);

		expect(removeAllAutoQuotes(draft, [q1, q2])).toBe('keep');
		expect(
			removeAutoQuote(
				'> edited\n\nwrite',
				[{ block: '> old\n\n', prefix: '', start: 0 }],
				0,
			).next,
		).toBe('> edited\n\nwrite');
	});

	it('tracks exact spans so user-pasted identical quote markup is never deleted', () => {
		const pasted = '> same\n\n';
		const appended = appendAutoQuote(pasted, pasted)!;
		expect(appended).toEqual({
			next: '> same\n\n> same\n\n',
			prefix: '',
			start: 8,
		});
		const quote = {
			id: 'q1',
			block: pasted,
			prefix: '',
			start: appended.start,
		};
		const shifted = syncAutoQuotes(appended.next, `intro ${appended.next}`, [
			quote,
		]);
		expect(shifted).toEqual([{ ...quote, start: 14 }]);
		const removed = removeAutoQuote(`intro ${appended.next}`, shifted, 0);
		expect(removed.next).toBe(`intro ${pasted}`);

		const deletedGenerated = syncAutoQuotes(
			`intro ${appended.next}`,
			`intro ${pasted}`,
			shifted,
		);
		expect(deletedGenerated).toEqual([]);
	});
});
