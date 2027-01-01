import type { RecapRhythmArchetype, YearRecap } from '@/actions/tmgr/recap';
import { createRecapExportAudioStream } from '@/utils/recapMusic';

export const RECAP_CANVAS_WIDTH = 1080;
export const RECAP_CANVAS_HEIGHT = 1920;
export const RECAP_VIDEO_FPS = 30;
export const RECAP_SLIDE_VIDEO_DURATION_MS = 6500;

const SLIDE_VIDEO_DURATIONS_MS: Record<RecapSlideId, number> = {
	intro: 5000,
	tasks: 6500,
	focus: 6500,
	rhythm: 7000,
	weekdays: 6500,
	routines: 6500,
	top: 7500,
	heatmap: 8000,
	finale: 9000,
};

export interface HeatmapCell {
	date: string;
	count: number;
	intensity: number;
	color: string;
}

export interface CalendarHeatmapHalves {
	firstHalf: HeatmapCell[];
	secondHalf: HeatmapCell[];
	cols: number;
}

export const buildCalendarHeatmapHalves = (
	year: number,
	entries: YearRecap['top']['heatmap'],
): CalendarHeatmapHalves => {
	const countsByDate = new Map<string, number>();
	const nonZero: number[] = [];
	for (const entry of entries) {
		if (!entry?.date) continue;
		const prev = countsByDate.get(entry.date) ?? 0;
		const next = prev + Math.max(0, entry.count || 0);
		countsByDate.set(entry.date, next);
	}
	for (const count of countsByDate.values()) {
		if (count > 0) nonZero.push(count);
	}
	nonZero.sort((a, b) => a - b);
	const p90 =
		nonZero.length > 0 ? nonZero[Math.floor((nonZero.length - 1) * 0.9)] : 1;
	const logScale = Math.log1p(Math.max(1, p90));

	const colorFor = (count: number): { intensity: number; color: string } => {
		if (count <= 0) {
			return { intensity: 0, color: 'rgba(244, 244, 245, 0.08)' };
		}
		const intensity = Math.min(1, Math.log1p(count) / logScale);
		if (intensity <= 0.3) {
			return { intensity, color: 'rgba(247, 94, 84, 0.34)' };
		}
		if (intensity <= 0.58) {
			return { intensity, color: 'rgba(247, 94, 84, 0.64)' };
		}
		if (intensity <= 0.84) {
			return { intensity, color: '#f75e54' };
		}
		return { intensity, color: '#ff9b85' };
	};

	const cols = 27;
	const totalCells = cols * 7;
	const buildRange = (startMonth: number, endMonth: number): HeatmapCell[] => {
		const cells: HeatmapCell[] = [];
		const start = new Date(Date.UTC(year, startMonth, 1));
		const end = new Date(Date.UTC(year, endMonth + 1, 0));
		const leadPad = (start.getUTCDay() + 6) % 7;
		for (let p = 0; p < leadPad; p++) {
			cells.push({
				date: '',
				count: 0,
				intensity: 0,
				color: 'rgba(244, 244, 245, 0.03)',
			});
		}
		for (
			const d = new Date(start.getTime());
			d <= end && cells.length < totalCells;
			d.setUTCDate(d.getUTCDate() + 1)
		) {
			const iso = d.toISOString().slice(0, 10);
			const count = countsByDate.get(iso) ?? 0;
			const { intensity, color } = colorFor(count);
			cells.push({ date: iso, count, intensity, color });
		}
		while (cells.length < totalCells) {
			cells.push({
				date: '',
				count: 0,
				intensity: 0,
				color: 'rgba(244, 244, 245, 0.03)',
			});
		}
		return cells;
	};

	return {
		firstHalf: buildRange(0, 5),
		secondHalf: buildRange(6, 11),
		cols,
	};
};

export const getRecapSlideVideoDurationMs = (
	slideId: RecapSlideId,
	recap?: YearRecap,
): number => {
	const base =
		SLIDE_VIDEO_DURATIONS_MS[slideId] ?? RECAP_SLIDE_VIDEO_DURATION_MS;
	if (slideId === 'top' && (recap?.top.categories.length ?? 0) >= 3) {
		return base + 1000;
	}
	return base;
};

const MANUL_SHEET_URL = '/manul-idle-sheet.png';
const MANUL_COLS = 6;
const MANUL_FRAME_COUNT = 30;
const MANUL_CELL_W = 88;
const MANUL_CELL_H = 128;

export const RECAP_SUPPORTED_MIME_TYPES = [
	'video/mp4;codecs=avc1',
	'video/mp4',
	'video/webm;codecs=vp9',
	'video/webm',
] as const;

export type RecapLocale = 'en' | 'ru';

export type RecapSlideId =
	| 'intro'
	| 'tasks'
	| 'focus'
	| 'rhythm'
	| 'weekdays'
	| 'routines'
	| 'top'
	| 'heatmap'
	| 'finale';

export interface RecapSlideDescriptor {
	id: RecapSlideId;
	index: number;
	total: number;
}

export interface VideoMimeSelection {
	mimeType: string;
	extension: 'mp4' | 'webm';
}

export interface RecapExportResult {
	blob: Blob;
	filename: string;
	mimeType: string;
}

export interface VideoExportOptions {
	onProgress?: (percent: number) => void;
	signal?: AbortSignal;
	fps?: number;
	slideDurationMs?: number;
	muted?: boolean;
}

export interface RenderSlideOptions {
	manulSheet?: HTMLImageElement | null;
	manulFrame?: number;
}

let cachedManulSheetPromise: Promise<HTMLImageElement | null> | null = null;

export const loadManulSpriteSheet = (): Promise<HTMLImageElement | null> => {
	if (cachedManulSheetPromise) return cachedManulSheetPromise;
	if (
		typeof window === 'undefined' ||
		typeof Image === 'undefined' ||
		/jsdom/i.test(typeof navigator !== 'undefined' ? navigator.userAgent : '')
	) {
		return Promise.resolve(null);
	}

	cachedManulSheetPromise = new Promise<HTMLImageElement | null>((resolve) => {
		const img = new Image();
		img.crossOrigin = 'anonymous';
		const timeout = setTimeout(() => resolve(null), 4000);
		img.onload = () => {
			clearTimeout(timeout);
			resolve(img.naturalWidth > 0 ? img : null);
		};
		img.onerror = () => {
			clearTimeout(timeout);
			resolve(null);
		};
		img.src = MANUL_SHEET_URL;
	});

	return cachedManulSheetPromise;
};

export const resolveRecapLocale = (locale?: string | null): RecapLocale =>
	typeof locale === 'string' && locale.toLowerCase().startsWith('ru')
		? 'ru'
		: 'en';

export const buildRecapSlides = (recap: YearRecap): RecapSlideDescriptor[] => {
	const ids: RecapSlideId[] = ['intro', 'tasks'];
	if (recap.focus.total_seconds > 0) {
		ids.push('focus');
	}
	ids.push('rhythm', 'weekdays');
	if (recap.routines.available) {
		ids.push('routines');
	}
	ids.push('top');
	if (recap.top.heatmap.length > 0) {
		ids.push('heatmap');
	}
	ids.push('finale');
	return ids.map((id, index) => ({
		id,
		index,
		total: ids.length,
	}));
};

