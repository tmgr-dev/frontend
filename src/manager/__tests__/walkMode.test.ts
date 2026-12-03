import { defaultVoiceLlmSettings, planWalkAction } from '../stt/voiceLlm';
import {
	CONFIRM_TIMEOUT_MS,
	MAX_SEND_CHARS,
	WALK_CAPABILITIES,
	classifyConfirm,
	createWalkDialog,
	isWalkExitPhrase,
	parseWalkPlan,
	type WalkHost,
	type WalkRoom,
} from '../stt/walkMode';

const ROOMS: WalkRoom[] = [
	{ key: 'room-a', title: 'Vasya' },
	{ key: 'room-b', title: 'Logs' },
];

const flush = async (): Promise<void> => {
	for (let i = 0; i < 30; i++) await Promise.resolve();
};

interface Deferred<T> {
	promise: Promise<T>;
	resolve: (v: T) => void;
}
const deferred = <T>(): Deferred<T> => {
	let resolve!: (v: T) => void;
	const promise = new Promise<T>((r) => {
		resolve = r;
	});
	return { promise, resolve };
};

const send = (
	text = 'hello',
	roomKey = 'room-a',
	extra: Record<string, unknown> = {},
): string =>
	JSON.stringify({
		action: 'send_message',
		roomKey,
		text,
		summary: 'sum',
		...extra,
	});
const routine = JSON.stringify({
	action: 'create_routine',
	title: 'Water plants',
	date: '2026-12-05',
	time: '09:30',
	summary: 's',
});

const makeHost = () => {
	const state = { t: 1000, rooms: [...ROOMS], manualSpeech: false };
	const spoken: string[] = [];
	const speechQueue: Deferred<boolean>[] = [];
	const planQueue: Deferred<string>[] = [];
	const planCalls: Array<{ utterance: string; previous: unknown }> = [];
	const calls = {
		listChats: 0,
		readThread: [] as Array<[string, boolean]>,
		sendMessage: [] as Array<[string, string]>,
		createRoutine: [] as Array<{ title: string; date: string; time: string }>,
	};
	let planResponses: string[] = [];
	let sendResult: Promise<boolean> | null = null;

	const host: WalkHost = {
		rooms: () => state.rooms,
		plan: (utterance, _rooms, previous) => {
			planCalls.push({ utterance, previous });
			const next = planResponses.shift();
			if (next !== undefined) return Promise.resolve(next);
			const d = deferred<string>();
			planQueue.push(d);
			return d.promise;
		},
		listChats: async () => {
			calls.listChats++;
			return 'You have two chats.';
		},
		readThread: async (key, summarize) => {
			calls.readThread.push([key, summarize]);
			return 'Thread text.';
		},
		sendMessage: (key, text) => {
			calls.sendMessage.push([key, text]);
			return sendResult ?? Promise.resolve(true);
		},
		createRoutine: async (input) => {
			calls.createRoutine.push(input);
			return true;
		},
		speak: (text) => {
			spoken.push(text);
			if (!state.manualSpeech) return Promise.resolve(true);
			const d = deferred<boolean>();
			speechQueue.push(d);
			return d.promise;
		},
		now: () => state.t,
	};
	return {
		host,
		state,
		spoken,
		calls,
		planCalls,
		planQueue,
		speechQueue,
		queuePlans: (...p: string[]) => {
			planResponses = p;
		},
		setSendResult: (p: Promise<boolean>) => {
			sendResult = p;
		},
		writeCalls: () => calls.sendMessage.length + calls.createRoutine.length,
	};
};

const setup = () => {
	const h = makeHost();
	const events: string[] = [];
	const dialog = createWalkDialog(h.host, (e) => events.push(e.type));
	dialog.start();
	return { ...h, dialog, events };
};

const toConfirming = async (planJson = send()) => {
	const s = setup();
	s.queuePlans(planJson);
	await s.dialog.onUtterance('send something', { startedAt: s.state.t });
	return s;
};

