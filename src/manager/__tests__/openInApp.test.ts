/**
 * @jest-environment jsdom
 */
import { invoke } from '@tauri-apps/api/core';
import {
	BROWSER_ALIASES,
	closeOpenInMenu,
	EDITOR_ALIASES,
	extractLinks,
	extractPaths,
	findLastLink,
	findLastPath,
	handleOpenInClick,
	handleOpenInContextMenu,
	isAbsolutePath,
	loadOpenApps,
	openApps,
	openInMenu,
	resolveOpenTarget,
} from '../openInApp';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));

const mockInvoke = invoke as jest.MockedFunction<typeof invoke>;
const BOTH = { links: true, paths: true };

describe('extractLinks', () => {
	it('returns http(s) URLs in order, unique, trimming trailing punctuation', () => {
		const md =
			'see https://a.example/x. and [docs](https://tmgr.dev/docs), again https://a.example/x';
		expect(extractLinks(md)).toEqual([
			'https://a.example/x',
			'https://tmgr.dev/docs',
		]);
	});

	it('ignores fenced code, inline code and non-http schemes', () => {
		const md = [
			'```',
			'https://hidden.example',
			'```',
			'`https://inline.example`',
			'mailto:me@example.com ftp://files.example',
			'https://shown.example',
		].join('\n');
		expect(extractLinks(md)).toEqual(['https://shown.example']);
	});
});

describe('extractPaths', () => {
	it('finds absolute POSIX paths in text and exact inline code', () => {
		const md =
			'open /srv/app/src/main.ts, then `/var/log/app.log` and /etc/hosts.';
		expect(extractPaths(md)).toEqual([
			'/srv/app/src/main.ts',
			'/var/log/app.log',
			'/etc/hosts',
		]);
	});

	it('skips URL path parts, dates, fractions, single segments and fenced code', () => {
		const md = [
			'https://tmgr.dev/docs/guide and 12/03/2026 and 1/2',
			'/single and //double/slash',
			'```',
			'/fenced/path/here',
			'```',
		].join('\n');
		expect(extractPaths(md)).toEqual([]);
	});

	it('does not take paths from inline code that is not a single path', () => {
		expect(extractPaths('run `cd /a/b && ls` now')).toEqual([]);
	});

	it('rejects dot segments', () => {
		expect(isAbsolutePath('/a/../b')).toBe(false);
		expect(isAbsolutePath('/a/b/c')).toBe(true);
	});
});

describe('findLastLink and findLastPath', () => {
	const messages = [
		{ id: 'm1', body: 'first https://one.example', roomLocal: true },
		{
			id: 'm2',
			body: 'two https://two.example and https://three.example',
			roomLocal: true,
		},
		{ id: 'm3', body: 'no link here', roomLocal: true },
	];

	it('returns the last link of the newest message that has one', () => {
		expect(findLastLink(messages)).toEqual({
			messageId: 'm2',
			url: 'https://three.example',
		});
		expect(findLastLink([])).toBeNull();
	});

	it('returns the newest path with the room locality, without filtering remote rooms', () => {
		const list = [
			{ id: 'a', body: 'at /local/one/file.txt', roomLocal: true },
			{ id: 'b', body: 'remote /remote/host/file.txt', roomLocal: false },
			{ id: 'c', body: 'nothing', roomLocal: false },
		];
		expect(findLastPath(list)).toEqual({
			messageId: 'b',
			value: '/remote/host/file.txt',
			roomLocal: false,
		});
		expect(findLastPath(list.slice(0, 1))).toEqual({
			messageId: 'a',
			value: '/local/one/file.txt',
			roomLocal: true,
		});
	});
});

describe('spoken-name aliases', () => {
	it('maps RU and EN browser names to allowlist ids', () => {
		expect(BROWSER_ALIASES['хроме']).toBe('chrome');
		expect(BROWSER_ALIASES['chrome']).toBe('chrome');
		expect(BROWSER_ALIASES['сафари']).toBe('safari');
		expect(BROWSER_ALIASES['файрфокс']).toBe('firefox');
		expect(BROWSER_ALIASES['арк']).toBe('arc');
		expect(BROWSER_ALIASES['брэйв']).toBe('brave');
		expect(BROWSER_ALIASES['эдж']).toBe('edge');
		expect(BROWSER_ALIASES['зен']).toBe('zen');
		expect(BROWSER_ALIASES['опера']).toBe('opera');
		expect(BROWSER_ALIASES['вивальди']).toBe('vivaldi');
	});

	it('maps editor and finder names', () => {
		expect(EDITOR_ALIASES['вс код']).toBe('vscode');
		expect(EDITOR_ALIASES['visual studio code']).toBe('vscode');
		expect(EDITOR_ALIASES['курсор']).toBe('cursor');
		expect(EDITOR_ALIASES['зед']).toBe('zed');
		expect(EDITOR_ALIASES['файндер']).toBe('finder');
		expect(EDITOR_ALIASES['finder']).toBe('finder');
	});
});

describe('loadOpenApps', () => {
	beforeEach(() => {
		mockInvoke.mockReset();
		openApps.value = null;
	});

	it('caches the detected apps and exposes them reactively', async () => {
		mockInvoke.mockResolvedValue({
			supported: true,
			browsers: [{ id: 'chrome', label: 'Chrome' }],
			editors: [],
			finder: true,
		});
		await loadOpenApps(true);
		await loadOpenApps();
		expect(mockInvoke).toHaveBeenCalledTimes(1);
		expect(mockInvoke).toHaveBeenCalledWith('manager_open_apps');
		expect(openApps.value?.supported).toBe(true);
	});

	it('returns null when the command fails', async () => {
		mockInvoke.mockRejectedValue(new Error('boom'));
		await expect(loadOpenApps(true)).resolves.toBeNull();
		expect(openApps.value).toBeNull();
	});
});