export const pickSupportedVideoMimeType = (
	isTypeSupported?: (mime: string) => boolean,
): VideoMimeSelection | null => {
	const check =
		isTypeSupported ??
		(typeof MediaRecorder !== 'undefined' &&
		typeof MediaRecorder.isTypeSupported === 'function'
			? (mime: string) => MediaRecorder.isTypeSupported(mime)
			: null);
	if (!check) return null;

	for (const mimeType of RECAP_SUPPORTED_MIME_TYPES) {
		if (check(mimeType)) {
			return {
				mimeType,
				extension: mimeType.startsWith('video/mp4') ? 'mp4' : 'webm',
			};
		}
	}
	return null;
};

const PALETTE = {
	bg: '#111113',
	card: '#19191c',
	cardBorder: 'rgba(244, 244, 245, 0.10)',
	coral: '#f75e54',
	coralDeep: '#df312f',
	glow: '#ffa096',
	ink: '#f4f4f5',
	inkMuted: 'rgba(244, 244, 245, 0.66)',
	inkSubtle: 'rgba(244, 244, 245, 0.42)',
	track: 'rgba(244, 244, 245, 0.18)',
} as const;

const COPY: Record<
	RecapLocale,
	{
		badge: (year: number) => string;
		introTitle: (year: number) => string;
		introSubtitle: string;
		activeDays: string;
		tasksEyebrow: string;
		tasksLabel: string;
		tasksCreated: (n: string) => string;
		busiestMonth: string;
		busiestDay: string;
		tasksUnit: string;
		focusEyebrow: string;
		focusHoursUnit: string;
		focusLabel: string;
		sessionsLabel: string;
		avgSessionLabel: string;
		minutesUnit: string;
		workWeeksLabel: (weeks: string) => string;
		rhythmEyebrow: string;
		peakHourLabel: string;
		energy24hLabel: string;
		weekdaysEyebrow: string;
		weekdaysSubtitle: string;
		favoriteDayLabel: string;
		routinesEyebrow: string;
		routinesLabel: string;
		longestStreakLabel: string;
		daysUnit: string;
		topRoutineLabel: string;
		topEyebrow: string;
		topWorkspaceLabel: string;
		topProjectsLabel: string;
		heatmapEyebrow: string;
		heatmapLabel: (year: number) => string;
		heatmapFirstHalf: string;
		heatmapSecondHalf: string;
		finaleEyebrow: string;
		statTasks: string;
		statFocus: string;
		statActiveDays: string;
		statPeakHour: string;
		statStreak: string;
		statWorkspace: string;
		watermark: (year: number) => string;
		months: string[];
		weekdaysShort: string[];
		weekdaysFull: string[];
		archetypes: Record<RecapRhythmArchetype, string>;
	}
> = {
	en: {
		badge: (year) => `TMGR · ${year} RECAP`,
		introTitle: (year) => `Your ${year} in TMGR`,
		introSubtitle: 'Every task, deep focus block, and streak — wrapped.',
		activeDays: 'ACTIVE DAYS',
		tasksEyebrow: 'EXECUTION',
		tasksLabel: 'tasks completed',
		tasksCreated: (n) => `${n} tasks created along the way`,
		busiestMonth: 'PEAK MONTH',
		busiestDay: 'BUSIEST DAY',
		tasksUnit: 'tasks',
		focusEyebrow: 'DEEP WORK',
		focusHoursUnit: 'h',
		focusLabel: 'hours of focused time',
		sessionsLabel: 'SESSIONS',
		avgSessionLabel: 'AVG SESSION',
		minutesUnit: 'min',
		workWeeksLabel: (weeks) => `≈ ${weeks} full 40h work weeks`,
		rhythmEyebrow: 'YOUR RHYTHM',
		peakHourLabel: 'PEAK HOUR',
		energy24hLabel: '24-HOUR ENERGY',
		weekdaysEyebrow: 'WEEKLY PULSE',
		weekdaysSubtitle: 'Your strongest day of the week',
		favoriteDayLabel: 'STRONGEST DAY',
		routinesEyebrow: 'CONSISTENCY',
		routinesLabel: 'routine completions',
		longestStreakLabel: 'LONGEST STREAK',
		daysUnit: 'days',
		topRoutineLabel: 'TOP ROUTINE',
		topEyebrow: 'HIGHLIGHTS',
		topWorkspaceLabel: 'TOP WORKSPACE',
		topProjectsLabel: 'TOP PROJECTS',
		heatmapEyebrow: 'YEAR IN PIXELS',
		heatmapLabel: (year) => `${year} ACTIVITY`,
		heatmapFirstHalf: 'JAN – JUN',
		heatmapSecondHalf: 'JUL – DEC',
		finaleEyebrow: 'YOUR 2026 PERSONA',
		statTasks: 'TASKS DONE',
		statFocus: 'FOCUS HOURS',
		statActiveDays: 'ACTIVE DAYS',
		statPeakHour: 'PEAK HOUR',
		statStreak: 'BEST STREAK',
		statWorkspace: 'TOP WORKSPACE',
		watermark: (year) => `tmgr.dev · #TMGR${year}`,
		months: [
			'January',
			'February',
			'March',
			'April',
			'May',
			'June',
			'July',
			'August',
			'September',
			'October',
			'November',
			'December',
		],
		weekdaysShort: ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'],
		weekdaysFull: [
			'Monday',
			'Tuesday',
			'Wednesday',
			'Thursday',
			'Friday',
			'Saturday',
			'Sunday',
		],
		archetypes: {
			early_bird: 'Early Bird',
			day_sprinter: 'Day Sprinter',
			evening_finisher: 'Evening Finisher',
			night_owl: 'Night Owl',
		},
	},
	ru: {
		badge: (year) => `TMGR · ИТОГИ ${year}`,
		introTitle: (year) => `Твой ${year} в TMGR`,
		introSubtitle:
			'Все задачи, часы фокуса и серии привычек — в одной истории.',
		activeDays: 'АКТИВНЫХ ДНЕЙ',
		tasksEyebrow: 'РЕЗУЛЬТАТ',
		tasksLabel: 'задач выполнено',
		tasksCreated: (n) => `создано задач за год: ${n}`,
		busiestMonth: 'ПИКОВЫЙ МЕСЯЦ',
		busiestDay: 'РЕКОРДНЫЙ ДЕНЬ',
		tasksUnit: 'задач',
		focusEyebrow: 'ГЛУБОКИЙ ФОКУС',
		focusHoursUnit: 'ч',
		focusLabel: 'часов в фокусе',
		sessionsLabel: 'СЕССИЙ',
		avgSessionLabel: 'СРЕДНЯЯ СЕССИЯ',
		minutesUnit: 'мин',
		workWeeksLabel: (weeks) => `≈ ${weeks} полных рабочих недель (40ч)`,
		rhythmEyebrow: 'ТВОЙ РИТМ',
		peakHourLabel: 'ПИКОВЫЙ ЧАС',
		energy24hLabel: 'ЭНЕРГИЯ ПО ЧАСАМ',
		weekdaysEyebrow: 'НЕДЕЛЬНЫЙ РИТМ',
		weekdaysSubtitle: 'Твой самый продуктивный день недели',
		favoriteDayLabel: 'СИЛЬНЫЙ ДЕНЬ',
		routinesEyebrow: 'СТАБИЛЬНОСТЬ',
		routinesLabel: 'выполнений рутин',
		longestStreakLabel: 'ЛУЧШАЯ СЕРИЯ',
		daysUnit: 'дн.',
		topRoutineLabel: 'ГЛАВНАЯ РУТИНА',
		topEyebrow: 'ГЛАВНОЕ ЗА ГОД',
		topWorkspaceLabel: 'ТОП ПРОСТРАНСТВО',
		topProjectsLabel: 'ТОП ПРОЕКТЫ',
		heatmapEyebrow: 'ГОД В ПИКСЕЛЯХ',
		heatmapLabel: (year) => `АКТИВНОСТЬ ${year}`,
		heatmapFirstHalf: 'ЯНВ – ИЮН',
		heatmapSecondHalf: 'ИЮЛ – ДЕК',
		finaleEyebrow: 'ТВОЙ АРХЕТИП ГОДА',
		statTasks: 'ЗАДАЧ ГОТОВО',
		statFocus: 'ЧАСОВ ФОКУСА',
		statActiveDays: 'АКТИВНЫХ ДНЕЙ',
		statPeakHour: 'ПИКОВЫЙ ЧАС',
		statStreak: 'ЛУЧШАЯ СЕРИЯ',
		statWorkspace: 'ПРОСТРАНСТВО',
		watermark: (year) => `tmgr.dev · #TMGR${year}`,
		months: [
			'Январь',
			'Февраль',
			'Март',
			'Апрель',
			'Май',
			'Июнь',
			'Июль',
			'Август',
			'Сентябрь',
			'Октябрь',
			'Ноябрь',
			'Декабрь',
		],
		weekdaysShort: ['Пн', 'Вт', 'Ср', 'Чт', 'Пт', 'Сб', 'Вс'],
		weekdaysFull: [
			'Понедельник',
			'Вторник',
			'Среда',
			'Четверг',
			'Пятница',
			'Суббота',
			'Воскресенье',
		],
		archetypes: {
			early_bird: 'Ранняя пташка',
			day_sprinter: 'Дневной спринтер',
			evening_finisher: 'Вечерний финишёр',
			night_owl: 'Ночная сова',
		},
	},
};

