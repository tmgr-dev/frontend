jest.mock('@xterm/xterm', () => ({ Terminal: class {} }));
jest.mock('@xterm/xterm/css/xterm.css', () => ({}), { virtual: true });
jest.mock('@xterm/addon-fit', () => ({ FitAddon: class {} }));
jest.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
jest.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));

import { wireTerminal } from '../xterm';

const setup = (tracking: boolean) => {
	let wheel: ((event: unknown) => void) | null = null;
	let onBinary: ((data: string) => void) | null = null;
	const host = {
		addEventListener: (name: string, fn: (event: unknown) => void) => {
			if (name === 'wheel') wheel = fn;
		},
	};
	const term = {
		attachCustomKeyEventHandler: jest.fn(),
		onData: jest.fn(),
		onBinary: (fn: (data: string) => void) => {
			onBinary = fn;
		},
	};
	const controller = {
		handleKey: jest.fn(),
		wheel: jest.fn(),
		onInput: jest.fn(),
		onBinary: jest.fn(),
		mouseTracking: () => tracking,
	};
	wireTerminal(term as never, host as never, controller);
	const event = {
		deltaY: -10,
		preventDefault: jest.fn(),
		stopPropagation: jest.fn(),
	};
	return { controller, event, wheel: wheel!, onBinary: onBinary! };
};

describe('wireTerminal mouse', () => {
	it('scrolls runner scrollback on wheel when the app has no mouse tracking', () => {
		const { controller, event, wheel } = setup(false);
		wheel(event);
		expect(controller.wheel).toHaveBeenCalledWith(-10);
		expect(event.preventDefault).toHaveBeenCalled();
	});

	it('leaves the wheel to xterm when the app tracks the mouse', () => {
		const { controller, event, wheel } = setup(true);
		wheel(event);
		expect(controller.wheel).not.toHaveBeenCalled();
		expect(event.preventDefault).not.toHaveBeenCalled();
		expect(event.stopPropagation).not.toHaveBeenCalled();
	});

	it('forwards xterm binary reports to the controller', () => {
		const { controller, onBinary } = setup(true);
		onBinary('\x1b[M \xe0!');
		expect(controller.onBinary).toHaveBeenCalledWith('\x1b[M \xe0!');
	});
});
