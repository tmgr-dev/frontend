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
import { createApp, nextTick, ref } from 'vue';

registerTS(() => ts);

const mockPrepareAudio = jest.fn();
const mockAudioUrl = jest.fn();
const mockRevealFolder = jest.fn();
const mockExport = jest.fn();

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

jest.mock('@/components/meetings/RecorderInsights.vue', () => ({
	__esModule: true,
	default: { render: () => null },
}));

jest.mock('@/components/meetings/RecorderPlayer.vue', () => ({
	__esModule: true,
	get default() {
		return loadSfc('../RecorderPlayer.vue', 'recorder-player');
	},
}));

jest.mock('@/components/meetings/RecorderTranscript.vue', () => ({
	__esModule: true,
	get default() {
		return loadSfc('../RecorderTranscript.vue', 'recorder-transcript');
	},
}));

jest.mock('@/utils/meetings/recorderApi', () => ({
	recorderPrepareAudio: (...args: unknown[]) => mockPrepareAudio(...args),
	recorderAudioUrl: (...args: unknown[]) => mockAudioUrl(...args),
	recorderRevealFolder: (...args: unknown[]) => mockRevealFolder(...args),
	recorderExport: (...args: unknown[]) => mockExport(...args),
}));

const sfcCache = new Map<string, any>();

function loadSfc(relPath: string, id: string) {
	const cached = sfcCache.get(id);
	if (cached) return cached;
	const full = join(__dirname, relPath);
	const source = readFileSync(full, 'utf8');
	const { descriptor } = parse(source, { filename: full });
	const script = compileScript(descriptor, { id });
	const tpl = compileTemplate({
		source: descriptor.template!.content,
		filename: full,
		id,
		compilerOptions: { bindingMetadata: script.bindings },
	});
	const transpiled = ts.transpileModule(
		`${script.content}\n${tpl.code.replace(/^export function render/m, 'function render')}\nmodule.exports.default.render = render;`,
		{
			compilerOptions: {
				module: ts.ModuleKind.CommonJS,
				target: ts.ScriptTarget.ES2020,
			},
		},
	);
	const mod = { exports: {} as any };
	const localRequire = (spec: string) => {
		if (spec.startsWith('@/')) {
			const base = join(process.cwd(), 'src', spec.slice(2));
			for (const candidate of [
				base,
				`${base}.ts`,
				`${base}.js`,
				join(base, 'index.ts'),
				join(base, 'index.js'),
			]) {
				if (existsSync(candidate) && statSync(candidate).isFile()) {
					return require(candidate);
				}
			}
			return require(base);
		}
		return require(spec);
	};
	new Function('require', 'module', 'exports', transpiled.outputText)(
		localRequire,
		mod,
		mod.exports,
	);
	sfcCache.set(id, mod.exports.default);
	return mod.exports.default;
}

const flush = async () => {
	for (let i = 0; i < 6; i++) {
		await Promise.resolve();
		await nextTick();
	}
};

let playMock: jest.Mock;
let pauseMock: jest.Mock;
let loadMock: jest.Mock;

beforeEach(() => {
	mockPrepareAudio.mockReset();
	mockAudioUrl.mockReset();
	mockRevealFolder.mockReset();
	mockExport.mockReset();

	mockPrepareAudio.mockResolvedValue({
		path: '/recordings/r1/mix.wav',
		protocolPath: '_recordings/r1/mix.wav',
		durationMs: 120_000,
		bytes: 3_840_044,
		version: 1001,
	});
	mockAudioUrl.mockImplementation(
		async (p: { protocolPath: string; version: number }) =>
			`tmgrfile://localhost/${encodeURIComponent(p.protocolPath)}?v=${p.version}`,
	);
	mockRevealFolder.mockResolvedValue(undefined);

	playMock = jest.fn().mockImplementation(function (this: HTMLMediaElement) {
		this.dispatchEvent(new Event('play'));
		return Promise.resolve();
	});
	pauseMock = jest.fn().mockImplementation(function (this: HTMLMediaElement) {
		this.dispatchEvent(new Event('pause'));
	});
	loadMock = jest.fn();

	Object.defineProperty(HTMLMediaElement.prototype, 'play', {
		configurable: true,
		value: playMock,
	});
	Object.defineProperty(HTMLMediaElement.prototype, 'pause', {
		configurable: true,
		value: pauseMock,
	});
	Object.defineProperty(HTMLMediaElement.prototype, 'load', {
		configurable: true,
		value: loadMock,
	});
});