const clamp01 = (v: number): number => Math.max(0, Math.min(1, v));
const easeOutCubic = (t: number): number => 1 - Math.pow(1 - clamp01(t), 3);

const formatInt = (value: number, locale: RecapLocale): string =>
	Math.round(value).toLocaleString(locale === 'ru' ? 'ru-RU' : 'en-US');

const formatDecimal = (value: number, locale: RecapLocale): string =>
	Number(value.toFixed(1)).toLocaleString(locale === 'ru' ? 'ru-RU' : 'en-US', {
		maximumFractionDigits: 1,
	});

const formatHour = (hour: number): string =>
	`${String(((Math.round(hour) % 24) + 24) % 24).padStart(2, '0')}:00`;

const formatDateShort = (isoDate: string, locale: RecapLocale): string => {
	const parts = isoDate.split('-').map(Number);
	if (parts.length !== 3 || parts.some(Number.isNaN)) return isoDate;
	const [, month, day] = parts;
	const monthName = COPY[locale].months[Math.max(0, Math.min(11, month - 1))];
	return `${day} ${monthName.slice(0, 3)}`;
};

const truncateText = (text: string, maxChars: number): string =>
	text.length > maxChars ? `${text.slice(0, maxChars - 1)}…` : text;

const drawRoundedRect = (
	ctx: CanvasRenderingContext2D,
	x: number,
	y: number,
	w: number,
	h: number,
	r: number,
) => {
	const radius = Math.min(r, w / 2, h / 2);
	ctx.beginPath();
	ctx.moveTo(x + radius, y);
	ctx.lineTo(x + w - radius, y);
	ctx.quadraticCurveTo(x + w, y, x + w, y + radius);
	ctx.lineTo(x + w, y + h - radius);
	ctx.quadraticCurveTo(x + w, y + h, x + w - radius, y + h);
	ctx.lineTo(x + radius, y + h);
	ctx.quadraticCurveTo(x, y + h, x, y + h - radius);
	ctx.lineTo(x, y + radius);
	ctx.quadraticCurveTo(x, y, x + radius, y);
	ctx.closePath();
};

const drawCard = (
	ctx: CanvasRenderingContext2D,
	x: number,
	y: number,
	w: number,
	h: number,
	radius = 32,
	accent = false,
) => {
	drawRoundedRect(ctx, x, y, w, h, radius);
	ctx.fillStyle = accent ? 'rgba(247, 94, 84, 0.14)' : PALETTE.card;
	ctx.fill();
	ctx.lineWidth = 2;
	ctx.strokeStyle = accent ? 'rgba(247, 94, 84, 0.48)' : PALETTE.cardBorder;
	ctx.stroke();
};

const drawPixelManul = (
	ctx: CanvasRenderingContext2D,
	centerX: number,
	topY: number,
	pixelSize: number,
) => {
	// 12x12 compact pixel-art Siberian Manul in coral TMGR hoodie + >_ visor
	const grid = [
		'..KK....KK..',
		'.KGGK..KGGK.',
		'.KGGGGGGGGK.',
		'KGGWGGGGWGGK',
		'KGGCCCCCCGGK',
		'KGGCCCCCCGGK',
		'.KGGGPPGGGK.',
		'..KRRRRRRK..',
		'.KRRRRRRRRK.',
		'.KRRWWWWWRK.',
		'.KRRRRRRRRK.',
		'..KKKKKKKK..',
	];
	const colors: Record<string, string> = {
		K: '#09090b',
		G: '#71717a',
		W: '#f4f4f5',
		C: '#18181b',
		P: '#ffa096',
		R: '#f75e54',
	};
	const startX = centerX - (grid[0].length * pixelSize) / 2;
	for (let row = 0; row < grid.length; row++) {
		for (let col = 0; col < grid[row].length; col++) {
			const ch = grid[row][col];
			const fill = colors[ch];
			if (!fill) continue;
			ctx.fillStyle = fill;
			ctx.fillRect(
				startX + col * pixelSize,
				topY + row * pixelSize,
				pixelSize,
				pixelSize,
			);
		}
	}
	// Glowing coral >_ accent on visor
	ctx.fillStyle = PALETTE.glow;
	ctx.fillRect(
		startX + 4 * pixelSize,
		topY + 4.5 * pixelSize,
		pixelSize,
		pixelSize * 0.7,
	);
	ctx.fillRect(
		startX + 6.5 * pixelSize,
		topY + 5 * pixelSize,
		pixelSize * 1.6,
		pixelSize * 0.5,
	);
};

