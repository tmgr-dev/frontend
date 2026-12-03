import {
	DEFAULT_SHORTCUTS,
	createRecentUrlGuard,
	describeAccelerator,
	eventToAccelerator,
	findConflict,
	mergeShortcuts,
	parseDeepLink,
	pickQuickAddWorkspace,
	primaryModifiersHint,
	registerShortcuts,
	sanitizeDeepLinkParams,
	shortcutActionsFor,
	splitQuickText,
	trayHotkeys,
	validateAccelerator,
} from '../desktopShortcuts';

const key = (code: string, mods: Partial<KeyboardEvent> = {}) =>
	({
		code,
		key: code,
		altKey: false,
		shiftKey: false,
		metaKey: false,
		ctrlKey: false,
		...mods,
	}) as KeyboardEvent;

describe('eventToAccelerator', () => {
	it('builds a Tauri accelerator from modifiers and the physical key', () => {
		expect(eventToAccelerator(key('Space', { altKey: true }))).toBe(
			'Alt+Space',
		);
		expect(
			eventToAccelerator(key('KeyT', { altKey: true, shiftKey: true })),
		).toBe('Alt+Shift+T');
		expect(eventToAccelerator(key('Digit1', { metaKey: true }), 'macos')).toBe(
			'Command+1',
		);
	});

	it('ignores a lone modifier press', () => {
		expect(eventToAccelerator(key('AltLeft', { altKey: true }))).toBeNull();
	});
});

describe('validateAccelerator', () => {
	it('requires a modifier', () => {
		expect(validateAccelerator('T')).toBe('needs-modifier');
		expect(validateAccelerator('Shift+T')).toBe('needs-modifier');
	});

	it('rejects system shortcuts', () => {
		expect(validateAccelerator('Command+Space')).toBe('reserved');
		expect(validateAccelerator('Command+Q')).toBe('reserved');
		expect(validateAccelerator('Command+Tab')).toBe('reserved');
	});

	it('accepts a free combination', () => {
		expect(validateAccelerator('Alt+Shift+T')).toBeNull();
	});
});

it('finds another action already using the same accelerator', () => {
	const config = mergeShortcuts({});
	expect(findConflict(config, 'timer', config.quickAdd.accelerator)).toBe(
		'quickAdd',
	);
	expect(findConflict(config, 'quickAdd', config.quickAdd.accelerator)).toBe(
		null,
	);
});

it('merges stored settings over defaults', () => {
	const merged = mergeShortcuts({
		timer: { accelerator: 'Control+T', enabled: false },
	});
	expect(merged.timer).toEqual({ accelerator: 'Control+T', enabled: false });
	expect(merged.quickAdd).toEqual(DEFAULT_SHORTCUTS.quickAdd);
});

it('enables every shortcut except terminal by default', () => {
	const { terminal, ...rest } = DEFAULT_SHORTCUTS;
	expect(Object.values(rest).every((s) => s.enabled)).toBe(true);
	expect(terminal.enabled).toBe(false);
});

it('describes an accelerator with macOS symbols', () => {
	expect(describeAccelerator('Alt+Shift+T', 'macos')).toBe('⌥⇧T');
	expect(describeAccelerator('Command+Control+Space', 'macos')).toBe('⌘⌃Space');
});

