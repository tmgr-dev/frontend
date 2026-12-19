/** @jest-environment jsdom */
import { renderMarkdown } from '@/decisions/markdown';
import {
	addCopyButtons,
	clickedExternalLink,
	copyBlockText,
	copyText,
	flashCopied,
	formatCtx,
	formatTime,
	groupMessages,
	isExternalUrl,
	quotePreview,
	renderBody,
	shouldAutoWrapCodeBlock,
	shownKind,
	statusTone,
	toggleCodeBlockWrap,
} from '../format';
import type { ChatMessage } from '../types';

const msg = (
	id: string,
	ts: number,
	author = 'u1',
	kind: ChatMessage['kind'] = 'text',
): ChatMessage => ({
	v: 1,
	id,
	room: { kind: 'manager', machine: 'm' },
	author: { kind: 'owner', id: author },
	ts_ms: ts,
	body_md: id,
	kind,
});

describe('formatCtx', () => {
	it('formats tokens as k', () => {
		expect(formatCtx(142000)).toBe('142k');
		expect(formatCtx(142400)).toBe('142k');
		expect(formatCtx(950)).toBe('950');
		expect(formatCtx(0)).toBe('0');
	});
});

describe('formatTime', () => {
	const now = new Date(2026, 10, 21, 15, 0).getTime();
	it('shows HH:MM for today', () => {
		expect(formatTime(new Date(2026, 10, 21, 9, 5).getTime(), now)).toBe(
			'09:05',
		);
	});
	it('shows a date for other days', () => {
		expect(formatTime(new Date(2026, 10, 20, 23, 59).getTime(), now)).toBe(
			'Nov 20',
		);
	});
	it('adds the year for other years', () => {
		expect(formatTime(new Date(2025, 11, 31, 10, 0).getTime(), now)).toBe(
			'Dec 31, 2025',
		);
	});
});

describe('statusTone', () => {
	it('maps known statuses and falls back to idle', () => {
		expect(statusTone('working')).toBe('working');
		expect(statusTone('waiting')).toBe('waiting');
		expect(statusTone('failed')).toBe('failed');
		expect(statusTone('done')).toBe('done');
		expect(statusTone('idle')).toBe('idle');
		expect(statusTone(undefined)).toBe('idle');
		expect(statusTone('weird' as never)).toBe('idle');
	});
});

describe('groupMessages', () => {
	const d = (day: number, h: number) => new Date(2026, 10, day, h).getTime();

	it('inserts day separators', () => {
		const items = groupMessages([msg('a', d(20, 10)), msg('b', d(21, 10))]);
		expect(items.map((i) => i.type)).toEqual([
			'day',
			'message',
			'day',
			'message',
		]);
	});

	it('groups consecutive messages of one author on the same day', () => {
		const items = groupMessages([
			msg('a', d(21, 10)),
			msg('b', d(21, 11)),
			msg('c', d(21, 12), 'u2'),
			msg('d', d(21, 13)),
		]);
		const flags = items.flatMap((i) =>
			i.type === 'message' ? [i.grouped] : [],
		);
		expect(flags).toEqual([false, true, false, false]);
	});

	it('treats unknown kinds as system and never groups them', () => {
		expect(shownKind(msg('a', 1, 'u1', 'future'))).toBe('system');
		expect(shownKind(msg('a', 1, 'u1', 'decision'))).toBe('decision');
		const items = groupMessages([
			msg('a', d(21, 1), 'u1', 'future'),
			msg('b', d(21, 2), 'u1', 'future'),
		]);
		expect(
			items.flatMap((i) => (i.type === 'message' ? [i.grouped] : [])),
		).toEqual([false, false]);
	});

	it('does not group across days or non-text kinds', () => {
		const items = groupMessages([
			msg('a', d(20, 23)),
			msg('b', d(21, 1)),
			msg('c', d(21, 2), 'u1', 'system'),
			msg('e', d(21, 3), 'u1', 'system'),
		]);
		const flags = items.flatMap((i) =>
			i.type === 'message' ? [i.grouped] : [],
		);
		expect(flags).toEqual([false, false, false, false]);
	});

	it('returns an empty list for no messages', () => {
		expect(groupMessages([])).toEqual([]);
	});
});

describe('quotePreview', () => {
	it('strips markdown', () => {
		expect(
			quotePreview(
				'# Title\n\n**bold** _it_ `code` [link](http://x.y) ![img](a.png)',
			),
		).toBe('Title bold it code link img');
	});

	it('drops list and quote markers and fences', () => {
		expect(quotePreview('> quoted\n- item\n```js\nlet a\n```')).toBe(
			'quoted item js let a',
		);
	});

	it('truncates with an ellipsis', () => {
		const out = quotePreview('x'.repeat(300), 120);
		expect(out).toHaveLength(120);
		expect(out.endsWith('…')).toBe(true);
	});

	it('keeps short text intact', () => {
		expect(quotePreview('hello')).toBe('hello');
	});
});

