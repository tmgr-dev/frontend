/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import { managerAllowCapture } from '../api';
import type { CaptureBlocked, RoomRef } from '../types';

jest.mock('../api', () => ({ managerAllowCapture: jest.fn() }));

const allowMock = managerAllowCapture as jest.MockedFunction<
	typeof managerAllowCapture
>;

const dir = join(__dirname, '..', 'components');

const toCjs = (code: string): string =>
	ts.transpileModule(code, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
			esModuleInterop: true,
		},
	}).outputText;

const run = (code: string, requireFn: (id: string) => unknown) => {
	const module = { exports: {} as Record<string, unknown> };
	new Function('module', 'exports', 'require', code)(
		module,
		module.exports,
		requireFn,
	);
	return module.exports;
};

const loadComponent = (name: string): Component => {
	const src = readFileSync(join(dir, `${name}.vue`), 'utf8');
	const { descriptor } = parse(src, { filename: `${name}.vue` });
	const script = compileScript(descriptor, { id: name });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename: `${name}.vue`,
		id: name,
	});
	const comp = run(toCjs(script.content), (id) => require(id))
		.default as Record<string, unknown>;
	const render = run(toCjs(template.code), (id) => require(id)).render;
	return { ...comp, render } as Component;
};

const CaptureBlockedBanner = loadComponent('CaptureBlockedBanner');

const session = (id: string): RoomRef => ({
	kind: 'session',
	machine: 'mx_local0000000000',
	session: id,
});

const mountBanner = (props: {
	room: RoomRef;
	blocked: CaptureBlocked;
	local?: boolean;
}) => {
	const host = document.createElement('div');
	document.body.appendChild(host);
	const i18n = createI18n({
		legacy: false,
		locale: 'en',
		messages: { en: { manager } },
	});
	const app = createApp({
		render: () =>
			h(CaptureBlockedBanner, {
				room: props.room,
				blocked: props.blocked,
				local: props.local ?? true,
			}),
	});
	app.use(i18n);
	app.mount(host);
	return {
		host,
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
};

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

const buttonNamed = (host: HTMLElement, text: string) =>
	Array.from(host.querySelectorAll<HTMLButtonElement>('button')).find(
		(b) => b.textContent?.trim() === text,
	);

describe('CaptureBlockedBanner', () => {
	beforeEach(() => {
		allowMock.mockReset();
		allowMock.mockResolvedValue(undefined);
	});

	it('names the agent and offers Allow and Not now for a local room', () => {
		const { host, unmount } = mountBanner({
			room: session('s_local0001'),
			blocked: { agent: 'claude', state: 'granted' },
		});
		expect(host.textContent).toContain(
			'Claude Code replies need permission to read its local logs',
		);
		expect(buttonNamed(host, 'Allow')).toBeDefined();
		expect(buttonNamed(host, 'Not now')).toBeDefined();
		unmount();
	});

	it('calls the command once with the room when the read logs choice is already granted', async () => {
		const room = session('s_local0002');
		const { host, unmount } = mountBanner({
			room,
			blocked: { agent: 'codex', state: 'granted' },
		});
		buttonNamed(host, 'Allow')!.click();
		await flush();
		expect(allowMock).toHaveBeenCalledTimes(1);
		expect(allowMock).toHaveBeenCalledWith(room);
		unmount();
	});

	it.each(['unset', 'denied'] as const)(
		'asks for confirmation first when the state is %s',
		async (state) => {
			const room = session(`s_confirm_${state}`);
			const { host, unmount } = mountBanner({
				room,
				blocked: { agent: 'agy', state },
			});
			buttonNamed(host, 'Allow')!.click();
			await flush();
			expect(allowMock).not.toHaveBeenCalled();
			expect(host.textContent).toContain(
				'Allow reading Antigravity logs on this computer. Reply text may be sent to Claude (Haiku) to detect questions.',
			);
			buttonNamed(host, 'Cancel')!.click();
			await flush();
			expect(buttonNamed(host, 'Allow')).toBeDefined();
			expect(allowMock).not.toHaveBeenCalled();

			buttonNamed(host, 'Allow')!.click();
			await flush();
			buttonNamed(host, 'Allow')!.click();
			await flush();
			expect(allowMock).toHaveBeenCalledTimes(1);
			expect(allowMock).toHaveBeenCalledWith(room);
			unmount();
		},
	);

	it('hides for that room after Not now', async () => {
		const room = session('s_local0004');
		const { host, unmount } = mountBanner({
			room,
			blocked: { agent: 'opencode', state: 'unset' },
		});
		buttonNamed(host, 'Not now')!.click();
		await flush();
		expect(host.querySelector('.cblock')).toBeNull();
		expect(allowMock).not.toHaveBeenCalled();
		unmount();

		const again = mountBanner({
			room,
			blocked: { agent: 'opencode', state: 'unset' },
		});
		expect(again.host.querySelector('.cblock')).toBeNull();
		again.unmount();
	});

	it('shows text only with the command for a room of another machine', () => {
		const { host, unmount } = mountBanner({
			room: session('s_remote0001'),
			blocked: { agent: 'claude', state: 'unset' },
			local: false,
		});
		expect(host.querySelectorAll('button')).toHaveLength(0);
		expect(host.textContent).toContain(
			'Claude Code replies need permission to read its local logs',
		);
		expect(host.textContent).toContain('tmgr usage consent allow');
		unmount();
	});

	it.each([
		[{ agent: 'codex', state: 'granted' }, 'AI Usage'],
		[{ agent: 'agy', state: 'granted' }, 'tmgr usage consent agy-allow'],
		[{ agent: 'opencode', state: 'denied' }, 'tmgr usage consent allow'],
		[
			{ agent: 'opencode', state: 'denied' },
			'tmgr usage consent opencode-allow',
		],
	] as [CaptureBlocked, string][])(
		'remote %j names the right command text',
		(blocked, expected) => {
			const { host, unmount } = mountBanner({
				room: session('s_remote0002'),
				blocked,
				local: false,
			});
			expect(host.textContent).toContain(expected);
			unmount();
		},
	);
});
