import {
	createAutoQuipGate,
	emitPokeQuip,
	MANUL_AUTO_QUIP_MAX_MS,
	MANUL_AUTO_QUIP_MIN_MS,
	nextAutoQuipDelayMs,
	pickManulQuip,
	tryEmitAutoQuip,
} from '../mascot/manulQuips';
import {
	createManulTracker,
	MANUL_BURST_COOLDOWN_MS,
	MANUL_ERROR_WINDOW_MS,
	MANUL_MIN_DWELL_MS,
	MANUL_NEEDS_ANSWER_WINDOW_MS,
	MANUL_SHIPPED_WINDOW_MS,
	MANUL_SLEEP_AFTER_MS,
	stepManulState,
	type ManulSnapshot,
	type ManulState,
} from '../mascot/manulState';

function makeSnapshot(overrides: Partial<ManulSnapshot> = {}): ManulSnapshot {
	return {
		voicePhase: 'idle',
		voiceAgentState: 'listening',
		screenAssistActive: false,
		openDecisionsCount: 0,
		activeWorkingCount: 0,
		thinkingActive: false,
		lastErrorAtMs: null,
		lastShippedAtMs: null,
		lastActivityAtMs: 100_000,
		nowMs: 100_000,
		...overrides,
	};
}

describe('manulState priority ladder', () => {
	const baseTime = 100_000;
	const readyTime = baseTime + MANUL_MIN_DWELL_MS;

	it('follows exact priority order from screen_assist down to idle', () => {
		const fullSignals: Partial<ManulSnapshot> = {
			screenAssistActive: true,
			voicePhase: 'connected',
			voiceAgentState: 'speaking',
			openDecisionsCount: 2,
			lastErrorAtMs: readyTime - 1_000,
			lastShippedAtMs: readyTime - 1_000,
			activeWorkingCount: 4,
			thinkingActive: true,
			lastActivityAtMs: 0,
			nowMs: readyTime,
		};

		const t0 = createManulTracker(baseTime);

		expect(stepManulState(t0, makeSnapshot(fullSignals)).state).toBe(
			'screen_assist',
		);

		expect(
			stepManulState(
				t0,
				makeSnapshot({ ...fullSignals, screenAssistActive: false }),
			).state,
		).toBe('speaking');

		expect(
			stepManulState(
				t0,
				makeSnapshot({
					...fullSignals,
					screenAssistActive: false,
					voiceAgentState: 'listening',
				}),
			).state,
		).toBe('listening');

		expect(
			stepManulState(
				t0,
				makeSnapshot({
					...fullSignals,
					screenAssistActive: false,
					voicePhase: 'idle',
				}),
			).state,
		).toBe('needs_answer');

		expect(
			stepManulState(
				t0,
				makeSnapshot({
					...fullSignals,
					screenAssistActive: false,
					voicePhase: 'idle',
					openDecisionsCount: 0,
				}),
			).state,
		).toBe('error');

		expect(
			stepManulState(
				t0,
				makeSnapshot({
					...fullSignals,
					screenAssistActive: false,
					voicePhase: 'idle',
					openDecisionsCount: 0,
					lastErrorAtMs: null,
				}),
			).state,
		).toBe('shipped');

		expect(
			stepManulState(
				t0,
				makeSnapshot({
					...fullSignals,
					screenAssistActive: false,
					voicePhase: 'idle',
					openDecisionsCount: 0,
					lastErrorAtMs: null,
					lastShippedAtMs: null,
				}),
			).state,
		).toBe('swarm');

		expect(
			stepManulState(
				t0,
				makeSnapshot({
					...fullSignals,
					screenAssistActive: false,
					voicePhase: 'idle',
					openDecisionsCount: 0,
					lastErrorAtMs: null,
					lastShippedAtMs: null,
					activeWorkingCount: 2,
				}),
			).state,
		).toBe('working');

		expect(
			stepManulState(
				t0,
				makeSnapshot({
					...fullSignals,
					screenAssistActive: false,
					voicePhase: 'idle',
					openDecisionsCount: 0,
					lastErrorAtMs: null,
					lastShippedAtMs: null,
					activeWorkingCount: 0,
				}),
			).state,
		).toBe('thinking');

		expect(
			stepManulState(
				t0,
				makeSnapshot({
					...fullSignals,
					screenAssistActive: false,
					voicePhase: 'idle',
					openDecisionsCount: 0,
					lastErrorAtMs: null,
					lastShippedAtMs: null,
					activeWorkingCount: 0,
					thinkingActive: false,
					lastActivityAtMs: readyTime - MANUL_SLEEP_AFTER_MS - 1,
				}),
			).state,
		).toBe('sleeping');

		expect(
			stepManulState(
				t0,
				makeSnapshot({
					nowMs: readyTime,
					lastActivityAtMs: readyTime - 10_000,
				}),
			).state,
		).toBe('idle');
	});
});

