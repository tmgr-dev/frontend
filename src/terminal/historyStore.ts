import { fuzzyMatch } from './fuzzy';
import { redactSecrets } from './redact';

const STORAGE_KEY = 'tmgr.terminal.history.v1';
const MAX_ENTRIES = 500;
const MAX_CMD_LEN = 1024;

export interface HistoryEntry {
	command: string;
	cwd: string;
	exitCode: number | null;
	lastUsedMs: number;
	durationMs: number | null;
	count: number;
}

export interface HistorySearchResult {
	entry: HistoryEntry;
	score: number;
	indices: number[];
}

const UNSAFE_CTRL =
	/[\u0000-\u001f\u007f-\u009f\u00ad\u034f\u061c\u180b-\u180f\u200b-\u200f\u2028-\u202e\u2060-\u206f\u2800\u3164\ufe00-\ufe0f\ufeff\ufff9-\ufffb\u115f\u1160\uffa0\u{e0000}-\u{e007f}]/u;

export const isSafeHistoryCommand = (command: unknown): command is string => {
	if (typeof command !== 'string') return false;
	if (UNSAFE_CTRL.test(command)) return false;
	const trimmed = command.trim();
	return trimmed.length > 0 && trimmed.length <= MAX_CMD_LEN;
};

const isSecretCommand = (command: string): boolean => {
	// Leading whitespace is the standard shell opt-out for history
	if (/^\s/.test(command)) return true;
	return redactSecrets(command).redactedCount > 0;
};

const normalizeCwd = (cwd: string | undefined): string =>
	(cwd ?? '').trim().replace(/\/+$/, '') || '';

const sanitizeEntry = (raw: unknown): HistoryEntry | null => {
	if (!raw || typeof raw !== 'object') return null;
	const r = raw as Record<string, unknown>;
	if (typeof r.command !== 'string') return null;
	if (/^\s/.test(r.command)) return null;
	const command = r.command.trim();
	if (!isSafeHistoryCommand(command)) return null;
	if (isSecretCommand(command)) return null;
	return {
		command,
		cwd: typeof r.cwd === 'string' ? normalizeCwd(r.cwd) : '',
		exitCode: typeof r.exitCode === 'number' ? r.exitCode : null,
		lastUsedMs: typeof r.lastUsedMs === 'number' ? r.lastUsedMs : Date.now(),
		durationMs: typeof r.durationMs === 'number' ? r.durationMs : null,
		count: typeof r.count === 'number' && r.count > 0 ? r.count : 1,
	};
};

export interface HistoryStore {
	record(input: {
		command: string;
		cwd?: string;
		exitCode?: number | null;
		timestampMs?: number;
		durationMs?: number | null;
	}): void;
	all(): HistoryEntry[];
	search(
		query: string,
		options?: { cwd?: string; cwdOnly?: boolean; limit?: number },
	): HistorySearchResult[];
	prefixMatches(
		prefix: string,
		options?: { cwd?: string; limit?: number },
	): HistoryEntry[];
	clear(): void;
}

