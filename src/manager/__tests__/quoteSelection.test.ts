/** @jest-environment jsdom */
import {
	quoteBlock,
	readMessageSelection,
	replaceAutoQuote,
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

	it('escapes Markdown and clips the formatted block to 2048 UTF-8 bytes', () => {
		expect(quoteBlock('> heading\n1. *bold*')).toBe(
			'> \\> heading\n> 1\\. \\*bold\\*\n\n',
		);
		const long = quoteBlock('😀'.repeat(1000));
		expect(new Blob([long]).size).toBeLessThanOrEqual(2048);
		expect(long.endsWith('…\n\n')).toBe(true);
	});

	it('replaces only an exact auto prefix and enforces the final body cap', () => {
		expect(replaceAutoQuote('> old\n\nwrite', '> new\n\n', '> old\n\n')).toBe(
			'> new\n\nwrite',
		);
		expect(replaceAutoQuote('> edited\n\nwrite', '', '> old\n\n')).toBe(
			'> edited\n\nwrite',
		);
		expect(replaceAutoQuote('x'.repeat(65536), '> a\n\n', null)).toBeNull();
	});
});
