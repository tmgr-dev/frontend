/**
 * @jest-environment jsdom
 */
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, h, nextTick, reactive, type Component } from 'vue';
import { createI18n } from 'vue-i18n';
import manager from '../../locales/en/manager.json';
import {
	createPermitPolicyStore,
	type PermitPolicyApi,
} from '../permitPolicyStore';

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

const loadComponent = (): Component => {
	const filename = join(__dirname, '..', 'components', 'PermitPolicy.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'pp' });
	const exports = run(toCjs(script.content), (id) => require(id));
	const comp = (exports.default ?? exports) as Component & { render?: unknown };
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'pp',
		compilerOptions: { mode: 'module' },
	});
	comp.render = run(toCjs(tpl.code), (id) => require(id)).render;
	return comp;
};

const i18n = createI18n({
	legacy: true,
	locale: 'en',
	messages: { en: { manager } },
});

const mount = (props: Record<string, unknown>) => {
	const el = document.createElement('div');
	document.body.appendChild(el);
	const comp = loadComponent();
	const app = createApp({ render: () => h(comp, { ...props }) }).use(i18n);
	app.mount(el);
	return { el, unmount: () => (app.unmount(), el.remove()) };
};

const radios = (el: HTMLElement) =>
	Array.from(el.querySelectorAll('input[type=radio]')) as HTMLInputElement[];

const pick = (el: HTMLElement, value: string) => {
	const r = radios(el).find((x) => x.value === value)!;
	r.checked = true;
	r.dispatchEvent(new Event('change'));
	return r;
};

describe('PermitPolicy control', () => {
	afterEach(() => jest.restoreAllMocks());

	it('lists the four options in order with their descriptions', () => {
		const { el, unmount } = mount({ value: 'presence' });
		expect(radios(el).map((r) => r.value)).toEqual([
			'none',
			'safe',
			'presence',
			'all',
		]);
		expect(radios(el).map((r) => r.checked)).toEqual([
			false,
			false,
			true,
			false,
		]);
		const text = el.textContent ?? '';
		expect(text).toContain('Desktop may answer');
		expect(text).toContain('Safe + Touch ID for dangerous');
		expect(text).toContain(
			'Dangerous permission cards need Touch ID on this Mac',
		);
		expect(text).toContain('The desktop never answers permission prompts');
		unmount();
	});

	it('emits when the already selected option is clicked', () => {
		const onChange = jest.fn();
		const { el, unmount } = mount({ value: 'presence', onChange });
		radios(el)
			.find((r) => r.value === 'presence')!
			.click();
		expect(onChange).toHaveBeenCalledWith('presence');
		unmount();
	});

	it('emits a safer choice without asking', () => {
		const confirm = jest.spyOn(window, 'confirm');
		const onChange = jest.fn();
		const { el, unmount } = mount({ value: 'presence', onChange });
		pick(el, 'safe');
		expect(onChange).toHaveBeenCalledWith('safe');
		expect(confirm).not.toHaveBeenCalled();
		unmount();
	});

	it('keeps the value when the All confirmation is cancelled', () => {
		const confirm = jest.spyOn(window, 'confirm').mockReturnValue(false);
		const onChange = jest.fn();
		const { el, unmount } = mount({ value: 'presence', onChange });
		pick(el, 'all');
		expect(confirm).toHaveBeenCalledWith(
			'The desktop will answer dangerous prompts with one tap, and new sessions started from the desktop on this Mac may run without the sandbox or in bypass mode.',
		);
		expect(onChange).not.toHaveBeenCalled();
		expect(radios(el).map((r) => r.checked)).toEqual([
			false,
			false,
			true,
			false,
		]);
		unmount();
	});

	it('emits All after the confirmation is accepted', () => {
		jest.spyOn(window, 'confirm').mockReturnValue(true);
		const onChange = jest.fn();
		const { el, unmount } = mount({ value: 'presence', onChange });
		pick(el, 'all');
		expect(onChange).toHaveBeenCalledWith('all');
		unmount();
	});

	it('does not ask again when All is clicked while already set', () => {
		const confirm = jest.spyOn(window, 'confirm');
		const onChange = jest.fn();
		const { el, unmount } = mount({ value: 'all', onChange });
		radios(el)
			.find((r) => r.value === 'all')!
			.click();
		expect(confirm).not.toHaveBeenCalled();
		expect(onChange).not.toHaveBeenCalled();
		unmount();
	});

	it('shows the old value again when raising to All fails Touch ID', async () => {
		jest.spyOn(window, 'confirm').mockReturnValue(true);
		const props = reactive({
			value: 'safe',
			busy: false,
			error: '',
			onChange: jest.fn(),
		});
		const { el, unmount } = mount(props);
		pick(el, 'all');
		expect(props.onChange).toHaveBeenCalledWith('all');
		props.busy = true;
		await nextTick();
		props.error = 'Touch ID was not confirmed';
		props.busy = false;
		await nextTick();
		expect(radios(el).map((r) => r.checked)).toEqual([
			false,
			true,
			false,
			false,
		]);
		expect(el.querySelector('[role=alert]')!.textContent).toContain(
			'Touch ID was not confirmed',
		);
		unmount();
	});

	it('is disabled with a note for an outdated runner', () => {
		const { el, unmount } = mount({ value: 'presence', outdated: true });
		expect(el.querySelector('fieldset')!.disabled).toBe(true);
		expect(el.textContent).toContain(
			'Update the tmgr runner to change this here.',
		);
		unmount();
	});

	it('shows the runner warning and a failed change as an alert', async () => {
		const { el, unmount } = mount({
			value: 'safe',
			warning: 'No Touch ID on this Mac',
			error: 'forbidden: inside a session',
		});
		await nextTick();
		expect(el.textContent).toContain('No Touch ID on this Mac');
		expect(el.querySelector('[role=alert]')!.textContent).toContain(
			'Could not change the setting: forbidden: inside a session',
		);
		unmount();
	});
});

