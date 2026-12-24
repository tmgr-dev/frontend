import { invoke } from '@tauri-apps/api/core';

export type StatsPeriod = 'today' | '7d' | '30d' | 'all';

export interface AppBreakdown {
	app: string;
	words: number;
	sessions: number;
}

export interface ModelBreakdown {
	model: string;
	words: number;
	sessions: number;
	avgInferMs: number;
}

export interface RecentDictation {
	id: number;
	ts: number;
	targetApp: string | null;
	model: string | null;
	wordCount: number;
	durationMs: number;
	textPreview: string;
}

export interface DictationStats {
	period: StatsPeriod;
	totalWords: number;
	totalSessions: number;
	totalDurationMs: number;
	avgWpm: number;
	timeSavedMs: number;
	streakDays: number;
	topApps: AppBreakdown[];
	byModel: ModelBreakdown[];
	recent: RecentDictation[];
}

export const STATS_PERIODS: readonly StatsPeriod[] = [
	'today',
	'7d',
	'30d',
	'all',
];

export const fetchSystemVoiceStats = (
	period: StatsPeriod,
): Promise<DictationStats> =>
	invoke<DictationStats>('system_voice_stats', { period });

export const clearSystemVoiceHistory = (): Promise<void> =>
	invoke<void>('system_voice_history_clear');

export const formatTimeSaved = (ms: number): string => {
	const totalSec = Math.max(0, Math.round(ms / 1000));
	if (totalSec < 60) return `${totalSec}s`;
	const totalMin = Math.floor(totalSec / 60);
	if (totalMin < 60) return `${totalMin}m`;
	const hours = Math.floor(totalMin / 60);
	const mins = totalMin % 60;
	return mins > 0 ? `${hours}h ${mins}m` : `${hours}h`;
};

export const formatLatencyMs = (ms: number): string => {
	if (ms < 1000) return `${Math.max(0, Math.round(ms))} ms`;
	return `${(ms / 1000).toFixed(1)} s`;
};

export const formatEventTime = (ts: number): string => {
	try {
		return new Date(ts).toLocaleTimeString([], {
			hour: '2-digit',
			minute: '2-digit',
		});
	} catch {
		return '';
	}
};
