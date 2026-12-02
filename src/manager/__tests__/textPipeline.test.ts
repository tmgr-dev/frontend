import {
	applyDictionary,
	applySelfCorrection,
	expandSpokenNewlines,
	formatSpokenLists,
	parseDictionary,
	postProcessDictation,
	startsWithCorrectionMarker,
} from '../stt/textPipeline';

const off = { selfCorrection: false, smartFormat: false, dictionary: [] };

describe('applySelfCorrection', () => {
	it.each([
		['задеплой на стейдж, ой нет, на прод', 'задеплой на прод'],
		['задеплой на стейдж... ой, нет, на прод', 'задеплой на прод'],
		['открой файл a, точнее файл b', 'открой файл b'],
		['сделай отчёт Пете, нет, сделай Васе', 'сделай Васе'],
		['Сделай отчёт Пете, нет, сделай Васе', 'Сделай Васе'],
		['задеплой на стейдж, нет, точнее на прод', 'задеплой на прод'],
		['открой файл a, вернее, файл b', 'открой файл b'],
		['deploy to staging, no wait, to production', 'deploy to production'],
		['Send it to Bob scratch that send it to Alice', 'Send it to Alice'],
		['call Bob, sorry, I mean call Alice', 'call Alice'],
		['задеплой на стейдж – ой нет – на прод', 'задеплой на прод'],
	])('corrects %j', (input, expected) => {
		expect(applySelfCorrection(input)).toBe(expected);
	});

	it('leaves text without markers unchanged', () => {
		const text = '  Просто текст, без правок.  ';
		expect(applySelfCorrection(text)).toBe(text);
	});

	it('does not match a marker inside a longer word', () => {
		expect(applySelfCorrection('неточнее всё')).toBe('неточнее всё');
	});

	it('strips a marker at the very start', () => {
		expect(applySelfCorrection(', точнее на прод')).toBe('на прод');
		expect(applySelfCorrection('Ой нет, на прод')).toBe('На прод');
	});

	it('leaves ordinary uses of точнее, вернее and I mean alone', () => {
		for (const text of [
			'это работает точнее чем раньше',
			'он вернее всех',
			'I mean it works',
			'no wait time is needed',
		]) {
			expect(applySelfCorrection(text)).toBe(text);
		}
	});

	it('detects a leading marker for cross-utterance correction', () => {
		expect(startsWithCorrectionMarker('Ой нет, на прод')).toBe(true);
		expect(startsWithCorrectionMarker('на прод ой нет')).toBe(false);
	});

	it('returns the head when nothing follows the marker', () => {
		expect(applySelfCorrection('задеплой на стейдж, ой нет')).toBe(
			'задеплой на стейдж',
		);
	});

	it('applies several markers left to right', () => {
		expect(
			applySelfCorrection(
				'задеплой на стейдж, ой нет, на прод, точнее на тест',
			),
		).toBe('задеплой на тест');
	});

	it('keeps a sentence before a verb correction and capitalises the tail', () => {
		expect(
			applySelfCorrection('Открой файл. Отправь Пете, ой нет, сделай Васе'),
		).toBe('Открой файл. Сделай Васе');
	});

	it('keeps text when a bare точнее has no anchor', () => {
		const text = 'отправь отчёт, точнее новость';
		expect(applySelfCorrection(text)).toBe(text);
	});

	it('does not treat an ordinary нет, сделай as a correction', () => {
		for (const text of [
			'если тестов нет, сделай их',
			'Проверь тесты. Если нет, сделай их',
			'сделай быстрее, точнее, аккуратнее',
			'он, вернее всего, придёт',
		]) {
			expect(applySelfCorrection(text)).toBe(text);
		}
	});

	it('drops the whole clause for a strong marker with no shared word', () => {
		expect(applySelfCorrection('отправь отчёт, ой нет, новость')).toBe(
			'новость',
		);
	});
});