describe('off macOS', () => {
	it('describes an accelerator with Ctrl, Alt and Shift', () => {
		expect(describeAccelerator('Alt+Shift+T', 'windows')).toBe('Alt+Shift+T');
		expect(describeAccelerator('CommandOrControl+Shift+K', 'linux')).toBe(
			'Ctrl+Shift+K',
		);
		expect(describeAccelerator('Super+Space', 'windows')).toBe('Win+Space');
		expect(describeAccelerator('Super+Space', 'linux')).toBe('Super+Space');
	});

	it('records Ctrl as CommandOrControl and the Windows key as Super', () => {
		expect(eventToAccelerator(key('KeyK', { ctrlKey: true }), 'windows')).toBe(
			'CommandOrControl+K',
		);
		expect(eventToAccelerator(key('KeyK', { metaKey: true }), 'linux')).toBe(
			'Super+K',
		);
		expect(eventToAccelerator(key('KeyK', { ctrlKey: true }), 'macos')).toBe(
			'Control+K',
		);
	});

	it('accepts Ctrl and Super as primary modifiers and reserves Ctrl+C', () => {
		expect(validateAccelerator('CommandOrControl+Shift+K')).toBeNull();
		expect(validateAccelerator('Super+K')).toBeNull();
		expect(validateAccelerator('CommandOrControl+C')).toBe('reserved');
	});

	it('offers the screenshot shortcut on macOS only', () => {
		expect(shortcutActionsFor('macos')).toContain('screenshot');
		expect(shortcutActionsFor('windows')).not.toContain('screenshot');
		expect(shortcutActionsFor('linux')).not.toContain('screenshot');
	});

	it('drops the selection shortcut and words the modifier hint without macOS symbols', () => {
		expect(shortcutActionsFor('macos')).toContain('selection');
		expect(shortcutActionsFor('windows')).not.toContain('selection');
		expect(shortcutActionsFor('linux')).not.toContain('selection');
		expect(primaryModifiersHint('macos')).toBe('Use at least one of ⌘ ⌃ ⌥');
		expect(primaryModifiersHint('windows')).toBe(
			'Use at least one of Ctrl, Alt, Win',
		);
	});

	it('does not register the selection shortcut', async () => {
		const registered: string[] = [];
		const api = {
			register: async (accelerator: string) => {
				registered.push(accelerator);
			},
			unregister: async () => {},
		};
		const result = await registerShortcuts(
			api,
			DEFAULT_SHORTCUTS,
			() => {},
			'windows',
		);
		expect(registered).not.toContain(DEFAULT_SHORTCUTS.selection.accelerator);
		expect(result.status.selection).toBe('off');
		expect(result.status.quickAdd).toBe('ok');
	});
});

describe('parseDeepLink open', () => {
	it.each([
		['tmgr://open', null],
		['tmgr://open/', null],
		['tmgr://open?path=%2Fws%2Fboard', '/ws/board'],
		['tmgr://open?path=/ws/board', '/ws/board'],
		['tmgr://open?path=', null],
	])('parses %s', (url, path) => {
		expect(parseDeepLink(url)).toEqual({ type: 'open', path });
	});

	it.each([
		'tmgr://open?path=/a&path=/b',
		'tmgr://open?path=/a&x=1',
		'tmgr://open?x=1',
		'tmgr://open?path=/a#frag',
		'tmgr://open#frag',
		'tmgr://open?path=%E0%A4%A',
		'tmgr://openx',
	])('rejects %s', (url) => {
		expect(parseDeepLink(url)).toBeNull();
	});
});

describe('parseDeepLink pages', () => {
	it('parses workspace and slug', () => {
		expect(parseDeepLink('tmgr://page/work/ivan-petrov-a1b2')).toEqual({
			type: 'page',
			workspaceCode: 'work',
			slug: 'ivan-petrov-a1b2',
		});
		expect(parseDeepLink(' tmgr://page/my_ws-1/kontekst/ ')).toEqual({
			type: 'page',
			workspaceCode: 'my_ws-1',
			slug: 'kontekst',
		});
	});

	it('does not take the numeric storage form of a markdown link for a deep link', () => {
		expect(parseDeepLink('tmgr://page/123')).toBeNull();
		expect(parseDeepLink('tmgr://page/123/')).toBeNull();
	});

	it('rejects malformed links', () => {
		expect(parseDeepLink('tmgr://page/')).toBeNull();
		expect(parseDeepLink('tmgr://page//slug')).toBeNull();
		expect(parseDeepLink('tmgr://page/work/a/b')).toBeNull();
		expect(parseDeepLink('tmgr://page/work/a%2Fb')).toBeNull();
		expect(parseDeepLink('tmgr://page/work/a?x=1')).toBeNull();
		expect(parseDeepLink('tmgr://page/work/..')).toBeNull();
	});
});

