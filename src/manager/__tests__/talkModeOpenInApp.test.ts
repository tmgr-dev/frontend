import {
	resolveOpenTarget,
	type OpenApps,
	type OpenMessage,
} from '../openInApp';
import {
	PENDING_ACTION_MS,
	sttSettings,
	talkMode,
	type TalkActionHost,
} from '../stt/talkMode';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

const APPS: OpenApps = {
	supported: true,
	browsers: [
		{ id: 'chrome', label: 'Chrome' },
		{ id: 'firefox', label: 'Firefox' },
	],
	editors: [{ id: 'cursor', label: 'Cursor' }],
	finder: true,
};

const LINK_MESSAGE: OpenMessage = {
	id: 'a1',
	body: 'Docs: https://example.com/docs/setup',
	roomLocal: true,
};
const PATH_MESSAGE: OpenMessage = {
	id: 'a2',
	body: 'Changed `/srv/project/src/app.ts` today',
	roomLocal: true,
};

const makeEnv = (
	messages: OpenMessage[],
	apps: OpenApps | null = APPS,
	expandedId: string | null = null,
) => {
	const runOpenTarget = jest.fn(async () => true);
	const host = {
		getRooms: () => [{ key: 'room-1', title: 'Alpha', slug: 'alpha' }],
		getActiveRoomKey: () => 'room-1',
		getDraftText: () => '',
		setDraftText: () => undefined,
		sendDraft: () => undefined,
		selectRoom: () => undefined,
		scrollBy: () => undefined,
		scrollTo: () => undefined,
		expandLast: () => undefined,
		closeModal: () => undefined,
		nextChat: () => undefined,
		nextUnread: () => undefined,
		nextQuestions: () => undefined,
		readAloud: () => undefined,
		showQuestions: () => undefined,
		dropAllQuestions: () => undefined,
		openArtifacts: () => undefined,
		stopAgent: () => undefined,
		resolveOpenTarget: (cmd) =>
			resolveOpenTarget(cmd, { messages, expandedId, apps }),
		runOpenTarget,
	} as TalkActionHost;
	return { host, runOpenTarget };
};

const say = (text: string) => talkMode.processTranscriptForTest(text, 'room-1');

