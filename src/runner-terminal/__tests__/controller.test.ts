import { createController, scrollIndicatorText } from '../controller';

const setup = () => {
	const writes: { data: string; done: () => void }[] = [];
	const term = {
		write: jest.fn((data: string, done?: () => void) => {
			writes.push({ data, done: done ?? (() => {}) });
		}),
		rows: 30,
	};
	const api = {
		ack: jest.fn().mockResolvedValue(undefined),
		input: jest.fn().mockResolvedValue(undefined),
		scroll: jest.fn().mockResolvedValue(undefined),
		detach: jest.fn().mockResolvedValue(undefined),
		openLink: jest.fn().mockResolvedValue(undefined),
	};
	const view = {
		setHeader: jest.fn(),
		setScrollText: jest.fn(),
		setNotice: jest.fn(),
		showClosed: jest.fn(),
		hideClosed: jest.fn(),
		closeWindow: jest.fn(),
	};
	const controller = createController({ term, api, view });
	return { term, api, view, controller, writes };
};

describe('terminal controller', () => {
	it('acks a data frame only after the write completed', () => {
		const { controller, api, writes } = setup();
		controller.handleFrame({ type: 'data', seq: 3, data: '\x1b[Hhi' });
		expect(writes[0].data).toBe('\x1b[Hhi');
		expect(api.ack).not.toHaveBeenCalled();
		writes[0].done();
		expect(api.ack).toHaveBeenCalledWith(3);
	});

	it('shows the state label and highlights Needs input', () => {
		const { controller, view } = setup();
		controller.handleFrame({
			type: 'state',
			state: { kind: 'blocked', sinceMs: 1, detail: 'Allow edit?' },
		});
		expect(view.setHeader).toHaveBeenLastCalledWith({
			label: 'Needs input',
			tone: 'attention',
			highlight: true,
			detail: 'Allow edit?',
		});
		controller.handleFrame({
			type: 'state',
			state: { kind: 'working', sinceMs: 2, detail: null },
		});
		expect(view.setHeader).toHaveBeenLastCalledWith(
			expect.objectContaining({ highlight: false, detail: null }),
		);
	});

	it('shows a scroll indicator only while scrolled back', () => {
		const { controller, view } = setup();
		controller.handleFrame({ type: 'scroll', offset: 12, max: 100 });
		expect(view.setScrollText).toHaveBeenLastCalledWith(
			'Scrolled back 12 lines — press End to return',
		);
		controller.handleFrame({ type: 'scroll', offset: 0, max: 100 });
		expect(view.setScrollText).toHaveBeenLastCalledWith(null);
		expect(scrollIndicatorText(1)).toBe(
			'Scrolled back 1 line — press End to return',
		);
	});

	it('shows the closed overlay and ignores input afterwards', () => {
		const { controller, view, api } = setup();
		controller.handleFrame({ type: 'closed', reason: 'runner stopped' });
		expect(view.showClosed).toHaveBeenCalledWith('runner stopped');
		controller.onInput('x');
		expect(api.input).not.toHaveBeenCalled();
		controller.reopened();
		expect(view.hideClosed).toHaveBeenCalled();
		controller.onInput('x');
		expect(api.input).toHaveBeenCalledWith('x');
	});

	it('shows a readable notice when input fails, silent on cancel', async () => {
		const { controller, view, api } = setup();
		api.input.mockRejectedValueOnce('busy');
		controller.onInput('x');
		await Promise.resolve();
		await Promise.resolve();
		expect(view.setNotice).toHaveBeenLastCalledWith(
			'The agent is busy, try again in a moment.',
		);
		api.input.mockRejectedValueOnce('cancelled');
		view.setNotice.mockClear();
		controller.onInput('y');
		await Promise.resolve();
		await Promise.resolve();
		expect(view.setNotice).not.toHaveBeenCalled();
		controller.onInput('z');
		await Promise.resolve();
		await Promise.resolve();
		expect(view.setNotice).toHaveBeenLastCalledWith(null);
	});

	it('scrolls with the wheel, clamped to the known range', () => {
		const { controller, api } = setup();
		controller.handleFrame({ type: 'scroll', offset: 0, max: 5 });
		controller.wheel(-100);
		expect(api.scroll).toHaveBeenLastCalledWith(3);
		controller.handleFrame({ type: 'scroll', offset: 3, max: 5 });
		controller.wheel(-100);
		expect(api.scroll).toHaveBeenLastCalledWith(5);
		controller.handleFrame({ type: 'scroll', offset: 5, max: 5 });
		controller.wheel(100);
		expect(api.scroll).toHaveBeenLastCalledWith(2);
	});

	it('handles Shift+PageUp/PageDown and End, passing other keys through', () => {
		const { controller, api } = setup();
		controller.handleFrame({ type: 'scroll', offset: 0, max: 200 });
		expect(controller.handleKey({ key: 'PageUp', shiftKey: true })).toBe(true);
		expect(api.scroll).toHaveBeenLastCalledWith(29);
		controller.handleFrame({ type: 'scroll', offset: 29, max: 200 });
		expect(controller.handleKey({ key: 'PageDown', shiftKey: true })).toBe(
			true,
		);
		expect(api.scroll).toHaveBeenLastCalledWith(0);
		controller.handleFrame({ type: 'scroll', offset: 10, max: 200 });
		expect(controller.handleKey({ key: 'End', shiftKey: false })).toBe(true);
		expect(api.scroll).toHaveBeenLastCalledWith(0);
		expect(controller.handleKey({ key: 'PageUp', shiftKey: false })).toBe(
			false,
		);
		expect(controller.handleKey({ key: 'a', shiftKey: true })).toBe(false);
	});

	it('End does not swallow the key when already at the bottom', () => {
		const { controller } = setup();
		expect(controller.handleKey({ key: 'End', shiftKey: false })).toBe(false);
	});

	it('detach tells the host and closes the window', async () => {
		const { controller, api, view } = setup();
		await controller.detach();
		expect(api.detach).toHaveBeenCalled();
		expect(view.closeWindow).toHaveBeenCalled();
	});

	it('opens links only through the host', () => {
		const { controller, api } = setup();
		controller.openLink('https://example.com');
		expect(api.openLink).toHaveBeenCalledWith('https://example.com');
	});

	it('batches and serializes rapid keystrokes in FIFO order without wedging on error', async () => {
		const { controller, api, view } = setup();
		const sent: string[] = [];
		const resolvers: Array<(ok?: boolean) => void> = [];
		api.input.mockImplementation(
			(data: string) =>
				new Promise<void>((resolve, reject) => {
					sent.push(data);
					resolvers.push((ok = true) =>
						ok ? resolve() : reject(new Error('input failed')),
					);
				}),
		);

		controller.onInput('a');
		controller.onInput('b');
		controller.onInput('c');
		expect(sent).toEqual(['a']);

		resolvers.shift()!(false);
		await Promise.resolve();
		await Promise.resolve();
		await Promise.resolve();
		expect(view.setNotice).toHaveBeenCalled();
		expect(sent).toEqual(['a', 'bc']);

		resolvers.shift()!(true);
		await Promise.resolve();
		await Promise.resolve();
		await Promise.resolve();
		expect(view.setNotice).toHaveBeenLastCalledWith(null);

		controller.onInput('d');
		controller.onInput('e');
		controller.handleFrame({ type: 'closed', reason: 'done' });
		resolvers.shift()!(true);
		await Promise.resolve();
		await Promise.resolve();
		await Promise.resolve();
		expect(sent).toEqual(['a', 'bc', 'd']);
	});

	it('sends binary input as a separate binary chunk, in order', async () => {
		const { controller, api } = setup();
		controller.onInput('a');
		controller.onBinary('\x1b[M \xe0\xe0');
		controller.onBinary('\x1b[M!!!');
		controller.onInput('b');
		for (let i = 0; i < 8; i++) await Promise.resolve();
		expect(api.input.mock.calls).toEqual([
			['a'],
			['\x1b[M \xe0\xe0\x1b[M!!!', true],
			['b'],
		]);
	});

	it('reports mouse tracking from the terminal modes', () => {
		const { controller, term } = setup();
		expect(controller.mouseTracking()).toBe(false);
		(term as { modes?: { mouseTrackingMode: string } }).modes = {
			mouseTrackingMode: 'none',
		};
		expect(controller.mouseTracking()).toBe(false);
		(term as { modes?: { mouseTrackingMode: string } }).modes = {
			mouseTrackingMode: 'x10',
		};
		expect(controller.mouseTracking()).toBe(false);
		(term as { modes?: { mouseTrackingMode: string } }).modes = {
			mouseTrackingMode: 'vt200',
		};
		expect(controller.mouseTracking()).toBe(true);
	});

	it('does not scroll back via wheel or Shift+PageUp while in alternate screen', () => {
		const { controller, api, term } = setup();
		controller.handleFrame({ type: 'scroll', offset: 0, max: 100 });
		(term as { buffer?: { active: { type?: string } } }).buffer = {
			active: { type: 'alternate' },
		};
		controller.wheel(-100);
		expect(api.scroll).not.toHaveBeenCalled();
		expect(controller.handleKey({ key: 'PageUp', shiftKey: true })).toBe(true);
		expect(api.scroll).not.toHaveBeenCalled();

		// End still returns to bottom if already scrolled before entering alt screen
		controller.handleFrame({ type: 'scroll', offset: 10, max: 100 });
		expect(controller.handleKey({ key: 'End', shiftKey: false })).toBe(true);
		expect(api.scroll).toHaveBeenLastCalledWith(0);
	});
});
