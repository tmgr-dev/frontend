import { routeVoiceInput, type VoiceCommand } from '../stt/commandRouter';
import {
	defaultVoiceLlmSettings,
	resolveAmbiguousCommand,
} from '../stt/voiceLlm';

const rooms = [
	{ key: 'r-chrome', title: 'Хром', slug: 'chrome' },
	{ key: 'r-link', title: 'Link checker', slug: 'link-checker' },
	{ key: 'r-cursor', title: 'Курсор', slug: 'cursor' },
	{ key: 'r-netscape', title: 'Нетскейп', slug: 'netscape' },
];

const route = (text: string, numbersActive = false): VoiceCommand =>
	routeVoiceInput(text, { rooms, numbersActive });

const positive: Array<[string, VoiceCommand]> = [
	['открой последнюю ссылку', { kind: 'open-link', app: null, which: 'last' }],
	[
		'открой последнюю ссылку в хроме',
		{ kind: 'open-link', app: 'chrome', which: 'last' },
	],
	[
		'открой последнюю ссылку в сафари',
		{ kind: 'open-link', app: 'safari', which: 'last' },
	],
	[
		'открой последнюю ссылку в браузере',
		{ kind: 'open-link', app: null, which: 'last' },
	],
	[
		'открой предыдущую ссылку в файрфоксе',
		{ kind: 'open-link', app: 'firefox', which: 'previous' },
	],
	[
		'открой пожалуйста последнюю ссылку',
		{ kind: 'open-link', app: null, which: 'last' },
	],
	[
		'покажи последний файл в Finder',
		{ kind: 'open-path', app: 'finder', scope: 'file' },
	],
	[
		'покажи последний файл в файндере',
		{ kind: 'open-path', app: 'finder', scope: 'file' },
	],
	[
		'открой последний файл в курсоре',
		{ kind: 'open-path', app: 'cursor', scope: 'file' },
	],
	[
		'открой последний файл в VS Code',
		{ kind: 'open-path', app: 'vscode', scope: 'file' },
	],
	[
		'открой папку в VS Code',
		{ kind: 'open-path', app: 'vscode', scope: 'folder' },
	],
	[
		'открой папку в Cursor',
		{ kind: 'open-path', app: 'cursor', scope: 'folder' },
	],
	['открой папку в Zed', { kind: 'open-path', app: 'zed', scope: 'folder' }],
	[
		'открой папку в Finder',
		{ kind: 'open-path', app: 'finder', scope: 'folder' },
	],
	[
		'покажи папку в файндере',
		{ kind: 'open-path', app: 'finder', scope: 'folder' },
	],
	['открой это в Cursor', { kind: 'open-path', app: 'cursor', scope: 'this' }],
	['открой это в VS Code', { kind: 'open-path', app: 'vscode', scope: 'this' }],
	['открой это в Zed', { kind: 'open-path', app: 'zed', scope: 'this' }],
	['открой это в Finder', { kind: 'open-path', app: 'finder', scope: 'this' }],
	[
		'открой это в хроме',
		{ kind: 'open-link', app: 'chrome', which: 'last', scope: 'this' },
	],
	['open the last link', { kind: 'open-link', app: null, which: 'last' }],
	[
		'open the last link in Chrome',
		{ kind: 'open-link', app: 'chrome', which: 'last' },
	],
	[
		'open the previous link in Firefox',
		{ kind: 'open-link', app: 'firefox', which: 'previous' },
	],
	[
		'show the last file in Finder',
		{ kind: 'open-path', app: 'finder', scope: 'file' },
	],
	[
		'open the last file in Cursor',
		{ kind: 'open-path', app: 'cursor', scope: 'file' },
	],
	[
		'open the folder in VS Code',
		{ kind: 'open-path', app: 'vscode', scope: 'folder' },
	],
	[
		'show the folder in Finder',
		{ kind: 'open-path', app: 'finder', scope: 'folder' },
	],
	['open this in Cursor', { kind: 'open-path', app: 'cursor', scope: 'this' }],
	[
		'open this in Chrome',
		{ kind: 'open-link', app: 'chrome', which: 'last', scope: 'this' },
	],
];

describe('voice open-in-app routing', () => {
	it.each(positive)('routes "%s" to the open-in-app command', (text, cmd) => {
		expect(route(text)).toEqual(cmd);
	});

	it.each(positive)(
		'"%s" never reaches room switching, even with a room named like the browser',
		(text) => {
			expect(['switch-room', 'room-not-found']).not.toContain(route(text).kind);
		},
	);

	it('keeps number commands when the numbers overlay is active', () => {
		expect(route('открой 3', true)).toEqual({ kind: 'number-open', n: 3 });
		expect(route('открой последнюю ссылку', true)).toEqual({
			kind: 'open-link',
			app: null,
			which: 'last',
		});
	});

	it('leaves unrelated "open" phrases unchanged', () => {
		expect(route('открой чат Хром')).toEqual({
			kind: 'switch-room',
			roomKey: 'r-chrome',
			roomTitle: 'Хром',
		});
		expect(route('открой артефакты')).toEqual({ kind: 'open-artifacts' });
	});

	const unknown: Array<[string, VoiceCommand]> = [
		[
			'открой последнюю ссылку в курсоре',
			{ kind: 'open-link', app: null, which: 'last', unknownApp: 'курсоре' },
		],
		[
			'открой последнюю ссылку в constructor',
			{
				kind: 'open-link',
				app: null,
				which: 'last',
				unknownApp: 'constructor',
			},
		],
		[
			'открой папку в нетскейпе',
			{
				kind: 'open-path',
				app: null,
				scope: 'folder',
				unknownApp: 'нетскейпе',
			},
		],
		[
			'open the folder in Netscape',
			{ kind: 'open-path', app: null, scope: 'folder', unknownApp: 'Netscape' },
		],
		[
			'покажи последний файл в хроме',
			{ kind: 'open-path', app: null, scope: 'file', unknownApp: 'хроме' },
		],
		[
			'open this in Netscape',
			{ kind: 'open-path', app: null, scope: 'this', unknownApp: 'Netscape' },
		],
	];

	it.each(unknown)(
		'keeps an unknown app word in "%s" as an open command with unknownApp',
		(text, cmd) => {
			const routed = route(text);
			expect(['switch-room', 'room-not-found']).not.toContain(routed.kind);
			expect(routed).toEqual(cmd);
		},
	);

	it('never lets the LLM router return open-in-app commands', async () => {
		const llm = {
			...defaultVoiceLlmSettings(),
			enabled: true,
			baseUrl: '',
			builtinModel: 'qwen-3.5-4b',
		};
		for (const reply of [
			'{"kind":"open-link","app":"chrome","which":"last"}',
			'{"kind":"open-path","app":"finder","scope":"file"}',
		]) {
			const transport = jest.fn().mockResolvedValue(reply);
			await expect(
				resolveAmbiguousCommand(
					'открой последнюю ссылку',
					rooms,
					llm,
					transport,
				),
			).resolves.toBeNull();
		}
	});
});