describe('renderBody', () => {
	const parse = (html: string): HTMLElement => {
		const root = document.createElement('div');
		root.innerHTML = html;
		return root;
	};

	it('renders markdown', () => {
		expect(renderBody('**hi**')).toContain('<strong>hi</strong>');
		expect(renderBody('')).toBe('');
	});

	it('neutralises script tags', () => {
		const root = parse(renderBody('<script>alert(1)</script>\n\nok'));
		expect(root.querySelector('script')).toBeNull();
	});

	it('neutralises javascript: links', () => {
		const root = parse(renderBody('[x](javascript:alert(1))'));
		const href = root.querySelector('a')?.getAttribute('href') ?? '';
		expect(href.toLowerCase()).not.toContain('javascript:');
	});

	it('neutralises onerror handlers', () => {
		const root = parse(renderBody('<img src=x onerror="alert(1)">'));
		expect(root.querySelector('[onerror]')).toBeNull();
		expect(root.querySelector('img')).toBeNull();
	});
});

const copyLabels = { copy: 'Copy', copied: 'Copied' };
const withButtons = (md: string): HTMLElement => {
	const root = document.createElement('div');
	root.innerHTML = addCopyButtons(renderBody(md), copyLabels);
	return root;
};
const longCode = Array.from({ length: 60 }, (_, i) => `line ${i + 1}`);