describe('parseDeepLink', () => {
	it('recognises the social sign-in callback', () => {
		const code = 'c'.repeat(43);
		const state = 's'.repeat(43);
		expect(
			parseDeepLink(`tmgr://auth/callback?code=${code}&state=${state}`),
		).toEqual({ type: 'auth', code, state });
		expect(parseDeepLink('tmgr://auth/callback?code=x')).toBeNull();
	});

	it('extracts a task id', () => {
		expect(parseDeepLink('tmgr://task/9233')).toEqual({
			type: 'task',
			taskId: 9233,
		});
		expect(parseDeepLink('tmgr://task/9233/')).toEqual({
			type: 'task',
			taskId: 9233,
		});
	});

	it('extracts the workspace from app and web task links', () => {
		const expected = { type: 'task', taskId: 9233, workspaceCode: 'work' };
		expect(parseDeepLink('tmgr://task/work/9233')).toEqual(expected);
		expect(parseDeepLink('https://tmgr.dev/work/tasks/9233')).toEqual(expected);
	});

	it('ignores unknown links', () => {
		expect(parseDeepLink('tmgr://task/abc')).toBeNull();
		expect(parseDeepLink('https://tmgr.dev/task/1')).toBeNull();
		expect(parseDeepLink('tmgr://other/1')).toBeNull();
	});

	it('opens a plugin view, with query params as a flat string map', () => {
		expect(parseDeepLink('tmgr://plugin/acme.board/view/report')).toEqual({
			type: 'view',
			pluginId: 'acme.board',
			viewId: 'report',
			params: {},
		});
		expect(
			parseDeepLink('tmgr://plugin/acme.board/view/report?taskId=5&tab=done'),
		).toEqual({
			type: 'view',
			pluginId: 'acme.board',
			viewId: 'report',
			params: { taskId: '5', tab: 'done' },
		});
	});

	it('runs a plugin command, expanding the local id to the manifest command id', () => {
		expect(parseDeepLink('tmgr://plugin/acme.board/command/refresh')).toEqual({
			type: 'command',
			pluginId: 'acme.board',
			commandId: 'acme.board.refresh',
			params: {},
		});
	});

	it.each([
		'tmgr://plugin/acme.board/view/report/extra',
		'tmgr://plugin/Acme.Board/view/report',
		'tmgr://plugin/acme.board/view/re port',
		'tmgr://plugin/acme.board/view/re%2Fport',
		'tmgr://plugin/acme%2eboard/view/report',
		'tmgr://plugin/acme.board/other/report',
		'tmgr://plugin/acme.board/view/',
		'tmgr://plugin//view/report',
		'tmgr://plugin/acme.board/view/report#frag',
	])('rejects malformed plugin links: %s', (url) => {
		expect(parseDeepLink(url)).toBeNull();
	});

	it('rejects params that are not a flat, bounded string map', () => {
		expect(
			parseDeepLink('tmgr://plugin/acme.board/view/report?a=1&a=2'),
		).toBeNull();
		expect(
			parseDeepLink(`tmgr://plugin/acme.board/view/report?${'x'.repeat(41)}=1`),
		).toBeNull();
		expect(
			parseDeepLink(
				`tmgr://plugin/acme.board/view/report?v=${'x'.repeat(501)}`,
			),
		).toBeNull();
		const manyParams = Array.from({ length: 21 }, (_, i) => `p${i}=1`).join(
			'&',
		);
		expect(
			parseDeepLink(`tmgr://plugin/acme.board/view/report?${manyParams}`),
		).toBeNull();
	});
});

describe('sanitizeDeepLinkParams', () => {
	it.each(['__proto__', 'constructor', 'prototype'])(
		'rejects %s as a param key',
		(key) => {
			expect(sanitizeDeepLinkParams([[key, 'x']])).toBeNull();
		},
	);

	it('keeps an ordinary key as a plain, harmless own key', () => {
		const params = sanitizeDeepLinkParams([['taskId', '5']]);
		expect(Object.getPrototypeOf(params)).toBeNull();
		expect(params).toEqual({ taskId: '5' });
	});
});

describe('createRecentUrlGuard', () => {
	it('treats the same url within the window as a duplicate, a new url or the same one later as not', () => {
		let now = 1000;
		const isDuplicate = createRecentUrlGuard(() => now);
		expect(isDuplicate('tmgr://task/1')).toBe(false);
		now += 1000;
		expect(isDuplicate('tmgr://task/1')).toBe(true);
		now += 10_000;
		expect(isDuplicate('tmgr://task/1')).toBe(false);
		expect(isDuplicate('tmgr://task/2')).toBe(false);
	});
});

describe('splitQuickText', () => {
	it('uses short single-line text as the title', () => {
		expect(splitQuickText('  Fix login  ')).toEqual({
			title: 'Fix login',
			note: '',
		});
	});

	it('moves long or multi-line text into the note', () => {
		const text = 'First line\nsecond line';
		expect(splitQuickText(text)).toEqual({ title: 'First line', note: text });
		const long = 'x'.repeat(200);
		const split = splitQuickText(long);
		expect(split.title.length).toBeLessThanOrEqual(120);
		expect(split.note).toBe(long);
	});
});

describe('pickQuickAddWorkspace', () => {
	const workspaces = [{ id: 1 }, { id: 56 }, { id: 58 }];

	it('prefers the remembered workspace', () => {
		expect(pickQuickAddWorkspace(workspaces, 58, 56)).toBe(58);
	});

	it('falls back to the current workspace when the remembered one is gone', () => {
		expect(pickQuickAddWorkspace(workspaces, 999, 56)).toBe(56);
		expect(pickQuickAddWorkspace(workspaces, null, 56)).toBe(56);
	});

	it('falls back to the first workspace', () => {
		expect(pickQuickAddWorkspace(workspaces, null, null)).toBe(1);
		expect(pickQuickAddWorkspace([], null, null)).toBeNull();
	});
});