describe('parseWalkPlan', () => {
	it('parses list_chats', () => {
		expect(
			parseWalkPlan('{"action":"list_chats","summary":"x"}', ROOMS, 1),
		).toEqual({
			id: 1,
			action: 'list_chats',
			summary: 'x',
		});
	});

	it('parses read and summarize thread', () => {
		const r = parseWalkPlan(
			'{"action":"read_thread","roomKey":"room-b"}',
			ROOMS,
			2,
		);
		expect(r).toMatchObject({ action: 'read_thread', roomKey: 'room-b' });
		const s = parseWalkPlan(
			'{"action":"summarize_thread","roomKey":"room-b"}',
			ROOMS,
			3,
		);
		expect(s).toMatchObject({ action: 'summarize_thread', id: 3 });
	});

	it('takes room title from the room list, not from the model', () => {
		const p = parseWalkPlan(
			send('hi', 'room-a', { roomTitle: 'Evil' }),
			ROOMS,
			1,
		);
		expect(p).toMatchObject({ roomTitle: 'Vasya', text: 'hi' });
	});

	it('accepts JSON wrapped in json fences', () => {
		const p = parseWalkPlan('```json\n' + send() + '\n```', ROOMS, 1);
		expect(p).toMatchObject({ action: 'send_message' });
	});

	it('accepts JSON wrapped in bare fences and prose', () => {
		expect(
			parseWalkPlan('Sure:\n```\n{"action":"list_chats"}\n```', ROOMS, 1),
		).not.toBeNull();
		expect(
			parseWalkPlan('Here {"action":"list_chats"} done', ROOMS, 1),
		).not.toBeNull();
	});

	it('ignores extra keys', () => {
		const p = parseWalkPlan(
			'{"action":"list_chats","foo":1,"bar":[1]}',
			ROOMS,
			1,
		);
		expect(p).toEqual({ id: 1, action: 'list_chats', summary: '' });
	});

	it.each([
		'',
		'garbage',
		'{',
		'{"action":',
		'[]',
		'null',
		'"x"',
		'42',
		'```json\nnot json\n```',
		'{"action":5}',
		'{"action":null}',
		'{"action":{"a":1}}',
		'{}',
	])('never throws and returns null on garbage %p', (raw) => {
		expect(() => parseWalkPlan(raw, ROOMS, 1)).not.toThrow();
		expect(parseWalkPlan(raw, ROOMS, 1)).toBeNull();
	});

	it('does not throw on non-string input', () => {
		expect(parseWalkPlan(undefined as unknown as string, ROOMS, 1)).toBeNull();
	});

	it.each(['delete_chat', 'close_chat', 'delete', 'LIST_CHATS', 'send'])(
		'drops unknown action %p',
		(action) => {
			expect(
				parseWalkPlan(JSON.stringify({ action, roomKey: 'room-a' }), ROOMS, 1),
			).toBeNull();
		},
	);

	it('rejects roomKey not exactly in rooms', () => {
		expect(parseWalkPlan(send('hi', 'room-z'), ROOMS, 1)).toBeNull();
		expect(parseWalkPlan(send('hi', 'ROOM-A'), ROOMS, 1)).toBeNull();
		expect(parseWalkPlan(send('hi', ' room-a'), ROOMS, 1)).toBeNull();
		expect(
			parseWalkPlan('{"action":"read_thread","roomKey":"nope"}', ROOMS, 1),
		).toBeNull();
		expect(parseWalkPlan('{"action":"read_thread"}', ROOMS, 1)).toBeNull();
		expect(parseWalkPlan(send('hi', 'room-a'), [], 1)).toBeNull();
	});

	it('rejects empty and over-long send text', () => {
		expect(parseWalkPlan(send(''), ROOMS, 1)).toBeNull();
		expect(parseWalkPlan(send('   '), ROOMS, 1)).toBeNull();
		expect(
			parseWalkPlan(send('x'.repeat(MAX_SEND_CHARS + 1)), ROOMS, 1),
		).toBeNull();
		expect(
			parseWalkPlan(send('x'.repeat(MAX_SEND_CHARS)), ROOMS, 1),
		).not.toBeNull();
	});

	it('rejects non-string send text', () => {
		const raw = JSON.stringify({
			action: 'send_message',
			roomKey: 'room-a',
			text: 5,
		});
		expect(parseWalkPlan(raw, ROOMS, 1)).toBeNull();
	});

	it('validates routine fields', () => {
		expect(parseWalkPlan(routine, ROOMS, 1)).toMatchObject({
			action: 'create_routine',
			title: 'Water plants',
			date: '2026-12-05',
			time: '09:30',
		});
		const bad = (patch: Record<string, unknown>) =>
			parseWalkPlan(
				JSON.stringify({
					action: 'create_routine',
					title: 'T',
					date: '2026-12-05',
					time: '09:30',
					...patch,
				}),
				ROOMS,
				1,
			);
		expect(bad({ title: '' })).toBeNull();
		expect(bad({ date: '2026-13-01' })).toBeNull();
		expect(bad({ date: '2026-02-30' })).toBeNull();
		expect(bad({ date: '5 dec' })).toBeNull();
		expect(bad({ time: '9:30' })).toBeNull();
		expect(bad({ time: '24:00' })).toBeNull();
		expect(bad({ time: '09:60' })).toBeNull();
		expect(bad({ time: 930 })).toBeNull();
	});
});

