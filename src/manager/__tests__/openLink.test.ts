import { managerOpenAppLink, managerOpenExternalUrl } from '../api';
import { openChatLink } from '../openLink';

jest.mock('../api', () => ({
	managerOpenAppLink: jest.fn(),
	managerOpenExternalUrl: jest.fn(),
}));

const appLink = managerOpenAppLink as jest.Mock;
const external = managerOpenExternalUrl as jest.Mock;
const TASK = 'https://tmgr.dev/tmgrdev/tasks/11604';

const click = (init: Partial<MouseEvent> = {}) =>
	({
		button: 0,
		metaKey: false,
		ctrlKey: false,
		shiftKey: false,
		altKey: false,
		...init,
	}) as MouseEvent;

beforeEach(() => {
	appLink.mockReset().mockResolvedValue(undefined);
	external.mockReset().mockResolvedValue(undefined);
});

describe('openChatLink', () => {
	it('opens app links inside the app on a plain click', () => {
		openChatLink(click(), TASK);
		expect(appLink).toHaveBeenCalledTimes(1);
		expect(appLink).toHaveBeenCalledWith(TASK);
		expect(external).not.toHaveBeenCalled();
	});

	it.each([
		['meta', { metaKey: true }],
		['ctrl', { ctrlKey: true }],
		['shift', { shiftKey: true }],
		['alt', { altKey: true }],
		['middle', { button: 1 }],
	])('uses the browser for %s click', (_name, init) => {
		openChatLink(click(init), TASK);
		expect(external).toHaveBeenCalledWith(TASK);
		expect(appLink).not.toHaveBeenCalled();
	});

	it('uses the browser for foreign hosts and unknown paths', () => {
		openChatLink(click(), 'https://example.com/a/b');
		openChatLink(click(), 'https://tmgr.dev/docs');
		expect(external).toHaveBeenCalledTimes(2);
		expect(appLink).not.toHaveBeenCalled();
	});

	it('falls back to the browser when the app command rejects', async () => {
		appLink.mockRejectedValue(new Error('x'));
		openChatLink(click(), TASK);
		await new Promise((r) => setTimeout(r, 0));
		expect(external).toHaveBeenCalledWith(TASK);
	});
});
