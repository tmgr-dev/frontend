export type WalkAction =
	| 'list_chats'
	| 'read_thread'
	| 'summarize_thread'
	| 'send_message'
	| 'create_routine';

export type WalkPlan =
	| { id: number; action: 'list_chats'; summary: string }
	| {
			id: number;
			action: 'read_thread' | 'summarize_thread';
			roomKey: string;
			summary: string;
	  }
	| {
			id: number;
			action: 'send_message';
			roomKey: string;
			roomTitle: string;
			text: string;
			summary: string;
	  }
	| {
			id: number;
			action: 'create_routine';
			title: string;
			date: string;
			time: string;
			summary: string;
	  };

export type WalkState =
	'idle' | 'listening' | 'planning' | 'confirming' | 'executing';

export interface WalkRoom {
	key: string;
	title: string;
}

export interface WalkHost {
	rooms(): WalkRoom[];
	plan(
		utterance: string,
		rooms: WalkRoom[],
		previous: WalkPlan | null,
	): Promise<string>;
	listChats(): Promise<string>;
	readThread(roomKey: string, summarize: boolean): Promise<string>;
	sendMessage(roomKey: string, text: string): Promise<boolean>;
	createRoutine(input: {
		title: string;
		date: string;
		time: string;
	}): Promise<boolean>;
	speak(text: string): Promise<boolean>;
	now(): number;
	speakable?(text: string): string;
}

export type WalkEvent =
	| { type: 'state'; state: WalkState }
	| { type: 'plan'; plan: WalkPlan }
	| {
			type: 'refused';
			reason: 'unknown_action' | 'none' | 'invalid';
			raw: string;
	  }
	| { type: 'cancelled'; reason: 'user' | 'timeout' | 'prompt_failed' }
	| { type: 'executed'; plan: WalkPlan; ok: boolean };

export const MAX_SEND_CHARS = 300;
export const CONFIRM_TIMEOUT_MS = 20_000;

const MAX_TITLE_CHARS = 200;
const ACTIONS: readonly string[] = [
	'list_chats',
	'read_thread',
	'summarize_thread',
	'send_message',
	'create_routine',
];

type ParseResult =
	| { ok: true; plan: WalkPlan }
	| { ok: false; reason: 'unknown_action' | 'none' | 'invalid' };

export const WALK_CAPABILITIES =
	'I can list your chats, read or summarize a chat, send a message, or create a routine.';

const extractJson = (raw: string): unknown => {
	const fenced = /```(?:json)?\s*([\s\S]*?)```/i.exec(raw);
	let body = fenced ? fenced[1] : raw;
	const first = body.indexOf('{');
	const last = body.lastIndexOf('}');
	if (first < 0 || last <= first) return null;
	body = body.slice(first, last + 1);
	try {
		return JSON.parse(body);
	} catch {
		return null;
	}
};

const validDate = (value: string): boolean => {
	const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
	if (!m) return false;
	const y = Number(m[1]);
	const mo = Number(m[2]);
	const d = Number(m[3]);
	const dt = new Date(Date.UTC(y, mo - 1, d));
	return (
		dt.getUTCFullYear() === y &&
		dt.getUTCMonth() === mo - 1 &&
		dt.getUTCDate() === d
	);
};

const validTime = (value: string): boolean =>
	/^([01]\d|2[0-3]):[0-5]\d$/.test(value);

const str = (v: unknown): string => (typeof v === 'string' ? v.trim() : '');

const parseDetailed = (
	raw: unknown,
	rooms: WalkRoom[],
	id: number,
	speakable: (text: string) => string = (x) => x,
): ParseResult => {
	const invalid: ParseResult = { ok: false, reason: 'invalid' };
	if (typeof raw !== 'string') return invalid;
	const data = extractJson(raw);
	if (!data || typeof data !== 'object' || Array.isArray(data)) return invalid;
	const obj = data as Record<string, unknown>;
	const action = obj.action;
	if (typeof action !== 'string' || action === '') return invalid;
	if (action === 'none') return { ok: false, reason: 'none' };
	if (!ACTIONS.includes(action)) return { ok: false, reason: 'unknown_action' };
	const summary = str(obj.summary);

	if (action === 'list_chats') {
		return { ok: true, plan: { id, action: 'list_chats', summary } };
	}

	if (action === 'create_routine') {
		const title = speakable(str(obj.title)).trim();
		const date = typeof obj.date === 'string' ? obj.date.trim() : '';
		const time = typeof obj.time === 'string' ? obj.time.trim() : '';
		if (
			!title ||
			title.length > MAX_TITLE_CHARS ||
			!validDate(date) ||
			!validTime(time)
		) {
			return invalid;
		}
		return {
			ok: true,
			plan: { id, action: 'create_routine', title, date, time, summary },
		};
	}

	const roomKey = typeof obj.roomKey === 'string' ? obj.roomKey : '';
	const room = rooms.find((r) => r.key === roomKey);
	if (!room) return invalid;

	if (action === 'send_message') {
		const text = speakable(str(obj.text)).trim();
		const roomTitle = speakable(room.title).trim();
		if (!text || !roomTitle || text.length > MAX_SEND_CHARS) return invalid;
		return {
			ok: true,
			plan: {
				id,
				action: 'send_message',
				roomKey,
				roomTitle,
				text,
				summary,
			},
		};
	}

	return {
		ok: true,
		plan: {
			id,
			action: action as 'read_thread' | 'summarize_thread',
			roomKey,
			summary,
		},
	};
};