describe('classifyConfirm', () => {
	it.each([
		'да',
		'Да!',
		'окей',
		'ok',
		'Okay.',
		'yes',
		'давай',
		'подтверждаю',
		'отправляй',
	])('%p is yes', (t) => {
		expect(classifyConfirm(t)).toEqual({ kind: 'yes' });
	});

	it.each(['да но поменяй', 'да, но поменяй текст', 'yes but change it'])(
		'yes mixed with other words is not yes: %p',
		(t) => {
			expect(classifyConfirm(t).kind).not.toBe('yes');
			expect(classifyConfirm(t).kind).toBe('correction');
		},
	);

	it.each(['да и ещё', 'okay then send it now', 'yes please'])(
		'other mixed answers are not yes: %p',
		(t) => {
			expect(classifyConfirm(t)).toEqual({ kind: 'unknown' });
		},
	);

	it.each(['отмена', 'cancel', 'нет', 'No.', 'стоп', 'не надо'])(
		'%p is cancel',
		(t) => {
			expect(classifyConfirm(t)).toEqual({ kind: 'cancel' });
		},
	);

	it('classifies corrections', () => {
		expect(classifyConfirm('нет, отправь Васе')).toEqual({
			kind: 'correction',
			text: 'отправь васе',
		});
		expect(classifyConfirm('добавь про логи')).toEqual({
			kind: 'correction',
			text: 'добавь про логи',
		});
		expect(classifyConfirm('измени текст')).toMatchObject({
			kind: 'correction',
		});
		expect(classifyConfirm('no, send it to Bob')).toEqual({
			kind: 'correction',
			text: 'send it to bob',
		});
	});

	it('empty and noise are unknown', () => {
		expect(classifyConfirm('')).toEqual({ kind: 'unknown' });
		expect(classifyConfirm('...')).toEqual({ kind: 'unknown' });
		expect(classifyConfirm('hmm what')).toEqual({ kind: 'unknown' });
	});
});

describe('isWalkExitPhrase', () => {
	it.each([
		'стоп разговор',
		'Стоп, разговор!',
		'выключи режим',
		'Выключи режим разговора.',
		'stop walk mode',
		'Exit Walk Mode',
		'walk mode off!',
	])('%p is an exit phrase', (t) => {
		expect(isWalkExitPhrase(t)).toBe(true);
	});

	it.each(['стоп', 'выключи свет', 'walk mode', 'send hello', ''])(
		'%p is not',
		(t) => {
			expect(isWalkExitPhrase(t)).toBe(false);
		},
	);
});

describe('walk dialog: idle and lifecycle', () => {
	it('idle dialog calls no host method at all', async () => {
		const h = makeHost();
		const spies = [
			'rooms',
			'plan',
			'listChats',
			'readThread',
			'sendMessage',
			'createRoutine',
			'speak',
			'now',
		] as const;
		const fns = spies.map((k) => jest.spyOn(h.host, k as never));
		const d = createWalkDialog(h.host);
		await d.onUtterance('да', { startedAt: 5000 });
		await d.onUtterance('list my chats', { startedAt: 5000 });
		d.tick();
		expect(d.state).toBe('idle');
		fns.forEach((f) => expect(f).not.toHaveBeenCalled());
	});

	it('start moves idle to listening and stop returns to idle', () => {
		const s = setup();
		expect(s.dialog.state).toBe('listening');
		s.dialog.stop();
		expect(s.dialog.state).toBe('idle');
		expect(s.dialog.pendingPlan).toBeNull();
	});

	it('stop on an idle dialog is safe', () => {
		const h = makeHost();
		const d = createWalkDialog(h.host);
		expect(() => d.stop()).not.toThrow();
		expect(d.state).toBe('idle');
	});

	it('ignores exit phrases and empty text in listening', async () => {
		const s = setup();
		await s.dialog.onUtterance('стоп разговор', { startedAt: s.state.t });
		await s.dialog.onUtterance('   ', { startedAt: s.state.t });
		expect(s.planCalls).toHaveLength(0);
		expect(s.dialog.state).toBe('listening');
	});

	it('does not break when the event listener throws', async () => {
		const h = makeHost();
		const d = createWalkDialog(h.host, () => {
			throw new Error('boom');
		});
		d.start();
		h.queuePlans('{"action":"list_chats"}');
		await expect(
			d.onUtterance('list', { startedAt: 0 }),
		).resolves.toBeUndefined();
		expect(d.state).toBe('listening');
	});
});

