const axiosGet = jest.fn();

jest.mock('@/plugins/axios', () => ({
	__esModule: true,
	default: {
		get: (...args: any[]) => axiosGet(...args),
	},
}));

import { getYearRecap, type YearRecap } from '@/actions/tmgr/recap';
import {
	buildRecapSlides,
	pickSupportedVideoMimeType,
	RECAP_CANVAS_HEIGHT,
	RECAP_CANVAS_WIDTH,
	renderRecapSlideToCanvas,
} from '@/utils/recapExporter';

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
		measureText: jest.fn((text: string) => ({ width: text.length * 14 })),
		createLinearGradient: jest.fn(() => gradient),
		createRadialGradient: jest.fn(() => gradient),
		fillStyle: '',
		strokeStyle: '',
		lineWidth: 1,
		font: '',
		textAlign: 'left',
		globalAlpha: 1,
	};
	return ctx as unknown as CanvasRenderingContext2D & typeof ctx;
};

beforeEach(() => {
	axiosGet.mockReset();
});

describe('buildRecapSlides', () => {
	it('returns all 7 slides when focus and routines are present', () => {
		const slides = buildRecapSlides(makeRecap());
		expect(slides.map((s) => s.id)).toEqual([
			'intro',
			'tasks',
			'focus',
			'rhythm',
			'routines',
			'top',
			'finale',
		]);
		expect(slides.every((s, idx) => s.index === idx && s.total === 7)).toBe(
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
			'top',
			'finale',
		]);
		expect(slides[slides.length - 1]).toEqual({
			id: 'finale',
			index: 5,
			total: 6,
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
			'routines',
			'top',
			'finale',
		]);
	});

	it('skips both focus and routines when both are empty', () => {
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
		});
		const slides = buildRecapSlides(recap);
		expect(slides.map((s) => s.id)).toEqual([
			'intro',
			'tasks',
			'rhythm',
			'top',
			'finale',
		]);
		expect(slides.every((s) => s.total === 5)).toBe(true);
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