export const createHistoryStore = (deps?: {
	load?: () => string | null;
	save?: (json: string) => void;
}): HistoryStore => {
	const loadRaw =
		deps?.load ??
		(() => {
			try {
				return globalThis.localStorage?.getItem(STORAGE_KEY) ?? null;
			} catch {
				return null;
			}
		});
	const saveRaw =
		deps?.save ??
		((json: string) => {
			try {
				globalThis.localStorage?.setItem(STORAGE_KEY, json);
			} catch {}
		});

	let entries: HistoryEntry[] = [];

	const hydrate = () => {
		const raw = loadRaw();
		if (!raw) return;
		try {
			const parsed = JSON.parse(raw);
			if (!Array.isArray(parsed)) return;
			entries = parsed
				.map(sanitizeEntry)
				.filter((e): e is HistoryEntry => e !== null)
				.slice(0, MAX_ENTRIES);
		} catch {
			entries = [];
		}
	};

	const persist = () => {
		saveRaw(JSON.stringify(entries));
	};

	hydrate();

	return {
		record(input) {
			if (!input.command || /^\s/.test(input.command)) return;
			const command = input.command.trim();
			if (!isSafeHistoryCommand(command)) return;
			if (isSecretCommand(command)) return;
			const cwd = normalizeCwd(input.cwd);
			const now = input.timestampMs ?? Date.now();
			const existingIdx = entries.findIndex(
				(e) => e.command === command && e.cwd === cwd,
			);
			if (existingIdx !== -1) {
				const prev = entries[existingIdx];
				entries.splice(existingIdx, 1);
				entries.unshift({
					command,
					cwd,
					exitCode:
						input.exitCode !== undefined ? input.exitCode : prev.exitCode,
					lastUsedMs: Math.max(now, prev.lastUsedMs),
					durationMs:
						input.durationMs !== undefined ? input.durationMs : prev.durationMs,
					count: prev.count + 1,
				});
			} else {
				entries.unshift({
					command,
					cwd,
					exitCode: input.exitCode ?? null,
					lastUsedMs: now,
					durationMs: input.durationMs ?? null,
					count: 1,
				});
				if (entries.length > MAX_ENTRIES) {
					entries = entries.slice(0, MAX_ENTRIES);
				}
			}
			persist();
		},

		all() {
			return [...entries];
		},

		search(query, options = {}) {
			const cwd = normalizeCwd(options.cwd);
			const cwdOnly = options.cwdOnly === true;
			const limit = options.limit ?? 50;
			const q = query.trim();

			const seenCommands = new Map<string, HistorySearchResult>();
			const now = Date.now();

			for (const entry of entries) {
				if (cwdOnly && cwd && entry.cwd !== cwd) continue;

				const match = q
					? fuzzyMatch(q, entry.command)
					: { score: 50, indices: [] };
				if (!match) continue;

				// Boost recency, same-cwd relevance, frequency, and successful exit
				const ageHours = Math.max(0, (now - entry.lastUsedMs) / 3_600_000);
				const recencyBoost = Math.max(0, 30 - Math.floor(ageHours / 4));
				const cwdBoost = cwd && entry.cwd === cwd ? 25 : 0;
				const freqBoost = Math.min(15, (entry.count - 1) * 3);
				const exitBoost = entry.exitCode === 0 ? 5 : 0;
				const totalScore =
					match.score + recencyBoost + cwdBoost + freqBoost + exitBoost;

				const prev = seenCommands.get(entry.command);
				if (!prev || totalScore > prev.score) {
					seenCommands.set(entry.command, {
						entry,
						score: totalScore,
						indices: match.indices,
					});
				}
			}

			return Array.from(seenCommands.values())
				.sort(
					(a, b) =>
						b.score - a.score || b.entry.lastUsedMs - a.entry.lastUsedMs,
				)
				.slice(0, limit);
		},

		prefixMatches(prefix, options = {}) {
			const p = prefix;
			if (!p || /^\s/.test(p)) return [];
			const cwd = normalizeCwd(options.cwd);
			const limit = options.limit ?? 4;
			const lower = p.toLowerCase();

			const matches: { entry: HistoryEntry; score: number }[] = [];
			const seen = new Set<string>();

			for (const entry of entries) {
				if (entry.command.length <= p.length) continue;
				if (!entry.command.toLowerCase().startsWith(lower)) continue;
				if (seen.has(entry.command)) continue;
				seen.add(entry.command);
				const cwdBoost = cwd && entry.cwd === cwd ? 100 : 0;
				const freqBoost = Math.min(20, entry.count * 2);
				matches.push({ entry, score: cwdBoost + freqBoost });
			}

			return matches
				.sort(
					(a, b) =>
						b.score - a.score || b.entry.lastUsedMs - a.entry.lastUsedMs,
				)
				.slice(0, limit)
				.map((m) => m.entry);
		},

		clear() {
			entries = [];
			persist();
		},
	};
};

let sharedStore: HistoryStore | null = null;

export const getSharedHistoryStore = (): HistoryStore => {
	if (!sharedStore) sharedStore = createHistoryStore();
	return sharedStore;
};
