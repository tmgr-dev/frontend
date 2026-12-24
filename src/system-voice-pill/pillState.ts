export type PillPhase =
	'hidden' | 'listening' | 'transcribing' | 'done' | 'error';

export interface PillPayload {
	phase: PillPhase;
	locale: string;
	message?: string | null;
}

export const PILL_EVENT = 'system-voice://pill';
export const LEVEL_EVENT = 'system-voice://level';

const BAR_WEIGHTS = [0.55, 0.9, 1.0, 0.85, 0.5];
const MIN_BAR_PX = 4;
const MAX_BAR_PX = 20;

export const isRussianLocale = (locale: string): boolean =>
	locale.trim().toLowerCase().startsWith('ru');

export const pillLabel = (
	phase: PillPhase,
	locale: string,
	message?: string | null,
): string => {
	const ru = isRussianLocale(locale);
	switch (phase) {
		case 'listening': {
			const trimmed = message?.trim();
			if (trimmed) return trimmed;
			return ru ? 'Слушаю…' : 'Listening…';
		}
		case 'transcribing':
			return ru ? 'Расшифровываю…' : 'Transcribing…';
		case 'done': {
			const trimmed = message?.trim();
			if (trimmed) return trimmed;
			return ru ? 'Вставлено' : 'Inserted';
		}
		case 'error': {
			const trimmed = message?.trim();
			if (trimmed) return trimmed;
			return ru ? 'Отменено' : 'Cancelled';
		}
		case 'hidden':
		default:
			return '';
	}
};

export const levelBarHeights = (level: number, tick: number): number[] => {
	const clamped = Number.isFinite(level) ? Math.max(0, Math.min(1, level)) : 0;
	return BAR_WEIGHTS.map((weight, idx) => {
		const wave = 0.75 + 0.25 * Math.sin(tick * 0.45 + idx * 1.1);
		const height =
			MIN_BAR_PX + (MAX_BAR_PX - MIN_BAR_PX) * clamped * weight * wave;
		return Math.round(Math.max(MIN_BAR_PX, Math.min(MAX_BAR_PX, height)));
	});
};
