/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { TextEncoder } from 'util';
import { createApp, h, nextTick, reactive, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import enManager from '../../locales/en/manager.json';
import ruManager from '../../locales/ru/manager.json';
import { RIGHT_PANEL_HIDE_AT } from '../panelWidths';
import type {
	ArtifactCard as ArtifactCardType,
	ArtifactDocument,
	ArtifactSummary,
	ArtifactVersionMeta,
	RoomRef,
} from '../types';

if (typeof globalThis.TextEncoder === 'undefined') {
	Object.assign(globalThis, { TextEncoder });
}

const mockRead = jest.fn();
const mockVersions = jest.fn();
const mockWrite = jest.fn();
const mockRollback = jest.fn();
const mockOpenExternalUrl = jest.fn((..._args: unknown[]) => Promise.resolve());

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));
jest.mock('../api', () => ({
	managerArtifactRead: (...args: unknown[]) => mockRead(...args),
	managerArtifactVersions: (...args: unknown[]) => mockVersions(...args),
	managerArtifactWrite: (...args: unknown[]) => mockWrite(...args),
	managerArtifactRollback: (...args: unknown[]) => mockRollback(...args),
	managerOpenExternalUrl: (...args: unknown[]) => mockOpenExternalUrl(...args),
}));

const dir = join(__dirname, '..', 'components');
const cache = new Map<string, Component>();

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

const load = (name: string): Component => {
	const hit = cache.get(name);
	if (hit) return hit;
	const filename = join(dir, `${name}.vue`);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: name });
	const scriptExports = run(toCjs(script.content), localRequire);
	const comp = (scriptExports.default ?? scriptExports) as Component & {
		render?: unknown;
	};
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: name,
		compilerOptions: { mode: 'module' },
	});
	const tplExports = run(toCjs(tpl.code), localRequire);
	comp.render = tplExports.render;
	cache.set(name, comp);
	return comp;
};

