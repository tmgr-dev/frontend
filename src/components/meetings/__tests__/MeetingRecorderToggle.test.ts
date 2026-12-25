/** @jest-environment jsdom */
import { i18n } from '@/i18n';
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

jest.mock('@/components/ui/switch', () => ({
	get Switch() {
		return mockLoad('../../ui/switch/Switch.vue', 'switch');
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
	return { Input: { render: () => h('input') } };
});
jest.mock('@/components/ui/label', () => {
	const { h } = jest.requireActual('vue');
	return {
		Label: {
			render(this: any) {
				return h('label', this.$attrs, this.$slots.default?.());
			},
		},
	};
});
jest.mock('@/components/meetings/PreMeetingBrief.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));
jest.mock('@/components/meetings/RecordingList.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));
jest.mock('@/components/meetings/RecorderConsent.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));
jest.mock('@/components/meetings/RecorderMeters.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));
jest.mock('@/utils/meetings/recorderApi', () => ({
	listenProgress: async () => () => undefined,
	listenCallDetected: async () => () => undefined,
	recorderCallDetectGet: async () => true,
	recorderCallDetectSet: async (enabled: boolean) => enabled,
	recorderCallDetectDismiss: async () => undefined,
	recorderSetConsent: async () => undefined,
	recorderStatus: async () => ({
		supported: true,
		modelInstalled: true,
		systemAudioSupported: true,
		state: 'idle',
	}),
	recorderList: async () => [],
}));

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

const mockLoad = loadSfc;

describe('MeetingRecorder toggle', () => {
	it('shows the recorder controls when the real switch is clicked on and hides them when clicked off', async () => {
		const host = document.createElement('div');
		document.body.appendChild(host);
		const app = createApp(
			loadSfc('../MeetingRecorder.vue', 'meeting-recorder'),
		).use(i18n);
		app.mount(host);

		const toggle = () =>
			host.querySelector('#meeting-recorder-toggle') as HTMLButtonElement;
		const flush = async () => {
			await nextTick();
			await new Promise((resolve) => setTimeout(resolve, 0));
		};

		expect(toggle().getAttribute('aria-checked')).toBe('false');
		expect(host.textContent).not.toContain('Record');

		toggle().click();
		await flush();
		expect(toggle().getAttribute('aria-checked')).toBe('true');
		expect(host.textContent).toContain('Record');

		toggle().click();
		await flush();
		expect(toggle().getAttribute('aria-checked')).toBe('false');
		expect(host.textContent).not.toContain('Record');

		app.unmount();
	});
});