const memory = (seed: Record<string, string> = {}) => {
	const data = { ...seed };
	return {
		data,
		getItem: (k: string) => data[k] ?? null,
		setItem: (k: string, v: string) => {
			data[k] = v;
		},
	};
};

describe('permit policy store', () => {
	const setup = (over: Partial<PermitPolicyApi> = {}, storage = memory()) => {
		const api: PermitPolicyApi = {
			policy: jest.fn(async () => ({ desktop: 'safe' as const })),
			set: jest.fn(async (d: string) => ({
				desktop: d as 'all',
				warning: 'w',
			})),
			...over,
		};
		return { api, storage, store: createPermitPolicyStore(api, storage) };
	};

	it('defaults to presence and loads the runner value', async () => {
		const { store } = setup();
		expect(store.desktop).toBe('presence');
		await store.refresh();
		expect(store.desktop).toBe('safe');
	});

	it('applies the answer of a set with its warning', async () => {
		const { api, store } = setup();
		await store.setDesktop('all');
		expect(api.set).toHaveBeenCalledWith('all');
		expect(store.desktop).toBe('all');
		expect(store.warning).toBe('w');
	});

	it('keeps the old value and shows the refusal when a set fails', async () => {
		const { store } = setup({
			set: async () => {
				throw 'forbidden: inside a session';
			},
		});
		await store.refresh();
		await store.setDesktop('all');
		expect(store.desktop).toBe('safe');
		expect(store.error).toBe('forbidden: inside a session');
		expect(store.busy).toBe(false);
	});

	it('marks an old runner as outdated', async () => {
		const { store } = setup({
			policy: async () => {
				throw 'runner_outdated';
			},
		});
		await store.refresh();
		expect(store.outdated).toBe(true);
		expect(store.error).toBe('');
	});
});

describe('permit policy inline visibility', () => {
	const api = (desktop: 'presence' | 'all' = 'presence') => ({
		policy: jest.fn(async () => ({ desktop })),
		set: jest.fn(async (d: string) => ({ desktop: d as 'all' })),
	});

	it('asks once: shown on first run, hidden after a pick, even after restart', async () => {
		const storage = memory();
		const first = createPermitPolicyStore(api(), storage);
		await first.refresh();
		expect(first.showInline).toBe(true);
		await first.setDesktop('presence');
		expect(first.showInline).toBe(false);
		const restarted = createPermitPolicyStore(api(), storage);
		await restarted.refresh();
		expect(restarted.showInline).toBe(false);
	});

	it('stays hidden when a non-default value is already set', async () => {
		const store = createPermitPolicyStore(api('all'), memory());
		await store.refresh();
		expect(store.showInline).toBe(false);
	});

	it('does not mark a failed save as chosen', async () => {
		const storage = memory();
		const failing = {
			...api(),
			set: jest.fn(async () => {
				throw new Error('boom');
			}),
		};
		const store = createPermitPolicyStore(failing, storage);
		await store.refresh();
		await store.setDesktop('none');
		expect(storage.data).toEqual({});
		expect(store.showInline).toBe(true);
	});

	it('keeps warnings, errors and outdated runner visible after a choice', async () => {
		const storage = memory({ 'manager.permitPolicy.chosen': '1' });
		const warned = createPermitPolicyStore(
			{
				policy: async () => ({ desktop: 'presence', warning: 'careful' }),
				set: async () => ({ desktop: 'presence' }),
			},
			storage,
		);
		await warned.refresh();
		expect(warned.showInline).toBe(true);
		const old = createPermitPolicyStore(
			{
				policy: async () => {
					throw new Error('runner_outdated');
				},
				set: async () => ({ desktop: 'presence' }),
			},
			storage,
		);
		await old.refresh();
		expect(old.showInline).toBe(true);
	});
});