describe('talkMode open-in-app commands', () => {
	beforeEach(() => {
		jest.useFakeTimers();
		talkMode.stop();
		sttSettings.settings.sendMode = 'explicit';
		sttSettings.settings.techNormalize = false;
	});
	afterEach(() => {
		talkMode.stop();
		talkMode.bindHost(null);
		jest.useRealTimers();
	});

	const setup = (...args: Parameters<typeof makeEnv>) => {
		const env = makeEnv(...args);
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		return env;
	};

	it('schedules an open-link with the URL host and runs it only after the cancel window', async () => {
		const env = setup([LINK_MESSAGE]);
		await say('открой последнюю ссылку в хроме');
		expect(talkMode.state.pendingActionKind).toBe('open-in-app');
		expect(talkMode.state.pendingActionTarget).toBe('example.com');
		expect(env.runOpenTarget).not.toHaveBeenCalled();

		jest.advanceTimersByTime(PENDING_ACTION_MS - 200);
		expect(env.runOpenTarget).not.toHaveBeenCalled();

		jest.advanceTimersByTime(300);
		expect(talkMode.state.pendingActionKind).toBeNull();
		expect(env.runOpenTarget).toHaveBeenCalledWith(
			expect.objectContaining({
				kind: 'link',
				value: 'https://example.com/docs/setup',
			}),
			'chrome',
			null,
		);
	});

	it('schedules an open-path with the full path as the label', async () => {
		const env = setup([PATH_MESSAGE]);
		await say('открой папку в Cursor');
		expect(talkMode.state.pendingActionKind).toBe('open-in-app');
		expect(talkMode.state.pendingActionTarget).toBe('/srv/project/src/app.ts');

		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.runOpenTarget).toHaveBeenCalledWith(
			expect.objectContaining({
				kind: 'path',
				value: '/srv/project/src/app.ts',
			}),
			'cursor',
			'folder',
		);
	});

	it('passes finder and the file scope through to the runner', async () => {
		const env = setup([PATH_MESSAGE]);
		await say('покажи последний файл в Finder');
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.runOpenTarget).toHaveBeenCalledWith(
			expect.anything(),
			'finder',
			'file',
		);
	});

	it('cancelling the pending open prevents it', async () => {
		const env = setup([LINK_MESSAGE]);
		await say('открой последнюю ссылку');
		expect(talkMode.state.pendingActionKind).toBe('open-in-app');
		talkMode.cancelPendingAction();
		expect(talkMode.state.pendingActionKind).toBeNull();
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.runOpenTarget).not.toHaveBeenCalled();
	});

	it('a spoken stop cancels the pending open', async () => {
		const env = setup([LINK_MESSAGE]);
		await say('открой последнюю ссылку');
		await say('стоп');
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.runOpenTarget).not.toHaveBeenCalled();
	});

	it('refuses a path from a remote room and schedules nothing', async () => {
		const env = setup([{ ...PATH_MESSAGE, roomLocal: false }]);
		await say('открой папку в Cursor');
		expect(talkMode.state.error).toBe('remote-path');
		expect(talkMode.state.pendingActionKind).toBeNull();
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.runOpenTarget).not.toHaveBeenCalled();
	});

	it('still opens a link from a remote room', async () => {
		const env = setup([{ ...LINK_MESSAGE, roomLocal: false }]);
		await say('открой последнюю ссылку');
		expect(talkMode.state.pendingActionKind).toBe('open-in-app');
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.runOpenTarget).toHaveBeenCalledTimes(1);
	});

	it('reports an app that is not detected and schedules nothing', async () => {
		setup([PATH_MESSAGE], { ...APPS, editors: [] });
		await say('открой папку в Cursor');
		expect(talkMode.state.error).toBe('app-not-found:cursor');
		expect(talkMode.state.pendingActionKind).toBeNull();
	});

	it.each([
		['открой последнюю ссылку в курсоре', 'курсоре'],
		['открой папку в нетскейпе', 'нетскейпе'],
		['open the folder in Netscape', 'Netscape'],
	])(
		'reports an unknown app word in "%s" without running anything',
		async (phrase, word) => {
			const env = setup([LINK_MESSAGE, PATH_MESSAGE]);
			await say(phrase);
			expect(talkMode.state.error).toBe(`app-not-found:${word}`);
			expect(talkMode.state.pendingActionKind).toBeNull();
			jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
			expect(env.runOpenTarget).not.toHaveBeenCalled();
		},
	);

	it('reports no link and no path when the chat has none', async () => {
		setup([{ id: 'a9', body: 'Nothing to open here', roomLocal: true }]);
		await say('открой последнюю ссылку');
		expect(talkMode.state.error).toBe('no-link');
		expect(talkMode.state.pendingActionKind).toBeNull();
		await say('покажи последний файл в Finder');
		expect(talkMode.state.error).toBe('no-path');
		expect(talkMode.state.pendingActionKind).toBeNull();
	});

	it('reports unavailable opening when apps are not supported', async () => {
		setup([LINK_MESSAGE], { ...APPS, supported: false });
		await say('открой последнюю ссылку');
		expect(talkMode.state.error).toBe('open-unavailable');
		expect(talkMode.state.pendingActionKind).toBeNull();
	});

	it('reports a failed open once the window has elapsed', async () => {
		const env = setup([LINK_MESSAGE]);
		env.runOpenTarget.mockResolvedValueOnce(false);
		await say('открой последнюю ссылку');
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		await Promise.resolve();
		expect(talkMode.state.error).toBe('open-failed');
	});

	it('"this" prefers the path in the message open in the reader, else the newest path', async () => {
		const older: OpenMessage = {
			id: 'a3',
			body: 'Also `/srv/project/README.md`',
			roomLocal: true,
		};
		const env = setup([PATH_MESSAGE, older], APPS, 'a2');
		await say('открой это в Cursor');
		expect(talkMode.state.pendingActionTarget).toBe('/srv/project/src/app.ts');
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(env.runOpenTarget).toHaveBeenCalledWith(
			expect.objectContaining({ value: '/srv/project/src/app.ts' }),
			'cursor',
			'this',
		);

		const newest = setup([PATH_MESSAGE, older]);
		await say('открой это в Cursor');
		expect(talkMode.state.pendingActionTarget).toBe('/srv/project/README.md');
		jest.advanceTimersByTime(PENDING_ACTION_MS + 100);
		expect(newest.runOpenTarget).toHaveBeenCalledWith(
			expect.objectContaining({ value: '/srv/project/README.md' }),
			'cursor',
			'this',
		);
	});
});
