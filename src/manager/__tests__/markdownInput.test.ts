import { applyMarkdownKeydown } from '../markdownInput';

describe('applyMarkdownKeydown', () => {
	describe('list continuation on Shift+Enter', () => {
		it('continues dash and star bullet lists preserving indentation', () => {
			expect(
				applyMarkdownKeydown('- first', 7, 7, { key: 'Enter', shiftKey: true }),
			).toEqual({
				value: '- first\n- ',
				selectionStart: 10,
				selectionEnd: 10,
			});

			expect(
				applyMarkdownKeydown('  * nested', 10, 10, {
					key: 'Enter',
					shiftKey: true,
				}),
			).toEqual({
				value: '  * nested\n  * ',
				selectionStart: 15,
				selectionEnd: 15,
			});
		});

		it('continues numbered lists with incremented number and indentation', () => {
			expect(
				applyMarkdownKeydown('1. first', 8, 8, {
					key: 'Enter',
					shiftKey: true,
				}),
			).toEqual({
				value: '1. first\n2. ',
				selectionStart: 12,
				selectionEnd: 12,
			});

			expect(
				applyMarkdownKeydown('  9. ninth', 10, 10, {
					key: 'Enter',
					shiftKey: true,
				}),
			).toEqual({
				value: '  9. ninth\n  10. ',
				selectionStart: 17,
				selectionEnd: 17,
			});
		});

		it('splits a list item when cursor is in the middle', () => {
			expect(
				applyMarkdownKeydown('- hello world', 7, 7, {
					key: 'Enter',
					shiftKey: true,
				}),
			).toEqual({
				value: '- hello\n-  world',
				selectionStart: 10,
				selectionEnd: 10,
			});
		});

		it('strips empty list marker to exit the list cleanly', () => {
			expect(
				applyMarkdownKeydown('- first\n- ', 10, 10, {
					key: 'Enter',
					shiftKey: true,
				}),
			).toEqual({
				value: '- first\n',
				selectionStart: 8,
				selectionEnd: 8,
			});

			expect(
				applyMarkdownKeydown('1. first\n2. ', 12, 12, {
					key: 'Enter',
					shiftKey: true,
				}),
			).toEqual({
				value: '1. first\n',
				selectionStart: 9,
				selectionEnd: 9,
			});

			expect(
				applyMarkdownKeydown('  * ', 4, 4, { key: 'Enter', shiftKey: true }),
			).toEqual({
				value: '',
				selectionStart: 0,
				selectionEnd: 0,
			});
		});

		it('returns null on plain text, Enter without Shift, or cursor before marker', () => {
			expect(
				applyMarkdownKeydown('plain text', 10, 10, {
					key: 'Enter',
					shiftKey: true,
				}),
			).toBeNull();
			expect(
				applyMarkdownKeydown('- item', 6, 6, { key: 'Enter', shiftKey: false }),
			).toBeNull();
			expect(
				applyMarkdownKeydown('- ', 0, 0, { key: 'Enter', shiftKey: true }),
			).toBeNull();
			expect(
				applyMarkdownKeydown('\n- item', 0, 0, {
					key: 'Enter',
					shiftKey: true,
				}),
			).toBeNull();
		});
	});

	describe('Tab and Shift+Tab list indent/outdent', () => {
		it('indents a single bullet or numbered list line by 2 spaces', () => {
			expect(applyMarkdownKeydown('- item', 6, 6, { key: 'Tab' })).toEqual({
				value: '  - item',
				selectionStart: 8,
				selectionEnd: 8,
			});

			expect(applyMarkdownKeydown('1. item', 3, 3, { key: 'Tab' })).toEqual({
				value: '  1. item',
				selectionStart: 5,
				selectionEnd: 5,
			});
		});

		it('outdents a single list line by up to 2 spaces or a tab', () => {
			expect(
				applyMarkdownKeydown('  - item', 8, 8, { key: 'Tab', shiftKey: true }),
			).toEqual({
				value: '- item',
				selectionStart: 6,
				selectionEnd: 6,
			});

			expect(
				applyMarkdownKeydown(' - item', 1, 1, { key: 'Tab', shiftKey: true }),
			).toEqual({
				value: '- item',
				selectionStart: 0,
				selectionEnd: 0,
			});

			expect(
				applyMarkdownKeydown('\t- item', 3, 3, { key: 'Tab', shiftKey: true }),
			).toEqual({
				value: '- item',
				selectionStart: 2,
				selectionEnd: 2,
			});
		});

		it('keeps focus in composer when outdenting a list line already at column 0', () => {
			expect(
				applyMarkdownKeydown('- item', 4, 4, { key: 'Tab', shiftKey: true }),
			).toEqual({
				value: '- item',
				selectionStart: 4,
				selectionEnd: 4,
			});
		});

		it('indents and outdents multi-line list selections accurately', () => {
			const text = '- one\n- two';
			expect(applyMarkdownKeydown(text, 2, 11, { key: 'Tab' })).toEqual({
				value: '  - one\n  - two',
				selectionStart: 4,
				selectionEnd: 15,
			});

			expect(
				applyMarkdownKeydown('  - one\n  - two', 2, 15, {
					key: 'Tab',
					shiftKey: true,
				}),
			).toEqual({
				value: '- one\n- two',
				selectionStart: 0,
				selectionEnd: 11,
			});

			expect(
				applyMarkdownKeydown('  - one\n  - two\nplain', 0, 16, {
					key: 'Tab',
					shiftKey: true,
				}),
			).toEqual({
				value: '- one\n- two\nplain',
				selectionStart: 0,
				selectionEnd: 12,
			});
		});

		it('returns null for non-list lines, mixed selections, or modified Tab', () => {
			expect(
				applyMarkdownKeydown('hello world', 5, 5, { key: 'Tab' }),
			).toBeNull();
			expect(
				applyMarkdownKeydown('  plain\n  - item', 0, 16, { key: 'Tab' }),
			).toBeNull();
			expect(
				applyMarkdownKeydown('  plain\n  - item', 0, 16, {
					key: 'Tab',
					shiftKey: true,
				}),
			).toBeNull();
			expect(
				applyMarkdownKeydown('- item', 6, 6, { key: 'Tab', ctrlKey: true }),
			).toBeNull();
			expect(
				applyMarkdownKeydown('- item', 6, 6, { key: 'Tab', altKey: true }),
			).toBeNull();
		});
	});

	describe('selection wrapping', () => {
		it('wraps selected text with backtick, asterisk, and underscore', () => {
			expect(applyMarkdownKeydown('say hello now', 4, 9, { key: '`' })).toEqual(
				{
					value: 'say `hello` now',
					selectionStart: 5,
					selectionEnd: 10,
				},
			);

			expect(
				applyMarkdownKeydown('say hello now', 4, 9, {
					key: '*',
					shiftKey: true,
				}),
			).toEqual({
				value: 'say *hello* now',
				selectionStart: 5,
				selectionEnd: 10,
			});

			expect(
				applyMarkdownKeydown('say hello now', 4, 9, {
					key: '_',
					shiftKey: true,
				}),
			).toEqual({
				value: 'say _hello_ now',
				selectionStart: 5,
				selectionEnd: 10,
			});
		});

		it('wraps selected text as a markdown link with cursor inside () on [', () => {
			expect(applyMarkdownKeydown('see docs', 4, 8, { key: '[' })).toEqual({
				value: 'see [docs]()',
				selectionStart: 11,
				selectionEnd: 11,
			});

			expect(
				applyMarkdownKeydown('see docs', 4, 8, { key: '[', altKey: true }),
			).toEqual({
				value: 'see [docs]()',
				selectionStart: 11,
				selectionEnd: 11,
			});
		});

		it('returns null when nothing is selected or modifier is held', () => {
			expect(applyMarkdownKeydown('hello', 2, 2, { key: '`' })).toBeNull();
			expect(applyMarkdownKeydown('hello', 2, 2, { key: '[' })).toBeNull();
			expect(
				applyMarkdownKeydown('hello', 0, 5, { key: '`', ctrlKey: true }),
			).toBeNull();
		});
	});

	describe('formatting shortcuts (Cmd/Ctrl + B, I, E)', () => {
		it('wraps selection for bold, italic, and inline code', () => {
			expect(
				applyMarkdownKeydown('hello world', 0, 5, { key: 'b', metaKey: true }),
			).toEqual({
				value: '**hello** world',
				selectionStart: 2,
				selectionEnd: 7,
			});

			expect(
				applyMarkdownKeydown('hello world', 6, 11, { key: 'I', ctrlKey: true }),
			).toEqual({
				value: 'hello *world*',
				selectionStart: 7,
				selectionEnd: 12,
			});

			expect(
				applyMarkdownKeydown('run npm test', 4, 12, {
					key: 'e',
					metaKey: true,
				}),
			).toEqual({
				value: 'run `npm test`',
				selectionStart: 5,
				selectionEnd: 13,
			});
		});

		it('toggles formatting off when already wrapped around or inside selection', () => {
			expect(
				applyMarkdownKeydown('**hello** world', 2, 7, {
					key: 'b',
					metaKey: true,
				}),
			).toEqual({
				value: 'hello world',
				selectionStart: 0,
				selectionEnd: 5,
			});

			expect(
				applyMarkdownKeydown('**hello** world', 0, 9, {
					key: 'b',
					ctrlKey: true,
				}),
			).toEqual({
				value: 'hello world',
				selectionStart: 0,
				selectionEnd: 5,
			});

			expect(
				applyMarkdownKeydown('`code`', 1, 5, { key: 'e', metaKey: true }),
			).toEqual({
				value: 'code',
				selectionStart: 0,
				selectionEnd: 4,
			});
		});

		it('supports combining bold and italic without unwrapping bold', () => {
			const bolded = applyMarkdownKeydown('hello', 0, 5, {
				key: 'b',
				metaKey: true,
			})!;
			expect(bolded.value).toBe('**hello**');

			const boldItalic = applyMarkdownKeydown(
				bolded.value,
				bolded.selectionStart,
				bolded.selectionEnd,
				{ key: 'i', metaKey: true },
			)!;
			expect(boldItalic).toEqual({
				value: '***hello***',
				selectionStart: 3,
				selectionEnd: 8,
			});

			const backToBold = applyMarkdownKeydown(
				boldItalic.value,
				boldItalic.selectionStart,
				boldItalic.selectionEnd,
				{ key: 'i', metaKey: true },
			)!;
			expect(backToBold).toEqual({
				value: '**hello**',
				selectionStart: 2,
				selectionEnd: 7,
			});
		});

		it('inserts empty marker pair with cursor inside and toggles it off', () => {
			const inserted = applyMarkdownKeydown('hi ', 3, 3, {
				key: 'b',
				metaKey: true,
			})!;
			expect(inserted).toEqual({
				value: 'hi ****',
				selectionStart: 5,
				selectionEnd: 5,
			});

			expect(
				applyMarkdownKeydown(
					inserted.value,
					inserted.selectionStart,
					inserted.selectionEnd,
					{ key: 'b', metaKey: true },
				),
			).toEqual({
				value: 'hi ',
				selectionStart: 3,
				selectionEnd: 3,
			});
		});

		it('ignores unrelated shortcuts or Shift/Alt combinations', () => {
			expect(
				applyMarkdownKeydown('hello', 0, 5, { key: 'k', metaKey: true }),
			).toBeNull();
			expect(
				applyMarkdownKeydown('hello', 0, 5, {
					key: 'b',
					metaKey: true,
					shiftKey: true,
				}),
			).toBeNull();
			expect(
				applyMarkdownKeydown('hello', 0, 5, {
					key: 'i',
					ctrlKey: true,
					altKey: true,
				}),
			).toBeNull();
		});
	});

	describe('IME composition guard', () => {
		it('ignores events while composing', () => {
			expect(
				applyMarkdownKeydown('- item', 6, 6, {
					key: 'Enter',
					shiftKey: true,
					isComposing: true,
				}),
			).toBeNull();
			expect(
				applyMarkdownKeydown('- item', 6, 6, {
					key: 'Tab',
					keyCode: 229,
				}),
			).toBeNull();
			expect(
				applyMarkdownKeydown('hello', 0, 5, {
					key: 'b',
					metaKey: true,
					isComposing: true,
				}),
			).toBeNull();
		});
	});
});
