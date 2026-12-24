import { i18n, setLocale } from '@/i18n';
import { compileScript, compileTemplate, parse } from '@vue/compiler-sfc';
import { renderToString } from '@vue/server-renderer';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';
import { createSSRApp } from 'vue';
import { defaultSystemVoiceSettings, systemVoice } from '../stt/systemVoice';
import {
	formatLatencyMs,
	formatTimeSaved,
	type DictationStats,
} from '../stt/systemVoiceStats';

const mockInvoke = jest.fn();

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('@tauri-apps/api/event', () => ({
	listen: jest.fn(() => Promise.resolve(() => {})),
}));

const loadComponent = () => {
	const filename = join(__dirname, '../components/SystemVoiceStats.vue');
	const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });
	const script = compileScript(descriptor, { id: 'system-voice-stats' });
	const template = compileTemplate({
		source: descriptor.template!.content,
		filename,
		id: 'system-voice-stats',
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

const sampleStats: DictationStats = {
	period: '7d',
	totalWords: 1240,
	totalSessions: 18,
	totalDurationMs: 420_000,
	avgWpm: 177,
	timeSavedMs: 1_440_000,
	streakDays: 5,
	topApps: [
		{ app: 'Cursor', words: 720, sessions: 10 },
		{ app: 'Slack', words: 520, sessions: 8 },
	],
	byModel: [
		{ model: 'gigaam-v3', words: 900, sessions: 12, avgInferMs: 320 },
		{ model: 'whisper-base', words: 340, sessions: 6, avgInferMs: 1250 },
	],
	recent: [
		{
			id: 42,
			ts: Date.UTC(2026, 3, 10, 14, 30),
			targetApp: 'Cursor',
			model: 'gigaam-v3',
			wordCount: 9,
			durationMs: 3500,
			textPreview: 'Please run the tests before merging this pull request.',
		},
	],
};

beforeEach(async () => {
	mockInvoke.mockReset();
	systemVoice.update(defaultSystemVoiceSettings());
	await setLocale('en', { persist: false });
});

describe('systemVoiceStats formatters', () => {
	it('formats time saved across seconds, minutes, and hours', () => {
		expect(formatTimeSaved(0)).toBe('0s');
		expect(formatTimeSaved(45_000)).toBe('45s');
		expect(formatTimeSaved(1_440_000)).toBe('24m');
		expect(formatTimeSaved(3_600_000)).toBe('1h');
		expect(formatTimeSaved(5_400_000)).toBe('1h 30m');
	});

	it('formats inference latency in ms and seconds', () => {
		expect(formatLatencyMs(320)).toBe('320 ms');
		expect(formatLatencyMs(1250)).toBe('1.3 s');
	});
});

describe('SystemVoiceStats', () => {
	it('renders hero metrics, top apps, models, and recent dictations in EN and RU', async () => {
		const Comp = loadComponent();
		const htmlEn = await renderToString(
			createSSRApp(Comp, { initialStats: sampleStats }).use(i18n),
		);

		expect(htmlEn).toContain('data-testid="system-voice-stats"');
		expect(htmlEn).toContain('24m');
		expect(htmlEn).toContain('1,240');
		expect(htmlEn).toContain('177');
		expect(htmlEn).toContain('5 d');
		expect(htmlEn).toContain('Cursor');
		expect(htmlEn).toContain('Slack');
		expect(htmlEn).toContain('gigaam-v3');
		expect(htmlEn).toContain('320 ms');
		expect(htmlEn).toContain('1.3 s');
		expect(htmlEn).toContain(
			'Please run the tests before merging this pull request.',
		);
		expect(htmlEn).toContain('data-testid="svs-copy-42"');
		expect(htmlEn).toContain('data-testid="svs-dict-42"');
		expect(htmlEn).toContain('+ Dictionary');
		expect(htmlEn).toContain('data-testid="svs-clear-btn"');

		await setLocale('ru', { persist: false });
		const htmlRu = await renderToString(
			createSSRApp(Comp, { initialStats: sampleStats }).use(i18n),
		);
		expect(htmlRu).toContain('Статистика и история диктовки');
		expect(htmlRu).toContain('Сегодня');
		expect(htmlRu).toContain('Копировать');
		expect(htmlRu).toContain('+ Словарь');
		expect(htmlRu).toContain('Очистить историю');
	});

	it('switches periods and queries system_voice_stats', async () => {
		const Comp = loadComponent();
		const todayStats: DictationStats = {
			...sampleStats,
			period: 'today',
			totalWords: 80,
		};
		mockInvoke.mockResolvedValue(todayStats);

		const ctx: Record<string, any> = {
			...Comp.data.call({ initialStats: sampleStats }),
		};
		ctx.load = Comp.methods.load.bind(ctx);

		await Comp.methods.selectPeriod.call(ctx, 'today');
		expect(mockInvoke).toHaveBeenCalledWith('system_voice_stats', {
			period: 'today',
		});
		expect(ctx.period).toBe('today');
		expect(ctx.stats.totalWords).toBe(80);
	});

	it('copies recent dictation preview to clipboard with temporary copied state', async () => {
		jest.useFakeTimers();
		const writeText = jest.fn().mockResolvedValue(undefined);
		Object.defineProperty(globalThis, 'navigator', {
			value: { clipboard: { writeText } },
			configurable: true,
		});

		const Comp = loadComponent();
		const ctx: Record<string, any> = {
			...Comp.data.call({ initialStats: sampleStats }),
		};

		await Comp.methods.copyItem.call(ctx, sampleStats.recent[0]);
		expect(writeText).toHaveBeenCalledWith(sampleStats.recent[0].textPreview);
		expect(ctx.copiedId).toBe(42);

		jest.advanceTimersByTime(1600);
		expect(ctx.copiedId).toBeNull();
		jest.useRealTimers();
	});

	it('clears history via system_voice_history_clear and reloads stats', async () => {
		const Comp = loadComponent();
		const emptyStats: DictationStats = {
			...sampleStats,
			totalWords: 0,
			totalSessions: 0,
			recent: [],
			topApps: [],
			byModel: [],
		};
		mockInvoke
			.mockResolvedValueOnce(undefined)
			.mockResolvedValueOnce(emptyStats);

		const ctx: Record<string, any> = {
			...Comp.data.call({ initialStats: sampleStats }),
		};
		ctx.load = Comp.methods.load.bind(ctx);

		await Comp.methods.clearHistory.call(ctx);
		expect(mockInvoke).toHaveBeenNthCalledWith(1, 'system_voice_history_clear');
		expect(mockInvoke).toHaveBeenNthCalledWith(2, 'system_voice_stats', {
			period: '7d',
		});
		expect(ctx.stats.totalSessions).toBe(0);
		expect(ctx.stats.recent).toEqual([]);
	});

	it('adds a term or replacement from recent dictation history and syncs via system_voice_apply', async () => {
		mockInvoke.mockResolvedValue({ supported: true });
		const Comp = loadComponent();
		const ctx: Record<string, any> = {
			...Comp.data.call({ initialStats: sampleStats }),
		};
		ctx.closeDictPopover = Comp.methods.closeDictPopover.bind(ctx);

		Comp.methods.toggleDictPopover.call(ctx, sampleStats.recent[0]);
		expect(ctx.dictItemId).toBe(42);
		expect(ctx.dictMode).toBe('term');
		expect(ctx.dictText).toBe(sampleStats.recent[0].textPreview);

		ctx.dictText = 'Infisical';
		await Comp.methods.saveDictEntry.call(ctx);
		expect(systemVoice.settings.dictionaryTerms).toEqual(['Infisical']);
		expect(mockInvoke).toHaveBeenCalledWith(
			'system_voice_apply',
			expect.objectContaining({
				settings: expect.objectContaining({
					dictionaryTerms: ['Infisical'],
				}),
			}),
		);
		expect(ctx.dictItemId).toBeNull();
		expect(ctx.addedDictId).toBe(42);

		Comp.methods.toggleDictPopover.call(ctx, sampleStats.recent[0]);
		ctx.dictMode = 'replacement';
		ctx.dictText = 'манул';
		ctx.dictTo = 'Manul';
		await Comp.methods.saveDictEntry.call(ctx);
		expect(systemVoice.settings.replacements).toEqual([
			{ from: 'манул', to: 'Manul' },
		]);
		expect(mockInvoke).toHaveBeenCalledTimes(2);
	});
});
