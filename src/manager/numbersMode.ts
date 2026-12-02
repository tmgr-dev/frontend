export type NumberKind = 'message' | 'link' | 'button';

export interface NumberTarget {
	n: number;
	kind: NumberKind;
	el: HTMLElement;
	messageId?: string;
	label: string;
}

export interface NumbersOptions {
	isVisible?: (el: HTMLElement, root: HTMLElement) => boolean;
	max?: number;
}

export interface NumbersController {
	readonly active: boolean;
	show(root: HTMLElement): NumberTarget[];
	refresh(): NumberTarget[];
	get(n: number): NumberTarget | undefined;
	hide(): void;
}

const MESSAGE_ATTR = 'data-mid';
const BADGE_ATTR = 'data-num-badge';
const LABEL_MAX = 60;

export const circled = (n: number): string =>
	n >= 1 && n <= 20 ? String.fromCharCode(0x2460 + n - 1) : `(${n})`;

const defaultIsVisible = (el: HTMLElement, root: HTMLElement): boolean => {
	const rect = el.getBoundingClientRect();
	if (rect.width <= 0 || rect.height <= 0) return false;
	const style = getComputedStyle(el);
	if (style.display === 'none' || style.visibility === 'hidden') return false;
	const rootRect = root.getBoundingClientRect();
	return rect.bottom > rootRect.top && rect.top < rootRect.bottom;
};

const labelOf = (el: HTMLElement): string => {
	const raw =
		el.textContent?.trim() ||
		el.getAttribute('aria-label')?.trim() ||
		el.getAttribute('title')?.trim() ||
		'';
	const text = raw.replace(/\s+/g, ' ');
	return text.length > LABEL_MAX ? text.slice(0, LABEL_MAX) : text;
};

const kindOf = (el: HTMLElement): NumberKind => {
	if (el.hasAttribute(MESSAGE_ATTR)) return 'message';
	return el.tagName === 'A' ? 'link' : 'button';
};

export const createNumbersController = (
	opts: NumbersOptions = {},
): NumbersController => {
	const isVisible = opts.isVisible ?? defaultIsVisible;
	const max = opts.max ?? 30;
	let root: HTMLElement | null = null;
	let targets: NumberTarget[] = [];
	let badges: HTMLElement[] = [];
	const touched = new Map<HTMLElement, string>();

	const hide = (): void => {
		for (const badge of badges) badge.remove();
		badges = [];
		for (const [el, original] of touched) el.style.position = original;
		touched.clear();
		targets = [];
		root = null;
	};

	const collect = (host: HTMLElement): NumberTarget[] => {
		const candidates = Array.from(
			host.querySelectorAll<HTMLElement>(
				`[${MESSAGE_ATTR}], [${MESSAGE_ATTR}] a[href], button:not([disabled])`,
			),
		).filter(
			(el) =>
				!el.closest(`[${BADGE_ATTR}]`) &&
				!(el.tagName !== 'DIV' && el.closest('[data-no-number]')) &&
				isVisible(el, host),
		);
		const positioned = candidates.map((el, index) => {
			const rect = el.getBoundingClientRect();
			return { el, index, top: rect.top, left: rect.left };
		});
		positioned.sort(
			(a, b) => a.top - b.top || a.left - b.left || a.index - b.index,
		);
		return positioned.slice(0, max).map(({ el }, i) => {
			const msg = el.closest<HTMLElement>(`[${MESSAGE_ATTR}]`);
			const messageId = msg?.getAttribute(MESSAGE_ATTR) ?? undefined;
			const target: NumberTarget = {
				n: i + 1,
				kind: kindOf(el),
				el,
				label: labelOf(el),
			};
			if (messageId !== undefined) target.messageId = messageId;
			return target;
		});
	};

	const draw = (list: NumberTarget[]): void => {
		for (const { el, n } of list) {
			const position = getComputedStyle(el).position;
			if (!touched.has(el) && (position === 'static' || position === '')) {
				touched.set(el, el.style.position);
				el.style.position = 'relative';
			}
			const badge = el.ownerDocument.createElement('span');
			badge.className = 'num-badge';
			badge.setAttribute('aria-hidden', 'true');
			badge.setAttribute(BADGE_ATTR, '');
			badge.style.pointerEvents = 'none';
			badge.textContent = circled(n);
			el.appendChild(badge);
			badges.push(badge);
		}
	};

	const show = (host: HTMLElement): NumberTarget[] => {
		hide();
		root = host;
		targets = collect(host);
		draw(targets);
		return targets.slice();
	};

	return {
		get active() {
			return root !== null;
		},
		show,
		refresh() {
			return root ? show(root) : [];
		},
		get(n: number) {
			return targets.find((t) => t.n === n);
		},
		hide,
	};
};