describe('manulState anti-spam hysteresis', () => {
	it('holds non-override state for minDwellMs during rapid multi-session churn', () => {
		let tracker = createManulTracker(10_000);

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				activeWorkingCount: 1,
				nowMs: 10_000 + MANUL_MIN_DWELL_MS,
			}),
		);
		expect(tracker.state).toBe('working');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				activeWorkingCount: 4,
				nowMs: 10_000 + MANUL_MIN_DWELL_MS + 500,
			}),
		);
		expect(tracker.state).toBe('working');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				activeWorkingCount: 0,
				thinkingActive: true,
				nowMs: 10_000 + MANUL_MIN_DWELL_MS + 2_000,
			}),
		);
		expect(tracker.state).toBe('working');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				activeWorkingCount: 4,
				nowMs: 10_000 + MANUL_MIN_DWELL_MS * 2,
			}),
		);
		expect(tracker.state).toBe('swarm');
	});

	it('allows immediate override for voice call, screen_assist, and needs_answer', () => {
		let tracker = createManulTracker(10_000);
		tracker = stepManulState(
			tracker,
			makeSnapshot({
				activeWorkingCount: 1,
				nowMs: 10_000 + MANUL_MIN_DWELL_MS,
			}),
		);
		expect(tracker.state).toBe('working');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				activeWorkingCount: 1,
				openDecisionsCount: 1,
				nowMs: 10_000 + MANUL_MIN_DWELL_MS + 100,
			}),
		);
		expect(tracker.state).toBe('needs_answer');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				voicePhase: 'connected',
				voiceAgentState: 'speaking',
				nowMs: 10_000 + MANUL_MIN_DWELL_MS + 200,
			}),
		);
		expect(tracker.state).toBe('speaking');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				voicePhase: 'connected',
				voiceAgentState: 'listening',
				screenAssistActive: true,
				nowMs: 10_000 + MANUL_MIN_DWELL_MS + 300,
			}),
		);
		expect(tracker.state).toBe('screen_assist');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				voicePhase: 'idle',
				screenAssistActive: false,
				activeWorkingCount: 1,
				nowMs: 10_000 + MANUL_MIN_DWELL_MS + 400,
			}),
		);
		expect(tracker.state).toBe('screen_assist');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				voicePhase: 'idle',
				screenAssistActive: false,
				activeWorkingCount: 1,
				nowMs: 10_000 + MANUL_MIN_DWELL_MS + 300 + MANUL_MIN_DWELL_MS,
			}),
		);
		expect(tracker.state).toBe('working');
	});
});

