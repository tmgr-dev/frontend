import $axios from '@/plugins/axios';

export type RecapRhythmArchetype =
	'early_bird' | 'day_sprinter' | 'evening_finisher' | 'night_owl';

export interface RecapCategoryStat {
	id: number;
	name: string;
	tasks_completed: number;
}

export interface RecapHeatmapDay {
	date: string;
	count: number;
}

export interface YearRecap {
	year: number;
	timezone: string;
	available: boolean;
	user: { id: number; name: string };
	active_days: number;
	tasks: {
		completed: number;
		created: number;
		busiest_month: { month: number; count: number } | null;
		busiest_day: { date: string; count: number } | null;
	};
	focus: {
		total_seconds: number;
		total_hours: number;
		session_count: number;
		avg_session_minutes: number;
		work_weeks_equivalent: number;
	};
	rhythm: {
		archetype: RecapRhythmArchetype;
		peak_hour: number;
		favorite_weekday: number;
		weekday_counts: number[];
		hour_buckets: number[];
	};
	routines: {
		available: boolean;
		completions: number;
		longest_streak_days: number;
		top_routine_title: string | null;
	};
	top: {
		workspace: { id: number; name: string; tasks_completed: number } | null;
		categories: RecapCategoryStat[];
		heatmap: RecapHeatmapDay[];
	};
	persona: {
		code: string;
		title_en: string;
		title_ru: string;
		tagline_en: string;
		tagline_ru: string;
	};
}

export const DEFAULT_RECAP_YEAR = 2026;

export const getDefaultRecapTimezone = (): string => {
	try {
		return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
	} catch {
		return 'UTC';
	}
};

export const getYearRecap = async (
	year: number = DEFAULT_RECAP_YEAR,
	tz: string = getDefaultRecapTimezone(),
): Promise<YearRecap | null> => {
	try {
		const response = await $axios.get(`/recap/${year}`, { params: { tz } });
		const payload = response?.data?.data ?? response?.data;
		if (
			!payload ||
			typeof payload !== 'object' ||
			typeof payload.available !== 'boolean'
		) {
			return null;
		}
		return payload as YearRecap;
	} catch {
		return null;
	}
};

export const recapDismissStorageKey = (year: number): string =>
	`tmgr:recap:dismissed:${year}`;

export const isRecapBannerDismissed = (year: number): boolean => {
	try {
		if (typeof localStorage === 'undefined') return false;
		return localStorage.getItem(recapDismissStorageKey(year)) === '1';
	} catch {
		return false;
	}
};

export const dismissRecapBanner = (year: number): void => {
	try {
		if (typeof localStorage === 'undefined') return;
		localStorage.setItem(recapDismissStorageKey(year), '1');
	} catch {
		// ignore storage errors in private mode
	}
};

export const recapSeenStorageKey = (year: number): string =>
	`tmgr:recap:seen:${year}`;

export const isRecapSeen = (year: number): boolean => {
	try {
		if (typeof localStorage === 'undefined') return false;
		return localStorage.getItem(recapSeenStorageKey(year)) === '1';
	} catch {
		return false;
	}
};

export const markRecapSeen = (year: number): void => {
	try {
		if (typeof localStorage === 'undefined') return;
		localStorage.setItem(recapSeenStorageKey(year), '1');
	} catch {
		// ignore storage errors in private mode
	}
};
