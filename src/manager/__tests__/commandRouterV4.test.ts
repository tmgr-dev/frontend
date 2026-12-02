import { routeVoiceInput, type VoiceCommand } from '../stt/commandRouter';
import { normalizeTechTerms } from '../stt/techNormalize';

const opts = { rooms: [] };

const positive: Array<[string, VoiceCommand]> = [
	['новая строка', { kind: 'insert-newline' }],
	['Перенос строки.', { kind: 'insert-newline' }],
	['с новой строки', { kind: 'insert-newline' }],
	['new line', { kind: 'insert-newline' }],
	['newline', { kind: 'insert-newline' }],
	['Новая строка, пожалуйста', { kind: 'insert-newline' }],
	['новый абзац', { kind: 'insert-paragraph' }],
	['New paragraph!', { kind: 'insert-paragraph' }],
	['в начало', { kind: 'scroll-top' }],
	['в начало текста', { kind: 'cursor-start' }],
	['курсор в начало', { kind: 'cursor-start' }],
	['go to the start', { kind: 'cursor-start' }],
	['cursor to start', { kind: 'cursor-start' }],
	['to the beginning', { kind: 'cursor-start' }],
	['в конец', { kind: 'scroll-bottom' }],
	['в конец текста', { kind: 'cursor-end' }],
	['курсор в конец', { kind: 'cursor-end' }],
	['go to the end', { kind: 'cursor-end' }],
	['cursor to end', { kind: 'cursor-end' }],
	[
		'после слова привет вставь мир',
		{ kind: 'insert-after-word', word: 'привет', text: 'мир' },
	],
	[
		'после слова "тмгр" добавь Фронтенд',
		{ kind: 'insert-after-word', word: 'тмгр', text: 'Фронтенд' },
	],
	[
		'после слова «деплой» вставь проверку',
		{ kind: 'insert-after-word', word: 'деплой', text: 'проверку' },
	],
	[
		'after the word deploy insert the fix',
		{ kind: 'insert-after-word', word: 'deploy', text: 'the fix' },
	],
	[
		'after the word API insert Redis',
		{ kind: 'insert-after-word', word: 'API', text: 'Redis' },
	],
	[
		'сделай реплай на сообщение про деплой',
		{ kind: 'reply-to-fragment', query: 'деплой' },
	],
	[
		'реплай на сообщение про базу',
		{ kind: 'reply-to-fragment', query: 'базу' },
	],
	[
		'ответь на сообщение про миграцию',
		{ kind: 'reply-to-fragment', query: 'миграцию' },
	],
	[
		'ответь на сообщение со словами тест падает',
		{ kind: 'reply-to-fragment', query: 'тест падает' },
	],
	[
		'reply to the message about login',
		{ kind: 'reply-to-fragment', query: 'login' },
	],
	[
		'reply to message about login',
		{ kind: 'reply-to-fragment', query: 'login' },
	],
	[
		'скопируй последнее сообщение',
		{ kind: 'copy-message', which: 'last', plain: false },
	],
	[
		'скопируй предпоследнее сообщение',
		{ kind: 'copy-message', which: 'previous', plain: false },
	],
	[
		'скопируй предыдущее сообщение',
		{ kind: 'copy-message', which: 'previous', plain: false },
	],
	[
		'скопируй последнее сообщение как обычный текст',
		{ kind: 'copy-message', which: 'last', plain: true },
	],
	[
		'скопируй предыдущее сообщение без форматирования',
		{ kind: 'copy-message', which: 'previous', plain: true },
	],
	[
		'copy the last message',
		{ kind: 'copy-message', which: 'last', plain: false },
	],
	['copy last message', { kind: 'copy-message', which: 'last', plain: false }],
	[
		'copy the previous message',
		{ kind: 'copy-message', which: 'previous', plain: false },
	],
	[
		'copy the last message as plain text',
		{ kind: 'copy-message', which: 'last', plain: true },
	],
	['скопируй код', { kind: 'copy-code', which: 'last' }],
	['скопируй последний сниппет', { kind: 'copy-code', which: 'last' }],
	['скопируй последний блок кода', { kind: 'copy-code', which: 'last' }],
	['скопируй первый сниппет', { kind: 'copy-code', which: 'first' }],
	['скопируй первый блок кода', { kind: 'copy-code', which: 'first' }],
	['скопируй второй сниппет', { kind: 'copy-code', which: 2 }],
	['скопируй третий сниппет', { kind: 'copy-code', which: 3 }],
	['скопируй сниппет два', { kind: 'copy-code', which: 2 }],
	['скопируй сниппет номер два', { kind: 'copy-code', which: 2 }],
	['copy code', { kind: 'copy-code', which: 'last' }],
	['copy the first snippet', { kind: 'copy-code', which: 'first' }],
	['copy the last code block', { kind: 'copy-code', which: 'last' }],
	['copy snippet 2', { kind: 'copy-code', which: 2 }],
];

const negative: string[] = [
	'мне нужно чтобы ты скопируй файл в папку',
	'скопируй файл в папку',
	'я скопируй последнее сообщение',
	'скопируй',
	'copy the message to the clipboard',
	'добавь новая строка в конце файла',
	'я вставлю код после слова',
	'после слова',
	'after lunch we insert the spec',
	'After lunch insert the notes',
	'ответь мне на сообщение',
	'я хочу в начало документа добавить заголовок',
	'надо дописать в конец файла',
	'the meeting ends and we reply to message about it later',
];

describe('commandRouter v4 positive phrases', () => {
	it.each(positive)('routes %j', (text, expected) => {
		expect(routeVoiceInput(text, opts)).toEqual(expected);
	});
});

describe('commandRouter v4 ordinary dictation stays dictate', () => {
	it.each(negative)('keeps %j as dictate', (text) => {
		expect(routeVoiceInput(text, opts).kind).toBe('dictate');
	});
});

describe('commandRouter v4 insert-after-word text normalization', () => {
	it('normalizes tech terms in the inserted text when enabled', () => {
		expect(
			routeVoiceInput('after the word API insert react router', {
				...opts,
				techNormalize: true,
			}),
		).toEqual({
			kind: 'insert-after-word',
			word: 'API',
			text: normalizeTechTerms('react router'),
		});
	});

	it('keeps inserted text raw when normalization is off', () => {
		expect(
			routeVoiceInput('after the word API insert react router', {
				...opts,
				techNormalize: false,
			}),
		).toEqual({
			kind: 'insert-after-word',
			word: 'API',
			text: 'react router',
		});
	});
});