describe('addCopyButtons', () => {
	it('adds a To Outbox button to code blocks only when an outbox label is given', () => {
		const md = '```\nconst a = 1;\n```\n\n> quoted';
		const plain = document.createElement('div');
		plain.innerHTML = addCopyButtons(renderBody(md), copyLabels);
		expect(plain.querySelectorAll('.blk-outbox')).toHaveLength(0);

		const root = document.createElement('div');
		root.innerHTML = addCopyButtons(renderBody(md), {
			...copyLabels,
			outbox: 'To Outbox',
		});
		const outbox = root.querySelectorAll('button.blk-outbox');
		expect(outbox).toHaveLength(1);
		expect(outbox[0].getAttribute('aria-label')).toBe('To Outbox');
		expect(root.querySelectorAll('button.blk-copy')).toHaveLength(2);
		expect(copyBlockText(outbox[0].closest('.blk'))).toBe('const a = 1;');
		const quoteCopy = root.querySelector('blockquote')!.parentElement!;
		expect(quoteCopy.querySelector('.blk-outbox')).toBeNull();
	});

	it('puts one copy button next to a fenced code block', () => {
		const root = withButtons('```\nconst a = 1;\nreturn a;\n```');
		const buttons = root.querySelectorAll('button.blk-copy');
		expect(buttons).toHaveLength(1);
		expect(buttons[0].getAttribute('aria-label')).toBe('Copy');
		expect(buttons[0].getAttribute('type')).toBe('button');
		expect(buttons[0].nextElementSibling?.tagName).toBe('PRE');
	});

	it('copies a fenced code block without the fence', () => {
		const root = withButtons('```\nconst a = 1;\nreturn a;\n```');
		const block = root.querySelector('button.blk-copy')!.parentElement!;
		expect(copyBlockText(block)).toBe('const a = 1;\nreturn a;');
	});

	it('copies the full text of a code block longer than the preview', () => {
		const root = withButtons('```\n' + longCode.join('\n') + '\n```');
		expect(root.querySelectorAll('button.blk-copy')).toHaveLength(1);
		const block = root.querySelector('button.blk-copy')!.parentElement!;
		expect(copyBlockText(block)).toBe(longCode.join('\n'));
	});

	it('copies a quote without the > markers and keeps paragraph breaks as newlines', () => {
		const root = withButtons(
			'> first line\n> still first\n>\n> second\n>\n> > nested',
		);
		const block = root.querySelector('button.blk-copy')!.parentElement!;
		expect(copyBlockText(block)).toBe(
			'first line\nstill first\n\nsecond\n\nnested',
		);
	});

	it('copies the heading and body of a quote', () => {
		const root = withButtons('> ## Title\n> body');
		const block = root.querySelector('button.blk-copy')!.parentElement!;
		expect(copyBlockText(block)).toBe('Title\n\nbody');
	});

	it('copies the text of a list item and its nested list', () => {
		const root = withButtons('> - a\n>   - b');
		const block = root.querySelector('button.blk-copy')!.parentElement!;
		expect(copyBlockText(block)).toBe('a\nb');
	});

	it('copies the code text of a fenced block inside a quote', () => {
		const root = withButtons('> intro\n>\n> ```\n> const a = 1;\n> ```');
		const block = root.querySelector('button.blk-copy')!.parentElement!;
		expect(copyBlockText(block)).toBe('intro\n\nconst a = 1;');
	});

	it('gives a quote containing code exactly one button', () => {
		const root = withButtons('> intro\n>\n> ```\n> x\n> ```');
		expect(root.querySelectorAll('.blk-copy')).toHaveLength(1);
	});

	it('gives a button only to the outer of nested quotes', () => {
		const root = withButtons('> outer\n>\n> > inner');
		expect(root.querySelectorAll('button.blk-copy')).toHaveLength(1);
	});

	it('leaves inline code and plain text without buttons', () => {
		expect(
			withButtons('plain `x` text').querySelectorAll('button'),
		).toHaveLength(0);
	});

	it('keeps the decisions renderer free of copy buttons', () => {
		const html = renderMarkdown('```\nx\n```\n\n> quote');
		expect(html).toContain('<pre>');
		expect(html).not.toContain('blk-copy');
		expect(html).not.toContain('<button');
	});

	it.each(['text', 'plaintext', 'txt', 'md', 'markdown', 'TEXT', 'Markdown'])(
		'auto-wraps fenced %s code blocks and sets Wrap button active',
		(lang) => {
			const root = document.createElement('div');
			root.innerHTML = addCopyButtons(
				renderBody(`\`\`\`${lang}\nvery long line\n\`\`\``),
				{ ...copyLabels, wrap: 'Wrap' },
			);
			const blk = root.querySelector('.blk')!;
			const wrapBtn = blk.querySelector<HTMLButtonElement>('button.blk-wrap')!;
			expect(blk.classList.contains('blk-wrapped')).toBe(true);
			expect(wrapBtn.textContent).toBe('Wrap');
			expect(wrapBtn.classList.contains('active')).toBe(true);
			expect(wrapBtn.getAttribute('aria-pressed')).toBe('true');
			expect(shouldAutoWrapCodeBlock(blk)).toBe(true);
			expect(copyBlockText(blk)).toBe('very long line');
		},
	);

	it.each(['ts', 'rs', 'java', 'bash', 'json', ''])(
		'keeps %s fenced code blocks unwrapped by default',
		(lang) => {
			const root = document.createElement('div');
			root.innerHTML = addCopyButtons(
				renderBody(`\`\`\`${lang}\nconst x = 1;\n\`\`\``),
				{ ...copyLabels, wrap: 'Wrap' },
			);
			const blk = root.querySelector('.blk')!;
			const wrapBtn = blk.querySelector<HTMLButtonElement>('button.blk-wrap')!;
			expect(blk.classList.contains('blk-wrapped')).toBe(false);
			expect(wrapBtn.classList.contains('active')).toBe(false);
			expect(wrapBtn.getAttribute('aria-pressed')).toBe('false');
			expect(shouldAutoWrapCodeBlock(blk)).toBe(false);
		},
	);

	it('does not add a Wrap button to blockquotes and toggles wrap on code blocks', () => {
		const root = document.createElement('div');
		root.innerHTML = addCopyButtons(
			renderBody('```ts\nconst x = 1;\n```\n\n> quote'),
			{ ...copyLabels, wrap: 'Wrap' },
		);
		const quoteBlk = root.querySelector('blockquote')!.closest('.blk')!;
		expect(quoteBlk.querySelector('.blk-wrap')).toBeNull();

		const codeBlk = root.querySelector('pre')!.closest('.blk')!;
		const wrapBtn =
			codeBlk.querySelector<HTMLButtonElement>('button.blk-wrap')!;
		expect(toggleCodeBlockWrap(wrapBtn)).toBe(true);
		expect(codeBlk.classList.contains('blk-wrapped')).toBe(true);
		expect(wrapBtn.classList.contains('active')).toBe(true);
		expect(wrapBtn.getAttribute('aria-pressed')).toBe('true');

		expect(toggleCodeBlockWrap(wrapBtn)).toBe(false);
		expect(codeBlk.classList.contains('blk-wrapped')).toBe(false);
		expect(wrapBtn.classList.contains('active')).toBe(false);
		expect(wrapBtn.getAttribute('aria-pressed')).toBe('false');
	});
});