describe('registerShortcuts', () => {
	type Handler = (event: { state: string }) => void;

	const fakeGlobalShortcuts = () => {
		const grabbed = new Map<string, Handler>();
		return {
			grabbed,
			register: async (accelerator: string, handler: Handler) => {
				if (grabbed.has(accelerator)) {
					throw new Error(`RegisterEventHotKey failed for ${accelerator}`);
				}
				grabbed.set(accelerator, handler);
			},
			unregister: async (accelerator: string) => {
				grabbed.delete(accelerator);
			},
		};
	};

	it('registers every enabled shortcut and reports disabled ones as off', async () => {
		const api = fakeGlobalShortcuts();
		const config = {
			...DEFAULT_SHORTCUTS,
			selection: { accelerator: 'Alt+Shift+C', enabled: false },
			terminal: { accelerator: 'Alt+Shift+X', enabled: true },
		};

		const result = await registerShortcuts(api, config, () => {}, 'macos');

		expect(result.status).toEqual({
			quickAdd: 'ok',
			timer: 'ok',
			screenshot: 'ok',
			selection: 'off',
			manager: 'ok',
			decisions: 'ok',
			terminal: 'ok',
		});
		expect(result.registered).toEqual([
			'Alt+Space',
			'Alt+Shift+T',
			'Alt+Shift+S',
			'Alt+Shift+M',
			'Alt+Shift+D',
			'Alt+Shift+X',
		]);
	});

	it('takes the shortcuts back after a page reload left them grabbed by the previous page', async () => {
		const api = fakeGlobalShortcuts();
		const previousPage: string[] = [];
		await registerShortcuts(
			api,
			DEFAULT_SHORTCUTS,
			(action) => previousPage.push(action),
			'macos',
		);

		const reloadedPage: string[] = [];
		const result = await registerShortcuts(
			api,
			DEFAULT_SHORTCUTS,
			(action) => reloadedPage.push(action),
			'macos',
		);

		expect(result.status).toEqual({
			quickAdd: 'ok',
			timer: 'ok',
			screenshot: 'ok',
			selection: 'ok',
			manager: 'ok',
			decisions: 'ok',
			terminal: 'off',
		});
		api.grabbed.get('Alt+Space')?.({ state: 'Pressed' });
		expect(reloadedPage).toEqual(['quickAdd']);
		expect(previousPage).toEqual([]);
	});

	it('never calls unregisterAll and leaves shortcuts registered by Rust alone', async () => {
		const api = fakeGlobalShortcuts();
		const unregisterAll = jest.fn();
		const spiedApi = Object.assign(api, { unregisterAll });
		const unregistered: string[] = [];
		const unregister = api.unregister;
		api.unregister = async (accelerator: string) => {
			unregistered.push(accelerator);
			return unregister(accelerator);
		};
		api.grabbed.set('Control+Shift+Space', () => {});

		await registerShortcuts(spiedApi, DEFAULT_SHORTCUTS, () => {}, 'macos');
		await registerShortcuts(spiedApi, DEFAULT_SHORTCUTS, () => {}, 'macos');

		expect(unregisterAll).not.toHaveBeenCalled();
		expect(unregistered).not.toContain('Control+Shift+Space');
		expect(unregistered.length).toBeGreaterThan(0);
		expect(api.grabbed.has('Control+Shift+Space')).toBe(true);
	});

	it('fires only on press, not on release', async () => {
		const api = fakeGlobalShortcuts();
		const fired: string[] = [];
		await registerShortcuts(
			api,
			DEFAULT_SHORTCUTS,
			(action) => fired.push(action),
			'macos',
		);

		api.grabbed.get('Alt+Shift+T')?.({ state: 'Released' });
		api.grabbed.get('Alt+Shift+T')?.({ state: 'Pressed' });

		expect(fired).toEqual(['timer']);
	});

	it('marks a shortcut another app holds as taken', async () => {
		const api = fakeGlobalShortcuts();
		const register = api.register;
		api.register = async (accelerator, handler) => {
			if (accelerator === 'Alt+Space') throw new Error('taken by another app');
			return register(accelerator, handler);
		};

		const result = await registerShortcuts(
			api,
			DEFAULT_SHORTCUTS,
			() => {},
			'macos',
		);

		expect(result.status.quickAdd).toBe('taken');
		expect(result.registered).not.toContain('Alt+Space');
	});
});

