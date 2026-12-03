import { toAppLink } from '@/utils/appLinks';
import { managerOpenAppLink, managerOpenExternalUrl } from './api';

export const openChatLink = (event: MouseEvent, href: string): void => {
	const plain =
		event.button === 0 &&
		!event.metaKey &&
		!event.ctrlKey &&
		!event.shiftKey &&
		!event.altKey;
	if (plain && toAppLink(href) !== null) {
		managerOpenAppLink(href).catch(() =>
			managerOpenExternalUrl(href).catch(() => undefined),
		);
		return;
	}
	managerOpenExternalUrl(href).catch(() => undefined);
};