const localRequire = (id: string): unknown => {
	if (id.endsWith('.vue'))
		return load(id.replace(/^.*\//, '').replace('.vue', ''));
	if (id === './viewHelpers') return require('../components/viewHelpers');
	if (id === './trust/trustHelpers')
		return require('../components/trust/trustHelpers');
	if (id === '../api') return require('../api');
	if (id === '../artifacts') return require('../artifacts');
	if (id === '../format') return require('../format');
	if (id === '../types') return require('../types');
	if (id === '@/decisions/markdown') return require('../../decisions/markdown');
	return require(id);
};

const makeI18n = (locale: 'en' | 'ru' = 'en') =>
	createI18n({
		legacy: true,
		locale,
		messages: { en: { manager: enManager }, ru: { manager: ruManager } },
	});

const flush = async () => {
	await Promise.resolve();
	await Promise.resolve();
	await nextTick();
	await Promise.resolve();
	await nextTick();
};

const room: RoomRef = { kind: 'session', machine: 'mac', session: 's1' };

const summaries: ArtifactSummary[] = [
	{
		name: 'older.md',
		mime: 'text/markdown',
		latest_version: 1,
		version_count: 1,
		updated_at_ms: 1000,
		updated_by: 'agent',
		size: 12,
		added_lines: 1,
		removed_lines: 0,
		summary: 'Initial draft',
	},
	{
		name: 'today-features.md',
		mime: 'text/markdown',
		latest_version: 2,
		version_count: 2,
		updated_at_ms: 5000,
		updated_by: 'agent',
		size: 42,
		added_lines: 3,
		removed_lines: 1,
		summary: 'Added inline viewer plan',
	},
];

const makeDoc = (
	name: string,
	version: number,
	latestVersion: number,
	content: string,
): ArtifactDocument => ({
	name,
	mime: 'text/markdown',
	version,
	latest_version: latestVersion,
	author: 'agent',
	ts_ms: 5000,
	size: content.length,
	sha256: `sha-${name}-${version}`,
	added_lines: 2,
	removed_lines: 0,
	content,
});

const makeVersions = (count: number): { versions: ArtifactVersionMeta[] } => ({
	versions: Array.from({ length: count }, (_, idx) => ({
		version: idx + 1,
		mime: 'text/markdown',
		author: idx === 0 ? 'agent' : 'user',
		ts_ms: 1000 + idx * 1000,
		size: 20,
		sha256: `sha-${idx + 1}`,
		added_lines: 2,
		removed_lines: 0,
	})),
});

describe('inline artifact viewer/editor & expanded modal', () => {
	beforeEach(() => {
		jest.clearAllMocks();
	});

	it('auto-opens the most-recently-updated artifact inline in ArtifactsTab', async () => {
		mockRead.mockResolvedValue(
			makeDoc(
				'today-features.md',
				2,
				2,
				'# Today Features\n\nShip inline art.',
			),
		);
		mockVersions.mockResolvedValue(makeVersions(2));

		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactsTab'), {
					room,
					items: summaries,
					hasRoom: true,
					viewMode: 'viewer',
				}),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		expect(mockRead).toHaveBeenCalledWith(room, 'today-features.md', undefined);
		expect(
			el.querySelector('.artifact-viewer-title')?.textContent?.trim(),
		).toBe('today-features.md');
		expect(el.textContent).toContain('Today Features');
		expect(el.textContent).toContain('All (2)');
		expect(el.textContent).toContain('Expand');
		expect(el.textContent).toContain('New');

		app.unmount();
		el.remove();
	});

	it('toggles back to list view via All (N) and selects another artifact inline', async () => {
		mockRead.mockResolvedValue(
			makeDoc('today-features.md', 2, 2, '# Today Features'),
		);
		mockVersions.mockResolvedValue(makeVersions(2));

		const state = reactive({
			viewMode: 'viewer' as 'viewer' | 'list' | 'create',
			selectedName: '',
		});
		const onList = jest.fn(() => {
			state.viewMode = 'list';
		});
		const onSelect = jest.fn((payload: { name: string }) => {
			state.selectedName = payload.name;
			state.viewMode = 'viewer';
		});

		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactsTab'), {
					room,
					items: summaries,
					hasRoom: true,
					selectedName: state.selectedName,
					viewMode: state.viewMode,
					onList,
					onSelect,
				}),
		}).use(makeI18n('ru'));
		app.mount(el);
		await flush();

		const backBtn = el.querySelector<HTMLButtonElement>('.artifacts-back-btn');
		expect(backBtn?.textContent).toContain('Все (2)');
		backBtn?.click();
		await flush();

		expect(onList).toHaveBeenCalledTimes(1);
		const rows = Array.from(
			el.querySelectorAll<HTMLButtonElement>('.artifact-row'),
		);
		expect(rows).toHaveLength(2);
		expect(rows[1].classList.contains('active')).toBe(true);

		mockRead.mockResolvedValueOnce(makeDoc('older.md', 1, 1, '# Older doc'));
		mockVersions.mockResolvedValueOnce(makeVersions(1));
		rows[0].click();
		await flush();

		expect(onSelect).toHaveBeenCalledWith({ name: 'older.md' });
		expect(mockRead).toHaveBeenLastCalledWith(room, 'older.md', undefined);
		expect(
			el.querySelector('.artifact-viewer-title')?.textContent?.trim(),
		).toBe('older.md');

		app.unmount();
		el.remove();
	});

	it('expands inline artifact into ArtifactDialog preserving mode and version', async () => {
		mockRead.mockImplementation(
			async (_room: RoomRef, name: string, version?: number) => {
				if (version === 1) {
					return makeDoc(name, 1, 2, 'line A\nline B');
				}
				return makeDoc(name, 2, 2, 'line A\nline C');
			},
		);
		mockVersions.mockResolvedValue(makeVersions(2));

		const expanded: Record<string, unknown>[] = [];
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactsTab'), {
					room,
					items: summaries,
					hasRoom: true,
					selectedName: 'today-features.md',
					viewMode: 'viewer',
					onExpand: (payload: Record<string, unknown>) =>
						expanded.push(payload),
				}),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		// Switch inline viewer to Diff mode first.
		const diffTab = Array.from(
			el.querySelectorAll<HTMLButtonElement>('[role="tab"]'),
		).find((b) => b.textContent?.trim() === 'Diff');
		expect(diffTab).toBeTruthy();
		diffTab!.click();
		await flush();

		const expandBtn = el.querySelector<HTMLButtonElement>(
			'.artifacts-expand-btn',
		);
		expandBtn?.click();
		await flush();

		expect(expanded).toHaveLength(1);
		expect(expanded[0]).toMatchObject({
			name: 'today-features.md',
			version: 2,
			mode: 'diff',
			create: false,
		});

		// Now mount ArtifactDialog with the expanded payload and verify it opens in Diff mode at v2.
		const modalEl = document.createElement('div');
		document.body.appendChild(modalEl);
		const modalApp = createApp({
			render: () =>
				h(load('ArtifactDialog'), {
					room,
					initialName: expanded[0].name,
					initialVersion: expanded[0].version,
					initialMode: expanded[0].mode,
					create: false,
				}),
		}).use(makeI18n('en'));
		modalApp.mount(modalEl);
		await flush();

		const modalDiffTab = Array.from(
			modalEl.querySelectorAll<HTMLButtonElement>('[role="tab"]'),
		).find((b) => b.textContent?.trim() === 'Diff');
		expect(modalDiffTab?.getAttribute('aria-selected')).toBe('true');
		expect(modalEl.querySelector('.artifact-diff-pre')).not.toBeNull();

		modalApp.unmount();
		modalEl.remove();
		app.unmount();
		el.remove();
	});

	it('syncs edits and rollbacks from ArtifactDialog back to inline ArtifactsTab immediately', async () => {
		let latestDoc = makeDoc('today-features.md', 2, 2, 'v2 body');
		let versionCount = 2;

		mockRead.mockImplementation(
			async (_room: RoomRef, name: string, version?: number) => {
				if (version === 1) return makeDoc(name, 1, versionCount, 'v1 body');
				return latestDoc;
			},
		);
		mockVersions.mockImplementation(async () => makeVersions(versionCount));
		mockWrite.mockImplementation(async () => {
			versionCount = 3;
			latestDoc = makeDoc('today-features.md', 3, 3, 'v3 updated body');
			return latestDoc;
		});
		mockRollback.mockImplementation(async () => {
			versionCount = 4;
			latestDoc = {
				...makeDoc('today-features.md', 4, 4, 'v1 body'),
				rolled_back_from: 1,
			};
			return latestDoc;
		});

		const state = reactive({
			refreshToken: 0,
			modalOpen: true,
			modalVersion: undefined as number | undefined,
		});

		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h('div', [
					h(load('ArtifactsTab'), {
						room,
						items: summaries,
						hasRoom: true,
						selectedName: 'today-features.md',
						viewMode: 'viewer',
						refreshToken: state.refreshToken,
					}),
					state.modalOpen
						? h(load('ArtifactDialog'), {
								room,
								initialName: 'today-features.md',
								initialVersion: state.modalVersion,
								initialMode: 'edit',
								onSaved: () => {
									state.refreshToken += 1;
								},
								onClose: () => {
									state.modalOpen = false;
								},
							})
						: null,
				]),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		expect(el.querySelector('.artifacts-tab')?.textContent).toContain(
			'v2 body',
		);

		// Save v3 inside the expanded modal.
		const modalTextarea = el.querySelector<HTMLTextAreaElement>(
			'.artifact-dialog textarea',
		);
		expect(modalTextarea).not.toBeNull();
		modalTextarea!.value = 'v3 updated body';
		modalTextarea!.dispatchEvent(new Event('input'));
		await nextTick();
		el.querySelector<HTMLFormElement>('.artifact-dialog form')?.dispatchEvent(
			new Event('submit', { cancelable: true }),
		);
		await flush();

		expect(mockWrite).toHaveBeenCalledTimes(1);
		// Close modal and verify inline panel already shows v3 updated body.
		state.modalOpen = false;
		await flush();
		expect(el.querySelector('.artifacts-tab')?.textContent).toContain(
			'v3 updated body',
		);

		// Re-open modal at v1 and rollback to v1 -> produces v4 and syncs inline panel.
		state.modalVersion = 1;
		state.modalOpen = true;
		await flush();
		const rollbackBtn = el.querySelector<HTMLButtonElement>(
			'.artifact-dialog .artifact-banner-info button',
		);
		expect(rollbackBtn).not.toBeNull();
		rollbackBtn!.click();
		await flush();

		expect(mockRollback).toHaveBeenCalledTimes(1);
		state.modalOpen = false;
		await flush();
		expect(el.querySelector('.artifacts-tab')?.textContent).toContain(
			'v1 body',
		);
		const inlineSelect = el.querySelector<HTMLSelectElement>(
			'.artifacts-tab .artifact-ver-select',
		);
		expect(inlineSelect?.value).toBe('4');

		app.unmount();
		el.remove();
	});

	it('opens ArtifactCard clicks inline in DetailPanel and switches tab to artifacts', async () => {
		mockRead.mockResolvedValue(
			makeDoc('today-features.md', 2, 2, '# Inline from card'),
		);
		mockVersions.mockResolvedValue(makeVersions(2));

		const card: ArtifactCardType = {
			v: 1,
			name: 'today-features.md',
			version: 2,
			action: 'updated',
			author: 'agent',
			added_lines: 4,
			removed_lines: 1,
			size: 512,
			summary: 'Refined design',
		};

		const state = reactive({
			tab: 'session',
			viewport: RIGHT_PANEL_HIDE_AT + 200,
			inlineName: '',
			inlineVersion: undefined as number | undefined,
			inlineViewMode: 'viewer' as 'viewer' | 'list' | 'create',
			dialog: null as { name: string; version?: number } | null,
		});

		const openArtifact = (payload: { name: string; version?: number }) => {
			if (state.viewport <= RIGHT_PANEL_HIDE_AT) {
				state.dialog = payload;
				return;
			}
			state.inlineName = payload.name;
			state.inlineVersion = payload.version;
			state.inlineViewMode = 'viewer';
			state.tab = 'artifacts';
		};

		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h('div', [
					h(load('ArtifactCard'), {
						card,
						onOpen: openArtifact,
					}),
					h(load('DetailPanel'), {
						tab: state.tab,
						rooms: [],
						info: {
							room,
							title: 'Session 1',
							unread: 0,
							local: true,
						},
						artifacts: summaries,
						artifactName: state.inlineName,
						artifactVersion: state.inlineVersion,
						artifactViewMode: state.inlineViewMode,
					}),
				]),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		expect(state.tab).toBe('session');
		el.querySelector<HTMLButtonElement>('.artifact-card')?.click();
		await flush();

		expect(state.tab).toBe('artifacts');
		expect(state.dialog).toBeNull();
		expect(mockRead).toHaveBeenCalledWith(room, 'today-features.md', 2);
		expect(el.querySelector('.det')?.textContent).toContain('Inline from card');

		// On narrow viewport where right panel is hidden, clicking ArtifactCard falls back to modal.
		state.viewport = RIGHT_PANEL_HIDE_AT - 100;
		el.querySelector<HTMLButtonElement>('.artifact-card')?.click();
		await flush();
		expect(state.dialog).toEqual({ name: 'today-features.md', version: 2 });

		app.unmount();
		el.remove();
	});

	it('supports inline create mode in ArtifactsTab (+ New, Cancel, Save)', async () => {
		mockWrite.mockResolvedValue(makeDoc('spec.md', 1, 1, '# New spec'));
		mockVersions.mockResolvedValue(makeVersions(1));

		const savedDocs: ArtifactDocument[] = [];
		const state = reactive({
			viewMode: 'create' as 'viewer' | 'list' | 'create',
		});

		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactsTab'), {
					room,
					items: summaries,
					hasRoom: true,
					viewMode: state.viewMode,
					onSaved: (doc: ArtifactDocument) => savedDocs.push(doc),
					onList: () => {
						state.viewMode = 'list';
					},
				}),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		const nameInput = el.querySelector<HTMLInputElement>(
			'#mgr-artifact-inline-name',
		);
		const contentInput = el.querySelector<HTMLTextAreaElement>(
			'#mgr-artifact-inline-content',
		);
		expect(nameInput).not.toBeNull();
		expect(contentInput).not.toBeNull();

		nameInput!.value = 'spec.md';
		nameInput!.dispatchEvent(new Event('input'));
		contentInput!.value = '# New spec';
		contentInput!.dispatchEvent(new Event('input'));
		await nextTick();

		el.querySelector<HTMLFormElement>('form')?.dispatchEvent(
			new Event('submit', { cancelable: true }),
		);
		await flush();

		expect(mockWrite).toHaveBeenCalledWith({
			room,
			name: 'spec.md',
			content: '# New spec',
			summary: undefined,
			expectedVersion: 0,
		});
		expect(savedDocs).toHaveLength(1);
		expect(savedDocs[0].name).toBe('spec.md');

		app.unmount();
		el.remove();
	});

	it('preserves newly selected version when clicking Expand before version read resolves', async () => {
		let resolveV1!: (doc: ArtifactDocument) => void;
		mockRead.mockImplementation(
			(_room: RoomRef, name: string, version?: number) => {
				if (version === 1) {
					return new Promise<ArtifactDocument>((resolve) => {
						resolveV1 = resolve;
					});
				}
				return Promise.resolve(makeDoc(name, 2, 2, 'v2 content'));
			},
		);
		mockVersions.mockResolvedValue(makeVersions(2));

		const expanded: Record<string, unknown>[] = [];
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactsTab'), {
					room,
					items: summaries,
					hasRoom: true,
					selectedName: 'today-features.md',
					viewMode: 'viewer',
					onExpand: (payload: Record<string, unknown>) =>
						expanded.push(payload),
				}),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		const select = el.querySelector<HTMLSelectElement>('.artifact-ver-select');
		expect(select?.value).toBe('2');
		select!.value = '1';
		select!.dispatchEvent(new Event('change'));
		await nextTick();

		// Click Expand BEFORE v1 read resolves.
		el.querySelector<HTMLButtonElement>('.artifacts-expand-btn')?.click();
		await nextTick();

		expect(expanded).toHaveLength(1);
		expect(expanded[0]).toMatchObject({
			name: 'today-features.md',
			version: 1,
		});

		resolveV1(makeDoc('today-features.md', 1, 2, 'v1 content'));
		await flush();
		app.unmount();
		el.remove();
	});

	it('prevents delayed refreshVersions from artifact A overwriting artifact B versions', async () => {
		let resolveDelayedVersionsA!: (v: {
			versions: ArtifactVersionMeta[];
		}) => void;
		let versionsACalls = 0;

		mockRead.mockImplementation(async (_room: RoomRef, name: string) =>
			makeDoc(name, name === 'today-features.md' ? 2 : 1, 2, `body ${name}`),
		);
		mockVersions.mockImplementation((_room: RoomRef, name: string) => {
			if (name === 'today-features.md') {
				versionsACalls += 1;
				if (versionsACalls === 2) {
					return new Promise((resolve) => {
						resolveDelayedVersionsA = resolve;
					});
				}
				return Promise.resolve(makeVersions(2));
			}
			return Promise.resolve(makeVersions(1));
		});
		mockWrite.mockResolvedValue(makeDoc('today-features.md', 3, 3, 'v3 saved'));

		const state = reactive({ selectedName: 'today-features.md' });
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactsTab'), {
					room,
					items: summaries,
					hasRoom: true,
					selectedName: state.selectedName,
					viewMode: 'viewer',
				}),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		// Enter edit and save artifact A (triggers delayed refreshVersions for A).
		const editTab = Array.from(
			el.querySelectorAll<HTMLButtonElement>('[role="tab"]'),
		).find((b) => b.textContent?.trim() === 'Edit');
		editTab!.click();
		await nextTick();
		el.querySelector<HTMLFormElement>('form')?.dispatchEvent(
			new Event('submit', { cancelable: true }),
		);
		await flush();

		// Switch to artifact B before A's refreshVersions resolves.
		state.selectedName = 'older.md';
		await flush();
		expect(el.querySelectorAll('.artifact-ver-select option').length).toBe(1);

		// Now resolve delayed versions for A (with 3 versions) — must NOT overwrite B.
		resolveDelayedVersionsA(makeVersions(3));
		await flush();
		expect(el.querySelectorAll('.artifact-ver-select option').length).toBe(1);

		app.unmount();
		el.remove();
	});

	it('blocks modal dismissal during pending save and avoids clobbering on retarget', async () => {
		let resolveSave!: (doc: ArtifactDocument) => void;
		mockRead.mockImplementation(async (_room: RoomRef, name: string) =>
			makeDoc(name, 2, 2, `body ${name}`),
		);
		mockVersions.mockResolvedValue(makeVersions(2));
		mockWrite.mockImplementation(
			() =>
				new Promise<ArtifactDocument>((resolve) => {
					resolveSave = resolve;
				}),
		);

		const onClose = jest.fn();
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactDialog'), {
					room,
					initialName: 'today-features.md',
					initialMode: 'edit',
					onClose,
				}),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		// Start save (pending).
		el.querySelector<HTMLFormElement>('form')?.dispatchEvent(
			new Event('submit', { cancelable: true }),
		);
		await nextTick();

		// Backdrop click, X click, and Escape must all be ignored while busy.
		el.querySelector<HTMLElement>('.trust-overlay')?.click();
		el.querySelector<HTMLButtonElement>('.reader-close')?.click();
		window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
		await nextTick();
		expect(onClose).not.toHaveBeenCalled();

		// Resolve save; now Escape closes cleanly.
		resolveSave(makeDoc('today-features.md', 3, 3, 'saved v3'));
		await flush();
		window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
		await nextTick();
		expect(onClose).toHaveBeenCalledTimes(1);

		app.unmount();
		el.remove();
	});

	it('clears previous artifact state synchronously when switching targets so Expand opens B and failed reads never expose A', async () => {
		let rejectB!: (err: Error) => void;
		mockRead.mockImplementation((_room: RoomRef, name: string) => {
			if (name === 'older.md') {
				return new Promise<ArtifactDocument>((_resolve, reject) => {
					rejectB = reject;
				});
			}
			return Promise.resolve(makeDoc(name, 2, 2, 'body A'));
		});
		mockVersions.mockResolvedValue(makeVersions(2));

		const expanded: Record<string, unknown>[] = [];
		const state = reactive({ selectedName: 'today-features.md' });
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactsTab'), {
					room,
					items: summaries,
					hasRoom: true,
					selectedName: state.selectedName,
					viewMode: 'viewer',
					onExpand: (payload: Record<string, unknown>) =>
						expanded.push(payload),
				}),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		expect(el.textContent).toContain('body A');

		// Switch to B while B's read is pending and click Expand immediately.
		state.selectedName = 'older.md';
		await nextTick();
		el.querySelector<HTMLButtonElement>('.artifacts-expand-btn')?.click();
		await nextTick();

		expect(expanded).toHaveLength(1);
		expect(expanded[0]).toMatchObject({ name: 'older.md', mode: 'view' });

		// Fail B's read — A's document must NOT remain rendered or actionable.
		rejectB(new Error('not found'));
		await flush();
		expect(el.textContent).not.toContain('body A');
		expect(el.textContent).toContain('not found');

		app.unmount();
		el.remove();
	});

	it('defers refreshToken while a save is pending so stale reads cannot overwrite the committed doc', async () => {
		let resolveSave!: (doc: ArtifactDocument) => void;
		mockRead.mockResolvedValue(makeDoc('today-features.md', 2, 2, 'v2 body'));
		mockVersions.mockResolvedValue(makeVersions(2));
		mockWrite.mockImplementation(
			() =>
				new Promise<ArtifactDocument>((resolve) => {
					resolveSave = resolve;
				}),
		);

		const state = reactive({ refreshToken: 0 });
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactsTab'), {
					room,
					items: summaries,
					hasRoom: true,
					selectedName: 'today-features.md',
					viewMode: 'viewer',
					refreshToken: state.refreshToken,
				}),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		const readsBeforeSave = mockRead.mock.calls.length;

		// Enter edit and submit save.
		const editTab = Array.from(
			el.querySelectorAll<HTMLButtonElement>('[role="tab"]'),
		).find((b) => b.textContent?.trim() === 'Edit');
		editTab!.click();
		await nextTick();
		el.querySelector<HTMLFormElement>('form')?.dispatchEvent(
			new Event('submit', { cancelable: true }),
		);
		await nextTick();

		// Trigger refreshToken while save is still in flight — must NOT fire a competing read.
		state.refreshToken += 1;
		await nextTick();
		expect(mockRead.mock.calls.length).toBe(readsBeforeSave);

		// Commit v3 — UI must show v3 body cleanly.
		resolveSave(makeDoc('today-features.md', 3, 3, 'v3 committed body'));
		await flush();
		expect(el.textContent).toContain('v3 committed body');

		app.unmount();
		el.remove();
	});

	it('restores selectedVersion when a version switch fails and tolerates versions-metadata failure', async () => {
		mockRead.mockImplementation(
			async (_room: RoomRef, name: string, version?: number) => {
				if (version === 1) throw new Error('v1 missing');
				return makeDoc(name, 2, 2, 'v2 body');
			},
		);
		mockVersions.mockResolvedValueOnce(makeVersions(2));

		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactsTab'), {
					room,
					items: summaries,
					hasRoom: true,
					selectedName: 'today-features.md',
					viewMode: 'viewer',
				}),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		const select = el.querySelector<HTMLSelectElement>('.artifact-ver-select');
		expect(select?.value).toBe('2');

		// Switch to v1 which rejects -> dropdown restores to v2.
		mockVersions.mockRejectedValueOnce(new Error('versions down'));
		select!.value = '1';
		select!.dispatchEvent(new Event('change'));
		await flush();

		expect(select?.value).toBe('2');
		expect(el.textContent).toContain('v1 missing');

		app.unmount();
		el.remove();
	});

	it('keeps create form usable when Reload latest fails on conflict, and transitions out of create on success', async () => {
		mockWrite.mockRejectedValueOnce(new Error('conflict: already exists'));
		mockRead.mockRejectedValueOnce(new Error('temporary read error'));

		const states: Record<string, unknown>[] = [];
		const el = document.createElement('div');
		document.body.appendChild(el);
		const app = createApp({
			render: () =>
				h(load('ArtifactsTab'), {
					room,
					items: summaries,
					hasRoom: true,
					viewMode: 'create',
					onStateChange: (s: Record<string, unknown>) => states.push(s),
				}),
		}).use(makeI18n('en'));
		app.mount(el);
		await flush();

		const nameInput = el.querySelector<HTMLInputElement>(
			'#mgr-artifact-inline-name',
		);
		nameInput!.value = 'today-features.md';
		nameInput!.dispatchEvent(new Event('input'));
		await nextTick();

		el.querySelector<HTMLFormElement>('form')?.dispatchEvent(
			new Event('submit', { cancelable: true }),
		);
		await flush();

		// Click Reload latest when read fails -> create form & name field remain intact.
		const reloadBtn = el.querySelector<HTMLButtonElement>(
			'.artifact-banner-warn button',
		);
		expect(reloadBtn).not.toBeNull();
		reloadBtn!.click();
		await flush();
		expect(el.querySelector('#mgr-artifact-inline-name')).not.toBeNull();

		// Retry conflict -> Reload latest succeeds -> transitions to non-create state with loaded doc.
		mockWrite.mockRejectedValueOnce(new Error('conflict: already exists'));
		el.querySelector<HTMLFormElement>('form')?.dispatchEvent(
			new Event('submit', { cancelable: true }),
		);
		await flush();
		mockRead.mockResolvedValueOnce(
			makeDoc('today-features.md', 2, 2, 'latest content'),
		);
		mockVersions.mockResolvedValueOnce(makeVersions(2));
		el.querySelector<HTMLButtonElement>(
			'.artifact-banner-warn button',
		)?.click();
		await flush();

		expect(states[states.length - 1]).toMatchObject({
			name: 'today-features.md',
			version: 2,
			create: false,
		});

		app.unmount();
		el.remove();
	});
});
