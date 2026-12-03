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
