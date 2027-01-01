const axiosGet = jest.fn();

jest.mock('@/plugins/axios', () => ({
	__esModule: true,
	default: {
		get: (...args: any[]) => axiosGet(...args),
	},
}));

import {
	getYearRecap,
	isRecapSeen,
	markRecapSeen,
	recapSeenStorageKey,
	type YearRecap,
} from '@/actions/tmgr/recap';
import {
	buildCalendarHeatmapHalves,
	buildRecapSlides,
	getRecapSlideVideoDurationMs,
	loadManulSpriteSheet,
	pickSupportedVideoMimeType,
	RECAP_CANVAS_HEIGHT,
	RECAP_CANVAS_WIDTH,
	renderRecapSlideToCanvas,
} from '@/utils/recapExporter';
import {
	createRecapExportAudioStream,
	createRecapMusicPlayer,
	isWebAudioSupported,
} from '@/utils/recapMusic';

const makeRecap = (overrides: Partial<YearRecap> = {}): YearRecap => ({
	year: 2026,
	timezone: 'Europe/Moscow',
	available: true,
	user: { id: 42, name: 'Alex' },
	active_days: 248,
	tasks: {
		completed: 612,
		created: 704,
		busiest_month: { month: 10, count: 84 },
		busiest_day: { date: '2026-10-14', count: 19 },
	},
	focus: {
		total_seconds: 1296000,
		total_hours: 360,
		session_count: 420,
		avg_session_minutes: 51,
		work_weeks_equivalent: 9,
	},
	rhythm: {
		archetype: 'night_owl',
		peak_hour: 22,
		favorite_weekday: 3,
		weekday_counts: [45, 72, 98, 84, 65, 31, 22],
		hour_buckets: Array.from({ length: 24 }, (_, h) => (h === 22 ? 90 : 10)),
	},
	routines: {
		available: true,
		completions: 310,
		longest_streak_days: 42,
		top_routine_title: 'Morning Review & Plan',
	},
	top: {
		workspace: { id: 7, name: 'TMGR Core', tasks_completed: 410 },
		categories: [
			{ id: 1, name: 'Backend API', tasks_completed: 210 },
			{ id: 2, name: 'Desktop App', tasks_completed: 140 },
			{ id: 3, name: 'Mobile', tasks_completed: 60 },
		],
		heatmap: Array.from({ length: 200 }, (_, i) => ({
			date: `2026-01-${String((i % 28) + 1).padStart(2, '0')}`,
			count: i % 5,
		})),
	},
	persona: {
		code: 'midnight_architect',
		title_en: 'Midnight Architect',
		title_ru: 'Полуночный архитектор',
		tagline_en: 'You build your sharpest work after dark.',
		tagline_ru: 'Твои лучшие решения рождаются после заката.',
	},
	...overrides,
});

const createMockCanvasContext = () => {
	const gradient = { addColorStop: jest.fn() };
	const ctx = {
		save: jest.fn(),
		restore: jest.fn(),
		fillRect: jest.fn(),
		fillText: jest.fn(),
		beginPath: jest.fn(),
		moveTo: jest.fn(),
		lineTo: jest.fn(),
		quadraticCurveTo: jest.fn(),
		closePath: jest.fn(),
		fill: jest.fn(),
		stroke: jest.fn(),
		drawImage: jest.fn(),
		measureText: jest.fn((text: string) => ({ width: text.length * 14 })),
		createLinearGradient: jest.fn(() => gradient),
		createRadialGradient: jest.fn(() => gradient),
		fillStyle: '',
		strokeStyle: '',
		lineWidth: 1,
		font: '',
		textAlign: 'left',
		globalAlpha: 1,
		imageSmoothingEnabled: true,
	};
	return ctx as unknown as CanvasRenderingContext2D & typeof ctx;
};

beforeEach(() => {
	axiosGet.mockReset();
});