describe('RecorderPlayer.vue', () => {
	it('prepares audio, toggles play/pause, scrubs, cycles speed, and releases on unmount', async () => {
		const RecorderPlayer = loadSfc('../RecorderPlayer.vue', 'recorder-player');
		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp(RecorderPlayer, {
			recordingId: 'aaaaaaaa-0000-4000-8000-000000000001',
			durationMs: 120_000,
		});
		app.use(i18n);
		app.mount(container);
		await flush();

		expect(mockPrepareAudio).toHaveBeenCalledWith(
			'aaaaaaaa-0000-4000-8000-000000000001',
		);
		const audio = container.querySelector('audio') as HTMLAudioElement;
		expect(audio.getAttribute('src')).toBe(
			'tmgrfile://localhost/_recordings%2Fr1%2Fmix.wav?v=1001',
		);

		const toggleBtn = container.querySelector(
			'[data-testid="recorder-player-toggle"]',
		) as HTMLButtonElement;
		toggleBtn.click();
		await flush();
		expect(playMock).toHaveBeenCalledTimes(1);

		toggleBtn.click();
		await flush();
		expect(pauseMock).toHaveBeenCalled();

		const speedBtn = container.querySelector(
			'[data-testid="recorder-player-speed"]',
		) as HTMLButtonElement;
		expect(speedBtn.textContent?.trim()).toBe('1×');
		speedBtn.click();
		await flush();
		expect(speedBtn.textContent?.trim()).toBe('1.25×');
		expect(audio.playbackRate).toBe(1.25);

		speedBtn.click();
		await flush();
		expect(speedBtn.textContent?.trim()).toBe('1.5×');
		expect(audio.playbackRate).toBe(1.5);

		speedBtn.click();
		await flush();
		expect(speedBtn.textContent?.trim()).toBe('2×');
		expect(audio.playbackRate).toBe(2);

		speedBtn.click();
		await flush();
		expect(speedBtn.textContent?.trim()).toBe('1×');
		expect(audio.playbackRate).toBe(1);

		const slider = container.querySelector(
			'[data-testid="recorder-player-slider"]',
		) as HTMLInputElement;
		slider.value = '42.5';
		slider.dispatchEvent(new Event('input'));
		await flush();
		expect(audio.currentTime).toBe(42.5);

		pauseMock.mockClear();
		loadMock.mockClear();
		app.unmount();
		container.remove();
		expect(pauseMock).toHaveBeenCalled();
		expect(loadMock).toHaveBeenCalled();
		expect(audio.getAttribute('src')).toBeNull();
	});

	it('shows error state and retries on click', async () => {
		mockPrepareAudio.mockRejectedValueOnce(new Error('mix failed'));
		const RecorderPlayer = loadSfc('../RecorderPlayer.vue', 'recorder-player');
		const container = document.createElement('div');
		document.body.appendChild(container);
		const app = createApp(RecorderPlayer, {
			recordingId: 'aaaaaaaa-0000-4000-8000-000000000001',
			durationMs: 60_000,
		});
		app.use(i18n);
		app.mount(container);
		await flush();

		const err = container.querySelector(
			'[data-testid="recorder-player-error"]',
		);
		expect(err?.textContent).toContain('mix failed');

		const retryBtn = err?.querySelector('button') as HTMLButtonElement;
		retryBtn.click();
		await flush();
		expect(mockPrepareAudio).toHaveBeenCalledTimes(2);
		expect(
			container.querySelector('[data-testid="recorder-player-error"]'),
		).toBeNull();

		app.unmount();
		container.remove();
	});
});