describe('formatSpokenLists', () => {
	it('converts consecutive ordinals into a numbered list with intro', () => {
		expect(
			formatSpokenLists(
				'Нужно сделать: первое, поправить тесты, второе, задеплоить, третье, написать changelog',
			),
		).toBe(
			'Нужно сделать:\n1. поправить тесты\n2. задеплоить\n3. написать changelog',
		);
	});

	it('handles English ordinals', () => {
		expect(
			formatSpokenLists('first, fix tests, second, ship it, third, relax'),
		).toBe('1. fix tests\n2. ship it\n3. relax');
		const unit = 'First, wait a second and retry';
		expect(formatSpokenLists(unit)).toBe(unit);
	});

	it('strips a leading "и" from list items', () => {
		expect(
			formatSpokenLists('первое, тесты, второе, и деплой, третье, релиз'),
		).toBe('1. тесты\n2. деплой\n3. релиз');
	});

	it('handles the пункт forms', () => {
		expect(formatSpokenLists('пункт один, яблоки, пункт два, груши')).toBe(
			'1. яблоки\n2. груши',
		);
	});

	it('returns text unchanged with a single ordinal', () => {
		const text = 'первое, и всё';
		expect(formatSpokenLists(text)).toBe(text);
	});

	it('returns text unchanged when the sequence does not start at first', () => {
		const text = 'второе, задеплоить, третье, changelog';
		expect(formatSpokenLists(text)).toBe(text);
	});

	it('returns text unchanged when markers are not consecutive', () => {
		const text = 'первое, a, третье, b';
		expect(formatSpokenLists(text)).toBe(text);
	});

	it('returns text unchanged when an item is empty', () => {
		const text = 'первое, второе, третье, c';
		expect(formatSpokenLists(text)).toBe(text);
	});
});

describe('ordinary sentences stay untouched', () => {
	it.each([
		'В таблице появилась новая строка.',
		'Файл должен заканчиваться на newline.',
		'Add a new line.',
		'Выводи каждый пункт с новой строки',
		'Смотри, не сделай хуже',
		'Задача не сложная, не сделай её слишком сложной',
		'Tell them no, wait until the review is done',
		'I am sorry I mean it',
		'Для этой задачи нет точнее инструмента, чем профайлер',
		'Нет точнее способа это измерить.',
		'Sorry, I mean it, this code is bad.',
		'Sorry I mean no offense, but this is wrong',
		'Мне кажется, нет, сделай лучше через хук.',
		'Не надо, нет, сделай это завтра.',
		'Первое время всё работало, второе обновление сломало.',
	])('%j', (text) => {
		expect(
			postProcessDictation(text, {
				selfCorrection: true,
				smartFormat: true,
				dictionary: [],
			}),
		).toBe(text);
	});
});

describe('expandSpokenNewlines', () => {
	it('replaces Russian newline phrases and swallows surrounding punctuation', () => {
		expect(expandSpokenNewlines('первая строка, новая строка, вторая')).toBe(
			'первая строка\nвторая',
		);
		expect(expandSpokenNewlines('текст, перенос строки, далее')).toBe(
			'текст\nдалее',
		);
		expect(expandSpokenNewlines('текст, с новой строки, далее')).toBe(
			'текст\nдалее',
		);
	});

	it('leaves the phrase alone inside ordinary prose', () => {
		for (const text of [
			'убери перенос строки в конце',
			'strip the trailing newline',
			'добавь new line после слова',
		]) {
			expect(expandSpokenNewlines(text)).toBe(text);
		}
	});

	it('replaces English newline phrases', () => {
		expect(expandSpokenNewlines('one, new line, two, newline, three')).toBe(
			'one\ntwo\nthree',
		);
	});

	it('maps paragraph phrases to a blank line', () => {
		expect(expandSpokenNewlines('one, новый абзац, two')).toBe('one\n\ntwo');
		expect(expandSpokenNewlines('one. new paragraph. two')).toBe('one\n\ntwo');
	});

	it('does not match phrases inside words', () => {
		const text = 'newlines and новаястрока';
		expect(expandSpokenNewlines(text)).toBe(text);
	});
});