const drawManulSprite = (
	ctx: CanvasRenderingContext2D,
	centerX: number,
	topY: number,
	targetHeight: number,
	sheet: HTMLImageElement | null | undefined,
	manulFrame: number = 0,
) => {
	if (sheet && typeof ctx.drawImage === 'function') {
		const idx =
			((Math.floor(manulFrame) % MANUL_FRAME_COUNT) + MANUL_FRAME_COUNT) %
			MANUL_FRAME_COUNT;
		const col = idx % MANUL_COLS;
		const row = Math.floor(idx / MANUL_COLS);
		const drawW = Math.round((targetHeight * MANUL_CELL_W) / MANUL_CELL_H);
		ctx.save();
		ctx.imageSmoothingEnabled = false;
		ctx.drawImage(
			sheet,
			col * MANUL_CELL_W,
			row * MANUL_CELL_H,
			MANUL_CELL_W,
			MANUL_CELL_H,
			Math.round(centerX - drawW / 2),
			Math.round(topY),
			drawW,
			Math.round(targetHeight),
		);
		ctx.restore();
		return;
	}
	const fallbackPixel = Math.max(8, Math.round(targetHeight / 15));
	const fallbackTop = topY + (targetHeight - fallbackPixel * 12) / 2;
	drawPixelManul(ctx, centerX, fallbackTop, fallbackPixel);
};

const wrapLines = (
	ctx: CanvasRenderingContext2D,
	text: string,
	maxWidth: number,
	maxLines = 3,
): string[] => {
	const words = text.split(/\s+/).filter(Boolean);
	const lines: string[] = [];
	let current = '';
	for (const word of words) {
		const candidate = current ? `${current} ${word}` : word;
		if (ctx.measureText(candidate).width <= maxWidth || !current) {
			current = candidate;
		} else {
			lines.push(current);
			current = word;
			if (lines.length === maxLines - 1) break;
		}
	}
	if (current) lines.push(current);
	return lines.slice(0, maxLines);
};

const drawBackground = (ctx: CanvasRenderingContext2D, slideIndex: number) => {
	const w = RECAP_CANVAS_WIDTH;
	const h = RECAP_CANVAS_HEIGHT;

	ctx.fillStyle = PALETTE.bg;
	ctx.fillRect(0, 0, w, h);

	const grad = ctx.createLinearGradient(0, 0, w, h);
	grad.addColorStop(0, '#181417');
	grad.addColorStop(0.5, PALETTE.bg);
	grad.addColorStop(1, '#191215');
	ctx.fillStyle = grad;
	ctx.fillRect(0, 0, w, h);

	const glowX = slideIndex % 2 === 0 ? w * 0.82 : w * 0.18;
	const glowY = 380 + (slideIndex % 3) * 260;
	const radial = ctx.createRadialGradient(glowX, glowY, 40, glowX, glowY, 720);
	radial.addColorStop(0, 'rgba(247, 94, 84, 0.28)');
	radial.addColorStop(0.5, 'rgba(223, 49, 47, 0.10)');
	radial.addColorStop(1, 'rgba(17, 17, 19, 0)');
	ctx.fillStyle = radial;
	ctx.fillRect(0, 0, w, h);

	const bottomRadial = ctx.createRadialGradient(
		w - glowX,
		h - 320,
		20,
		w - glowX,
		h - 320,
		620,
	);
	bottomRadial.addColorStop(0, 'rgba(255, 160, 150, 0.14)');
	bottomRadial.addColorStop(1, 'rgba(17, 17, 19, 0)');
	ctx.fillStyle = bottomRadial;
	ctx.fillRect(0, 0, w, h);
};

const drawChrome = (
	ctx: CanvasRenderingContext2D,
	recap: YearRecap,
	slide: RecapSlideDescriptor,
	progress01: number,
	locale: RecapLocale,
) => {
	const copy = COPY[locale];
	const padX = 72;
	const totalWidth = RECAP_CANVAS_WIDTH - padX * 2;
	const gap = 12;
	const segWidth = (totalWidth - gap * (slide.total - 1)) / slide.total;
	const barY = 76;

	for (let i = 0; i < slide.total; i++) {
		const x = padX + i * (segWidth + gap);
		drawRoundedRect(ctx, x, barY, segWidth, 8, 4);
		ctx.fillStyle = PALETTE.track;
		ctx.fill();

		const fillRatio =
			i < slide.index ? 1 : i === slide.index ? clamp01(progress01) : 0;
		if (fillRatio > 0) {
			drawRoundedRect(ctx, x, barY, Math.max(8, segWidth * fillRatio), 8, 4);
			ctx.fillStyle = PALETTE.ink;
			ctx.fill();
		}
	}

	// Brand pill
	drawRoundedRect(ctx, padX, 128, 360, 56, 28);
	ctx.fillStyle = 'rgba(247, 94, 84, 0.15)';
	ctx.fill();
	ctx.lineWidth = 2;
	ctx.strokeStyle = 'rgba(247, 94, 84, 0.40)';
	ctx.stroke();

	ctx.fillStyle = PALETTE.glow;
	ctx.font = '700 24px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
	ctx.textAlign = 'center';
	ctx.fillText(copy.badge(recap.year), padX + 180, 164);

	// Bottom watermark
	ctx.fillStyle = PALETTE.inkSubtle;
	ctx.font = '600 26px "JetBrains Mono", monospace';
	ctx.textAlign = 'center';
	ctx.fillText(
		copy.watermark(recap.year),
		RECAP_CANVAS_WIDTH / 2,
		RECAP_CANVAS_HEIGHT - 84,
	);
	ctx.textAlign = 'left';
};

