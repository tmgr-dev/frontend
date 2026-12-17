import type { ManulState } from './manulState';

export interface ManulQuipContext {
	activeWorkingCount?: number;
	openDecisionsCount?: number;
	roomName?: string;
}

type QuipTemplate = (ctx: ManulQuipContext) => string;

export const MANUL_AUTO_QUIP_MIN_MS = 90_000;
export const MANUL_AUTO_QUIP_MAX_MS = 120_000;
export const MANUL_QUIP_DISPLAY_MS = 5_000;

function shortRoom(roomName?: string): string {
	const trimmed = (roomName ?? '').trim();
	if (!trimmed) return 'this chat';
	return trimmed.length > 26 ? `${trimmed.slice(0, 25)}…` : trimmed;
}

const QUIP_POOLS: Record<ManulState, readonly QuipTemplate[]> = {
	idle: [
		() => 'Staring at the cursor will not ship it.',
		() => 'Round, warm, and deeply unimpressed.',
		(ctx) => `All quiet in ${shortRoom(ctx.roomName)}. Suspicious.`,
		() => 'No active agents. Just us and your backlog.',
		() => 'Zero tokens burned. Financially responsible.',
	],
	working: [
		(ctx) => {
			const n = ctx.activeWorkingCount ?? 1;
			return n === 1
				? '1 agent coding. You can pretend you are supervising.'
				: `${n} agents grinding. Stay out of their way.`;
		},
		(ctx) =>
			`Watching ${shortRoom(ctx.roomName)} compile so you don't have to.`,
		() => 'Tokens burning nicely. Hope the prompt was clear.',
		() => 'Keyboard clacking. Surely no regressions this time.',
		() => 'Do not touch the diff while it is still hot.',
	],
	swarm: [
		(ctx) =>
			`${ctx.activeWorkingCount ?? 3} agents loose at once. Bold strategy.`,
		() => 'Full swarm online. Your token budget sends its regards.',
		(ctx) =>
			`${ctx.activeWorkingCount ?? 3} parallel branches. Merge conflict bingo.`,
		() => 'A whole pack hunting bugs. I just supervise.',
		() => 'Multiple agents running. Someone grab a fire extinguisher.',
	],
	needs_answer: [
		(ctx) => {
			const n = ctx.openDecisionsCount ?? 1;
			return n === 1
				? '1 decision waiting. The human is the bottleneck.'
				: `${n} decisions queued. Your agents are staring at you.`;
		},
		() => 'Click a button, boss. I do not have opposable thumbs.',
		(ctx) => `${shortRoom(ctx.roomName)} wants your blessing. Chop-chop.`,
		() => 'Blocked on human approval. Classic.',
		() => 'Read the card before clicking approve. Or live dangerously.',
	],
	shipped: [
		() => 'Shipped. Nobody breathe on prod.',
		(ctx) => `${shortRoom(ctx.roomName)} finished. Miracles do happen.`,
		() => 'Green build. Frame it before the next commit.',
		() => 'Done and dusted. Treating myself to a nap.',
		() => 'It actually passed. Even I am mildly impressed.',
	],
	error: [
		() => 'Something exploded. Shocking, truly.',
		(ctx) => `${shortRoom(ctx.roomName)} hit a wall. Blame the cache.`,
		() => 'Red logs again. Have you tried reading the stack trace?',
		() => 'Not my fault. I was just sitting here looking round.',
		() => 'Task failed successfully. Time to debug.',
	],
	thinking: [
		() => 'Cogs turning. Please hold your interruptions.',
		(ctx) => `${shortRoom(ctx.roomName)} is overthinking this.`,
		() => 'Contemplating the architecture. Mostly judging it.',
		() => 'Loading next questionable idea…',
		() => 'Deep in thought. Do not shake the monitor.',
	],
	sleeping: [
		() => 'Zzz… wake me when prod is on fire.',
		() => 'Idle for 15 minutes. Officially on break.',
		() => 'Napping on the warm GPU. Do not disturb.',
		() => 'No activity detected. Entering loaf mode.',
	],
	screen_assist: [
		() => 'Eyes on your screen. Close the embarrassing tabs.',
		() => 'Screen assist live. I see every typo you make.',
		() => 'Watching your desktop. Tidy those windows.',
		() => 'Looking right at it. Point and I will judge.',
	],
	listening: [
		() => 'Ears perked. Speak clearly, human.',
		() => 'Listening live. No rambling.',
		() => 'Mic is hot. Say the word.',
		() => 'All ears. Even the flat Siberian ones.',
	],
	speaking: [
		() => 'Shh, the voice agent has the floor.',
		() => 'Talking it through so you do not have to type.',
		() => 'Voice reply incoming. Try not to interrupt.',
		() => 'Broadcasting wisdom. Mostly.',
	],
};

export function pickManulQuip(
	state: ManulState,
	ctx: ManulQuipContext = {},
	lastQuip?: string | null,
	rng: () => number = Math.random,
): string {
	const pool = QUIP_POOLS[state] ?? QUIP_POOLS.idle;
	const rendered = pool.map((fn) => fn(ctx));
	if (rendered.length <= 1) {
		return rendered[0] ?? 'Staring at the cursor will not ship it.';
	}
	const filtered = lastQuip
		? rendered.filter((line) => line !== lastQuip)
		: rendered;
	const candidates = filtered.length > 0 ? filtered : rendered;
	const raw = rng();
	const clamped = Number.isFinite(raw)
		? Math.min(Math.max(raw, 0), 0.999999)
		: 0;
	const idx = Math.floor(clamped * candidates.length);
	return candidates[idx];
}

export function nextAutoQuipDelayMs(rng: () => number = Math.random): number {
	const raw = rng();
	const clamped = Number.isFinite(raw) ? Math.min(Math.max(raw, 0), 1) : 0;
	return Math.round(
		MANUL_AUTO_QUIP_MIN_MS +
			clamped * (MANUL_AUTO_QUIP_MAX_MS - MANUL_AUTO_QUIP_MIN_MS),
	);
}

export interface AutoQuipGate {
	nextAllowedAtMs: number;
	lastText: string | null;
}

export function createAutoQuipGate(
	nowMs: number,
	rng: () => number = Math.random,
): AutoQuipGate {
	return {
		nextAllowedAtMs: nowMs + nextAutoQuipDelayMs(rng),
		lastText: null,
	};
}

export function tryEmitAutoQuip(
	gate: AutoQuipGate,
	state: ManulState,
	ctx: ManulQuipContext,
	nowMs: number,
	muted: boolean,
	rng: () => number = Math.random,
): { gate: AutoQuipGate; text: string | null } {
	if (muted || nowMs < gate.nextAllowedAtMs) {
		return { gate, text: null };
	}
	const text = pickManulQuip(state, ctx, gate.lastText, rng);
	return {
		text,
		gate: {
			nextAllowedAtMs: nowMs + nextAutoQuipDelayMs(rng),
			lastText: text,
		},
	};
}

export function emitPokeQuip(
	gate: AutoQuipGate,
	state: ManulState,
	ctx: ManulQuipContext,
	rng: () => number = Math.random,
): { gate: AutoQuipGate; text: string } {
	const text = pickManulQuip(state, ctx, gate.lastText, rng);
	return {
		text,
		gate: {
			...gate,
			lastText: text,
		},
	};
}