describe('buildRecapSlides', () => {
	it('returns all 9 slides when focus, routines, and heatmap are present', () => {
		const slides = buildRecapSlides(makeRecap());
		expect(slides.map((s) => s.id)).toEqual([
			'intro',
			'tasks',
			'focus',
			'rhythm',
			'weekdays',
			'routines',
			'top',
			'heatmap',
			'finale',
		]);
		expect(slides.every((s, idx) => s.index === idx && s.total === 9)).toBe(
			true,
		);
	});

	it('skips routines slide when routines.available is false', () => {
		const recap = makeRecap({
			routines: {
				available: false,
				completions: 0,
				longest_streak_days: 0,
				top_routine_title: null,
			},
		});
		const slides = buildRecapSlides(recap);
		expect(slides.map((s) => s.id)).toEqual([
			'intro',
			'tasks',
			'focus',
			'rhythm',
			'weekdays',
			'top',
			'heatmap',
			'finale',
		]);
		expect(slides[slides.length - 1]).toEqual({
			id: 'finale',
			index: 7,
			total: 8,
		});
	});

	it('skips focus slide when focus.total_seconds is 0', () => {
		const recap = makeRecap({
			focus: {
				total_seconds: 0,
				total_hours: 0,
				session_count: 0,
				avg_session_minutes: 0,
				work_weeks_equivalent: 0,
			},
		});
		const slides = buildRecapSlides(recap);
		expect(slides.map((s) => s.id)).toEqual([
			'intro',
			'tasks',
			'rhythm',
			'weekdays',
			'routines',
			'top',
			'heatmap',
			'finale',
		]);
	});

	it('skips heatmap slide when heatmap is empty', () => {
		const recap = makeRecap({
			top: {
				workspace: { id: 7, name: 'TMGR Core', tasks_completed: 410 },
				categories: [],
				heatmap: [],
			},
		});
		const slides = buildRecapSlides(recap);
		expect(slides.map((s) => s.id)).toEqual([
			'intro',
			'tasks',
			'focus',
			'rhythm',
			'weekdays',
			'routines',
			'top',
			'finale',
		]);
	});

	it('skips focus, routines, and heatmap when all three are empty', () => {
		const recap = makeRecap({
			focus: {
				total_seconds: 0,
				total_hours: 0,
				session_count: 0,
				avg_session_minutes: 0,
				work_weeks_equivalent: 0,
			},
			routines: {
				available: false,
				completions: 0,
				longest_streak_days: 0,
				top_routine_title: null,
			},
			top: {
				workspace: { id: 7, name: 'TMGR Core', tasks_completed: 410 },
				categories: [],
				heatmap: [],
			},
		});
		const slides = buildRecapSlides(recap);
		expect(slides.map((s) => s.id)).toEqual([
			'intro',
			'tasks',
			'rhythm',
			'weekdays',
			'top',
			'finale',
		]);
		expect(slides.every((s) => s.total === 6)).toBe(true);
	});
});

describe('renderRecapSlideToCanvas', () => {
	it('renders every slide cleanly at 1080x1920 for EN and RU locales', () => {
		const recap = makeRecap();
		const slides = buildRecapSlides(recap);

		for (const locale of ['en', 'ru'] as const) {
			for (const slide of slides) {
				const ctx = createMockCanvasContext();
				renderRecapSlideToCanvas(ctx, recap, slide, 1, locale);
				expect(ctx.save).toHaveBeenCalledTimes(1);
				expect(ctx.restore).toHaveBeenCalledTimes(1);
				expect(ctx.fillRect).toHaveBeenCalledWith(
					0,
					0,
					RECAP_CANVAS_WIDTH,
					RECAP_CANVAS_HEIGHT,
				);
				expect(ctx.fillText).toHaveBeenCalled();
			}
		}
	});

	it('renders localized Russian persona title on finale slide', () => {
		const recap = makeRecap();
		const slides = buildRecapSlides(recap);
		const finale = slides[slides.length - 1];
		const ctx = createMockCanvasContext();

		renderRecapSlideToCanvas(ctx, recap, finale, 1, 'ru');

		const drawnTexts = ctx.fillText.mock.calls.map((call) => String(call[0]));
		expect(drawnTexts.some((text) => text.includes('Полуночный'))).toBe(true);
		expect(drawnTexts.some((text) => text.includes('ИТОГИ 2026'))).toBe(true);
	});

	it('draws animated 16-bit Manul sprite frame on intro and finale when sheet is provided', () => {
		const recap = makeRecap();
		const slides = buildRecapSlides(recap);
		const fakeSheet = {
			naturalWidth: 528,
			naturalHeight: 640,
		} as HTMLImageElement;

		const introCtx = createMockCanvasContext();
		renderRecapSlideToCanvas(introCtx, recap, slides[0], 1, 'en', {
			manulSheet: fakeSheet,
			manulFrame: 7, // col 1, row 1
		});
		expect(introCtx.drawImage).toHaveBeenCalledWith(
			fakeSheet,
			88,
			128,
			88,
			128,
			expect.any(Number),
			expect.any(Number),
			expect.any(Number),
			expect.any(Number),
		);

		const finaleCtx = createMockCanvasContext();
		renderRecapSlideToCanvas(
			finaleCtx,
			recap,
			slides[slides.length - 1],
			1,
			'en',
			{
				manulSheet: fakeSheet,
				manulFrame: 0,
			},
		);
		expect(finaleCtx.drawImage).toHaveBeenCalledWith(
			fakeSheet,
			0,
			0,
			88,
			128,
			expect.any(Number),
			expect.any(Number),
			expect.any(Number),
			expect.any(Number),
		);
	});

	it('resolves loadManulSpriteSheet to null safely in Jest/jsdom', async () => {
		expect(await loadManulSpriteSheet()).toBeNull();
	});
});

