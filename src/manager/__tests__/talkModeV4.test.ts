import { sttSettings, talkMode, type TalkActionHost } from '../stt/talkMode';
import { talkV4 } from '../stt/talkV4Settings';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

const MESSAGES = [
	{ id: 'm1', body: 'Старое сообщение про базу' },
	{
		id: 'm2',
		body: 'Вот код:\n```sh\nnpm test\n```\nи ещё\n```sh\nnpm run lint\n```',
	},
	{ id: 'm3', body: '**Готово**, деплой на `прод` завершён' },
];

const makeHost = () => {
	let draft = '';
	const copied: string[] = [];
	const replies: string[] = [];
	const host = {
		getRooms: () => [{ key: 'room-1', title: 'Alpha', slug: 'alpha' }],
		getActiveRoomKey: () => 'room-1',
		getDraftText: () => draft,
		setDraftText: (t: string) => {
			draft = t;
		},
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
		getCopyCandidates: () => MESSAGES,
		copyToClipboard: (text: string) => {
			copied.push(text);
			return true;
		},
		replyToFragment: (q: string) => {
			replies.push(q);
			return q.includes('базу');
		},
	} as TalkActionHost;
	return { host, copied, replies, getDraft: () => draft };
};

describe('talkMode v4 text commands', () => {
	beforeEach(() => {
		jest.useFakeTimers();
		talkMode.stop();
		sttSettings.settings.sendMode = 'explicit';
		sttSettings.settings.techNormalize = false;
		talkV4.update({
			selfCorrection: true,
			smartFormat: true,
			dictionary: '',
		});
	});
	afterEach(() => {
		talkMode.stop();
		talkMode.bindHost(null);
		jest.useRealTimers();
	});

	const setup = () => {
		const env = makeHost();
		talkMode.bindHost(env.host);
		talkMode.state.active = true;
		return env;
	};
	const say = (text: string) =>
		talkMode.processTranscriptForTest(text, 'room-1');

	it('applies self-correction inside one utterance', async () => {
		const env = setup();
		await say('задеплой на стейдж, ой нет, на прод');
		expect(env.getDraft()).toBe('задеплой на прод');
	});

	it('applies self-correction across utterances', async () => {
		const env = setup();
		await say('задеплой на стейдж');
		await say('ой нет, на прод');
		expect(env.getDraft()).toBe('задеплой на прод');
	});

	it('leaves the correction off when disabled', async () => {
		const env = setup();
		talkV4.update({ selfCorrection: false });
		await say('задеплой на стейдж, ой нет, на прод');
		expect(env.getDraft()).toContain('ой нет');
	});

	it('formats spoken lists and applies the dictionary', async () => {
		const env = setup();
		talkV4.update({ dictionary: 'кубер => Kubernetes' });
		await say(
			'Нужно: первое, поправить кубер, второе, задеплоить, третье, релиз',
		);
		expect(env.getDraft()).toBe(
			'Нужно:\n1. поправить Kubernetes\n2. задеплоить\n3. релиз',
		);
	});

	it('inserts a newline only into a non-empty draft', async () => {
		const env = setup();
		await say('новая строка');
		expect(env.getDraft()).toBe('');
		await say('первая часть');
		await say('новая строка');
		await say('вторая часть');
		expect(env.getDraft()).toBe('первая часть\nвторая часть');
	});

	it('moves the voice caret to the start and back to the end', async () => {
		const env = setup();
		await say('мир');
		await say('в начало текста');
		await say('привет');
		expect(env.getDraft()).toBe('привет мир');
		await say('в конец текста');
		await say('друг');
		expect(env.getDraft()).toBe('привет мир друг');
	});

	it('drops a stale voice caret when the draft was edited elsewhere', async () => {
		const env = setup();
		await say('мир');
		await say('в начало текста');
		env.host.setDraftText('мир!');
		await say('привет');
		expect(env.getDraft()).toBe('мир! привет');
	});

	it('inserts after a word and reports a missing word', async () => {
		const env = setup();
		await say('задеплой на прод сегодня');
		await say('после слова прод вставь срочно');
		expect(env.getDraft()).toBe('задеплой на прод срочно сегодня');
		await say('после слова нету вставь x');
		expect(talkMode.state.error).toBe('word-not-found:нету');
	});

	it('copies messages and code blocks with a notice', async () => {
		const env = setup();
		await say('скопируй последнее сообщение как обычный текст');
		expect(env.copied.pop()).toBe('Готово, деплой на прод завершён');
		expect(talkMode.state.notice).toBe('copied');
		await say('скопируй предпоследнее сообщение');
		expect(env.copied.pop()).toBe(MESSAGES[1].body);
		await say('скопируй код');
		expect(env.copied.pop()).toBe('npm run lint');
		await say('скопируй первый сниппет');
		expect(env.copied.pop()).toBe('npm test');
		jest.advanceTimersByTime(3000);
		expect(talkMode.state.notice).toBe('');
	});

	it('replies to a message by fragment and reports a miss', async () => {
		const env = setup();
		await say('сделай реплай на сообщение про базу');
		expect(env.replies).toEqual(['базу']);
		expect(talkMode.state.error).toBeNull();
		await say('сделай реплай на сообщение про погоду');
		expect(talkMode.state.error).toBe('reply-not-found:погоду');
	});
});