describe('manulState burst cooldowns', () => {
	it('shows error for 10s then suppresses a second error during 20s burst cooldown', () => {
		let tracker = createManulTracker(0);

		const err1 = 10_000;
		tracker = stepManulState(
			tracker,
			makeSnapshot({ lastErrorAtMs: err1, nowMs: err1 }),
		);
		expect(tracker.state).toBe('error');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				lastErrorAtMs: err1,
				nowMs: err1 + MANUL_ERROR_WINDOW_MS - 1_000,
			}),
		);
		expect(tracker.state).toBe('error');

		const afterErr1 = err1 + MANUL_ERROR_WINDOW_MS + 500;
		tracker = stepManulState(
			tracker,
			makeSnapshot({ lastErrorAtMs: err1, nowMs: afterErr1 }),
		);
		expect(tracker.state).toBe('idle');

		const err2 = afterErr1 + MANUL_MIN_DWELL_MS + 500;
		expect(err2 - err1).toBeLessThan(MANUL_BURST_COOLDOWN_MS);
		tracker = stepManulState(
			tracker,
			makeSnapshot({ lastErrorAtMs: err2, nowMs: err2 }),
		);
		expect(tracker.state).toBe('idle');

		const err3 = err1 + MANUL_BURST_COOLDOWN_MS + 500;
		tracker = stepManulState(
			tracker,
			makeSnapshot({ lastErrorAtMs: err3, nowMs: err3 }),
		);
		expect(tracker.state).toBe('error');
	});

	it('keeps active error and shipped windows open when a second burst event arrives mid-window', () => {
		let errTracker = createManulTracker(0);
		const err1 = 10_000;
		errTracker = stepManulState(
			errTracker,
			makeSnapshot({ lastErrorAtMs: err1, nowMs: err1 }),
		);
		expect(errTracker.state).toBe('error');

		// Second error arrives at +4s (after minDwellMs) — must NOT truncate err1's 10s window
		errTracker = stepManulState(
			errTracker,
			makeSnapshot({ lastErrorAtMs: err1 + 4_000, nowMs: err1 + 5_000 }),
		);
		expect(errTracker.state).toBe('error');

		// Once err1's 10s window expires, the second error is still in 20s cooldown
		errTracker = stepManulState(
			errTracker,
			makeSnapshot({
				lastErrorAtMs: err1 + 4_000,
				nowMs: err1 + MANUL_ERROR_WINDOW_MS + 500,
			}),
		);
		expect(errTracker.state).toBe('idle');

		let shipTracker = createManulTracker(0);
		const ship1 = 20_000;
		shipTracker = stepManulState(
			shipTracker,
			makeSnapshot({ lastShippedAtMs: ship1, nowMs: ship1 }),
		);
		expect(shipTracker.state).toBe('shipped');

		shipTracker = stepManulState(
			shipTracker,
			makeSnapshot({ lastShippedAtMs: ship1 + 4_000, nowMs: ship1 + 5_000 }),
		);
		expect(shipTracker.state).toBe('shipped');

		shipTracker = stepManulState(
			shipTracker,
			makeSnapshot({
				lastShippedAtMs: ship1 + 4_000,
				nowMs: ship1 + MANUL_SHIPPED_WINDOW_MS + 500,
			}),
		);
		expect(shipTracker.state).toBe('idle');
	});

	it('shows shipped for 8s then suppresses a second completion during 20s burst cooldown', () => {
		let tracker = createManulTracker(0);

		const ship1 = 10_000;
		tracker = stepManulState(
			tracker,
			makeSnapshot({ lastShippedAtMs: ship1, nowMs: ship1 }),
		);
		expect(tracker.state).toBe('shipped');

		const afterShip1 = ship1 + MANUL_SHIPPED_WINDOW_MS + 500;
		tracker = stepManulState(
			tracker,
			makeSnapshot({ lastShippedAtMs: ship1, nowMs: afterShip1 }),
		);
		expect(tracker.state).toBe('idle');

		const ship2 = afterShip1 + MANUL_MIN_DWELL_MS + 500;
		expect(ship2 - ship1).toBeLessThan(MANUL_BURST_COOLDOWN_MS);
		tracker = stepManulState(
			tracker,
			makeSnapshot({ lastShippedAtMs: ship2, nowMs: ship2 }),
		);
		expect(tracker.state).toBe('idle');

		const ship3 = ship1 + MANUL_BURST_COOLDOWN_MS + 500;
		tracker = stepManulState(
			tracker,
			makeSnapshot({ lastShippedAtMs: ship3, nowMs: ship3 }),
		);
		expect(tracker.state).toBe('shipped');
	});
});

