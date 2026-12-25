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

const mockTranscribe = jest.fn(async (..._args: unknown[]) => undefined);
const mockStatus = jest.fn();
const mockList = jest.fn();
const mockGet = jest.fn();

jest.mock('@/components/ui/switch', () => {
	const { h } = jest.requireActual('vue');
	return {
		Switch: {
			props: ['checked', 'disabled'],
			emits: ['update:checked'],
			render(this: any) {
				return h('button', {
					id: this.$attrs.id,
					'aria-checked': String(!!this.checked),
					onClick: () => this.$emit('update:checked', !this.checked),
				});
			},
		},
	};
});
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
jest.mock('@/components/meetings/RecorderConsent.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));
jest.mock('@/components/meetings/RecorderMeters.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));
jest.mock('@/components/meetings/RecorderInsights.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));
jest.mock('@/components/meetings/RecorderPlayer.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));
jest.mock('@/components/meetings/RecorderTranscript.vue', () => ({
	__esModule: true,
	get default() {
		return loadSfc('../RecorderTranscript.vue', 'recorder-transcript');
	},
}));
jest.mock('@/components/meetings/RecordingList.vue', () => ({
	__esModule: true,
	get default() {
		return loadSfc('../RecordingList.vue', 'recording-list');
	},
}));
jest.mock('@/utils/meetings/recorderApi', () => ({
	listenProgress: async () => () => undefined,
	listenCallDetected: async () => () => undefined,
	recorderCallDetectGet: async () => true,
	recorderCallDetectSet: async (enabled: boolean) => enabled,
	recorderCallDetectDismiss: async () => undefined,
	recorderSetConsent: async () => undefined,
	recorderStatus: (...args: unknown[]) => mockStatus(...args),
	recorderList: (...args: unknown[]) => mockList(...args),
	recorderGet: (...args: unknown[]) => mockGet(...args),
	recorderTranscribe: (...args: unknown[]) => mockTranscribe(...args),
	recorderRevealFolder: async () => undefined,
	recorderCancel: async () => undefined,
	recorderDelete: async () => undefined,
	recorderExport: async () => null,
	recorderNoteAdd: async () => undefined,
	recorderSelftest: async () => undefined,
	recorderSetMuted: async () => undefined,
	recorderStart: async () => undefined,
	recorderStop: async () => undefined,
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

const flush = async () => {
	await nextTick();
	await new Promise((resolve) => setTimeout(resolve, 0));
	await nextTick();
};

describe('MeetingRecorder model selector and Re-transcribe', () => {
	beforeEach(() => {
		localStorage.clear();
		localStorage.setItem('tmgr.meetings.recorder.enabled.v1', '1');
		mockTranscribe.mockClear();
		mockStatus.mockReset();
		mockList.mockReset();
		mockGet.mockReset();
	});

	it('renders model selector, model badges, and passes selected model to Re-transcribe and Transcribe', async () => {
		mockStatus.mockResolvedValue({
			supported: true,
			systemAudioSupported: true,
			state: 'idle',
			recordingId: null,
			elapsedMs: 0,
			micLevel: 0,
			systemLevel: 0,
			systemSilent: false,
			muted: false,
			consentGiven: true,
			freeBytes: 1_000_000_000,
			modelInstalled: true,
			model: 'gigaam',
			availableModels: [
				{
					code: 'gigaam',
					label: 'GigaAM v4 (Russian + IT, offline)',
					kind: 'local',
				},
				{
					code: 'turbo',
					label: 'Whisper large-v3-turbo (multilingual)',
					kind: 'local',
				},
				{
					code: 'external',
					label: 'External STT (whisper-1)',
					kind: 'external',
				},
			],
		});
		mockList.mockResolvedValue([
			{
				id: 'done-with-audio',
				title: 'Standup',
				startedAt: 1_700_000_000_000,
				durationMs: 60_000,
				status: 'done',
				model: 'turbo',
				language: 'auto',
				hasAudio: true,
				error: null,
				systemSilent: false,
				resumable: false,
				mutedRanges: [],
			},
			{
				id: 'done-no-audio',
				title: 'Old Sync',
				startedAt: 1_699_000_000_000,
				durationMs: 30_000,
				status: 'done',
				model: 'gigaam',
				language: 'ru',
				hasAudio: false,
				error: null,
				systemSilent: false,
				resumable: false,
				mutedRanges: [],
			},
			{
				id: 'recorded-item',
				title: 'Fresh Call',
				startedAt: 1_701_000_000_000,
				durationMs: 45_000,
				status: 'recorded',
				model: null,
				language: null,
				hasAudio: true,
				error: null,
				systemSilent: false,
				resumable: false,
				mutedRanges: [],
			},
		]);
		mockGet.mockResolvedValue({
			meta: {
				id: 'done-with-audio',
				title: 'Standup',
				startedAt: 1_700_000_000_000,
				durationMs: 60_000,
				status: 'done',
				model: 'turbo',
				language: 'auto',
				hasAudio: true,
				error: null,
				systemSilent: false,
				resumable: false,
				mutedRanges: [],
			},
			segments: [
				{ startMs: 0, endMs: 1000, speaker: 'You', text: 'Hello team' },
			],
			notes: [],
			insights: null,
			insightsStale: false,
		});

		const host = document.createElement('div');
		document.body.appendChild(host);
		const app = createApp(
			loadSfc('../MeetingRecorder.vue', 'meeting-recorder-model'),
		).use(i18n);
		app.mount(host);
		await flush();

		const select = host.querySelector(
			'#meeting-recorder-model',
		) as HTMLSelectElement;
		expect(select).not.toBeNull();
		expect(select.value).toBe('gigaam');
		expect(Array.from(select.options).map((o) => o.value)).toEqual([
			'gigaam',
			'turbo',
			'external',
		]);

		expect(host.textContent).toContain('Whisper turbo');
		expect(host.textContent).toContain('GigaAM v4');

		const buttons = Array.from(host.querySelectorAll('button'));
		const retranscribeButtons = buttons.filter(
			(b) => b.textContent?.trim() === 'Re-transcribe',
		);
		expect(retranscribeButtons).toHaveLength(1);
		expect(retranscribeButtons[0].disabled).toBe(false);

		const viewButton = buttons.find((b) => b.textContent?.trim() === 'View');
		viewButton?.click();
		await flush();
		expect(host.textContent).toContain('Hello team');

		select.value = 'external';
		select.dispatchEvent(new Event('change'));
		await flush();

		retranscribeButtons[0].click();
		await flush();
		expect(mockTranscribe).toHaveBeenCalledWith(
			'done-with-audio',
			false,
			'external',
		);

		const disabledRetranscribe = Array.from(
			host.querySelectorAll('button'),
		).find((b) => b.textContent?.trim() === 'Re-transcribe');
		expect(disabledRetranscribe?.disabled).toBe(true);
		expect(select.disabled).toBe(true);

		app.unmount();
		host.remove();
	});

	it('passes selected model when clicking Transcribe on a recorded item', async () => {
		mockStatus.mockResolvedValue({
			supported: true,
			systemAudioSupported: true,
			state: 'idle',
			recordingId: null,
			elapsedMs: 0,
			micLevel: 0,
			systemLevel: 0,
			systemSilent: false,
			muted: false,
			consentGiven: true,
			freeBytes: 1_000_000_000,
			modelInstalled: true,
			model: 'gigaam',
			availableModels: [
				{
					code: 'gigaam',
					label: 'GigaAM v4 (Russian + IT, offline)',
					kind: 'local',
				},
			],
		});
		mockList.mockResolvedValue([
			{
				id: 'rec-1',
				title: 'Call',
				startedAt: 1_700_000_000_000,
				durationMs: 10_000,
				status: 'recorded',
				model: null,
				language: null,
				hasAudio: true,
				error: null,
				systemSilent: false,
				resumable: false,
				mutedRanges: [],
			},
		]);

		const host = document.createElement('div');
		document.body.appendChild(host);
		const app = createApp(
			loadSfc('../MeetingRecorder.vue', 'meeting-recorder-transcribe'),
		).use(i18n);
		app.mount(host);
		await flush();

		const transcribeBtn = Array.from(host.querySelectorAll('button')).find(
			(b) => b.textContent?.trim() === 'Transcribe',
		);
		expect(transcribeBtn).toBeDefined();
		transcribeBtn?.click();
		await flush();
		expect(mockTranscribe).toHaveBeenCalledWith('rec-1', false, 'gigaam');

		app.unmount();
		host.remove();
	});
});