describe('RecordingList + RecorderTranscript seeking and reveal folder', () => {
	const baseMeta = {
		id: 'aaaaaaaa-0000-4000-8000-000000000001',
		title: 'Weekly sync',
		startedAt: 1_700_000_000_000,
		durationMs: 120_000,
		status: 'done' as const,
		model: 'turbo',
		language: 'en',
		hasAudio: true,
		error: null,
		systemSilent: false,
		resumable: false,
		mutedRanges: [],
	};

	const baseDetail = {
		meta: baseMeta,
		segments: [
			{
				startMs: 15_000,
				endMs: 20_000,
				speaker: 'You' as const,
				text: 'Hello team',
			},
		],
		notes: [{ tMs: 65_000, text: 'Follow up on rollout', tag: 'task' }],
		insights: null,
		insightsStale: false,
	};

	it('reveals folder and seeks audio when clicking segment or note timestamps', async () => {
		const RecordingList = loadSfc('../RecordingList.vue', 'recording-list');
		const viewing = ref(baseDetail);
		const container = document.createElement('div');
		document.body.appendChild(container);

		const app = createApp({
			components: { RecordingList },
			setup() {
				return { recordings: [baseMeta], viewing };
			},
			template:
				'<RecordingList :recordings="recordings" :viewing="viewing" :viewing-id="viewing.meta.id" />',
		});
		app.use(i18n);
		app.mount(container);
		await flush();

		const revealBtn = container.querySelector(
			'[data-testid="recording-reveal-folder"]',
		) as HTMLButtonElement;
		revealBtn.click();
		await flush();
		expect(mockRevealFolder).toHaveBeenCalledWith(baseMeta.id);

		const audio = container.querySelector('audio') as HTMLAudioElement;
		const timestamps = container.querySelectorAll(
			'[data-testid="transcript-timestamp"]',
		);
		expect(timestamps.length).toBe(2);

		(timestamps[0] as HTMLButtonElement).click();
		await flush();
		expect(audio.currentTime).toBe(15);
		expect(playMock).toHaveBeenCalledTimes(1);

		(timestamps[1] as HTMLButtonElement).click();
		await flush();
		expect(audio.currentTime).toBe(65);
		expect(playMock).toHaveBeenCalledTimes(2);

		app.unmount();
		container.remove();
	});

	it('hides player and disables clickable timestamps when hasAudio is false', async () => {
		const RecordingList = loadSfc('../RecordingList.vue', 'recording-list');
		const noAudioMeta = { ...baseMeta, hasAudio: false };
		const noAudioDetail = { ...baseDetail, meta: noAudioMeta };
		const container = document.createElement('div');
		document.body.appendChild(container);

		const app = createApp({
			components: { RecordingList },
			setup() {
				return { recordings: [noAudioMeta], viewing: noAudioDetail };
			},
			template:
				'<RecordingList :recordings="recordings" :viewing="viewing" :viewing-id="viewing.meta.id" />',
		});
		app.use(i18n);
		app.mount(container);
		await flush();

		expect(
			container.querySelector('[data-testid="recorder-player"]'),
		).toBeNull();
		expect(
			container.querySelectorAll('[data-testid="transcript-timestamp"]').length,
		).toBe(0);

		app.unmount();
		container.remove();
	});

	it('renders start–end time range and duration when endedAt is present', async () => {
		const RecordingList = loadSfc('../RecordingList.vue', 'recording-list');
		const start = new Date(2026, 11, 25, 11, 4).getTime();
		const end = new Date(2026, 11, 25, 11, 23).getTime();
		const timedMeta = {
			...baseMeta,
			startedAt: start,
			endedAt: end,
			durationMs: (18 * 60 + 25) * 1000,
		};
		const container = document.createElement('div');
		document.body.appendChild(container);

		const app = createApp({
			components: { RecordingList },
			setup() {
				return { recordings: [timedMeta] };
			},
			template: '<RecordingList :recordings="recordings" />',
		});
		app.use(i18n);
		app.mount(container);
		await flush();

		const label = container
			.querySelector('[data-testid="recording-time-range"]')
			?.textContent?.trim();
		expect(label).toContain('11:04–11:23');
		expect(label).toContain('18:25');

		app.unmount();
		container.remove();
	});
});