export const parseWalkPlan = (
	raw: string,
	rooms: WalkRoom[],
	id: number,
	speakable?: (text: string) => string,
): WalkPlan | null => {
	const res = parseDetailed(raw, rooms, id, speakable);
	return res.ok ? res.plan : null;
};

const normalize = (text: string): string =>
	text
		.toLowerCase()
		.replace(/ё/g, 'е')
		.replace(/[^\p{L}\p{N}\s]/gu, ' ')
		.replace(/\s+/g, ' ')
		.trim();

const YES = new Set([
	'да',
	'окей',
	'ок',
	'ok',
	'okay',
	'yes',
	'давай',
	'подтверждаю',
	'отправляй',
]);
const CANCEL = new Set([
	'отмена',
	'отмени',
	'cancel',
	'нет',
	'no',
	'стоп',
	'stop',
	'не надо',
]);
const NO_WORDS = new Set(['нет', 'no']);
const CORRECTION_VERBS = new Set([
	'добавь',
	'измени',
	'поменяй',
	'исправь',
	'замени',
	'change',
	'add',
	'edit',
	'replace',
	'instead',
]);
const BUT_WORDS = new Set(['но', 'but']);

export type ConfirmAnswer =
	| { kind: 'yes' }
	| { kind: 'cancel' }
	| { kind: 'correction'; text: string }
	| { kind: 'unknown' };

export const classifyConfirm = (text: string): ConfirmAnswer => {
	const norm = normalize(text);
	if (!norm) return { kind: 'unknown' };
	if (YES.has(norm)) return { kind: 'yes' };
	if (CANCEL.has(norm)) return { kind: 'cancel' };
	const words = norm.split(' ');
	const first = words[0];

	if (NO_WORDS.has(first)) {
		const rest = words.slice(1).join(' ');
		return rest ? { kind: 'correction', text: rest } : { kind: 'cancel' };
	}
	if (CORRECTION_VERBS.has(first)) return { kind: 'correction', text: norm };
	if (YES.has(first) && BUT_WORDS.has(words[1] ?? '') && words.length > 2) {
		return { kind: 'correction', text: words.slice(2).join(' ') };
	}
	return { kind: 'unknown' };
};

const EXIT_PHRASES = new Set([
	'стоп разговор',
	'выключи режим',
	'выключи режим разговора',
	'stop walk mode',
	'stop talking',
	'exit walk mode',
	'walk mode off',
]);

export const isWalkExitPhrase = (text: string): boolean =>
	EXIT_PHRASES.has(normalize(text));

export interface WalkDialog {
	readonly state: WalkState;
	readonly pendingPlan: WalkPlan | null;
	start(): void;
	stop(): void;
	onUtterance(text: string, meta: { startedAt: number }): Promise<void>;
	tick(): void;
}

export const confirmPrompt = (plan: WalkPlan): string => {
	if (plan.action === 'send_message') {
		return `Send to «${plan.roomTitle}»: «${plan.text}». Okay?`;
	}
	if (plan.action === 'create_routine') {
		return `Create routine «${plan.title}» on ${plan.date} at ${plan.time}. Okay?`;
	}
	return '';
};