describe('Terminal hotkey', () => {
	it('defaults to Alt+Shift+X, off', () => {
		expect(DEFAULT_SHORTCUTS.terminal).toEqual({
			accelerator: 'Alt+Shift+X',
			enabled: false,
		});
	});

	it('is offered on every platform', () => {
		expect(shortcutActionsFor('macos')).toContain('terminal');
		expect(shortcutActionsFor('windows')).toContain('terminal');
	});

	it('keeps a stored config without it valid', () => {
		expect(
			mergeShortcuts({ timer: { accelerator: 'Control+T', enabled: true } })
				.terminal,
		).toEqual(DEFAULT_SHORTCUTS.terminal);
	});

	it('stays off when upgrading a stored config with other keys enabled', () => {
		const merged = mergeShortcuts({
			quickAdd: { accelerator: 'Alt+Space', enabled: true },
			timer: { accelerator: 'Alt+Shift+T', enabled: true },
			manager: { accelerator: 'Alt+Shift+M', enabled: true },
		});
		expect(merged.terminal.enabled).toBe(false);
		expect(merged.timer.enabled).toBe(true);
	});

	it('keeps a stored enabled terminal hotkey', () => {
		expect(
			mergeShortcuts({
				terminal: { accelerator: 'Alt+Shift+X', enabled: true },
			}).terminal.enabled,
		).toBe(true);
	});

	it('reports a conflict with another action', () => {
		const config = mergeShortcuts({
			manager: { accelerator: 'Alt+Shift+X', enabled: true },
		});
		expect(findConflict(config, 'terminal', 'Alt+Shift+X')).toBe('manager');
	});
});

describe('Manager and Decisions hotkeys', () => {
	it('default to combinations that apps and macOS leave alone', () => {
		expect(DEFAULT_SHORTCUTS.manager.accelerator).toBe('Alt+Shift+M');
		expect(DEFAULT_SHORTCUTS.decisions.accelerator).toBe('Alt+Shift+D');
		const taken = ['Command+Shift+M', 'Command+Shift+D'];
		expect(taken).not.toContain(DEFAULT_SHORTCUTS.manager.accelerator);
		expect(taken).not.toContain(DEFAULT_SHORTCUTS.decisions.accelerator);
	});

	it('are offered where their windows exist', () => {
		expect(shortcutActionsFor('macos')).toEqual(
			expect.arrayContaining(['manager', 'decisions']),
		);
		expect(shortcutActionsFor('windows')).toContain('manager');
		expect(shortcutActionsFor('windows')).not.toContain('decisions');
	});

	it('keep a stored config without the new actions valid', () => {
		const merged = mergeShortcuts({
			timer: { accelerator: 'Control+T', enabled: true },
		});
		expect(merged.manager).toEqual(DEFAULT_SHORTCUTS.manager);
		expect(merged.decisions).toEqual(DEFAULT_SHORTCUTS.decisions);
	});

	it('reject a recorded combination already used by the other window', () => {
		const config = mergeShortcuts({
			decisions: { accelerator: 'Alt+Shift+M', enabled: true },
		});
		expect(findConflict(config, 'manager', 'Alt+Shift+M')).toBe('decisions');
	});

	it('are registered with the other shortcuts and report a taken key', async () => {
		const calls: string[] = [];
		const api = {
			unregister: async () => {},
			register: async (accelerator: string) => {
				if (accelerator === 'Alt+Shift+M') throw new Error('taken');
				calls.push(accelerator);
			},
		};
		const result = await registerShortcuts(
			api,
			DEFAULT_SHORTCUTS,
			() => {},
			'macos',
		);
		expect(result.status.manager).toBe('taken');
		expect(result.status.decisions).toBe('ok');
		expect(calls).toContain('Alt+Shift+D');
	});

	it('show only registered hotkeys in the tray', () => {
		const status = { manager: 'taken', decisions: 'ok' } as const;
		expect(trayHotkeys(DEFAULT_SHORTCUTS, status)).toEqual({
			manager: null,
			decisions: 'Alt+Shift+D',
			terminal: null,
		});
		expect(trayHotkeys(DEFAULT_SHORTCUTS, { decisions: 'off' })).toEqual({
			manager: null,
			decisions: null,
			terminal: null,
		});
	});

	it('show the terminal hotkey in the tray once registered', () => {
		expect(trayHotkeys(DEFAULT_SHORTCUTS, { terminal: 'ok' }).terminal).toBe(
			'Alt+Shift+X',
		);
	});
});
