/**
 * @jest-environment jsdom
 */
import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { renderToString } from '@vue/server-renderer';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createSSRApp } from 'vue';
import {
	extractClickableFilePath,
	formatFileSize,
	isConflictError,
	isPathWithinCwd,
	isPlausibleRelativeFilePath,
} from '../silentFiles';

const mockInvoke = jest.fn();

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
	Channel: jest.fn(),
}));

const loadDrawer = () => {
	const filename = join(__dirname, '../components/SilentFileDrawer.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'silent-file-drawer' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'silent-file-drawer',
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const transpile = (code: string) =>
		ts.transpileModule(code, {
			compilerOptions: {
				module: ts.ModuleKind.CommonJS,
				target: ts.ScriptTarget.ES2020,
			},
		}).outputText;
	const run = (code: string) => {
		const module = { exports: {} as Record<string, any> };
		new Function('require', 'module', 'exports', transpile(code))(
			(id: string) => {
				if (id === '../api') return require('../api');
				if (id === '../silentFiles') return require('../silentFiles');
				if (id === './Icon.vue') {
					return {
						default: {
							name: 'ManagerIcon',
							props: ['name'],
							template: '<svg />',
						},
					};
				}
				return require(id);
			},
			module,
			module.exports,
		);
		return module.exports;
	};
	return {
		...run(script.content).default,
		render: run(template.code).render,
	};
};

beforeEach(async () => {
	mockInvoke.mockReset();
	await setLocale('en', { persist: false });
});

describe('SilentFileDrawer', () => {
	it('renders the Hidden from chat badge in EN and RU', async () => {
		const Drawer = loadDrawer();
		const enHtml = await renderToString(
			createSSRApp(Drawer, { cwd: '/work/repo' }).use(i18n),
		);
		expect(enHtml).toContain('data-testid="silent-file-drawer"');
		expect(enHtml).toContain('data-testid="silent-file-badge"');
		expect(enHtml).toContain('Hidden from chat');
		expect(enHtml).toContain('data-testid="silent-file-picker"');

		await setLocale('ru', { persist: false });
		const ruHtml = await renderToString(
			createSSRApp(Drawer, { cwd: '/work/repo' }).use(i18n),
		);
		expect(ruHtml).toContain('Невидимо для чата');
	});

	it('opens, edits, saves via Cmd+S, and never invokes chat or PTY send commands', async () => {
		const Drawer = loadDrawer();
		mockInvoke.mockImplementation((cmd: string) => {
			if (cmd === 'manager_session_read_file') {
				return Promise.resolve({
					path: '/work/repo/src/app.ts',
					rel_path: 'src/app.ts',
					content: 'const x = 1;\n',
					size_bytes: 13,
					modified_ms: 1700000000000,
					read_only: false,
				});
			}
			if (cmd === 'manager_session_write_file') {
				return Promise.resolve({
					path: '/work/repo/src/app.ts',
					rel_path: 'src/app.ts',
					size_bytes: 13,
					modified_ms: 1700000005000,
				});
			}
			throw new Error(`unexpected command: ${cmd}`);
		});

		const ctx: Record<string, any> = {
			...Drawer.data.call({ initialPath: 'src/app.ts' }),
			cwd: '/work/repo',
			initialPath: 'src/app.ts',
			$refs: {},
			$nextTick: (fn: () => void) => Promise.resolve().then(fn),
			$emit: jest.fn(),
			focusEditor: jest.fn(),
			focusSearch: jest.fn(),
			showSavedNotice: Drawer.methods.showSavedNotice,
			save: Drawer.methods.save,
			togglePicker: Drawer.methods.togglePicker,
			requestClose: Drawer.methods.requestClose,
		};
		Object.defineProperty(ctx, 'isDirty', {
			get() {
				return Drawer.computed.isDirty.call(ctx);
			},
		});
		Object.defineProperty(ctx, 'canSave', {
			get() {
				return Drawer.computed.canSave.call(ctx);
			},
		});

		await Drawer.methods.openFile.call(ctx, 'src/app.ts');
		expect(ctx.currentFile?.rel_path).toBe('src/app.ts');
		expect(ctx.isDirty).toBe(false);
		expect(ctx.canSave).toBe(false);

		ctx.draft = 'const x = 2;\n';
		expect(ctx.isDirty).toBe(true);
		expect(ctx.canSave).toBe(true);

		const keyEvent = new KeyboardEvent('keydown', {
			key: 's',
			metaKey: true,
			cancelable: true,
		});
		Drawer.methods.onDrawerKeydown.call(ctx, keyEvent);
		await new Promise((r) => setTimeout(r, 0));

		expect(keyEvent.defaultPrevented).toBe(true);
		expect(mockInvoke).toHaveBeenCalledWith('manager_session_write_file', {
			cwd: '/work/repo',
			path: 'src/app.ts',
			content: 'const x = 2;\n',
			expectedModifiedMs: 1700000000000,
			force: false,
		});
		expect(ctx.isDirty).toBe(false);
		expect(ctx.savedNotice).toBe(true);
		expect(ctx.currentFile?.modified_ms).toBe(1700000005000);

		const invokedCmds = mockInvoke.mock.calls.map((c) => c[0]);
		expect(invokedCmds).toEqual([
			'manager_session_read_file',
			'manager_session_write_file',
		]);
		expect(invokedCmds).not.toContain('manager_send');
		expect(invokedCmds).not.toContain('manager_pty_input');
	});

	it('handles optimistic mtime conflict with Reload and Overwrite options', async () => {
		const Drawer = loadDrawer();
		mockInvoke
			.mockRejectedValueOnce(
				new Error('conflict: file changed on disk (expected 100, current 200)'),
			)
			.mockResolvedValueOnce({
				path: '/work/repo/notes.md',
				rel_path: 'notes.md',
				size_bytes: 9,
				modified_ms: 300,
			});

		const ctx: Record<string, any> = {
			...Drawer.data.call({ initialPath: 'notes.md' }),
			cwd: '/work/repo',
			currentFile: {
				path: '/work/repo/notes.md',
				rel_path: 'notes.md',
				content: 'old',
				size_bytes: 3,
				modified_ms: 100,
				read_only: false,
			},
			draft: 'new draft',
			savedContent: 'old',
			showSavedNotice: Drawer.methods.showSavedNotice,
		};

		await Drawer.methods.save.call(ctx, false);
		expect(ctx.conflict).toBe(true);
		expect(ctx.error).toBe('');

		await Drawer.methods.save.call(ctx, true);
		expect(ctx.conflict).toBe(false);
		expect(ctx.savedContent).toBe('new draft');
		expect(mockInvoke).toHaveBeenLastCalledWith('manager_session_write_file', {
			cwd: '/work/repo',
			path: 'notes.md',
			content: 'new draft',
			expectedModifiedMs: 100,
			force: true,
		});
	});

	it('lists session files via manager_session_list_files', async () => {
		const Drawer = loadDrawer();
		mockInvoke.mockResolvedValueOnce([
			{ rel_path: 'src/index.ts', size_bytes: 512, modified_ms: 1000 },
		]);

		const ctx: Record<string, any> = {
			...Drawer.data.call({ initialPath: null }),
			cwd: '/work/repo',
			query: 'index',
		};

		await Drawer.methods.fetchFiles.call(ctx);
		expect(mockInvoke).toHaveBeenCalledWith('manager_session_list_files', {
			cwd: '/work/repo',
			query: 'index',
			limit: 200,
		});
		expect(ctx.entries).toHaveLength(1);
		expect(ctx.entries[0].rel_path).toBe('src/index.ts');
	});

	it('preserves dirty state if the user edits while a save is in flight', async () => {
		const Drawer = loadDrawer();
		let resolveWrite!: (v: unknown) => void;
		mockInvoke.mockImplementationOnce(
			() =>
				new Promise((resolve) => {
					resolveWrite = resolve;
				}),
		);

		const ctx: Record<string, any> = {
			...Drawer.data.call({ initialPath: 'a.ts' }),
			cwd: '/work/repo',
			currentFile: {
				path: '/work/repo/a.ts',
				rel_path: 'a.ts',
				content: 'v1',
				size_bytes: 2,
				modified_ms: 100,
				read_only: false,
			},
			draft: 'v2',
			savedContent: 'v1',
			showSavedNotice: Drawer.methods.showSavedNotice,
		};
		Object.defineProperty(ctx, 'isDirty', {
			get() {
				return Drawer.computed.isDirty.call(ctx);
			},
		});

		const savePromise = Drawer.methods.save.call(ctx, false);
		ctx.draft = 'v3-typed-during-save';
		resolveWrite({
			path: '/work/repo/a.ts',
			rel_path: 'a.ts',
			size_bytes: 2,
			modified_ms: 200,
		});
		await savePromise;

		expect(ctx.savedContent).toBe('v2');
		expect(ctx.draft).toBe('v3-typed-during-save');
		expect(ctx.isDirty).toBe(true);
	});
});

describe('silentFiles helpers', () => {
	it('extracts clickable paths inside cwd and blocks escapes', () => {
		const root = document.createElement('div');
		root.innerHTML =
			'<span class="open-path" data-open-path="/work/repo/src/main.ts"><code>/work/repo/src/main.ts</code></span>' +
			'<button class="open-in-btn">▾</button>' +
			'<span class="open-path" data-open-path="/etc/passwd">/etc/passwd</span>' +
			'<p>Edit <code id="rel">src/App.vue:42:5</code> or <code id="esc">../secret.env</code></p>' +
			'<pre><code id="block">src/ignored.ts</code></pre>';

		const insideSpan = root.querySelectorAll('.open-path')[0];
		const outsideSpan = root.querySelectorAll('.open-path')[1];
		const dropdownBtn = root.querySelector('.open-in-btn')!;
		const relCode = root.querySelector('#rel')!;
		const escCode = root.querySelector('#esc')!;
		const blockCode = root.querySelector('#block')!;

		expect(extractClickableFilePath(insideSpan, '/work/repo')).toBe(
			'/work/repo/src/main.ts',
		);
		expect(extractClickableFilePath(outsideSpan, '/work/repo')).toBeNull();
		expect(extractClickableFilePath(dropdownBtn, '/work/repo')).toBeNull();
		expect(extractClickableFilePath(relCode, '/work/repo')).toBe('src/App.vue');
		expect(extractClickableFilePath(escCode, '/work/repo')).toBeNull();
		expect(extractClickableFilePath(blockCode, '/work/repo')).toBeNull();
	});

	it('validates helper predicates', () => {
		expect(isPathWithinCwd('/work/repo/a.ts', '/work/repo')).toBe(true);
		expect(isPathWithinCwd('/work/repo2/a.ts', '/work/repo')).toBe(false);
		expect(isPlausibleRelativeFilePath('src/foo.rs:12')).toBe(true);
		expect(isPlausibleRelativeFilePath('https://example.com/a.ts')).toBe(false);
		expect(isConflictError(new Error('conflict: changed'))).toBe(true);
		expect(isConflictError(new Error('permission denied'))).toBe(false);
		expect(formatFileSize(512)).toBe('512 B');
		expect(formatFileSize(2048)).toBe('2.0 KB');
	});
});