export const createWalkDialog = (
	host: WalkHost,
	onEvent?: (e: WalkEvent) => void,
): WalkDialog => {
	let state: WalkState = 'idle';
	let pending: WalkPlan | null = null;
	let promptFinishedAt: number | null = null;
	let generation = 0;
	let nextId = 0;

	const emit = (e: WalkEvent): void => {
		try {
			onEvent?.(e);
		} catch {
			return;
		}
	};

	const setState = (next: WalkState): void => {
		if (state === next) return;
		state = next;
		emit({ type: 'state', state });
	};

	const say = async (text: string): Promise<boolean> => {
		if (!text) return true;
		try {
			return (await host.speak(text)) !== false;
		} catch {
			return false;
		}
	};

	const backToListening = async (g: number, text: string): Promise<void> => {
		await say(text);
		if (g !== generation) return;
		setState('listening');
	};

	const runReadOnly = async (plan: WalkPlan, g: number): Promise<void> => {
		setState('executing');
		let out: string;
		try {
			if (plan.action === 'list_chats') out = await host.listChats();
			else if (
				plan.action === 'read_thread' ||
				plan.action === 'summarize_thread'
			) {
				out = await host.readThread(
					plan.roomKey,
					plan.action === 'summarize_thread',
				);
			} else out = '';
		} catch {
			out = 'Could not complete that.';
		}
		if (g !== generation) return;
		await backToListening(g, out);
	};

	const askConfirm = async (plan: WalkPlan, g: number): Promise<void> => {
		pending = plan;
		promptFinishedAt = null;
		setState('confirming');
		const played = await say(confirmPrompt(plan));
		if (g !== generation || pending !== plan) return;
		if (!played) {
			pending = null;
			emit({ type: 'cancelled', reason: 'prompt_failed' });
			setState('listening');
			return;
		}
		promptFinishedAt = host.now();
	};

	const runPlan = async (
		text: string,
		previous: WalkPlan | null,
	): Promise<void> => {
		const g = generation;
		pending = null;
		promptFinishedAt = null;
		setState('planning');
		const id = ++nextId;
		const rooms = host.rooms();
		let raw: string | null;
		try {
			raw = await host.plan(text, rooms, previous);
		} catch {
			raw = null;
		}
		if (g !== generation) return;
		const res = parseDetailed(raw, rooms, id, host.speakable);
		if (!res.ok) {
			emit({ type: 'refused', reason: res.reason, raw: raw ?? '' });
			await backToListening(
				g,
				res.reason === 'unknown_action'
					? 'Not available by voice.'
					: res.reason === 'none'
						? WALK_CAPABILITIES
						: 'I did not understand.',
			);
			return;
		}
		emit({ type: 'plan', plan: res.plan });
		if (
			res.plan.action === 'send_message' ||
			res.plan.action === 'create_routine'
		) {
			await askConfirm(res.plan, g);
		} else {
			await runReadOnly(res.plan, g);
		}
	};

	const execute = async (plan: WalkPlan): Promise<void> => {
		const g = generation;
		pending = null;
		promptFinishedAt = null;
		setState('executing');
		let ok = false;
		let missing = false;
		try {
			if (plan.action === 'send_message') {
				if (host.rooms().some((r) => r.key === plan.roomKey)) {
					ok = await host.sendMessage(plan.roomKey, plan.text);
				} else missing = true;
			} else if (plan.action === 'create_routine') {
				ok = await host.createRoutine({
					title: plan.title,
					date: plan.date,
					time: plan.time,
				});
			}
		} catch {
			ok = false;
		}
		if (g !== generation) return;
		emit({ type: 'executed', plan, ok });
		let msg: string;
		if (missing) msg = 'That chat is no longer available.';
		else if (plan.action === 'send_message')
			msg = ok ? 'Sent.' : 'Could not send.';
		else msg = ok ? 'Routine created.' : 'Could not create the routine.';
		await backToListening(g, msg);
	};

	const expire = (): void => {
		pending = null;
		promptFinishedAt = null;
		emit({ type: 'cancelled', reason: 'timeout' });
		setState('listening');
		void say('Cancelled.');
	};

	const isExpired = (): boolean =>
		promptFinishedAt !== null &&
		host.now() - promptFinishedAt >= CONFIRM_TIMEOUT_MS;

	const handleConfirm = async (
		text: string,
		startedAt: number,
	): Promise<void> => {
		const plan = pending;
		if (!plan || promptFinishedAt === null) return;
		if (startedAt < promptFinishedAt) return;
		if (isExpired()) {
			expire();
			return;
		}
		if (isWalkExitPhrase(text)) return;
		const answer = classifyConfirm(text);
		if (answer.kind === 'yes') {
			await execute(plan);
		} else if (answer.kind === 'cancel') {
			pending = null;
			promptFinishedAt = null;
			emit({ type: 'cancelled', reason: 'user' });
			setState('listening');
			void say('Cancelled.');
		} else if (answer.kind === 'correction') {
			await runPlan(answer.text, plan);
		}
	};

	return {
		get state() {
			return state;
		},
		get pendingPlan() {
			return pending;
		},
		start() {
			if (state !== 'idle') return;
			generation++;
			setState('listening');
		},
		stop() {
			generation++;
			pending = null;
			promptFinishedAt = null;
			setState('idle');
		},
		async onUtterance(text, meta) {
			const trimmed = text.trim();
			if (!trimmed) return;
			if (state === 'listening') {
				if (isWalkExitPhrase(trimmed)) return;
				await runPlan(trimmed, null);
			} else if (state === 'confirming') {
				await handleConfirm(trimmed, meta.startedAt);
			}
		},
		tick() {
			if (state === 'confirming' && isExpired()) expire();
		},
	};
};
