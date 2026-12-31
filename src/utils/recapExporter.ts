import type { RecapRhythmArchetype, YearRecap } from '@/actions/tmgr/recap';

export const RECAP_CANVAS_WIDTH = 1080;
export const RECAP_CANVAS_HEIGHT = 1920;
export const RECAP_VIDEO_FPS = 30;
export const RECAP_SLIDE_VIDEO_DURATION_MS = 3200;

export const RECAP_SUPPORTED_MIME_TYPES = [
	'video/mp4;codecs=avc1',
	'video/mp4',
	'video/webm;codecs=vp9',
	'video/webm',
] as const;

export type RecapLocale = 'en' | 'ru';

export type RecapSlideId =
	'intro' | 'tasks' | 'focus' | 'rhythm' | 'routines' | 'top' | 'finale';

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
}

export const resolveRecapLocale = (locale?: string | null): RecapLocale =>
	typeof locale === 'string' && locale.toLowerCase().startsWith('ru')
		? 'ru'
		: 'en';

export const buildRecapSlides = (recap: YearRecap): RecapSlideDescriptor[] => {
	const ids: RecapSlideId[] = ['intro', 'tasks'];
	if (recap.focus.total_seconds > 0) {
		ids.push('focus');
	}
	ids.push('rhythm');
	if (recap.routines.available) {
		ids.push('routines');
	}
	ids.push('top', 'finale');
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
		favoriteDayLabel: string;
		routinesEyebrow: string;
		routinesLabel: string;
		longestStreakLabel: string;
		daysUnit: string;
		topRoutineLabel: string;
		topEyebrow: string;
		topWorkspaceLabel: string;
		topProjectsLabel: string;
		heatmapLabel: (year: number) => string;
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
		favoriteDayLabel: 'STRONGEST DAY',
		routinesEyebrow: 'CONSISTENCY',
		routinesLabel: 'routine completions',
		longestStreakLabel: 'LONGEST STREAK',
		daysUnit: 'days',
		topRoutineLabel: 'TOP ROUTINE',
		topEyebrow: 'HIGHLIGHTS',
		topWorkspaceLabel: 'TOP WORKSPACE',
		topProjectsLabel: 'TOP PROJECTS',
		heatmapLabel: (year) => `${year} ACTIVITY`,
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
		favoriteDayLabel: 'СИЛЬНЫЙ ДЕНЬ',
		routinesEyebrow: 'СТАБИЛЬНОСТЬ',
		routinesLabel: 'выполнений рутин',
		longestStreakLabel: 'ЛУЧШАЯ СЕРИЯ',
		daysUnit: 'дн.',
		topRoutineLabel: 'ГЛАВНАЯ РУТИНА',
		topEyebrow: 'ГЛАВНОЕ ЗА ГОД',
		topWorkspaceLabel: 'ТОП ПРОСТРАНСТВО',
		topProjectsLabel: 'ТОП ПРОЕКТЫ',
		heatmapLabel: (year) => `АКТИВНОСТЬ ${year}`,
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
): void => {
	const locale = resolveRecapLocale(localeInput);
	const copy = COPY[locale];
	const t = easeOutCubic(clamp01(progress01 * 1.4));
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
			340 + yOffset,
			280,
			280,
			64,
			true,
		);
		drawPixelManul(ctx, RECAP_CANVAS_WIDTH / 2, 396 + yOffset, 14);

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
				`${formatInt(recap.tasks.busiest_month.count, locale)} ${copy.tasksUnit}`,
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
			`${formatDecimal(recap.focus.total_hours * t, locale)}${copy.focusHoursUnit}`,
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
			`${formatInt(recap.focus.avg_session_minutes * t, locale)} ${copy.minutesUnit}`,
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

		const halfW = (contentW - 28) / 2;
		const metaY = 530 + yOffset;
		drawCard(ctx, padX, metaY, halfW, 200, 32, true);
		ctx.fillStyle = PALETTE.glow;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.peakHourLabel, padX + 34, metaY + 58);
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '800 68px "JetBrains Mono", monospace';
		ctx.fillText(formatHour(recap.rhythm.peak_hour), padX + 34, metaY + 150);

		const rightX = padX + halfW + 28;
		drawCard(ctx, rightX, metaY, halfW, 200, 32, false);
		ctx.fillStyle = PALETTE.inkSubtle;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.favoriteDayLabel, rightX + 34, metaY + 58);
		const favIdx = Math.max(0, Math.min(6, recap.rhythm.favorite_weekday - 1));
		ctx.fillStyle = PALETTE.ink;
		ctx.font = '800 50px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
		ctx.fillText(copy.weekdaysFull[favIdx], rightX + 34, metaY + 146);

		// 7-day vertical bar chart
		const chartY = 800 + yOffset;
		const chartH = 660;
		drawCard(ctx, padX, chartY, contentW, chartH, 40, false);

		const counts = Array.from(
			{ length: 7 },
			(_, i) => recap.rhythm.weekday_counts[i] ?? 0,
		);
		const maxCount = Math.max(1, ...counts);
		const barAreaX = padX + 54;
		const barAreaW = contentW - 108;
		const barSlotW = barAreaW / 7;
		const barW = 72;
		const maxBarH = 420;
		const baselineY = chartY + chartH - 110;

		for (let i = 0; i < 7; i++) {
			const ratio = (counts[i] / maxCount) * t;
			const h = Math.max(18, Math.round(maxBarH * ratio));
			const x = barAreaX + i * barSlotW + (barSlotW - barW) / 2;
			const y = baselineY - h;
			const isFav = i === favIdx;

			drawRoundedRect(ctx, x, y, barW, h, 20);
			ctx.fillStyle = isFav ? PALETTE.coral : 'rgba(244, 244, 245, 0.20)';
			ctx.fill();

			ctx.textAlign = 'center';
			ctx.fillStyle = isFav ? PALETTE.glow : PALETTE.inkMuted;
			ctx.font =
				'700 28px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(copy.weekdaysShort[i], x + barW / 2, baselineY + 52);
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
			`${formatInt(recap.routines.longest_streak_days * t, locale)} ${copy.daysUnit}`,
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
		ctx.fillText(copy.topEyebrow, padX, 320 + yOffset);

		let cursorY = 368 + yOffset;
		if (recap.top.workspace) {
			drawCard(ctx, padX, cursorY, contentW, 220, 36, true);
			ctx.fillStyle = PALETTE.glow;
			ctx.font = '700 24px "JetBrains Mono", monospace';
			ctx.fillText(copy.topWorkspaceLabel, padX + 38, cursorY + 58);
			ctx.fillStyle = PALETTE.ink;
			ctx.font =
				'800 54px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(
				truncateText(recap.top.workspace.name, 22),
				padX + 38,
				cursorY + 132,
			);
			ctx.fillStyle = PALETTE.inkMuted;
			ctx.font =
				'600 30px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(
				`${formatInt(recap.top.workspace.tasks_completed, locale)} ${copy.tasksUnit}`,
				padX + 38,
				cursorY + 186,
			);
			cursorY += 256;
		}

		const topCategories = recap.top.categories.slice(0, 3);
		drawCard(ctx, padX, cursorY, contentW, 410, 36, false);
		ctx.fillStyle = PALETTE.inkSubtle;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.topProjectsLabel, padX + 38, cursorY + 58);

		const maxCat = Math.max(1, ...topCategories.map((c) => c.tasks_completed));
		topCategories.forEach((cat, idx) => {
			const rowY = cursorY + 114 + idx * 96;
			ctx.fillStyle = PALETTE.ink;
			ctx.font =
				'700 34px Inter, -apple-system, BlinkMacSystemFont, sans-serif';
			ctx.fillText(
				`${idx + 1}. ${truncateText(cat.name, 24)}`,
				padX + 38,
				rowY,
			);

			ctx.textAlign = 'right';
			ctx.fillStyle = PALETTE.glow;
			ctx.font = '700 30px "JetBrains Mono", monospace';
			ctx.fillText(
				formatInt(cat.tasks_completed, locale),
				padX + contentW - 38,
				rowY,
			);
			ctx.textAlign = 'left';

			const barTrackW = contentW - 76;
			drawRoundedRect(ctx, padX + 38, rowY + 18, barTrackW, 14, 7);
			ctx.fillStyle = PALETTE.track;
			ctx.fill();

			const barFillW = Math.max(
				16,
				barTrackW * (cat.tasks_completed / maxCat) * t,
			);
			drawRoundedRect(ctx, padX + 38, rowY + 18, barFillW, 14, 7);
			ctx.fillStyle = idx === 0 ? PALETTE.coral : PALETTE.glow;
			ctx.fill();
		});
		cursorY += 446;

		// Mini-heatmap grid (26 columns x 7 rows = last 182 days or year sample)
		drawCard(ctx, padX, cursorY, contentW, 350, 36, false);
		ctx.fillStyle = PALETTE.inkSubtle;
		ctx.font = '700 24px "JetBrains Mono", monospace';
		ctx.fillText(copy.heatmapLabel(recap.year), padX + 38, cursorY + 58);

		const cols = 26;
		const rows = 7;
		const totalCells = cols * rows;
		const heatmap = recap.top.heatmap;
		const recent =
			heatmap.length > totalCells
				? heatmap.slice(heatmap.length - totalCells)
				: heatmap;
		const maxHeat = Math.max(1, ...recent.map((d) => d.count));
		const cellGap = 6;
		const gridW = contentW - 76;
		const cellSize = Math.floor((gridW - cellGap * (cols - 1)) / cols);
		const startX = padX + 38;
		const startY = cursorY + 92;

		for (let i = 0; i < totalCells; i++) {
			const col = Math.floor(i / rows);
			const row = i % rows;
			const count = recent[i]?.count ?? 0;
			const intensity = count === 0 ? 0 : Math.min(1, count / maxHeat);
			ctx.fillStyle =
				intensity === 0
					? 'rgba(244, 244, 245, 0.07)'
					: intensity < 0.35
						? 'rgba(247, 94, 84, 0.35)'
						: intensity < 0.7
							? 'rgba(247, 94, 84, 0.70)'
							: PALETTE.coral;
			drawRoundedRect(
				ctx,
				startX + col * (cellSize + cellGap),
				startY + row * (cellSize + cellGap),
				cellSize,
				cellSize,
				6,
			);
			ctx.fill();
		}
	} else if (slide.id === 'finale') {
		drawPixelManul(ctx, RECAP_CANVAS_WIDTH / 2, 270 + yOffset, 10);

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
						value: `${formatDecimal(recap.focus.total_hours, locale)}${copy.focusHoursUnit}`,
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
						value: `${formatInt(recap.routines.longest_streak_days, locale)} ${copy.daysUnit}`,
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

	renderRecapSlideToCanvas(ctx, recap, slide, 1, locale);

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
	const slideDurationMs =
		options.slideDurationMs ?? RECAP_SLIDE_VIDEO_DURATION_MS;
	const frameIntervalMs = 1000 / fps;
	const framesPerSlide = Math.max(
		1,
		Math.round((slideDurationMs / 1000) * fps),
	);
	const totalFrames = slides.length * framesPerSlide;

	const canvas = document.createElement('canvas');
	canvas.width = RECAP_CANVAS_WIDTH;
	canvas.height = RECAP_CANVAS_HEIGHT;
	const ctx = canvas.getContext('2d');
	if (!ctx || typeof canvas.captureStream !== 'function') {
		throw new Error('Canvas captureStream is unavailable');
	}

	const stream = canvas.captureStream(fps);
	const recorder = new MediaRecorder(stream, {
		mimeType: selection.mimeType,
		videoBitsPerSecond: 6_000_000,
	});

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
		for (let s = 0; s < slides.length; s++) {
			const slide = slides[s];
			for (let f = 0; f < framesPerSlide; f++) {
				if (options.signal?.aborted) {
					recorder.stop();
					stream.getTracks().forEach((track) => track.stop());
					throw new DOMException('Video export cancelled', 'AbortError');
				}
				const progress01 = framesPerSlide <= 1 ? 1 : f / (framesPerSlide - 1);
				renderRecapSlideToCanvas(ctx, recap, slide, progress01, locale);

				// Subtle fade-out transition on final 6 frames of each slide
				if (s < slides.length - 1 && f >= framesPerSlide - 6) {
					const fade = (f - (framesPerSlide - 6) + 1) / 6;
					ctx.save();
					ctx.fillStyle = `rgba(17, 17, 19, ${(fade * 0.85).toFixed(3)})`;
					ctx.fillRect(0, 0, RECAP_CANVAS_WIDTH, RECAP_CANVAS_HEIGHT);
					ctx.restore();
				}

				const rendered = s * framesPerSlide + f + 1;
				options.onProgress?.(
					Math.min(99, Math.round((rendered / totalFrames) * 100)),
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
		stream.getTracks().forEach((track) => track.stop());
	}

	const blob = new Blob(chunks, { type: selection.mimeType });
	return {
		blob,
		filename: `tmgr-recap-${recap.year}.${selection.extension}`,
		mimeType: selection.mimeType,
	};
};
