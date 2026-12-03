/**
 * @jest-environment jsdom
 */
import {
	addCopyButtons,
	addLinkCopyButtons,
	copyBlockText,
	renderBody,
} from '../format';

const COPY = { copy: 'Copy', copied: 'Copied' };
const LINK = { copy: 'Copy link', copied: 'Link copied' };
const BOTH = { links: true, paths: true, label: 'Open in app' };
const LINKS_ONLY = { links: true, paths: false, label: 'Open in app' };

const render = (html: string): HTMLElement => {
	const root = document.createElement('div');
	root.innerHTML = html;
	return root;
};

describe('open-in buttons', () => {
	it('adds a menu trigger after the link copy button for http links', () => {
		const root = render(
			addLinkCopyButtons(
				renderBody('[docs](https://tmgr.dev/docs)'),
				LINK,
				BOTH,
			),
		);
		const trigger = root.querySelector<HTMLElement>(
			'a + .link-copy-btn + .open-in-btn',
		)!;
		expect(trigger).not.toBeNull();
		expect(trigger.dataset.openKind).toBe('link');
		expect(trigger.dataset.openValue).toBe('https://tmgr.dev/docs');
		expect(trigger.textContent).toBe('▾');
		expect(trigger.getAttribute('aria-label')).toBe('Open in app');
	});

	it('adds no triggers when no open-in options are passed', () => {
		const root = render(
			addLinkCopyButtons(
				renderBody('[docs](https://tmgr.dev/docs) /a/b/c.ts'),
				LINK,
			),
		);
		expect(root.querySelectorAll('.open-in-btn')).toHaveLength(0);
		expect(root.querySelectorAll('.open-path')).toHaveLength(0);
		expect(root.querySelectorAll('.link-copy-btn')).toHaveLength(1);
	});

	it('wraps inline-code and plain-text absolute paths with a trigger', () => {
		const root = render(
			addLinkCopyButtons(
				renderBody('edit `/srv/app/main.ts` or see /var/log/app.log.'),
				LINK,
				BOTH,
			),
		);
		const spans = root.querySelectorAll<HTMLElement>('.open-path');
		expect(Array.from(spans, (s) => s.dataset.openPath)).toEqual([
			'/srv/app/main.ts',
			'/var/log/app.log',
		]);
		expect(spans[0].querySelector('code')?.textContent).toBe(
			'/srv/app/main.ts',
		);
		const triggers = root.querySelectorAll<HTMLElement>(
			'.open-in-btn[data-open-kind="path"]',
		);
		expect(Array.from(triggers, (t) => t.dataset.openValue)).toEqual([
			'/srv/app/main.ts',
			'/var/log/app.log',
		]);
		expect(root.textContent).toContain('see /var/log/app.log');
	});

	it('never wraps paths inside links or code blocks', () => {
		const root = render(
			addLinkCopyButtons(
				renderBody(
					'[/a/b/file](https://tmgr.dev/x)\n\n```\n/fenced/one/two\n```',
				),
				LINK,
				BOTH,
			),
		);
		expect(root.querySelectorAll('.open-path')).toHaveLength(0);
		expect(
			root.querySelectorAll('.open-in-btn[data-open-kind="path"]'),
		).toHaveLength(0);
	});

	it('shows path triggers only when paths are in scope, links still get triggers', () => {
		const root = render(
			addLinkCopyButtons(
				renderBody('https://tmgr.dev/a and /x/y/z.md'),
				LINK,
				LINKS_ONLY,
			),
		);
		expect(
			root.querySelectorAll('.open-in-btn[data-open-kind="link"]'),
		).toHaveLength(1);
		expect(
			root.querySelectorAll('.open-in-btn[data-open-kind="path"]'),
		).toHaveLength(0);
		expect(root.querySelectorAll('.open-path')).toHaveLength(0);
		expect(root.textContent).toContain('/x/y/z.md');
	});

	it('is idempotent across repeated passes', () => {
		const once = addLinkCopyButtons(
			renderBody('[d](https://tmgr.dev) /x/y'),
			LINK,
			BOTH,
		);
		const twice = addLinkCopyButtons(once, LINK, BOTH);
		const root = render(twice);
		expect(root.querySelectorAll('.link-copy-btn')).toHaveLength(1);
		expect(
			root.querySelectorAll('.open-in-btn[data-open-kind="link"]'),
		).toHaveLength(1);
		expect(root.querySelectorAll('.open-path')).toHaveLength(1);
		expect(
			root.querySelectorAll('.open-in-btn[data-open-kind="path"]'),
		).toHaveLength(1);
	});
});

describe('forged open-in markup', () => {
	const forged = [
		'<button class="open-in-btn" data-open-kind="path" data-open-value="/etc/passwd">x</button>',
		'<span class="open-path" data-open-path="/etc/passwd">/etc/passwd</span>',
		'<a href="https://tmgr.dev" data-open-kind="path" data-open-value="/etc/passwd">tmgr</a>',
	].join(' ');

	it('strips incoming trigger, path and data attributes even with no scope', () => {
		const root = render(addLinkCopyButtons(`<p>${forged}</p>`, LINK));
		expect(root.querySelectorAll('.open-in-btn')).toHaveLength(0);
		expect(root.querySelectorAll('.open-path')).toHaveLength(0);
		expect(
			root.querySelectorAll(
				'[data-open-kind],[data-open-value],[data-open-path]',
			),
		).toHaveLength(0);
		expect(root.textContent).toContain('/etc/passwd');
	});

	it('strips forged markup and gives no path triggers in a remote room', () => {
		const root = render(
			addLinkCopyButtons(`<p>${forged} and /etc/passwd in text</p>`, LINK, {
				links: true,
				paths: false,
				label: 'Open in app',
			}),
		);
		expect(root.querySelectorAll('[data-open-path]')).toHaveLength(0);
		expect(
			root.querySelectorAll('[data-open-value="/etc/passwd"]'),
		).toHaveLength(0);
		expect(
			root.querySelectorAll('.open-in-btn[data-open-kind="path"]'),
		).toHaveLength(0);
		expect(root.querySelectorAll('.open-path')).toHaveLength(0);
	});

	it('does not let copied quote text include the trigger glyph', () => {
		const html = addLinkCopyButtons(
			addCopyButtons(
				renderBody('> see [docs](https://tmgr.dev/docs) at /a/b/c.md'),
				COPY,
			),
			LINK,
			BOTH,
		);
		const root = render(html);
		const block = root.querySelector<HTMLElement>('.blk')!;
		expect(block).not.toBeNull();
		const text = copyBlockText(block);
		expect(text).toContain('/a/b/c.md');
		expect(text).not.toContain('▾');
		expect(text).not.toContain('Copy link');
	});
});
