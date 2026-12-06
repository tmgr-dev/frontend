import { i18n } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { renderToString } from '@vue/server-renderer';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createSSRApp } from 'vue';

const mockLlmStatus = jest.fn();
const mockProcess = jest.fn();
let mockMounted: (() => void) | undefined;
let mockProgress: ((payload: any) => void) | undefined;

jest.mock('vue', () => ({
	...jest.requireActual('vue'),
	onMounted: (fn: () => void) => {
		mockMounted = fn;
	},
	onUnmounted: jest.fn(),
}));
jest.mock('@/components/ui/button', () => {
	const { h } = jest.requireActual('vue');
	return {
		Button: {
			render(this: any) {
				return h('button', this.$attrs, this.$slots.default?.());
			},
		},
	};
});
jest.mock('@/utils/meetings/recorderApi', () => ({
	recorderLlmStatus: (...args: unknown[]) => mockLlmStatus(...args),
	recorderProcess: (...args: unknown[]) => mockProcess(...args),
	recorderProcessCancel: jest.fn(),
	listenProcess: async (callback: (payload: any) => void) => {
		mockProgress = callback;
		return () => undefined;
	},
}));

const loadComponent = () => {
	const filename = join(__dirname, '../RecorderInsights.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'recorder-insights' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'recorder-insights',
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const run = (code: string) => {
		const module = { exports: {} as Record<string, any> };
		const out = ts.transpileModule(code, {
			compilerOptions: {
				module: ts.ModuleKind.CommonJS,
				target: ts.ScriptTarget.ES2020,
			},
		}).outputText;
		new Function('require', 'module', 'exports', out)(
			require,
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

const detail = (over: Record<string, unknown> = {}) => ({
	meta: { id: 'r1', title: 'Standup', startedAt: 0 },
	segments: [],
	notes: [],
	insights: null,
	insightsStale: false,
	...over,
});

const mountPanel = async (
	llm: Record<string, unknown>,
	props: Record<string, unknown> = {},
) => {
	mockLlmStatus.mockResolvedValue({ label: '', remoteHost: null, ...llm });
	const component = loadComponent();
	const emitted: [string, unknown][] = [];
	const state = component.setup(
		{ detail: detail(), blocked: false, ...props },
		{ emit: (name: string, payload: unknown) => emitted.push([name, payload]) },
	);
	mockMounted!();
	await new Promise((resolve) => setTimeout(resolve, 0));
	const render = () =>
		renderToString(
			createSSRApp(
				{
					...component,
					props: ['detail', 'blocked'],
					setup: () => state,
				},
				{ detail: (props.detail ?? detail()) as any, blocked: false },
			).use(i18n),
		);
	return { state, emitted, render };
};

beforeEach(() => {
	mockLlmStatus.mockReset();
	mockProcess.mockReset();
	mockProcess.mockResolvedValue(undefined);
});

describe('RecorderInsights', () => {
	it('allows processing when the local model is ready', async () => {
		const { state } = await mountPanel({ state: 'ready', label: 'Qwen' });

		expect(state.canProcess.value).toBe(true);
		expect(state.needsConfirm.value).toBe(false);
	});

	it.each(['notConfigured', 'notInstalled'])(
		'blocks processing and points to Manager > Voice when %s',
		async (kind) => {
			const { state } = await mountPanel({ state: kind });

			expect(state.canProcess.value).toBe(false);
			expect(state.llmMessage.value).toContain('Manager > Voice');
		},
	);

	it('requires the host confirmation for a remote model and sends it', async () => {
		const { state } = await mountPanel({
			state: 'remote',
			remoteHost: 'llm.example.com',
		});

		expect(state.needsConfirm.value).toBe(true);
		expect(state.canProcess.value).toBe(false);

		state.confirmed.value = true;
		expect(state.canProcess.value).toBe(true);
		await state.start();
		expect(mockProcess).toHaveBeenCalledWith('r1', 'llm.example.com');
	});

	it('does not send a host for a local model', async () => {
		const { state } = await mountPanel({ state: 'ready' });

		await state.start();

		expect(mockProcess).toHaveBeenCalledWith('r1', null);
	});

	it('is blocked while transcribing or recording', async () => {
		const { state } = await mountPanel({ state: 'ready' }, { blocked: true });

		expect(state.canProcess.value).toBe(false);
	});

	it('tracks progress and reports done', async () => {
		const { state, emitted } = await mountPanel({ state: 'ready' });
		await state.start();

		mockProgress!({
			id: 'r1',
			phase: 'mapping',
			done: 1,
			total: 4,
			error: null,
		});
		expect(state.processing.value).toBe(true);
		expect(state.percent.value).toBe(25);

		mockProgress!({ id: 'r1', phase: 'done', done: 0, total: 0, error: null });
		expect(state.processing.value).toBe(false);
		expect(emitted).toContainEqual(['processed', undefined]);
	});

	it('renders results as plain text and flags stale insights', async () => {
		const insights = {
			summary: '<b>Bold</b> summary',
			decisions: ['Ship'],
			actionItems: [{ text: 'Send deck', owner: 'Ana', startMs: 65_000 }],
			openQuestions: ['Who pays?'],
			noteSections: [{ tMs: 1_000, tag: 'task', text: 'Check budget' }],
		};
		const { render } = await mountPanel(
			{ state: 'ready' },
			{ detail: detail({ insights, insightsStale: true }) },
		);

		const html = await render();

		expect(html).toContain('&lt;b&gt;Bold&lt;/b&gt; summary');
		expect(html).not.toContain('<b>Bold</b>');
		expect(html).toContain('[01:05]');
		expect(html).toContain('Ana');
		expect(html).toContain('Who pays?');
		expect(html).toContain('Check budget');
		expect(html).toContain('changed after these insights');
	});
});