describe('parseDictionary', () => {
	it('parses the supported separators and skips blanks and comments', () => {
		const raw = [
			'# comment',
			'',
			'тмгр => tmgr',
			'кубер -> Kubernetes',
			'деплой → deploy',
			'Пете\tPeter',
			'   ',
			'=> nothing',
		].join('\n');
		expect(parseDictionary(raw)).toEqual([
			{ said: 'тмгр', insert: 'tmgr' },
			{ said: 'кубер', insert: 'Kubernetes' },
			{ said: 'деплой', insert: 'deploy' },
			{ said: 'Пете', insert: 'Peter' },
		]);
	});

	it('turns \\n escapes into real newlines', () => {
		expect(parseDictionary('подпись => Best\\nAnna')).toEqual([
			{ said: 'подпись', insert: 'Best\nAnna' },
		]);
	});

	it('skips lines without a separator', () => {
		expect(parseDictionary('просто строка')).toEqual([]);
	});

	it('caps the number of entries at 500', () => {
		const raw = Array.from({ length: 600 }, (_, i) => `w${i} => x${i}`).join(
			'\n',
		);
		expect(parseDictionary(raw)).toHaveLength(500);
	});
});

describe('applyDictionary', () => {
	const entries = [
		{ said: 'тмгр', insert: 'tmgr' },
		{ said: 'ТМГР', insert: 'TMGR' },
		{ said: 'кубер', insert: 'Kubernetes' },
	];

	it('replaces whole phrases case-insensitively and keeps punctuation', () => {
		expect(applyDictionary('Открой (Тмгр), пожалуйста.', [entries[0]])).toBe(
			'Открой (tmgr), пожалуйста.',
		);
	});

	it('does not replace inside longer words', () => {
		expect(applyDictionary('тмгрово кубер', entries)).toBe(
			'тмгрово Kubernetes',
		);
	});

	it('prefers the longest matching said', () => {
		expect(
			applyDictionary('кубер', [
				{ said: 'кубер', insert: 'short' },
				{ said: 'кубер та', insert: 'long' },
			]),
		).toBe('short');
		expect(
			applyDictionary('кубер та', [
				{ said: 'кубер', insert: 'short' },
				{ said: 'кубер та', insert: 'long' },
			]),
		).toBe('long');
	});

	it('does not rescan inserted text', () => {
		expect(
			applyDictionary('a', [
				{ said: 'a', insert: 'b' },
				{ said: 'b', insert: 'c' },
			]),
		).toBe('b');
	});

	it('escapes regex metacharacters in said', () => {
		expect(
			applyDictionary('цена $5 (ок)', [{ said: '$5 (ок)', insert: 'five' }]),
		).toBe('цена five');
	});

	it('returns text unchanged for an empty dictionary', () => {
		expect(applyDictionary('текст', [])).toBe('текст');
	});

	it('is idempotent when inserts contain no said phrase', () => {
		const once = applyDictionary('тмгр и кубер', entries);
		expect(once).toBe('tmgr и Kubernetes');
		expect(applyDictionary(once, entries)).toBe(once);
	});
});

describe('postProcessDictation', () => {
	it('runs no stages when all options are off', () => {
		const text = 'точнее, первое, a, второе, b';
		expect(postProcessDictation(text, off)).toBe(text);
	});

	it('applies self-correction, lists, newlines and dictionary in order', () => {
		const out = postProcessDictation(
			'Итог: первое, тмгр, второе, деплой, третье, тест, новая строка',
			{
				selfCorrection: true,
				smartFormat: true,
				dictionary: [{ said: 'тмгр', insert: 'tmgr' }],
			},
		);
		expect(out).toBe('Итог:\n1. tmgr\n2. деплой\n3. тест');
	});

	it('lets a dictionary entry override a marker word', () => {
		expect(
			postProcessDictation('a, точнее a b', {
				selfCorrection: true,
				smartFormat: false,
				dictionary: [{ said: 'b', insert: 'B!' }],
			}),
		).toBe('a B!');
	});

	it('trims the result', () => {
		expect(
			postProcessDictation('  текст  ', {
				selfCorrection: false,
				smartFormat: false,
				dictionary: [],
			}),
		).toBe('текст');
	});
});