describe('copyText', () => {
	const setClipboard = (value: unknown) =>
		Object.defineProperty(navigator, 'clipboard', {
			value,
			configurable: true,
		});
	const setExecCommand = (fn: jest.Mock) =>
		Object.defineProperty(document, 'execCommand', {
			value: fn,
			configurable: true,
		});

	afterEach(() => {
		setClipboard(undefined);
		setExecCommand(jest.fn(() => false));
	});

	it('uses the async clipboard API when it is available', async () => {
		const writeText = jest.fn().mockResolvedValue(undefined);
		setClipboard({ writeText });
		await expect(copyText('hello')).resolves.toBe(true);
		expect(writeText).toHaveBeenCalledWith('hello');
	});

	it('falls back to execCommand through a temporary textarea without a clipboard API', async () => {
		setClipboard(undefined);
		let seen: string | undefined;
		setExecCommand(
			jest.fn(() => {
				seen = document.querySelector('textarea')?.value;
				return true;
			}),
		);
		await expect(copyText('fallback text')).resolves.toBe(true);
		expect(seen).toBe('fallback text');
		expect(document.execCommand).toHaveBeenCalledWith('copy');
		expect(document.querySelector('textarea')).toBeNull();
	});

	it('falls back when writeText rejects', async () => {
		setClipboard({
			writeText: jest.fn().mockRejectedValue(new Error('denied')),
		});
		setExecCommand(jest.fn(() => true));
		await expect(copyText('x')).resolves.toBe(true);
		expect(document.execCommand).toHaveBeenCalledWith('copy');
	});

	it('reports failure when the fallback copy is refused', async () => {
		setClipboard(undefined);
		setExecCommand(jest.fn(() => false));
		await expect(copyText('x')).resolves.toBe(false);
	});
});

describe('flashCopied', () => {
	beforeEach(() => jest.useFakeTimers());
	afterEach(() => jest.useRealTimers());

	it('shows Copied for 1.5 s, restarts on repeat, then resets to Copy', () => {
		const root = withButtons('```\nx\n```');
		document.body.appendChild(root);
		const btn = root.querySelector<HTMLButtonElement>('button.blk-copy')!;

		flashCopied(btn);
		expect(btn.textContent).toBe('Copied');
		expect(btn.getAttribute('aria-label')).toBe('Copied');

		jest.advanceTimersByTime(1000);
		flashCopied(btn);
		jest.advanceTimersByTime(1499);
		expect(btn.textContent).toBe('Copied');

		jest.advanceTimersByTime(1);
		expect(btn.textContent).toBe('Copy');
		expect(btn.getAttribute('aria-label')).toBe('Copy');
		root.remove();
	});
});

describe('isExternalUrl and clickedExternalLink', () => {
	it('accepts http, https, and mailto URLs and rejects unsafe or relative schemes', () => {
		for (const ok of [
			'https://example.com/a?b=1#c',
			'http://localhost:3000/dashboard',
			'https://tmgr.dev/tmgrdev/tasks/11541',
			'mailto:hi@tmgr.dev',
			'mailto:?subject=Hi',
		]) {
			expect(isExternalUrl(ok)).toBe(true);
		}
		for (const bad of [
			'',
			'   ',
			'mailto:',
			'mailto:?',
			'mailto:?#fragment',
			'javascript:alert(1)',
			'data:text/html,hi',
			'file:///etc/passwd',
			'tmgr://task/11541',
			'tel:+1234567890',
			'/relative/path',
			'#anchor',
		]) {
			expect(isExternalUrl(bad)).toBe(false);
		}
	});

	it('extracts href from nested elements and prevents navigation for all links', () => {
		const root = document.createElement('div');
		root.innerHTML =
			'<a href="https://example.com/y"><code>code</code></a>' +
			'<a href="/internal">rel</a>' +
			'<a href="javascript:alert(1)">bad</a>' +
			'<span>plain</span>';

		const codeEvent = new MouseEvent('click', {
			bubbles: true,
			cancelable: true,
		});
		Object.defineProperty(codeEvent, 'target', {
			value: root.querySelector('code'),
		});
		expect(clickedExternalLink(codeEvent)).toBe('https://example.com/y');
		expect(codeEvent.defaultPrevented).toBe(true);

		const relEvent = new MouseEvent('click', {
			bubbles: true,
			cancelable: true,
		});
		Object.defineProperty(relEvent, 'target', {
			value: root.querySelector('a[href="/internal"]'),
		});
		expect(clickedExternalLink(relEvent)).toBeNull();
		expect(relEvent.defaultPrevented).toBe(true);

		const badEvent = new MouseEvent('click', {
			bubbles: true,
			cancelable: true,
		});
		Object.defineProperty(badEvent, 'target', {
			value: root.querySelector('a[href^="javascript:"]'),
		});
		expect(clickedExternalLink(badEvent)).toBeNull();
		expect(badEvent.defaultPrevented).toBe(true);

		const plainEvent = new MouseEvent('click', {
			bubbles: true,
			cancelable: true,
		});
		Object.defineProperty(plainEvent, 'target', {
			value: root.querySelector('span'),
		});
		expect(clickedExternalLink(plainEvent)).toBeNull();
		expect(plainEvent.defaultPrevented).toBe(false);
	});
});