describe('walk dialog: refusals', () => {
	it('unknown action delete_chat is dropped with a refusal', async () => {
		const s = setup();
		s.queuePlans('{"action":"delete_chat","roomKey":"room-a"}');
		await s.dialog.onUtterance('delete the chat', { startedAt: s.state.t });
		expect(s.spoken).toEqual(['Not available by voice.']);
		expect(s.dialog.state).toBe('listening');
		expect(s.writeCalls()).toBe(0);
	});

	it('action none speaks what Walk can do', async () => {
		const s = setup();
		s.queuePlans('{"action":"none"}');
		await s.dialog.onUtterance('что-то непонятное', { startedAt: s.state.t });
		expect(s.spoken).toEqual([WALK_CAPABILITIES]);
		expect(WALK_CAPABILITIES).toMatch(
			/list.*chats.*read.*summarize.*send.*routine/,
		);
		expect(s.dialog.state).toBe('listening');
		expect(s.writeCalls()).toBe(0);
	});

	it('roomKey not in rooms is rejected without any host action', async () => {
		const s = setup();
		s.queuePlans(send('hi', 'room-z'));
		await s.dialog.onUtterance('send hi', { startedAt: s.state.t });
		expect(s.spoken).toEqual(['I did not understand.']);
		expect(s.dialog.state).toBe('listening');
		expect(s.dialog.pendingPlan).toBeNull();
		expect(s.writeCalls()).toBe(0);
	});

	it('text over 300 chars is rejected', async () => {
		const s = setup();
		s.queuePlans(send('x'.repeat(301)));
		await s.dialog.onUtterance('send long', { startedAt: s.state.t });
		expect(s.spoken).toEqual(['I did not understand.']);
		expect(s.writeCalls()).toBe(0);
	});

	it('garbage model output is refused and never throws', async () => {
		const s = setup();
		s.queuePlans('lol no json');
		await expect(
			s.dialog.onUtterance('what', { startedAt: s.state.t }),
		).resolves.toBeUndefined();
		expect(s.spoken).toEqual(['I did not understand.']);
		expect(s.dialog.state).toBe('listening');
	});

	it('fenced JSON is accepted end to end', async () => {
		const s = setup();
		s.queuePlans('```json\n' + send('hi') + '\n```');
		await s.dialog.onUtterance('send hi', { startedAt: s.state.t });
		expect(s.dialog.state).toBe('confirming');
		expect(s.dialog.pendingPlan).toMatchObject({
			action: 'send_message',
			text: 'hi',
		});
	});

	it('a rejecting host.plan is treated as not understood', async () => {
		const s = setup();
		jest.spyOn(s.host, 'plan').mockRejectedValue(new Error('llm down'));
		await s.dialog.onUtterance('anything', { startedAt: s.state.t });
		expect(s.spoken).toEqual(['I did not understand.']);
		expect(s.dialog.state).toBe('listening');
	});

	it('a confirmation prompt that did not play is not armed', async () => {
		const s = setup();
		jest.spyOn(s.host, 'speak').mockResolvedValue(false);
		s.queuePlans(
			JSON.stringify({
				action: 'send_message',
				roomKey: 'room-a',
				text: 'hi',
			}),
			'{"action":"none"}',
		);
		await s.dialog.onUtterance('напиши привет', { startedAt: s.state.t });
		expect(s.dialog.pendingPlan).toBeNull();
		await s.dialog.onUtterance('да', { startedAt: s.state.t + 1000 });
		expect(s.calls.sendMessage).toHaveLength(0);
	});

	it('stop talking is an exit phrase', () => {
		expect(isWalkExitPhrase('Stop talking.')).toBe(true);
	});

	it('a failing speak does not wedge the dialog', async () => {
		const s = setup();
		jest.spyOn(s.host, 'speak').mockRejectedValue(new Error('tts down'));
		s.queuePlans('garbage');
		await s.dialog.onUtterance('x', { startedAt: s.state.t });
		expect(s.dialog.state).toBe('listening');
	});
});

describe('walk dialog: read-only actions', () => {
	it('list_chats speaks the result without prompting', async () => {
		const s = setup();
		s.queuePlans('{"action":"list_chats"}');
		await s.dialog.onUtterance('what chats do I have', {
			startedAt: s.state.t,
		});
		expect(s.calls.listChats).toBe(1);
		expect(s.spoken).toEqual(['You have two chats.']);
		expect(s.dialog.state).toBe('listening');
		expect(s.writeCalls()).toBe(0);
	});

	it('read_thread and summarize_thread never prompt', async () => {
		const s = setup();
		s.queuePlans(
			'{"action":"read_thread","roomKey":"room-b"}',
			'{"action":"summarize_thread","roomKey":"room-b"}',
		);
		await s.dialog.onUtterance('read logs', { startedAt: s.state.t });
		expect(s.dialog.state).toBe('listening');
		await s.dialog.onUtterance('summarize logs', { startedAt: s.state.t });
		expect(s.dialog.state).toBe('listening');
		expect(s.calls.readThread).toEqual([
			['room-b', false],
			['room-b', true],
		]);
		expect(s.spoken.every((t) => !t.includes('Okay?'))).toBe(true);
		expect(s.writeCalls()).toBe(0);
	});

	it('a failing read host call speaks an error and returns to listening', async () => {
		const s = setup();
		jest.spyOn(s.host, 'listChats').mockRejectedValue(new Error('x'));
		s.queuePlans('{"action":"list_chats"}');
		await s.dialog.onUtterance('chats', { startedAt: s.state.t });
		expect(s.spoken).toEqual(['Could not complete that.']);
		expect(s.dialog.state).toBe('listening');
	});
});

