import {
	createManulEasterEggTracker,
	emitManulChatSent,
	MANUL_EASTER_EGG_COOLDOWN_MS,
	MANUL_EASTER_EGG_DURATION_MS,
	MANUL_EASTER_EGGS,
	matchManulEasterEgg,
	onManulChatSent,
	pruneManulEasterEgg,
	triggerManulEasterEgg,
	type ManulEasterEggId,
} from '../mascot/manulEasterEggs';

describe('matchManulEasterEgg', () => {
	const cases: Array<[ManulEasterEggId, string[]]> = [
		[
			'deploy_friday',
			[
				'deploy now',
				'Let us DEPLOY!',
				'деплой на прод',
				'ДЕПЛОЙ!',
				'готов релиз',
				'cut a release today',
				'ship it!',
				'ship   it',
				'выкатывай скорее',
			],
		],
		[
			'lgtm_stamp',
			[
				'lgtm',
				'LGTM!',
				'looks approved to me',
				'ставлю апрув',
				'merge it please',
				'merge   it',
				'всё заебись',
			],
		],
		[
			'this_is_fine',
			[
				'ну пиздец',
				'ПИЗДА рулю',
				'this is fine',
				'This   Is   Fine.',
				'прод упал!',
				'prod is down again',
				'у нас всё горит',
			],
		],
		[
			'uppercut',
			[
				'бьём баги',
				'бье\u0308м баги',
				'бъем этот тест',
				'мощный апперкот',
				'uppercut!',
				'time to fight',
				'там драка в треде',
				'mortal kombat mode',
			],
		],
		[
			'boxing',
			['иду на бокс', 'boxing gloves on', 'punch that bug', 'вмажь по нему'],
		],
		[
			'fireball',
			['кидай фаербол', 'cast fireball!', 'HADOUKEN!', 'жги напалмом'],
		],
		[
			'metal_guitar',
			[
				'play guitar',
				'акустическая гитара',
				'включай рок!',
				'let us rock',
				'heavy metal',
				'чистый метал',
				'time to shred',
			],
		],
	];

	it('covers all 7 easter-egg groups in both Russian and English', () => {
		expect(MANUL_EASTER_EGGS).toHaveLength(7);
		for (const [expectedId, samples] of cases) {
			for (const sample of samples) {
				const match = matchManulEasterEgg(sample);
				expect(match?.id).toBe(expectedId);
				expect(match?.quip.length).toBeGreaterThan(0);
			}
		}
	});

	it('avoids false positives on substrings and word-internal matches', () => {
		const nonMatches = [
			'',
			'   ',
			'rockets are launching',
			'bedrock foundation',
			'fireworks tonight',
			'fireballs everywhere',
			'deployment pipeline succeeded',
			'deploy\u0301ment pipeline succeeded',
			'redeploy the staging service',
			'already deployed yesterday',
			'сегодня важный урок',
			'пророк предсказал',
			'не поджигай ничего',
			'fighters in the arena',
			'unapproved draft',
			'metalwork shop',
			'paper shredder',
			'foo_deploy_bar',
		];

		for (const sample of nonMatches) {
			expect(matchManulEasterEgg(sample)).toBeNull();
		}
	});
});

describe('manulEasterEggs burst lifecycle and cooldown', () => {
	it('uses a 3.2s burst duration and 6s anti-spam cooldown', () => {
		expect(MANUL_EASTER_EGG_DURATION_MS).toBe(3_200);
		expect(MANUL_EASTER_EGG_COOLDOWN_MS).toBe(6_000);
	});

	it('expires the burst after 3.2s and enforces the 6s cooldown', () => {
		const t0 = 50_000;
		let tracker = createManulEasterEggTracker();

		const miss = triggerManulEasterEgg(tracker, 'just a normal chat', t0);
		expect(miss.burst).toBeNull();
		expect(miss.tracker.lastTriggeredAtMs).toBeNull();
		tracker = miss.tracker;

		const first = triggerManulEasterEgg(tracker, 'let us deploy!', t0);
		expect(first.burst).toEqual({
			id: 'deploy_friday',
			quip: 'Deploying on Friday? Bold.',
			startedAtMs: t0,
			expiresAtMs: t0 + MANUL_EASTER_EGG_DURATION_MS,
		});
		tracker = first.tracker;

		const spamDuringBurst = triggerManulEasterEgg(tracker, 'lgtm', t0 + 1_000);
		expect(spamDuringBurst.burst).toBeNull();
		expect(spamDuringBurst.tracker.active?.id).toBe('deploy_friday');
		tracker = spamDuringBurst.tracker;

		const stillActive = pruneManulEasterEgg(
			tracker,
			t0 + MANUL_EASTER_EGG_DURATION_MS - 1,
		);
		expect(stillActive.active?.id).toBe('deploy_friday');

		const expired = pruneManulEasterEgg(
			tracker,
			t0 + MANUL_EASTER_EGG_DURATION_MS,
		);
		expect(expired.active).toBeNull();
		tracker = expired;

		const duringCooldown = triggerManulEasterEgg(
			tracker,
			'lgtm',
			t0 + MANUL_EASTER_EGG_COOLDOWN_MS - 1,
		);
		expect(duringCooldown.burst).toBeNull();
		expect(duringCooldown.tracker.active).toBeNull();
		tracker = duringCooldown.tracker;

		const afterCooldown = triggerManulEasterEgg(
			tracker,
			'lgtm',
			t0 + MANUL_EASTER_EGG_COOLDOWN_MS,
		);
		expect(afterCooldown.burst?.id).toBe('lgtm_stamp');
		expect(afterCooldown.tracker.active?.id).toBe('lgtm_stamp');
	});
});

describe('manulEasterEggs chat-sent event bus', () => {
	it('notifies subscribers on non-empty sends and supports unsubscribe', () => {
		const received: string[] = [];
		const off = onManulChatSent((text) => received.push(text));

		emitManulChatSent('   ');
		emitManulChatSent('ship it');
		off();
		emitManulChatSent('lgtm');

		expect(received).toEqual(['ship it']);
	});
});
