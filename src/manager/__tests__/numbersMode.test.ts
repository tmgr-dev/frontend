/** @jest-environment jsdom */
import { circled, createNumbersController } from '../numbersMode';

const build = (html: string): HTMLElement => {
	document.body.innerHTML = `<div id="root">${html}</div>`;
	return document.getElementById('root') as HTMLElement;
};

const badgesIn = (root: HTMLElement) =>
	root.querySelectorAll('[data-num-badge]');

describe('numbersMode decision cards', () => {
	test('never numbers buttons inside a decision card', () => {
		const root = build(
			'<div data-mid="a">A<div data-no-number><button>Approve</button><a href="/x">x</a></div><button>Copy</button></div>',
		);
		const t = createNumbersController({ isVisible: () => true }).show(root);
		expect(t.map((x) => x.label)).toEqual(['AApprovexCopy', 'Copy']);
		expect(t.some((x) => x.label === 'Approve')).toBe(false);
	});
});

describe('numbersMode', () => {
	test('circled maps 1, 20 and 21+', () => {
		expect(circled(1)).toBe('①');
		expect(circled(20)).toBe('⑳');
		expect(circled(21)).toBe('(21)');
	});

	test('numbers messages in order starting at 1', () => {
		const root = build('<div data-mid="a">A</div><div data-mid="b">B</div>');
		const t = createNumbersController({ isVisible: () => true }).show(root);
		expect(t.map((x) => [x.n, x.kind, x.messageId])).toEqual([
			[1, 'message', 'a'],
			[2, 'message', 'b'],
		]);
	});

	test('link and button inside a message get their own numbers after it', () => {
		const root = build(
			'<div data-mid="a">A <a href="/x">lnk</a><button>btn</button></div><div data-mid="b">B</div>',
		);
		const t = createNumbersController({ isVisible: () => true }).show(root);
		expect(t.map((x) => x.kind)).toEqual([
			'message',
			'link',
			'button',
			'message',
		]);
		expect(t[1].messageId).toBe('a');
		expect(t[1].label).toBe('lnk');
	});

	test('standalone buttons are included without messageId', () => {
		const root = build('<div data-mid="a">A</div><button>Send</button>');
		const t = createNumbersController({ isVisible: () => true }).show(root);
		expect(t[1].kind).toBe('button');
		expect(t[1].messageId).toBeUndefined();
	});

	test('max caps the number of targets', () => {
		const root = build(
			Array.from(
				{ length: 10 },
				(_, i) => `<div data-mid="m${i}">x</div>`,
			).join(''),
		);
		const c = createNumbersController({ isVisible: () => true, max: 3 });
		expect(c.show(root)).toHaveLength(3);
		expect(badgesIn(root)).toHaveLength(3);
	});

	test('default max is 30', () => {
		const root = build(
			Array.from(
				{ length: 40 },
				(_, i) => `<div data-mid="m${i}">x</div>`,
			).join(''),
		);
		expect(
			createNumbersController({ isVisible: () => true }).show(root),
		).toHaveLength(30);
	});

	test('isVisible filters elements out', () => {
		const root = build(
			'<div data-mid="a">A</div><div data-mid="b" class="h">B</div>',
		);
		const c = createNumbersController({
			isVisible: (el) => !el.classList.contains('h'),
		});
		expect(c.show(root).map((x) => x.messageId)).toEqual(['a']);
	});

	test('default isVisible skips zero-size elements', () => {
		const root = build('<div data-mid="a">A</div>');
		expect(createNumbersController().show(root)).toHaveLength(0);
	});

	test('repeated show does not duplicate badges', () => {
		const root = build('<div data-mid="a">A</div><button>b</button>');
		const c = createNumbersController({ isVisible: () => true });
		c.show(root);
		c.show(root);
		expect(badgesIn(root)).toHaveLength(2);
	});

	test('hide removes badges and restores inline position', () => {
		const root = build(
			'<div data-mid="a">A</div><div data-mid="b" style="position:absolute">B</div>',
		);
		const c = createNumbersController({ isVisible: () => true });
		c.show(root);
		const [a, b] = Array.from(root.querySelectorAll<HTMLElement>('[data-mid]'));
		expect(a.style.position).toBe('relative');
		expect(b.style.position).toBe('absolute');
		c.hide();
		expect(badgesIn(root)).toHaveLength(0);
		expect(a.style.position).toBe('');
		expect(b.style.position).toBe('absolute');
		expect(c.active).toBe(false);
		expect(c.get(1)).toBeUndefined();
	});

	test('badge attributes', () => {
		const root = build('<div data-mid="a">A</div>');
		createNumbersController({ isVisible: () => true }).show(root);
		const badge = root.querySelector('.num-badge') as HTMLElement;
		expect(badge.getAttribute('aria-hidden')).toBe('true');
		expect(badge.style.pointerEvents).toBe('none');
		expect(badge.textContent).toBe('①');
	});

	test('get(n) returns the target', () => {
		const root = build('<div data-mid="a">A</div><div data-mid="b">B</div>');
		const c = createNumbersController({ isVisible: () => true });
		c.show(root);
		expect(c.active).toBe(true);
		expect(c.get(2)?.messageId).toBe('b');
		expect(c.get(3)).toBeUndefined();
	});

	test('refresh renumbers after DOM change', () => {
		const root = build('<div data-mid="a">A</div><div data-mid="b">B</div>');
		const c = createNumbersController({ isVisible: () => true });
		c.show(root);
		root.querySelector('[data-mid="a"]')?.remove();
		const t = c.refresh();
		expect(t.map((x) => [x.n, x.messageId])).toEqual([[1, 'b']]);
		expect(badgesIn(root)).toHaveLength(1);
	});

	test('badge is never nested inside a badge', () => {
		const root = build(
			'<div data-mid="a">A <a href="/x">l</a></div><button>b</button>',
		);
		const c = createNumbersController({ isVisible: () => true });
		c.show(root);
		c.refresh();
		expect(
			root.querySelectorAll('[data-num-badge] [data-num-badge]'),
		).toHaveLength(0);
	});

	test('labels exclude badge text on refresh and are truncated', () => {
		const root = build(`<div data-mid="a">${'x'.repeat(100)}</div>`);
		const c = createNumbersController({ isVisible: () => true });
		c.show(root);
		const t = c.refresh();
		expect(t[0].label).toBe('x'.repeat(60));
	});

	test('disabled buttons are skipped', () => {
		const root = build('<button disabled>no</button><button>yes</button>');
		const t = createNumbersController({ isVisible: () => true }).show(root);
		expect(t.map((x) => x.label)).toEqual(['yes']);
	});
});