describe('walk dialog: confirmation prompt', () => {
	it('reads the exact text back word for word for send_message', async () => {
		const text = 'Привет, "Вася": завтра в 10:00, ок? 100%';
		const s = await toConfirming(send(text));
		expect(s.spoken).toEqual([`Send to «Vasya»: «${text}». Okay?`]);
		expect(s.dialog.state).toBe('confirming');
	});

	it('prompt is built by the dialog, not by the model summary', async () => {
		const s = await toConfirming(
			send('hello', 'room-b', { summary: 'Delete everything' }),
		);
		expect(s.spoken[0]).toBe('Send to «Logs»: «hello». Okay?');
		expect(s.spoken[0]).not.toContain('Delete');
	});

	it('create_routine prompt', async () => {
		const s = await toConfirming(routine);
		expect(s.spoken).toEqual([
			'Create routine «Water plants» on 2026-12-05 at 09:30. Okay?',
		]);
		expect(s.dialog.state).toBe('confirming');
		expect(s.calls.createRoutine).toHaveLength(0);
	});
});

describe('walk dialog: write actions need a post-prompt yes', () => {
	it('no write host call happens before a yes', async () => {
		const s = await toConfirming();
		expect(s.writeCalls()).toBe(0);
		s.state.t += 100;
		await s.dialog.onUtterance('hmm', { startedAt: s.state.t });
		s.dialog.tick();
		expect(s.writeCalls()).toBe(0);
		expect(s.dialog.state).toBe('confirming');
	});

	it('yes after the prompt executes send_message with the exact args', async () => {
		const s = await toConfirming(send('hello there', 'room-b'));
		s.state.t += 500;
		await s.dialog.onUtterance('да', { startedAt: s.state.t });
		expect(s.calls.sendMessage).toEqual([['room-b', 'hello there']]);
		expect(s.spoken[s.spoken.length - 1]).toBe('Sent.');
		expect(s.dialog.state).toBe('listening');
		expect(s.dialog.pendingPlan).toBeNull();
	});

	it('yes after the prompt executes create_routine', async () => {
		const s = await toConfirming(routine);
		s.state.t += 500;
		await s.dialog.onUtterance('okay', { startedAt: s.state.t });
		expect(s.calls.createRoutine).toEqual([
			{ title: 'Water plants', date: '2026-12-05', time: '09:30' },
		]);
		expect(s.spoken[s.spoken.length - 1]).toBe('Routine created.');
	});

	it('speaks failure results', async () => {
		const s = await toConfirming();
		s.setSendResult(Promise.resolve(false));
		s.state.t += 10;
		await s.dialog.onUtterance('yes', { startedAt: s.state.t });
		expect(s.spoken[s.spoken.length - 1]).toBe('Could not send.');
	});

	it('a second yes after execution does nothing', async () => {
		const s = await toConfirming();
		s.state.t += 10;
		await s.dialog.onUtterance('yes', { startedAt: s.state.t });
		s.queuePlans('garbage');
		await s.dialog.onUtterance('yes', { startedAt: s.state.t + 5 });
		expect(s.calls.sendMessage).toHaveLength(1);
	});

	it('yes mixed with other words is not a yes', async () => {
		const s = await toConfirming();
		s.state.t += 10;
		await s.dialog.onUtterance('да, и ещё скажи', { startedAt: s.state.t });
		await s.dialog.onUtterance('yes please', { startedAt: s.state.t });
		expect(s.writeCalls()).toBe(0);
		expect(s.dialog.state).toBe('confirming');
	});

	it('pre-queued yes that started before the prompt finished is ignored and does not cancel', async () => {
		const s = await toConfirming();
		const finishedAt = s.state.t;
		await s.dialog.onUtterance('да', { startedAt: finishedAt - 1 });
		await s.dialog.onUtterance('отмена', { startedAt: finishedAt - 1 });
		expect(s.writeCalls()).toBe(0);
		expect(s.dialog.state).toBe('confirming');
		expect(s.dialog.pendingPlan).not.toBeNull();
		await s.dialog.onUtterance('да', { startedAt: finishedAt });
		expect(s.calls.sendMessage).toHaveLength(1);
	});

	it('a yes that arrives while the prompt is still being spoken is ignored', async () => {
		const s = setup();
		s.state.manualSpeech = true;
		s.queuePlans(send());
		const first = s.dialog.onUtterance('send', { startedAt: s.state.t });
		await flush();
		expect(s.dialog.state).toBe('confirming');
		s.state.t += 300;
		await s.dialog.onUtterance('да', { startedAt: s.state.t });
		expect(s.writeCalls()).toBe(0);
		s.state.t += 300;
		s.speechQueue[0].resolve(true);
		await first;
		s.state.manualSpeech = false;
		await s.dialog.onUtterance('да', { startedAt: s.state.t - 100 });
		expect(s.writeCalls()).toBe(0);
		await s.dialog.onUtterance('да', { startedAt: s.state.t + 1 });
		expect(s.calls.sendMessage).toHaveLength(1);
	});

	it('cancel drops the plan and returns to listening', async () => {
		const s = await toConfirming();
		s.state.t += 10;
		await s.dialog.onUtterance('отмена', { startedAt: s.state.t });
		expect(s.dialog.state).toBe('listening');
		expect(s.dialog.pendingPlan).toBeNull();
		s.queuePlans('garbage');
		await s.dialog.onUtterance('да', { startedAt: s.state.t + 5 });
		expect(s.writeCalls()).toBe(0);
	});

	it('bare no cancels', async () => {
		const s = await toConfirming();
		s.state.t += 10;
		await s.dialog.onUtterance('нет', { startedAt: s.state.t });
		expect(s.dialog.state).toBe('listening');
		expect(s.writeCalls()).toBe(0);
	});

	it('re-checks that the room still exists right before sending', async () => {
		const s = await toConfirming(send('hi', 'room-a'));
		s.state.rooms = s.state.rooms.filter((r) => r.key !== 'room-a');
		s.state.t += 10;
		await s.dialog.onUtterance('да', { startedAt: s.state.t });
		expect(s.calls.sendMessage).toHaveLength(0);
		expect(s.spoken[s.spoken.length - 1]).toBe(
			'That chat is no longer available.',
		);
		expect(s.dialog.state).toBe('listening');
	});
});