describe('click and contextmenu handlers', () => {
	beforeEach(() => {
		closeOpenInMenu();
		document.body.innerHTML = '';
	});

	const fire = (
		el: Element,
		type: 'click' | 'contextmenu',
		scope = BOTH,
	): MouseEvent => {
		const ev = new MouseEvent(type, { bubbles: true, cancelable: true });
		el.dispatchEvent(ev);
		if (type === 'click') handleOpenInClick(ev, scope);
		else handleOpenInContextMenu(ev, scope);
		return ev;
	};

	it('opens the menu from an open-in button for a valid path when the scope allows it', () => {
		document.body.innerHTML =
			'<div><button class="open-in-btn" data-open-kind="path" data-open-value="/a/b/c.ts">▾</button></div>';
		const btn = document.querySelector<HTMLElement>('.open-in-btn')!;
		const ev = fire(btn, 'click');
		expect(ev.defaultPrevented).toBe(true);
		expect(openInMenu.open).toBe(true);
		expect(openInMenu.target).toEqual({ kind: 'path', value: '/a/b/c.ts' });
		expect(openInMenu.anchor).toBe(btn);
	});

	it('refuses path targets when the room is not local', () => {
		document.body.innerHTML =
			'<button class="open-in-btn" data-open-kind="path" data-open-value="/a/b/c.ts">▾</button>';
		fire(document.querySelector('.open-in-btn')!, 'click', {
			links: true,
			paths: false,
		});
		expect(openInMenu.open).toBe(false);
	});

	it('toggles closed when the same button is clicked again', () => {
		document.body.innerHTML =
			'<button class="open-in-btn" data-open-kind="link" data-open-value="https://a.example">▾</button>';
		const btn = document.querySelector<HTMLElement>('.open-in-btn')!;
		fire(btn, 'click');
		fire(btn, 'click');
		expect(openInMenu.open).toBe(false);
	});

	it('does not open for a tampered non-absolute path value', () => {
		document.body.innerHTML =
			'<button class="open-in-btn" data-open-kind="path" data-open-value="../etc">▾</button>';
		fire(document.querySelector('.open-in-btn')!, 'click');
		expect(openInMenu.open).toBe(false);
	});

	it('opens the path menu on contextmenu of a stamped path span only', () => {
		document.body.innerHTML =
			'<span class="open-path" data-open-path="/x/y/z"><code>/x/y/z</code></span><button class="open-in-btn" data-open-kind="path" data-open-value="/x/y/z">▾</button>';
		const span = document.querySelector<HTMLElement>('[data-open-path]')!;
		const ev = fire(span.firstElementChild!, 'contextmenu');
		expect(ev.defaultPrevented).toBe(true);
		expect(openInMenu.target).toEqual({ kind: 'path', value: '/x/y/z' });
		expect(openInMenu.anchor).toBe(document.querySelector('.open-in-btn'));
	});

	it('leaves contextmenu alone for a plain span with a path-looking class', () => {
		document.body.innerHTML = '<span class="open-path">/etc/passwd</span>';
		const ev = fire(document.querySelector('.open-path')!, 'contextmenu');
		expect(ev.defaultPrevented).toBe(false);
		expect(openInMenu.open).toBe(false);
	});

	it('opens the link menu on contextmenu of an http link and respects the link scope', () => {
		document.body.innerHTML = '<a href="https://tmgr.dev/docs">docs</a>';
		const link = document.querySelector('a')!;
		const denied = fire(link, 'contextmenu', { links: false, paths: false });
		expect(denied.defaultPrevented).toBe(false);
		expect(openInMenu.open).toBe(false);

		fire(link, 'contextmenu');
		expect(openInMenu.target).toEqual({
			kind: 'link',
			value: 'https://tmgr.dev/docs',
		});
		expect(openInMenu.anchor).toBe(link);
	});
});

describe('resolveOpenTarget links in the reader', () => {
	const apps = {
		supported: true,
		browsers: [{ id: 'chrome', label: 'Chrome' }],
		editors: [],
		finder: true,
	};
	const messages = [
		{ id: 'm1', body: 'See https://a.example/one', roomLocal: true },
		{ id: 'm2', body: 'And https://b.example/two', roomLocal: true },
	];

	it('prefers the expanded message for scope this', () => {
		const cmd = {
			kind: 'open-link' as const,
			app: 'chrome' as const,
			which: 'last' as const,
			scope: 'this' as const,
		};
		const hit = resolveOpenTarget(cmd, { messages, expandedId: 'm1', apps });
		expect(hit).toMatchObject({ ok: true, value: 'https://a.example/one' });
		const plain = resolveOpenTarget(
			{ ...cmd, scope: undefined },
			{ messages, expandedId: 'm1', apps },
		);
		expect(plain).toMatchObject({ ok: true, value: 'https://b.example/two' });
	});

	it('reports an unknown spoken app as app-not-found with the word', () => {
		const input = { messages, expandedId: null, apps };
		expect(
			resolveOpenTarget(
				{ kind: 'open-link', app: null, which: 'last', unknownApp: 'курсоре' },
				input,
			),
		).toEqual({ ok: false, error: 'app-not-found:курсоре' });
		expect(
			resolveOpenTarget(
				{ kind: 'open-path', app: null, scope: 'file', unknownApp: 'Netscape' },
				input,
			),
		).toEqual({ ok: false, error: 'app-not-found:Netscape' });
	});
});