describe('manulState needs_answer burst & 3-minute sleep', () => {
	it('uses a 15s needs_answer burst and a 3-minute sleep threshold', () => {
		expect(MANUL_NEEDS_ANSWER_WINDOW_MS).toBe(15_000);
		expect(MANUL_SLEEP_AFTER_MS).toBe(3 * 60_000);
	});

	it('does not pin needs_answer forever when openDecisionsCount stays positive', () => {
		const t0 = 10_000;
		let tracker = createManulTracker(t0);

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 3,
				activeWorkingCount: 1,
				lastActivityAtMs: t0,
				nowMs: t0,
			}),
		);
		expect(tracker.state).toBe('needs_answer');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 3,
				activeWorkingCount: 1,
				lastActivityAtMs: t0,
				nowMs: t0 + MANUL_NEEDS_ANSWER_WINDOW_MS - 1,
			}),
		);
		expect(tracker.state).toBe('needs_answer');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 3,
				activeWorkingCount: 1,
				lastActivityAtMs: t0,
				nowMs: t0 + MANUL_NEEDS_ANSWER_WINDOW_MS,
			}),
		);
		expect(tracker.state).toBe('working');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 3,
				activeWorkingCount: 4,
				lastActivityAtMs: t0,
				nowMs: t0 + MANUL_NEEDS_ANSWER_WINDOW_MS + MANUL_MIN_DWELL_MS,
			}),
		);
		expect(tracker.state).toBe('swarm');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 3,
				activeWorkingCount: 0,
				lastActivityAtMs:
					t0 + MANUL_NEEDS_ANSWER_WINDOW_MS + MANUL_MIN_DWELL_MS,
				nowMs: t0 + MANUL_NEEDS_ANSWER_WINDOW_MS + MANUL_MIN_DWELL_MS * 2,
			}),
		);
		expect(tracker.state).toBe('idle');
	});

	it('triggers a fresh 15s needs_answer burst only when openDecisionsCount increases', () => {
		const t0 = 10_000;
		let tracker = createManulTracker(t0);

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 2,
				activeWorkingCount: 1,
				lastActivityAtMs: t0,
				nowMs: t0,
			}),
		);
		expect(tracker.state).toBe('needs_answer');

		const afterInitial = t0 + MANUL_NEEDS_ANSWER_WINDOW_MS;
		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 2,
				activeWorkingCount: 1,
				lastActivityAtMs: t0,
				nowMs: afterInitial,
			}),
		);
		expect(tracker.state).toBe('working');

		// Decrementing openDecisionsCount does not re-trigger needs_answer
		const afterDecrement = afterInitial + 1_000;
		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 1,
				activeWorkingCount: 1,
				lastActivityAtMs: t0,
				nowMs: afterDecrement,
			}),
		);
		expect(tracker.state).toBe('working');

		// A new decision arriving (1 -> 2) triggers an immediate 15s burst
		const newDecisionAt = afterDecrement + 500;
		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 2,
				activeWorkingCount: 1,
				lastActivityAtMs: newDecisionAt,
				nowMs: newDecisionAt,
			}),
		);
		expect(tracker.state).toBe('needs_answer');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 2,
				activeWorkingCount: 0,
				lastActivityAtMs: newDecisionAt,
				nowMs: newDecisionAt + MANUL_NEEDS_ANSWER_WINDOW_MS - 1,
			}),
		);
		expect(tracker.state).toBe('needs_answer');

		// After 15s, returns to idle when nothing is working
		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 2,
				activeWorkingCount: 0,
				lastActivityAtMs: newDecisionAt,
				nowMs: newDecisionAt + MANUL_NEEDS_ANSWER_WINDOW_MS,
			}),
		);
		expect(tracker.state).toBe('idle');
	});

	it('activates sleeping after 3 minutes of inactivity even with old open decisions', () => {
		const t0 = 50_000;
		let tracker = createManulTracker(t0);

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 2,
				lastActivityAtMs: t0,
				nowMs: t0,
			}),
		);
		expect(tracker.state).toBe('needs_answer');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 2,
				lastActivityAtMs: t0,
				nowMs: t0 + MANUL_NEEDS_ANSWER_WINDOW_MS,
			}),
		);
		expect(tracker.state).toBe('idle');

		// Still awake right at 3 minutes
		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 2,
				lastActivityAtMs: t0,
				nowMs: t0 + MANUL_SLEEP_AFTER_MS,
			}),
		);
		expect(tracker.state).toBe('idle');

		// Sleeps once past 3 minutes of inactivity even though 2 old decisions remain open
		const sleepAt = t0 + MANUL_SLEEP_AFTER_MS + 1;
		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 2,
				lastActivityAtMs: t0,
				nowMs: sleepAt,
			}),
		);
		expect(tracker.state).toBe('sleeping');

		// A new decision (2 -> 3) wakes Manul for 15s, then returns to sleeping if still inactive
		const wakeAt = sleepAt + 10_000;
		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 3,
				lastActivityAtMs: t0,
				nowMs: wakeAt,
			}),
		);
		expect(tracker.state).toBe('needs_answer');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 3,
				lastActivityAtMs: t0,
				nowMs: wakeAt + MANUL_NEEDS_ANSWER_WINDOW_MS,
			}),
		);
		expect(tracker.state).toBe('sleeping');
	});

	it('releases needs_answer immediately when openDecisionsCount drops to 0 within minDwellMs', () => {
		const t0 = 10_000;
		let tracker = createManulTracker(t0);

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 1,
				activeWorkingCount: 1,
				lastActivityAtMs: t0,
				nowMs: t0,
			}),
		);
		expect(tracker.state).toBe('needs_answer');

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				openDecisionsCount: 0,
				activeWorkingCount: 1,
				lastActivityAtMs: t0 + 500,
				nowMs: t0 + 500,
			}),
		);
		expect(tracker.state).toBe('working');
	});

	it('releases needs_answer immediately at 15s expiry even if voice call masked most of the burst', () => {
		const t0 = 10_000;
		let tracker = createManulTracker(t0);

		tracker = stepManulState(
			tracker,
			makeSnapshot({
				voicePhase: 'connected',
				voiceAgentState: 'speaking',
				openDecisionsCount: 1,
				lastActivityAtMs: t0,
				nowMs: t0,
			}),
		);
		expect(tracker.state).toBe('speaking');

		// Voice call ends at +14s; 1s remains in the 15s burst
		tracker = stepManulState(
			tracker,
			makeSnapshot({
				voicePhase: 'idle',
				openDecisionsCount: 1,
				activeWorkingCount: 1,
				lastActivityAtMs: t0 + 14_000,
				nowMs: t0 + 14_000,
			}),
		);
		expect(tracker.state).toBe('needs_answer');

		// At +15s (only 1s of dwell in needs_answer), burst expires and releases immediately
		tracker = stepManulState(
			tracker,
			makeSnapshot({
				voicePhase: 'idle',
				openDecisionsCount: 1,
				activeWorkingCount: 1,
				lastActivityAtMs: t0 + 14_000,
				nowMs: t0 + MANUL_NEEDS_ANSWER_WINDOW_MS,
			}),
		);
		expect(tracker.state).toBe('working');
	});
});

