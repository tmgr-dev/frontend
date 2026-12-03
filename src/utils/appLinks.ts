import { buildOpenUrl, OPEN_PATH } from './openDesktopLink';
import { parseTaskLink, WEB_ORIGIN } from './taskLinks';

export const toAppLink = (href: string): string | null => {
	const trimmed = (href || '').trim();
	let url: URL;
	try {
		url = new URL(trimmed);
	} catch {
		return null;
	}
	if (url.origin !== WEB_ORIGIN || url.port || url.username || url.password)
		return null;
	if (parseTaskLink(trimmed)) return trimmed;
	const path = url.pathname.replace(/\/$/, '');
	return OPEN_PATH.test(path) ? buildOpenUrl(path) : null;
};

export const deadlineGuard =
	(deadline: number | null | undefined, now: () => number = Date.now) =>
	<A extends unknown[], R>(fn: (...args: A) => R) =>
	(...args: A): R => {
		if (typeof deadline === 'number' && now() > deadline) {
			throw new Error('link open timed out');
		}
		return fn(...args);
	};