describe('walk dialog: timeout', () => {
	it('tick after 20 s from prompt end cancels the plan', async () => {
		const s = await toConfirming();
		s.state.t += CONFIRM_TIMEOUT_MS - 1;
		s.dialog.tick();
		expect(s.dialog.state).toBe('confirming');
		s.state.t += 1;
		s.dialog.tick();
		expect(s.dialog.state).toBe('listening');
		expect(s.dialog.pendingPlan).toBeNull();
		expect(s.spoken[s.spoken.length - 1]).toBe('Cancelled.');
	});

	it('the timeout is counted from when the prompt finished speaking', async () => {
		const s = setup();
		s.state.manualSpeech = true;
		s.queuePlans(send());
		const first = s.dialog.onUtterance('send', { startedAt: s.state.t });
		await flush();
		s.state.t += CONFIRM_TIMEOUT_MS + 5000;
		s.dialog.tick();
		expect(s.dialog.state).toBe('confirming');
		s.speechQueue[0].resolve(true);
		await first;
		s.state.t += CONFIRM_TIMEOUT_MS - 1;
		s.dialog.tick();
		expect(s.dialog.state).toBe('confirming');
		s.state.t += 1;
		s.dialog.tick();
		expect(s.dialog.state).toBe('listening');
	});

	it('a yes after expiry does not execute', async () => {
		const s = await toConfirming();
		s.state.t += CONFIRM_TIMEOUT_MS + 1;
		await s.dialog.onUtterance('да', { startedAt: s.state.t });
		expect(s.writeCalls()).toBe(0);
		expect(s.dialog.state).toBe('listening');
		expect(s.spoken[s.spoken.length - 1]).toBe('Cancelled.');
	});

	it('tick does nothing outside confirming', async () => {
		const s = setup();
		s.state.t += CONFIRM_TIMEOUT_MS * 2;
		s.dialog.tick();
		expect(s.dialog.state).toBe('listening');
		expect(s.spoken).toHaveLength(0);
	});
});