describe('manulQuips dynamic interpolation & anti-spam rate limiting', () => {
	const allStates: ManulState[] = [
		'idle',
		'working',
		'needs_answer',
		'shipped',
		'error',
		'thinking',
		'swarm',
		'sleeping',
		'screen_assist',
		'listening',
		'speaking',
	];

	it('produces non-empty quips for every state and interpolates context', () => {
		for (const state of allStates) {
			const text = pickManulQuip(
				state,
				{
					activeWorkingCount: 5,
					openDecisionsCount: 3,
					roomName: 'backend-api',
				},
				null,
				() => 0,
			);
			expect(text.length).toBeGreaterThan(0);
		}

		expect(
			pickManulQuip('swarm', { activeWorkingCount: 5 }, null, () => 0),
		).toContain('5 agents');

		expect(
			pickManulQuip('needs_answer', { openDecisionsCount: 3 }, null, () => 0),
		).toContain('3 decisions');

		expect(
			pickManulQuip('working', { activeWorkingCount: 1 }, null, () => 0),
		).toContain('1 agent');

		const longRoom = 'very-long-room-name-that-exceeds-twenty-six-characters';
		const rendered = pickManulQuip(
			'shipped',
			{ roomName: longRoom },
			null,
			() => 0.25,
		);
		expect(rendered).toContain('…');
	});

	it('avoids repeating the exact previous quip consecutively', () => {
		const first = pickManulQuip('idle', {}, null, () => 0);
		const second = pickManulQuip('idle', {}, first, () => 0);
		expect(second).not.toBe(first);
	});

	it('computes auto-quip delay strictly within 90s-120s bounds', () => {
		expect(nextAutoQuipDelayMs(() => 0)).toBe(MANUL_AUTO_QUIP_MIN_MS);
		expect(nextAutoQuipDelayMs(() => 1)).toBe(MANUL_AUTO_QUIP_MAX_MS);
		expect(nextAutoQuipDelayMs(() => 0.5)).toBe(105_000);
	});

	it('rate-limits auto-quips to max 1 per 90-120s and respects mute, while poke is instant', () => {
		let gate = createAutoQuipGate(1_000, () => 0);
		expect(gate.nextAllowedAtMs).toBe(1_000 + MANUL_AUTO_QUIP_MIN_MS);

		const early = tryEmitAutoQuip(
			gate,
			'working',
			{ activeWorkingCount: 2 },
			50_000,
			false,
			() => 0,
		);
		expect(early.text).toBeNull();

		const mutedRes = tryEmitAutoQuip(
			gate,
			'working',
			{ activeWorkingCount: 2 },
			200_000,
			true,
			() => 0,
		);
		expect(mutedRes.text).toBeNull();

		const ready = tryEmitAutoQuip(
			gate,
			'working',
			{ activeWorkingCount: 2 },
			1_000 + MANUL_AUTO_QUIP_MIN_MS,
			false,
			() => 1,
		);
		expect(ready.text).toBeTruthy();
		gate = ready.gate;
		expect(gate.nextAllowedAtMs).toBe(
			1_000 + MANUL_AUTO_QUIP_MIN_MS + MANUL_AUTO_QUIP_MAX_MS,
		);

		const spamCheck = tryEmitAutoQuip(
			gate,
			'swarm',
			{ activeWorkingCount: 4 },
			1_000 + MANUL_AUTO_QUIP_MIN_MS + 10_000,
			false,
			() => 0,
		);
		expect(spamCheck.text).toBeNull();

		const poke = emitPokeQuip(
			gate,
			'swarm',
			{ activeWorkingCount: 4 },
			() => 0,
		);
		expect(poke.text).toContain('4 agents');
		expect(poke.gate.nextAllowedAtMs).toBe(gate.nextAllowedAtMs);
	});
});