describe('pickSupportedVideoMimeType', () => {
	it('prioritizes mp4 avc1 over mp4 over webm vp9 over webm', () => {
		expect(pickSupportedVideoMimeType(() => true)).toEqual({
			mimeType: 'video/mp4;codecs=avc1',
			extension: 'mp4',
		});

		expect(
			pickSupportedVideoMimeType((mime) => mime !== 'video/mp4;codecs=avc1'),
		).toEqual({
			mimeType: 'video/mp4',
			extension: 'mp4',
		});

		expect(
			pickSupportedVideoMimeType((mime) => mime.startsWith('video/webm')),
		).toEqual({
			mimeType: 'video/webm;codecs=vp9',
			extension: 'webm',
		});

		expect(pickSupportedVideoMimeType((mime) => mime === 'video/webm')).toEqual(
			{
				mimeType: 'video/webm',
				extension: 'webm',
			},
		);

		expect(pickSupportedVideoMimeType(() => false)).toBeNull();
	});
});

describe('getYearRecap action', () => {
	it('fetches /recap/{year} with tz param and unwraps data envelope', async () => {
		const payload = makeRecap();
		axiosGet.mockResolvedValue({ data: { data: payload } });

		const result = await getYearRecap(2026, 'America/New_York');

		expect(axiosGet).toHaveBeenCalledWith('/recap/2026', {
			params: { tz: 'America/New_York' },
		});
		expect(result).toEqual(payload);
	});

	it('returns null silently on 404 or network error', async () => {
		axiosGet.mockRejectedValueOnce({ response: { status: 404 } });
		expect(await getYearRecap(2026, 'UTC')).toBeNull();

		axiosGet.mockRejectedValueOnce(new Error('Network Error'));
		expect(await getYearRecap(2026, 'UTC')).toBeNull();
	});
});

describe('isRecapSeen / markRecapSeen', () => {
	const originalLocalStorage = (globalThis as any).localStorage;

	afterEach(() => {
		if (originalLocalStorage === undefined) {
			delete (globalThis as any).localStorage;
		} else {
			(globalThis as any).localStorage = originalLocalStorage;
		}
	});

	it('returns false safely when localStorage is unavailable', () => {
		delete (globalThis as any).localStorage;
		expect(isRecapSeen(2026)).toBe(false);
		expect(() => markRecapSeen(2026)).not.toThrow();
	});

	it('tracks seen state per year in localStorage', () => {
		const backing = new Map<string, string>();
		(globalThis as any).localStorage = {
			getItem: (key: string) => backing.get(key) ?? null,
			setItem: (key: string, value: string) => {
				backing.set(key, String(value));
			},
		};

		expect(recapSeenStorageKey(2026)).toBe('tmgr:recap:seen:2026');
		expect(isRecapSeen(2026)).toBe(false);
		markRecapSeen(2026);
		expect(isRecapSeen(2026)).toBe(true);
		expect(backing.get('tmgr:recap:seen:2026')).toBe('1');
		expect(isRecapSeen(2025)).toBe(false);
	});
});

describe('recapMusic safe guards', () => {
	it('handles missing AudioContext safely without throwing', () => {
		expect(isWebAudioSupported()).toBe(false);
		const player = createRecapMusicPlayer();
		expect(player.isMuted()).toBe(false);
		expect(() => {
			player.start();
			player.resume();
			player.pause();
			player.setMuted(true);
			player.stop();
		}).not.toThrow();
		expect(player.isMuted()).toBe(true);
		expect(createRecapExportAudioStream()).toBeNull();
		expect(createRecapExportAudioStream({ muted: true })).toBeNull();
	});
});

describe('getRecapSlideVideoDurationMs', () => {
	it('paces video slides between 5s and 9s based on content density', () => {
		expect(getRecapSlideVideoDurationMs('intro')).toBe(5000);
		expect(getRecapSlideVideoDurationMs('tasks')).toBe(6500);
		expect(getRecapSlideVideoDurationMs('rhythm')).toBe(7000);
		expect(getRecapSlideVideoDurationMs('heatmap')).toBe(8000);
		expect(getRecapSlideVideoDurationMs('finale')).toBe(9000);
		expect(getRecapSlideVideoDurationMs('top', makeRecap())).toBe(8500);
	});
});

describe('buildCalendarHeatmapHalves', () => {
	it('places entries on real calendar dates and resists outlier compression', () => {
		const entries = [
			{ date: '2026-01-10', count: 5 },
			{ date: '2026-03-15', count: 18 },
			{ date: '2026-06-20', count: 30 },
			{ date: '2026-11-04', count: 813 },
			{ date: '2026-12-28', count: 25 },
		];
		const { firstHalf, secondHalf } = buildCalendarHeatmapHalves(2026, entries);
		expect(firstHalf).toHaveLength(189);
		expect(secondHalf).toHaveLength(189);

		const dec28 = secondHalf.find((c) => c.date === '2026-12-28');
		expect(dec28?.count).toBe(25);
		expect(dec28?.intensity).toBeGreaterThan(0.5);

		const nov4 = secondHalf.find((c) => c.date === '2026-11-04');
		expect(nov4?.count).toBe(813);
		expect(nov4?.color).toBe('#ff9b85');
	});
});