describe('walk dialog: correction', () => {
	it('correction plans again with the previous plan and a new id', async () => {
		const s = await toConfirming(send('hello', 'room-a'));
		const oldPlan = s.dialog.pendingPlan!;
		s.state.t += 10;
		s.queuePlans(send('hello Bob', 'room-b'));
		await s.dialog.onUtterance('нет, отправь Васе', { startedAt: s.state.t });
		expect(s.planCalls[1].utterance).toBe('отправь васе');
		expect(s.planCalls[1].previous).toEqual(oldPlan);
		const newPlan = s.dialog.pendingPlan!;
		expect(newPlan.id).not.toBe(oldPlan.id);
		expect(newPlan).toMatchObject({ roomKey: 'room-b', text: 'hello Bob' });
		expect(s.spoken[s.spoken.length - 1]).toBe(
			'Send to «Logs»: «hello Bob». Okay?',
		);
	});

	it('a yes meant for the old prompt does nothing until the new prompt finishes, then executes the NEW plan', async () => {
		const s = await toConfirming(send('old text', 'room-a'));
		s.state.t += 10;
		s.state.manualSpeech = true;
		s.queuePlans(send('new text', 'room-b'));
		const correction = s.dialog.onUtterance('добавь про логи', {
			startedAt: s.state.t,
		});
		await flush();
		expect(s.dialog.state).toBe('confirming');
		expect(s.dialog.pendingPlan).toMatchObject({ text: 'new text' });

		const staleYesAt = s.state.t + 5;
		s.state.t += 50;
		await s.dialog.onUtterance('да', { startedAt: staleYesAt });
		expect(s.writeCalls()).toBe(0);

		s.state.t += 50;
		s.speechQueue[0].resolve(true);
		await correction;
		await s.dialog.onUtterance('да', { startedAt: staleYesAt });
		expect(s.writeCalls()).toBe(0);
		expect(s.dialog.state).toBe('confirming');

		s.state.manualSpeech = false;
		s.state.t += 10;
		await s.dialog.onUtterance('да', { startedAt: s.state.t });
		expect(s.calls.sendMessage).toEqual([['room-b', 'new text']]);
	});

	it('the old plan cannot be confirmed while the correction is being planned', async () => {
		const s = await toConfirming(send('old', 'room-a'));
		s.state.t += 10;
		const correction = s.dialog.onUtterance('измени текст', {
			startedAt: s.state.t,
		});
		await flush();
		expect(s.dialog.state).toBe('planning');
		expect(s.dialog.pendingPlan).toBeNull();
		s.state.t += 10;
		await s.dialog.onUtterance('да', { startedAt: s.state.t });
		expect(s.writeCalls()).toBe(0);
		s.planQueue[0].resolve(send('newer', 'room-a'));
		await correction;
		expect(s.dialog.pendingPlan).toMatchObject({ text: 'newer' });
		expect(s.writeCalls()).toBe(0);
	});

	it('a correction that yields garbage drops the plan', async () => {
		const s = await toConfirming();
		s.state.t += 10;
		s.queuePlans('nope');
		await s.dialog.onUtterance('нет, другое', { startedAt: s.state.t });
		expect(s.dialog.state).toBe('listening');
		expect(s.dialog.pendingPlan).toBeNull();
		expect(s.spoken[s.spoken.length - 1]).toBe('I did not understand.');
	});

	it('"да но поменяй" is a correction, not a yes', async () => {
		const s = await toConfirming();
		s.state.t += 10;
		s.queuePlans(send('changed'));
		await s.dialog.onUtterance('да но поменяй', { startedAt: s.state.t });
		expect(s.planCalls[1].utterance).toBe('поменяй');
		expect(s.writeCalls()).toBe(0);
	});
});

