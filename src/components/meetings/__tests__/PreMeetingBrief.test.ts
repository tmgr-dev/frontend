/** @jest-environment jsdom */
import { i18n } from '@/i18n';
import type { PreMeetingBrief } from '@/utils/meetings/preMeetingBrief';
import {
	compileScript,
	compileTemplate,
	parse,
	registerTS,
} from '@vue/compiler-sfc';
import { existsSync, readFileSync, statSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createApp, nextTick } from 'vue';

registerTS(() => ts);

const mockFetchBrief = jest.fn();
const mockListSessions = jest.fn();
const mockSendBrief = jest.fn();

jest.mock('@/store', () => ({
	__esModule: true,
	default: {
		getters: {
			currentWorkspace: { id: 1, code: 'tmgr', name: 'TMGR' },
		},
	},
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

jest.mock('@/components/ui/input', () => {
	const { h } = jest.requireActual('vue');
	return {
		Input: {
			props: ['modelValue', 'placeholder', 'disabled'],
			emits: ['update:modelValue'],
			render(this: any) {
				return h('input', {
					...this.$attrs,
					value: this.modelValue,
					placeholder: this.placeholder,
					disabled: this.disabled,
					onInput: (e: Event) =>
						this.$emit(
							'update:modelValue',
							(e.target as HTMLInputElement).value,
						),
				});
			},
		},
	};
});

jest.mock('@/utils/meetings/preMeetingBrief', () => {
	const actual = jest.requireActual('@/utils/meetings/preMeetingBrief');
	return {
		...actual,
		fetchPreMeetingBrief: (...args: unknown[]) => mockFetchBrief(...args),
		listManagerChatSessions: (...args: unknown[]) => mockListSessions(...args),
		sendBriefToManagerChat: (...args: unknown[]) => mockSendBrief(...args),
	};
});

const loadSfc = (relative: string, id: string) => {
	const filename = join(__dirname, relative);
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, {
		id,
		fs: {
			fileExists: (file) => existsSync(file) && statSync(file).isFile(),
			readFile: (file) => readFileSync(file, 'utf8'),
		},
	});
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id,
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

const sampleBrief = (
	overrides: Partial<PreMeetingBrief> = {},
): PreMeetingBrief => ({
	topic: 'Auth refactor',
	keywords: ['auth', 'refactor'],
	tasks: [
		{
			id: 42,
			title: 'Fix OAuth refresh race',
			status: 'In Progress',
			category: 'Backend',
			blocked: false,
			blockedReason: null,
			snippet: 'Investigate 401 on expired token',
			updatedAt: '2026-12-24T10:00:00Z',
			route: '/tmgr/tasks/42',
			score: 14,
		},
	],
	pages: [
		{
			id: 7,
			slug: 'auth-sync',
			title: 'Auth sync notes',
			type: 'meeting',
			snippet: 'Agreed to keep 1h access tokens',
			updatedAt: '2026-12-23T10:00:00Z',
			route: '/tmgr/pages/auth-sync',
			score: 11,
		},
	],
	promises: [
		{
			id: 'decision-9',
			kind: 'decision',
			title: 'Approve Auth rollout',
			detail: 'Ready for prod?',
			status: 'open',
			updatedAt: '2026-12-24T09:00:00Z',
			route: null,
			score: 10,
		},
	],
	warnings: [],
	generatedAt: 1,
	...overrides,
});

const flush = async () => {
	await Promise.resolve();
	await nextTick();
	await new Promise((resolve) => setTimeout(resolve, 0));
	await nextTick();
};

const mountBrief = (props: Record<string, unknown> = {}) => {
	const host = document.createElement('div');
	document.body.appendChild(host);
	const component = loadSfc('../PreMeetingBrief.vue', 'pre-meeting-brief');
	const emittedStart: unknown[] = [];
	const app = createApp(component, {
		meetingTitle: 'Auth refactor',
		canRecord: true,
		recording: false,
		onStartRecording: () => emittedStart.push(true),
		...props,
	}).use(i18n);
	app.mount(host);
	return {
		host,
		emittedStart,
		unmount: () => {
			app.unmount();
			host.remove();
		},
	};
};

beforeEach(() => {
	mockFetchBrief.mockReset();
	mockListSessions.mockReset();
	mockSendBrief.mockReset();
});

describe('PreMeetingBrief.vue', () => {
	it('does not auto-fetch on mount and renders matched groups on Prepare brief click', async () => {
		mockFetchBrief.mockResolvedValue(sampleBrief());
		const { host, emittedStart, unmount } = mountBrief();

		await flush();
		expect(mockFetchBrief).not.toHaveBeenCalled();

		const submit = host.querySelector(
			'button[type="submit"]',
		) as HTMLButtonElement;
		submit.click();
		await flush();

		expect(mockFetchBrief).toHaveBeenCalledTimes(1);
		expect(mockFetchBrief).toHaveBeenCalledWith(
			'Auth refactor',
			expect.objectContaining({ workspaceCode: 'tmgr' }),
		);
		expect(host.textContent).toContain('Fix OAuth refresh race');
		expect(host.textContent).toContain('Auth sync notes');
		expect(host.textContent).toContain('Approve Auth rollout');
		expect(
			host.querySelector('a[href="/tmgr/pages/auth-sync"]'),
		).not.toBeNull();

		const buttons = Array.from(host.querySelectorAll('button'));
		const startBtn = buttons.find((b) =>
			b.textContent?.includes('Start recording'),
		);
		expect(startBtn).toBeDefined();
		startBtn!.click();
		expect(emittedStart).toHaveLength(1);

		unmount();
	});

	it('ignores stale responses when a newer request completes first', async () => {
		let resolveFirst!: (value: PreMeetingBrief) => void;
		let resolveSecond!: (value: PreMeetingBrief) => void;
		const firstPromise = new Promise<PreMeetingBrief>((resolve) => {
			resolveFirst = resolve;
		});
		const secondPromise = new Promise<PreMeetingBrief>((resolve) => {
			resolveSecond = resolve;
		});

		mockFetchBrief
			.mockReturnValueOnce(firstPromise)
			.mockReturnValueOnce(secondPromise);

		const { host, unmount } = mountBrief({ meetingTitle: 'Old topic' });
		const form = host.querySelector('form') as HTMLFormElement;
		const input = host.querySelector('input') as HTMLInputElement;

		form.dispatchEvent(new Event('submit'));
		await nextTick();

		input.value = 'New topic';
		input.dispatchEvent(new Event('input'));
		await nextTick();
		form.dispatchEvent(new Event('submit'));
		await nextTick();

		resolveSecond(
			sampleBrief({
				topic: 'New topic',
				tasks: [
					{
						id: 99,
						title: 'Fresh task',
						status: 'Open',
						category: null,
						blocked: false,
						blockedReason: null,
						snippet: '',
						updatedAt: null,
						route: null,
						score: 10,
					},
				],
				pages: [],
				promises: [],
			}),
		);
		await flush();
		expect(host.textContent).toContain('Fresh task');

		resolveFirst(
			sampleBrief({
				topic: 'Old topic',
				tasks: [
					{
						id: 1,
						title: 'Stale task',
						status: 'Open',
						category: null,
						blocked: false,
						blockedReason: null,
						snippet: '',
						updatedAt: null,
						route: null,
						score: 10,
					},
				],
				pages: [],
				promises: [],
			}),
		);
		await flush();
		expect(host.textContent).toContain('Fresh task');
		expect(host.textContent).not.toContain('Stale task');

		unmount();
	});

	it('copies brief markdown and sends brief to Manager Chat', async () => {
		const writeText = jest.fn().mockResolvedValue(undefined);
		Object.defineProperty(navigator, 'clipboard', {
			configurable: true,
			value: { writeText },
		});
		mockFetchBrief.mockResolvedValue(sampleBrief());
		mockListSessions.mockResolvedValue([
			{
				id: 's1',
				title: 'Main Manager',
				room: { kind: 'manager', machine: 'mac-1' },
				lastTsMs: 1,
				isManager: true,
			},
		]);
		mockSendBrief.mockResolvedValue(undefined);

		const { host, unmount } = mountBrief();
		(host.querySelector('button[type="submit"]') as HTMLButtonElement).click();
		await flush();

		const buttons = Array.from(host.querySelectorAll('button'));
		const copyBtn = buttons.find((b) => b.textContent?.includes('Copy brief'));
		copyBtn!.click();
		await flush();
		expect(writeText).toHaveBeenCalledWith(
			expect.stringContaining('Fix OAuth refresh race'),
		);

		const sendBtn = buttons.find((b) =>
			b.textContent?.includes('Send to Manager Chat'),
		);
		sendBtn!.click();
		await flush();
		expect(mockSendBrief).toHaveBeenCalledWith(
			{ kind: 'manager', machine: 'mac-1' },
			expect.stringContaining('Auth sync notes'),
		);
		expect(host.textContent).toContain('Sent to Main Manager');

		unmount();
	});

	it('renders empty state and partial source warning cleanly', async () => {
		mockFetchBrief.mockResolvedValue(
			sampleBrief({
				tasks: [],
				pages: [],
				promises: [],
				warnings: ['pages'],
			}),
		);
		const { host, unmount } = mountBrief();
		(host.querySelector('button[type="submit"]') as HTMLButtonElement).click();
		await flush();

		expect(host.textContent).toContain('Nothing matching this topic');
		expect(host.textContent).toContain('Some sources could not be loaded');

		unmount();
	});

	it('clears displayed brief and aborts in-flight fetch when topic changes', async () => {
		let capturedSignal: AbortSignal | undefined;
		mockFetchBrief.mockImplementation(
			(_topic: string, opts?: { signal?: AbortSignal }) => {
				capturedSignal = opts?.signal;
				return new Promise(() => undefined);
			},
		);

		const { host, unmount } = mountBrief({ meetingTitle: 'Topic A' });
		const form = host.querySelector('form') as HTMLFormElement;
		const input = host.querySelector('input') as HTMLInputElement;

		form.dispatchEvent(new Event('submit'));
		await nextTick();
		expect(capturedSignal?.aborted).toBe(false);

		input.value = 'Topic B';
		input.dispatchEvent(new Event('input'));
		await flush();
		expect(capturedSignal?.aborted).toBe(true);

		unmount();
	});
});