export const renderRecapSlideToCanvas = (
	ctx: CanvasRenderingContext2D,
	recap: YearRecap,
	slide: RecapSlideDescriptor,
	progress01: number,
	localeInput: string = 'en',
	options: RenderSlideOptions = {},
): void => {
	const locale = resolveRecapLocale(localeInput);
	const copy = COPY[locale];
	const t = easeOutCubic(clamp01(progress01 * 5.0));
	const yOffset = (1 - t) * 44;

	ctx.save();
	drawBackground(ctx, slide.index);
	drawChrome(ctx, recap, slide, progress01, locale);

	ctx.globalAlpha = Math.max(0.15, t);
	const padX = 72;
	const contentW = RECAP_CANVAS_WIDTH - padX * 2;

	if (slide.id === 'intro') {
		drawCard(
			ctx,
			RECAP_CANVAS_WIDTH / 2 - 140,
			330 + yOffset,
			280,
			280,
			64,
			true,
		);
		drawManulSprite(
			ctx,
			RECAP_CANVAS_WIDTH / 2,
			354 + yOffset,
			232,
			options.manulSheet,
			options.manulFrame ?? 0,
		);

		ctx.textAlign = 'center';
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '800 84px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			copy.introTitle(recap.year),
			RECAP_CANVAS_WIDTH / 2,
			748 + yOffset,
		);

		ctx.fillStyle = PALETTE.glow;
		ctx.font = '700 54px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			truncateText(recap.user.name || 'TMGR User', 24),
			RECAP_CANVAS_WIDTH / 2,
			836 + yOffset,
		);

		ctx.fillStyle = PALETTE.inkMuted;
		ctx.font = '500 34px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		const subLines = wrapLines(ctx, copy.introSubtitle, contentW - 80, 2);
		subLines.forEach((line, idx) => {
			ctx.fillText(line, RECAP_CANVAS_WIDTH / 2, 924 + idx * 46 + yOffset);
		});

		drawCard(ctx, padX + 90, 1120 + yOffset, contentW - 180, 260, 40, false);
		ctx.fillStyle = PALETTE.coral;
		ctx.font = '800 124px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			formatInt(recap.active_days * t, locale),
			RECAP_CANVAS_WIDTH / 2,
			1268 + yOffset,
		);
		ctx.fillStyle = PALETTE.inkMuted;
		ctx.font = '700 28px "JetBrains Mono", monospace';
		ctx.fillText(copy.activeDays, RECAP_CANVAS_WIDTH / 2, 1334 + yOffset);
	} else if (slide.id === 'tasks') {
		ctx.textAlign = 'left';
		ctx.fillStyle = PALETTE.coral;
		ctx.font = '700 28px "JetBrains Mono", monospace';
		ctx.fillText(copy.tasksEyebrow, padX, 340 + yOffset);

		ctx.fillStyle = PALETTE.ink;
		ctx.font = '900 184px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			formatInt(recap.tasks.completed * t, locale),
			padX,
			552 + yOffset,
		);

		ctx.fillStyle = PALETTE.ink;
		ctx.font = '700 56px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(copy.tasksLabel, padX, 640 + yOffset);

		ctx.fillStyle = PALETTE.inkMuted;
		ctx.font = '500 34px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			copy.tasksCreated(formatInt(recap.tasks.created, locale)),
			padX,
			710 + yOffset,
		);

		const cardY = 860 + yOffset;
		const cardH = 310;
		const halfW = (contentW - 28) / 2;

		drawCard(ctx, padX, cardY, halfW, cardH, 36, true);
		ctx.fillStyle = PALETTE.glow;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.busiestMonth, padX + 36, cardY + 64);
		const monthLabel = recap.tasks.busiest_month
			? copy.months[
					Math.max(0, Math.min(11, recap.tasks.busiest_month.month - 1))
				]
			: '—';
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '800 52px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(monthLabel, padX + 36, cardY + 162);
		if (recap.tasks.busiest_month) {
			ctx.fillStyle = PALETTE.inkMuted;
			ctx.font =
				'600 32px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(
				`${formatInt(recap.tasks.busiest_month.count, locale)} ${
					copy.tasksUnit
				}`,
				padX + 36,
				cardY + 236,
			);
		}

		const rightX = padX + halfW + 28;
		drawCard(ctx, rightX, cardY, halfW, cardH, 36, false);
		ctx.fillStyle = PALETTE.inkSubtle;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.busiestDay, rightX + 36, cardY + 64);
		const dayLabel = recap.tasks.busiest_day
			? formatDateShort(recap.tasks.busiest_day.date, locale)
			: '—';
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '800 52px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(dayLabel, rightX + 36, cardY + 162);
		if (recap.tasks.busiest_day) {
			ctx.fillStyle = PALETTE.coral;
			ctx.font =
				'700 32px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(
				`${formatInt(recap.tasks.busiest_day.count, locale)} ${copy.tasksUnit}`,
				rightX + 36,
				cardY + 236,
			);
		}
	} else if (slide.id === 'focus') {
		ctx.textAlign = 'left';
		ctx.fillStyle = PALETTE.coral;
		ctx.font = '700 28px "JetBrains Mono", monospace';
		ctx.fillText(copy.focusEyebrow, padX, 340 + yOffset);

		ctx.fillStyle = PALETTE.ink;
		ctx.font = '900 176px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			`${formatDecimal(recap.focus.total_hours * t, locale)}${
				copy.focusHoursUnit
			}`,
			padX,
			546 + yOffset,
		);

		ctx.fillStyle = PALETTE.ink;
		ctx.font = '700 52px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(copy.focusLabel, padX, 632 + yOffset);

		drawCard(ctx, padX, 720 + yOffset, contentW, 130, 32, true);
		ctx.fillStyle = PALETTE.glow;
		ctx.font = '700 36px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			copy.workWeeksLabel(
				formatDecimal(recap.focus.work_weeks_equivalent, locale),
			),
			padX + 40,
			798 + yOffset,
		);

		const statY = 900 + yOffset;
		const halfW = (contentW - 28) / 2;
		drawCard(ctx, padX, statY, halfW, 270, 36, false);
		ctx.fillStyle = PALETTE.inkSubtle;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.sessionsLabel, padX + 36, statY + 64);
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '800 88px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			formatInt(recap.focus.session_count * t, locale),
			padX + 36,
			statY + 190,
		);

		const rightX = padX + halfW + 28;
		drawCard(ctx, rightX, statY, halfW, 270, 36, false);
		ctx.fillStyle = PALETTE.inkSubtle;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.avgSessionLabel, rightX + 36, statY + 64);
		ctx.fillStyle = PALETTE.coral;
		ctx.font = '800 82px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			`${formatInt(recap.focus.avg_session_minutes * t, locale)} ${
				copy.minutesUnit
			}`,
			rightX + 36,
			statY + 190,
		);
	} else if (slide.id === 'rhythm') {
		ctx.textAlign = 'left';
		ctx.fillStyle = PALETTE.coral;
		ctx.font = '700 28px "JetBrains Mono", monospace';
		ctx.fillText(copy.rhythmEyebrow, padX, 340 + yOffset);

		const archetypeLabel =
			copy.archetypes[recap.rhythm.archetype] ?? copy.archetypes.day_sprinter;
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '900 88px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(archetypeLabel, padX, 462 + yOffset);

		const metaY = 530 + yOffset;
		drawCard(ctx, padX, metaY, contentW, 200, 36, true);
		ctx.fillStyle = PALETTE.glow;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.peakHourLabel, padX + 38, metaY + 62);
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '800 84px "JetBrains Mono", monospace';
		ctx.fillText(formatHour(recap.rhythm.peak_hour), padX + 38, metaY + 158);

		// 24-hour energy bar chart
		const chartY = 790 + yOffset;
		const chartH = 660;
		drawCard(ctx, padX, chartY, contentW, chartH, 40, false);

		ctx.fillStyle = PALETTE.inkSubtle;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.energy24hLabel, padX + 42, chartY + 64);

		const buckets = Array.from(
			{ length: 24 },
			(_, h) => recap.rhythm.hour_buckets[h] ?? 0,
		);
		const maxBucket = Math.max(1, ...buckets);
		const peakHour = ((Math.round(recap.rhythm.peak_hour) % 24) + 24) % 24;
		const barAreaX = padX + 42;
		const barAreaW = contentW - 84;
		const barSlotW = barAreaW / 24;
		const barW = Math.max(14, Math.floor(barSlotW * 0.68));
		const maxBarH = 400;
		const baselineY = chartY + chartH - 110;

		for (let h = 0; h < 24; h++) {
			const ratio = (buckets[h] / maxBucket) * t;
			const barH = Math.max(14, Math.round(maxBarH * ratio));
			const x = barAreaX + h * barSlotW + (barSlotW - barW) / 2;
			const y = baselineY - barH;
			const isPeak = h === peakHour;

			drawRoundedRect(ctx, x, y, barW, barH, 8);
			ctx.fillStyle = isPeak ? PALETTE.coral : 'rgba(244, 244, 245, 0.22)';
			ctx.fill();

			if (h === 0 || h === 6 || h === 12 || h === 18 || h === 23) {
				ctx.textAlign = 'center';
				ctx.fillStyle = isPeak ? PALETTE.glow : PALETTE.inkMuted;
				ctx.font = '700 24px "JetBrains Mono", monospace';
				ctx.fillText(String(h).padStart(2, '0'), x + barW / 2, baselineY + 52);
			}
		}
		ctx.textAlign = 'left';
	} else if (slide.id === 'weekdays') {
		ctx.textAlign = 'left';
		ctx.fillStyle = PALETTE.coral;
		ctx.font = '700 28px "JetBrains Mono", monospace';
		ctx.fillText(copy.weekdaysEyebrow, padX, 340 + yOffset);

		const favIdx = Math.max(0, Math.min(6, recap.rhythm.favorite_weekday - 1));
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '900 96px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(copy.weekdaysFull[favIdx], padX, 470 + yOffset);

		ctx.fillStyle = PALETTE.inkMuted;
		ctx.font = '500 36px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(copy.weekdaysSubtitle, padX, 540 + yOffset);

		// 7-day vertical bar chart
		const chartY = 650 + yOffset;
		const chartH = 760;
		drawCard(ctx, padX, chartY, contentW, chartH, 40, false);

		const counts = Array.from(
			{ length: 7 },
			(_, i) => recap.rhythm.weekday_counts[i] ?? 0,
		);
		const maxCount = Math.max(1, ...counts);
		const barAreaX = padX + 54;
		const barAreaW = contentW - 108;
		const barSlotW = barAreaW / 7;
		const barW = 76;
		const maxBarH = 490;
		const baselineY = chartY + chartH - 120;

		for (let i = 0; i < 7; i++) {
			const ratio = (counts[i] / maxCount) * t;
			const h = Math.max(20, Math.round(maxBarH * ratio));
			const x = barAreaX + i * barSlotW + (barSlotW - barW) / 2;
			const y = baselineY - h;
			const isFav = i === favIdx;

			drawRoundedRect(ctx, x, y, barW, h, 22);
			ctx.fillStyle = isFav ? PALETTE.coral : 'rgba(244, 244, 245, 0.20)';
			ctx.fill();

			ctx.textAlign = 'center';
			ctx.fillStyle = isFav ? PALETTE.glow : PALETTE.inkMuted;
			ctx.font =
				'700 28px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(copy.weekdaysShort[i], x + barW / 2, baselineY + 56);
		}
		ctx.textAlign = 'left';
	} else if (slide.id === 'routines') {
		ctx.textAlign = 'left';
		ctx.fillStyle = PALETTE.coral;
		ctx.font = '700 28px "JetBrains Mono", monospace';
		ctx.fillText(copy.routinesEyebrow, padX, 340 + yOffset);

		ctx.fillStyle = PALETTE.ink;
		ctx.font = '900 184px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			formatInt(recap.routines.completions * t, locale),
			padX,
			552 + yOffset,
		);

		ctx.fillStyle = PALETTE.ink;
		ctx.font = '700 54px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(copy.routinesLabel, padX, 640 + yOffset);

		drawCard(ctx, padX, 760 + yOffset, contentW, 270, 36, true);
		ctx.fillStyle = PALETTE.glow;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.longestStreakLabel, padX + 42, 828 + yOffset);
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '900 108px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			`${formatInt(recap.routines.longest_streak_days * t, locale)} ${
				copy.daysUnit
			}`,
			padX + 42,
			966 + yOffset,
		);

		if (recap.routines.top_routine_title) {
			drawCard(ctx, padX, 1080 + yOffset, contentW, 260, 36, false);
			ctx.fillStyle = PALETTE.inkSubtle;
			ctx.font = '700 24px "JetBrains Mono", monospace';
			ctx.fillText(copy.topRoutineLabel, padX + 42, 1148 + yOffset);
			ctx.fillStyle = PALETTE.ink;
			ctx.font =
				'700 46px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			const lines = wrapLines(
				ctx,
				recap.routines.top_routine_title,
				contentW - 84,
				2,
			);
			lines.forEach((line, idx) => {
				ctx.fillText(line, padX + 42, 1228 + idx * 58 + yOffset);
			});
		}
	} else if (slide.id === 'top') {
		ctx.textAlign = 'left';
		ctx.fillStyle = PALETTE.coral;
		ctx.font = '700 28px "JetBrains Mono", monospace';
		ctx.fillText(copy.topEyebrow, padX, 340 + yOffset);

		let cursorY = 400 + yOffset;
		if (recap.top.workspace) {
			drawCard(ctx, padX, cursorY, contentW, 250, 36, true);
			ctx.fillStyle = PALETTE.glow;
			ctx.font = '700 24px "JetBrains Mono", monospace';
			ctx.fillText(copy.topWorkspaceLabel, padX + 38, cursorY + 62);
			ctx.fillStyle = PALETTE.ink;
			ctx.font =
				'800 58px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(
				truncateText(recap.top.workspace.name, 22),
				padX + 38,
				cursorY + 146,
			);
			ctx.fillStyle = PALETTE.inkMuted;
			ctx.font =
				'600 32px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(
				`${formatInt(recap.top.workspace.tasks_completed, locale)} ${
					copy.tasksUnit
				}`,
				padX + 38,
				cursorY + 206,
			);
			cursorY += 290;
		}

		const topCategories = recap.top.categories.slice(0, 5);
		const listH = Math.max(380, 120 + topCategories.length * 116);
		drawCard(ctx, padX, cursorY, contentW, listH, 36, false);
		ctx.fillStyle = PALETTE.inkSubtle;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.topProjectsLabel, padX + 38, cursorY + 62);

		const maxCat = Math.max(1, ...topCategories.map((c) => c.tasks_completed));
		topCategories.forEach((cat, idx) => {
			const rowY = cursorY + 130 + idx * 112;
			ctx.fillStyle = PALETTE.ink;
			ctx.font =
				'700 36px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(
				`${idx + 1}. ${truncateText(cat.name, 24)}`,
				padX + 38,
				rowY,
			);

			ctx.textAlign = 'right';
			ctx.fillStyle = PALETTE.glow;
			ctx.font = '700 32px "JetBrains Mono", monospace';
			ctx.fillText(
				formatInt(cat.tasks_completed, locale),
				padX + contentW - 38,
				rowY,
			);
			ctx.textAlign = 'left';

			const barTrackW = contentW - 76;
			drawRoundedRect(ctx, padX + 38, rowY + 22, barTrackW, 16, 8);
			ctx.fillStyle = PALETTE.track;
			ctx.fill();

			const barFillW = Math.max(
				18,
				barTrackW * (cat.tasks_completed / maxCat) * t,
			);
			drawRoundedRect(ctx, padX + 38, rowY + 22, barFillW, 16, 8);
			ctx.fillStyle = idx === 0 ? PALETTE.coral : PALETTE.glow;
			ctx.fill();
		});
	} else if (slide.id === 'heatmap') {
		ctx.textAlign = 'left';
		ctx.fillStyle = PALETTE.coral;
		ctx.font = '700 28px "JetBrains Mono", monospace';
		ctx.fillText(copy.heatmapEyebrow, padX, 330 + yOffset);

		ctx.fillStyle = PALETTE.ink;
		ctx.font = '900 84px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(copy.heatmapLabel(recap.year), padX, 444 + yOffset);

		const { firstHalf, secondHalf, cols } = buildCalendarHeatmapHalves(
			recap.year,
			recap.top.heatmap,
		);
		const rows = 7;

		const cardY = 510 + yOffset;
		const cardH = 690;
		drawCard(ctx, padX, cardY, contentW, cardH, 40, false);

		const cellGap = 7;
		const gridW = contentW - 76;
		const cellSize = Math.floor((gridW - cellGap * (cols - 1)) / cols);
		const startX = padX + 38;

		const drawHeatBlock = (
			cells: HeatmapCell[],
			blockTopY: number,
			label: string,
			waveOffset: number,
		) => {
			ctx.fillStyle = PALETTE.inkSubtle;
			ctx.font = '700 22px "JetBrains Mono", monospace';
			ctx.fillText(label, startX, blockTopY + 22);
			const gridTop = blockTopY + 44;

			for (let i = 0; i < cells.length; i++) {
				const col = Math.floor(i / rows);
				const row = i % rows;
				const cell = cells[i];
				const revealAt = waveOffset + (col / cols) * 0.45;
				const visible = t >= revealAt;
				ctx.fillStyle = visible ? cell.color : 'rgba(244, 244, 245, 0.06)';
				drawRoundedRect(
					ctx,
					startX + col * (cellSize + cellGap),
					gridTop + row * (cellSize + cellGap),
					cellSize,
					cellSize,
					6,
				);
				ctx.fill();
			}
		};

		drawHeatBlock(firstHalf, cardY + 38, copy.heatmapFirstHalf, 0);
		drawHeatBlock(secondHalf, cardY + 360, copy.heatmapSecondHalf, 0.35);

		const statY = cardY + cardH + 36;
		const halfW = (contentW - 28) / 2;
		drawCard(ctx, padX, statY, halfW, 250, 36, true);
		ctx.fillStyle = PALETTE.glow;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.activeDays, padX + 36, statY + 64);
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '900 92px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(
			formatInt(recap.active_days * t, locale),
			padX + 36,
			statY + 186,
		);

		const rightX = padX + halfW + 28;
		drawCard(ctx, rightX, statY, halfW, 250, 36, false);
		ctx.fillStyle = PALETTE.inkSubtle;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.busiestDay, rightX + 36, statY + 64);
		const dayLabel = recap.tasks.busiest_day
			? formatDateShort(recap.tasks.busiest_day.date, locale)
			: '—';
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '800 52px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(dayLabel, rightX + 36, statY + 148);
		if (recap.tasks.busiest_day) {
			ctx.fillStyle = PALETTE.coral;
			ctx.font =
				'700 32px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(
				`${formatInt(recap.tasks.busiest_day.count, locale)} ${copy.tasksUnit}`,
				rightX + 36,
				statY + 210,
			);
		}
	} else if (slide.id === 'finale') {
		drawManulSprite(
			ctx,
			RECAP_CANVAS_WIDTH / 2,
			236 + yOffset,
			196,
			options.manulSheet,
			options.manulFrame ?? 0,
		);

		ctx.textAlign = 'center';
		ctx.fillStyle = PALETTE.coral;
		ctx.font = '700 28px "JetBrains Mono", monospace';
		ctx.fillText(copy.finaleEyebrow, RECAP_CANVAS_WIDTH / 2, 466 + yOffset);

		const personaTitle =
			locale === 'ru'
				? recap.persona.title_ru || recap.persona.title_en
				: recap.persona.title_en || recap.persona.title_ru;
		const personaTagline =
			locale === 'ru'
				? recap.persona.tagline_ru || recap.persona.tagline_en
				: recap.persona.tagline_en || recap.persona.tagline_ru;

		ctx.fillStyle = PALETTE.ink;
		ctx.font = '900 78px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		const titleLines = wrapLines(ctx, personaTitle, contentW - 40, 2);
		titleLines.forEach((line, idx) => {
			ctx.fillText(line, RECAP_CANVAS_WIDTH / 2, 574 + idx * 88 + yOffset);
		});

		const tagStartY = 574 + titleLines.length * 88 + 18 + yOffset;
		ctx.fillStyle = PALETTE.inkMuted;
		ctx.font = '500 34px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		const tagLines = wrapLines(ctx, personaTagline, contentW - 80, 3);
		tagLines.forEach((line, idx) => {
			ctx.fillText(line, RECAP_CANVAS_WIDTH / 2, tagStartY + idx * 48);
		});

		// 4 hero stat pills (2x2)
		const pills: Array<{ label: string; value: string; accent?: boolean }> = [
			{
				label: copy.statTasks,
				value: formatInt(recap.tasks.completed, locale),
				accent: true,
			},
			recap.focus.total_seconds > 0
				? {
						label: copy.statFocus,
						value: `${formatDecimal(recap.focus.total_hours, locale)}${
							copy.focusHoursUnit
						}`,
					}
				: {
						label: copy.statActiveDays,
						value: formatInt(recap.active_days, locale),
					},
			{
				label: copy.statPeakHour,
				value: formatHour(recap.rhythm.peak_hour),
			},
			recap.routines.available
				? {
						label: copy.statStreak,
						value: `${formatInt(recap.routines.longest_streak_days, locale)} ${
							copy.daysUnit
						}`,
					}
				: {
						label: copy.statWorkspace,
						value: truncateText(recap.top.workspace?.name ?? 'TMGR', 12),
					},
		];

		const gridY = 1040 + yOffset;
		const pillW = (contentW - 28) / 2;
		const pillH = 240;
		pills.forEach((pill, idx) => {
			const col = idx % 2;
			const row = Math.floor(idx / 2);
			const x = padX + col * (pillW + 28);
			const y = gridY + row * (pillH + 28);
			drawCard(ctx, x, y, pillW, pillH, 36, pill.accent);

			ctx.textAlign = 'left';
			ctx.fillStyle = pill.accent ? PALETTE.glow : PALETTE.inkSubtle;
			ctx.font = '700 22px "JetBrains Mono", monospace';
			ctx.fillText(pill.label, x + 36, y + 66);

			ctx.fillStyle = PALETTE.ink;
			ctx.font =
				'800 62px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(pill.value, x + 36, y + 166);
		});
	}

	ctx.restore();
};

const isTouchDevice = (): boolean =>
	typeof navigator !== 'undefined' &&
	((navigator.maxTouchPoints ?? 0) > 0 ||
		/iPhone|iPad|iPod|Android/i.test(navigator.userAgent));

export const shareOrDownloadBlob = async (
	blob: Blob,
	filename: string,
	mimeType: string,
): Promise<'shared' | 'downloaded'> => {
	if (
		isTouchDevice() &&
		typeof navigator !== 'undefined' &&
		typeof navigator.share === 'function' &&
		typeof File !== 'undefined'
	) {
		const file = new File([blob], filename, { type: mimeType });
		if (
			typeof navigator.canShare !== 'function' ||
			navigator.canShare({ files: [file] })
		) {
			try {
				await navigator.share({ files: [file], title: filename });
				return 'shared';
			} catch (err: any) {
				if (err?.name === 'AbortError') return 'shared';
				if (err?.name === 'NotAllowedError') throw err;
			}
		}
	}

	const url = URL.createObjectURL(blob);
	try {
		const link = document.createElement('a');
		link.href = url;
		link.download = filename;
		link.rel = 'noopener';
		document.body.appendChild(link);
		link.click();
		document.body.removeChild(link);
		return 'downloaded';
	} finally {
		setTimeout(() => URL.revokeObjectURL(url), 10000);
	}
};

export const renderRecapSlideToPngBlob = async (
	recap: YearRecap,
	slide: RecapSlideDescriptor,
	locale: string = 'en',
): Promise<RecapExportResult> => {
	const canvas = document.createElement('canvas');
	canvas.width = RECAP_CANVAS_WIDTH;
	canvas.height = RECAP_CANVAS_HEIGHT;
	const ctx = canvas.getContext('2d');
	if (!ctx) throw new Error('Canvas 2D context is unavailable');

	const manulSheet = await loadManulSpriteSheet();
	renderRecapSlideToCanvas(ctx, recap, slide, 1, locale, {
		manulSheet,
		manulFrame: 0,
	});

	const blob = await new Promise<Blob>((resolve, reject) => {
		canvas.toBlob(
			(result) =>
				result ? resolve(result) : reject(new Error('Failed to encode PNG')),
			'image/png',
		);
	});

	return {
		blob,
		filename: `tmgr-recap-${recap.year}-slide-${slide.index + 1}.png`,
		mimeType: 'image/png',
	};
};

export const exportRecapSlidePng = async (
	recap: YearRecap,
	slide: RecapSlideDescriptor,
	locale: string = 'en',
): Promise<RecapExportResult> => {
	const result = await renderRecapSlideToPngBlob(recap, slide, locale);
	await shareOrDownloadBlob(result.blob, result.filename, result.mimeType);
	return result;
};

export const renderRecapVideoBlob = async (
	recap: YearRecap,
	locale: string = 'en',
	options: VideoExportOptions = {},
): Promise<RecapExportResult> => {
	const selection = pickSupportedVideoMimeType();
	if (!selection) {
		throw new Error('Video export is not supported in this browser');
	}

	const slides = buildRecapSlides(recap);
	const fps = options.fps ?? RECAP_VIDEO_FPS;
	const frameIntervalMs = 1000 / fps;
	const framesForSlides = slides.map((slide) => {
		const durationMs =
			options.slideDurationMs ?? getRecapSlideVideoDurationMs(slide.id, recap);
		return Math.max(1, Math.round((durationMs / 1000) * fps));
	});
	const totalFrames = framesForSlides.reduce((sum, n) => sum + n, 0);

	const canvas = document.createElement('canvas');
	canvas.width = RECAP_CANVAS_WIDTH;
	canvas.height = RECAP_CANVAS_HEIGHT;
	const ctx = canvas.getContext('2d');
	if (!ctx || typeof canvas.captureStream !== 'function') {
		throw new Error('Canvas captureStream is unavailable');
	}

	const manulSheet = await loadManulSpriteSheet();
	const canvasStream = canvas.captureStream(fps);
	let exportAudio = createRecapExportAudioStream({ muted: options.muted });

	let stream: MediaStream = canvasStream;
	let recorder: MediaRecorder;
	if (exportAudio) {
		const combined = new MediaStream([
			...canvasStream.getVideoTracks(),
			...exportAudio.stream.getAudioTracks(),
		]);
		try {
			recorder = new MediaRecorder(combined, {
				mimeType: selection.mimeType,
				videoBitsPerSecond: 6_000_000,
			});
			stream = combined;
		} catch {
			exportAudio.stop();
			exportAudio = null;
			recorder = new MediaRecorder(canvasStream, {
				mimeType: selection.mimeType,
				videoBitsPerSecond: 6_000_000,
			});
		}
	} else {
		recorder = new MediaRecorder(canvasStream, {
			mimeType: selection.mimeType,
			videoBitsPerSecond: 6_000_000,
		});
	}

	const chunks: BlobPart[] = [];
	recorder.ondataavailable = (event) => {
		if (event.data && event.data.size > 0) chunks.push(event.data);
	};

	const stopped = new Promise<void>((resolve, reject) => {
		recorder.onstop = () => resolve();
		recorder.onerror = (event: any) =>
			reject(event?.error ?? new Error('MediaRecorder error'));
	});

	recorder.start(250);
	options.onProgress?.(0);

	try {
		let globalFrameIdx = 0;
		for (let s = 0; s < slides.length; s++) {
			const slide = slides[s];
			const slideFrames = framesForSlides[s];
			for (let f = 0; f < slideFrames; f++) {
				if (options.signal?.aborted) {
					recorder.stop();
					throw new DOMException('Video export cancelled', 'AbortError');
				}
				const progress01 = slideFrames <= 1 ? 1 : f / (slideFrames - 1);
				renderRecapSlideToCanvas(ctx, recap, slide, progress01, locale, {
					manulSheet,
					manulFrame: Math.floor(globalFrameIdx / 2.4) % MANUL_FRAME_COUNT,
				});

				// Subtle fade-out transition on final 6 frames of each slide
				if (s < slides.length - 1 && f >= slideFrames - 6) {
					const fade = (f - (slideFrames - 6) + 1) / 6;
					ctx.save();
					ctx.fillStyle = `rgba(17, 17, 19, ${(fade * 0.85).toFixed(3)})`;
					ctx.fillRect(0, 0, RECAP_CANVAS_WIDTH, RECAP_CANVAS_HEIGHT);
					ctx.restore();
				}

				globalFrameIdx += 1;
				options.onProgress?.(
					Math.min(99, Math.round((globalFrameIdx / totalFrames) * 100)),
				);

				await new Promise<void>((resolve) =>
					setTimeout(resolve, frameIntervalMs),
				);
			}
		}

		recorder.stop();
		await stopped;
		options.onProgress?.(100);
	} finally {
		exportAudio?.stop();
		canvasStream.getTracks().forEach((track) => track.stop());
		stream.getTracks().forEach((track) => track.stop());
	}

	const blob = new Blob(chunks, { type: selection.mimeType });
	return {
		blob,
		filename: `tmgr-recap-${recap.year}.${selection.extension}`,
		mimeType: selection.mimeType,
	};
};
