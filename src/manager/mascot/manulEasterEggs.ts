export type ManulEasterEggId =
	| 'deploy_friday'
	| 'lgtm_stamp'
	| 'this_is_fine'
	| 'uppercut'
	| 'boxing'
	| 'fireball'
	| 'metal_guitar';

export interface ManulEasterEggDef {
	id: ManulEasterEggId;
	quip: string;
	keywords: readonly string[];
	pattern: RegExp;
}

export interface ManulEasterEggBurst {
	id: ManulEasterEggId;
	quip: string;
	startedAtMs: number;
	expiresAtMs: number;
}

export interface ManulEasterEggTracker {
	active: ManulEasterEggBurst | null;
	lastTriggeredAtMs: number | null;
}

export const MANUL_EASTER_EGG_DURATION_MS = 3_200;
export const MANUL_EASTER_EGG_COOLDOWN_MS = 6_000;

function buildKeywordPattern(keywords: readonly string[]): RegExp {
	const escaped = keywords.map((kw) =>
		kw.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/\s+/g, '\\s+'),
	);
	return new RegExp(
		`(?<![\\p{L}\\p{M}\\p{N}_])(?:${escaped.join('|')})(?![\\p{L}\\p{M}\\p{N}_])`,
		'iu',
	);
}

function defineEasterEgg(
	id: ManulEasterEggId,
	quip: string,
	keywords: readonly string[],
): ManulEasterEggDef {
	return {
		id,
		quip,
		keywords,
		pattern: buildKeywordPattern(keywords),
	};
}

export const MANUL_EASTER_EGGS: readonly ManulEasterEggDef[] = [
	defineEasterEgg('deploy_friday', 'Deploying on Friday? Bold.', [
		'deploy',
		'деплой',
		'релиз',
		'release',
		'ship it',
		'выкатывай',
	]),
	defineEasterEgg('lgtm_stamp', "LGTM. Didn't read a single line.", [
		'lgtm',
		'approved',
		'апрув',
		'merge it',
		'заебись',
	]),
	defineEasterEgg('this_is_fine', 'Prod is fine. Totally fine.', [
		'пиздец',
		'пизда',
		'this is fine',
		'прод упал',
		'prod is down',
		'горит',
	]),
	defineEasterEgg('uppercut', 'SHORYUKEN! Take that, bug.', [
		'бьём',
		'бъем',
		'апперкот',
		'uppercut',
		'fight',
		'драка',
		'mortal',
	]),
	defineEasterEgg('boxing', 'Float like a daemon, sting like a crash.', [
		'бокс',
		'boxing',
		'punch',
		'вмажь',
	]),
	defineEasterEgg('fireball', 'HADOUKEN! Straight to prod.', [
		'фаербол',
		'fireball',
		'hadouken',
		'жги',
	]),
	defineEasterEgg('metal_guitar', 'SHREDDING THROUGH THE BACKLOG!', [
		'guitar',
		'гитара',
		'рок',
		'rock',
		'metal',
		'метал',
		'shred',
	]),
];

export function matchManulEasterEgg(text: string): ManulEasterEggDef | null {
	if (!text || !text.trim()) return null;
	const normalized = text.normalize('NFC');
	for (const egg of MANUL_EASTER_EGGS) {
		if (egg.pattern.test(normalized)) {
			return egg;
		}
	}
	return null;
}

export function createManulEasterEggTracker(): ManulEasterEggTracker {
	return {
		active: null,
		lastTriggeredAtMs: null,
	};
}

export function pruneManulEasterEgg(
	tracker: ManulEasterEggTracker,
	nowMs: number,
): ManulEasterEggTracker {
	if (!tracker.active) return tracker;
	if (
		nowMs >= tracker.active.expiresAtMs ||
		nowMs < tracker.active.startedAtMs
	) {
		return {
			...tracker,
			active: null,
		};
	}
	return tracker;
}

export function triggerManulEasterEgg(
	tracker: ManulEasterEggTracker,
	text: string,
	nowMs: number,
): { tracker: ManulEasterEggTracker; burst: ManulEasterEggBurst | null } {
	const pruned = pruneManulEasterEgg(tracker, nowMs);
	const match = matchManulEasterEgg(text);
	if (!match) {
		return { tracker: pruned, burst: null };
	}
	if (
		pruned.lastTriggeredAtMs !== null &&
		nowMs >= pruned.lastTriggeredAtMs &&
		nowMs - pruned.lastTriggeredAtMs < MANUL_EASTER_EGG_COOLDOWN_MS
	) {
		return { tracker: pruned, burst: null };
	}
	const burst: ManulEasterEggBurst = {
		id: match.id,
		quip: match.quip,
		startedAtMs: nowMs,
		expiresAtMs: nowMs + MANUL_EASTER_EGG_DURATION_MS,
	};
	return {
		burst,
		tracker: {
			active: burst,
			lastTriggeredAtMs: nowMs,
		},
	};
}

type ManulChatSentListener = (text: string) => void;
const chatSentListeners = new Set<ManulChatSentListener>();

export function emitManulChatSent(text: string): void {
	if (!text || !text.trim()) return;
	for (const listener of chatSentListeners) {
		listener(text);
	}
}

export function onManulChatSent(listener: ManulChatSentListener): () => void {
	chatSentListeners.add(listener);
	return () => {
		chatSentListeners.delete(listener);
	};
}
