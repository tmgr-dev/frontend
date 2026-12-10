const MONTHS = [
	'Jan',
	'Feb',
	'Mar',
	'Apr',
	'May',
	'Jun',
	'Jul',
	'Aug',
	'Sep',
	'Oct',
	'Nov',
	'Dec',
];

export const FLOATING_DATE_HIDE_MS = 1200;

export interface FloatingDateLabels {
	yesterday?: string;
}

export const formatFloatingDate = (
	tsMs: number,
	now: number,
	labels?: FloatingDateLabels,
): string | null => {
	if (!Number.isFinite(tsMs) || tsMs <= 0 || !Number.isFinite(now)) {
		return null;
	}
	const today = new Date(now);
	const startOfToday = new Date(
		today.getFullYear(),
		today.getMonth(),
		today.getDate(),
	).getTime();
	const startOfTomorrow = new Date(
		today.getFullYear(),
		today.getMonth(),
		today.getDate() + 1,
	).getTime();
	if (tsMs >= startOfToday && tsMs < startOfTomorrow) {
		return null;
	}
	const startOfYesterday = new Date(
		today.getFullYear(),
		today.getMonth(),
		today.getDate() - 1,
	).getTime();
	if (tsMs >= startOfYesterday && tsMs < startOfToday) {
		return labels?.yesterday ?? 'Yesterday';
	}
	const at = new Date(tsMs);
	const base = `${MONTHS[at.getMonth()]} ${at.getDate()}`;
	return at.getFullYear() === today.getFullYear()
		? base
		: `${base}, ${at.getFullYear()}`;
};

export interface PositionedMessage {
	bottom: number;
	ts: number;
}

export const findTopVisibleMessageTs = (
	containerTop: number,
	items: readonly PositionedMessage[],
): number | null => {
	if (items.length === 0) return null;
	let lo = 0;
	let hi = items.length;
	while (lo < hi) {
		const mid = (lo + hi) >>> 1;
		if (items[mid].bottom > containerTop) {
			hi = mid;
		} else {
			lo = mid + 1;
		}
	}
	for (let i = lo; i < items.length; i += 1) {
		const ts = items[i].ts;
		if (Number.isFinite(ts) && ts > 0) return ts;
	}
	return null;
};

export const findTopVisibleMessageTsInDom = (
	container: HTMLElement,
): number | null => {
	const els = container.querySelectorAll<HTMLElement>('[data-ts]');
	if (els.length === 0) return null;
	const containerTop = container.getBoundingClientRect().top;
	let lo = 0;
	let hi = els.length;
	while (lo < hi) {
		const mid = (lo + hi) >>> 1;
		if (els[mid].getBoundingClientRect().bottom > containerTop) {
			hi = mid;
		} else {
			lo = mid + 1;
		}
	}
	for (let i = lo; i < els.length; i += 1) {
		const ts = Number(els[i].dataset.ts);
		if (Number.isFinite(ts) && ts > 0) return ts;
	}
	return null;
};