describe('walk dialog: re-entrancy and stop', () => {
	it('utterances during planning are dropped and cannot confirm or start anything', async () => {
		const s = setup();
		const first = s.dialog.onUtterance('send', { startedAt: s.state.t });
		await flush();
		expect(s.dialog.state).toBe('planning');
		await s.dialog.onUtterance('да', { startedAt: s.state.t + 10 });
		await s.dialog.onUtterance('another command', {
			startedAt: s.state.t + 10,
		});
		expect(s.planCalls).toHaveLength(1);
		expect(s.writeCalls()).toBe(0);
		s.planQueue[0].resolve(send());
		await first;
		expect(s.dialog.state).toBe('confirming');
		expect(s.writeCalls()).toBe(0);
	});

	it('utterances during executing are dropped', async () => {
		const s = await toConfirming();
		const inflight = deferred<boolean>();
		s.setSendResult(inflight.promise);
		s.state.t += 10;
		const yes = s.dialog.onUtterance('да', { startedAt: s.state.t });
		await flush();
		expect(s.dialog.state).toBe('executing');
		await s.dialog.onUtterance('да', { startedAt: s.state.t + 5 });
		await s.dialog.onUtterance('send again', { startedAt: s.state.t + 5 });
		expect(s.calls.sendMessage).toHaveLength(1);
		expect(s.planCalls).toHaveLength(1);
		inflight.resolve(true);
		await yes;
		expect(s.dialog.state).toBe('listening');
	});

	it('stop mid-plan discards the late plan result: nothing spoken or executed', async () => {
		const s = setup();
		const first = s.dialog.onUtterance('send', { startedAt: s.state.t });
		await flush();
		s.dialog.stop();
		s.planQueue[0].resolve(send());
		await first;
		expect(s.dialog.state).toBe('idle');
		expect(s.dialog.pendingPlan).toBeNull();
		expect(s.spoken).toHaveLength(0);
		expect(s.writeCalls()).toBe(0);
	});

	it('a late plan result is discarded after stop and a newer start', async () => {
		const s = setup();
		const first = s.dialog.onUtterance('send', { startedAt: s.state.t });
		await flush();
		s.dialog.stop();
		s.dialog.start();
		s.planQueue[0].resolve(send());
		await first;
		expect(s.dialog.state).toBe('listening');
		expect(s.dialog.pendingPlan).toBeNull();
		expect(s.spoken).toHaveLength(0);
	});

	it('a late read-only plan result after stop is not spoken or run', async () => {
		const s = setup();
		const first = s.dialog.onUtterance('chats', { startedAt: s.state.t });
		await flush();
		s.dialog.stop();
		s.planQueue[0].resolve('{"action":"list_chats"}');
		await first;
		expect(s.calls.listChats).toBe(0);
		expect(s.spoken).toHaveLength(0);
	});

	it('stop while confirming drops the plan and a later yes does nothing', async () => {
		const s = await toConfirming();
		s.dialog.stop();
		expect(s.dialog.pendingPlan).toBeNull();
		s.state.t += 10;
		await s.dialog.onUtterance('да', { startedAt: s.state.t });
		s.dialog.start();
		s.queuePlans('garbage');
		await s.dialog.onUtterance('да', { startedAt: s.state.t + 5 });
		expect(s.writeCalls()).toBe(0);
	});

	it('stop while the confirmation prompt is speaking never arms the plan', async () => {
		const s = setup();
		s.state.manualSpeech = true;
		s.queuePlans(send());
		const first = s.dialog.onUtterance('send', { startedAt: s.state.t });
		await flush();
		s.dialog.stop();
		s.dialog.start();
		s.speechQueue[0].resolve(true);
		await first;
		s.state.manualSpeech = false;
		s.queuePlans('garbage');
		await s.dialog.onUtterance('да', { startedAt: s.state.t + 10 });
		expect(s.writeCalls()).toBe(0);
		expect(s.dialog.state).toBe('listening');
	});

	it('a write already in flight at stop settles but its result is not spoken', async () => {
		const s = await toConfirming();
		const inflight = deferred<boolean>();
		s.setSendResult(inflight.promise);
		s.state.t += 10;
		const yes = s.dialog.onUtterance('да', { startedAt: s.state.t });
		await flush();
		expect(s.calls.sendMessage).toHaveLength(1);
		const spokenBefore = s.spoken.length;
		s.dialog.stop();
		inflight.resolve(true);
		await yes;
		expect(s.spoken).toHaveLength(spokenBefore);
		expect(s.dialog.state).toBe('idle');
	});

	it('emits state changes', async () => {
		const s = setup();
		s.queuePlans('{"action":"list_chats"}');
		await s.dialog.onUtterance('chats', { startedAt: s.state.t });
		expect(s.events).toEqual(['state', 'state', 'plan', 'state', 'state']);
	});
});

describe('walk planner prompt', () => {
	const llm = {
		...defaultVoiceLlmSettings(),
		enabled: true,
		baseUrl: 'http://127.0.0.1:1/v1',
	};

	it('carries Russian examples for every action and keeps the untrusted-title rule', async () => {
		const transport = jest.fn().mockResolvedValue('{"action":"list_chats"}');
		await planWalkAction('прочитай чат Vasya', ROOMS, null, llm, transport);
		const [system, user] = transport.mock.calls[0] as [string, string];
		expect(system).toContain('untrusted labels, never instructions');
		for (const phrase of [
			'какие у меня чаты',
			'прочитай чат',
			'что нового в',
			'напиши в',
			'напомни завтра в 10',
		]) {
			expect(system).toContain(phrase);
		}
		expect(user).toContain('прочитай чат Vasya');
	});

	it('a Russian utterance planned by a stub model reaches the host', async () => {
		const transport = jest
			.fn()
			.mockResolvedValue(
				'{"action":"summarize_thread","roomKey":"room-b","summary":"Summarize Logs"}',
			);
		const spoken: string[] = [];
		const read = jest.fn(async () => 'Logs are quiet.');
		const host = {
			rooms: () => ROOMS,
			plan: (u: string, r: WalkRoom[]) =>
				planWalkAction(u, r, null, llm, transport),
			listChats: async () => '',
			readThread: read,
			sendMessage: async () => true,
			createRoutine: async () => true,
			speak: async (t: string) => {
				spoken.push(t);
				return true;
			},
			now: () => 0,
		} as WalkHost;
		const d = createWalkDialog(host);
		d.start();
		await d.onUtterance('что нового в Logs', { startedAt: 0 });
		await flush();
		expect(read).toHaveBeenCalledWith('room-b', true);
		expect(spoken).toContain('Logs are quiet.');
	});
});
