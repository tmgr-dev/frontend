import type { ShellSession } from './types';

export interface MachineEntry {
	id: string;
	name: string;
	enabled: boolean;
}

export type SwitcherItem =
	| {
			kind: 'session';
			id: string;
			machine?: string;
			label: string;
			detail: string;
	  }
	| { kind: 'machine'; id: string; label: string; detail: string };

export const cwdTail = (cwd: string): string => {
	const parts = cwd.split('/').filter(Boolean);
	if (parts.length === 0) return cwd || '/';
	return parts.slice(-2).join('/');
};

export const fuzzyScore = (query: string, text: string): number | null => {
	const q = query.trim().toLowerCase();
	if (q.length === 0) return 0;
	const hay = text.toLowerCase();
	const at = hay.indexOf(q);
	if (at === 0) return 300 - Math.min(hay.length, 100);
	if (at > 0) return 200 - Math.min(at, 100);
	let pos = -1;
	let gaps = 0;
	for (const ch of q) {
		const next = hay.indexOf(ch, pos + 1);
		if (next === -1) return null;
		if (pos !== -1) gaps += next - pos - 1;
		pos = next;
	}
	return 100 - Math.min(gaps, 99);
};

export const buildItems = (
	sessions: ShellSession[],
	machines: MachineEntry[],
): SwitcherItem[] => [
	...sessions.map((s): SwitcherItem => {
		const remote = machines.find((m) => m.id === s.machine && m.id !== 'local');
		return {
			kind: 'session',
			id: s.id,
			machine: s.machine,
			label: s.name,
			detail: remote ? `${remote.name}: ${s.cwd}` : s.cwd,
		};
	}),
	...machines
		.filter((m) => m.enabled)
		.map((m): SwitcherItem => ({
			kind: 'machine',
			id: m.id,
			label: `New terminal on ${m.name}`,
			detail: '',
		})),
];

export const filterItems = (
	items: SwitcherItem[],
	query: string,
): SwitcherItem[] => {
	const scored = items.flatMap((item, index) => {
		const byLabel = fuzzyScore(query, item.label);
		const byDetail =
			item.detail && query.trim() ? fuzzyScore(query, item.detail) : null;
		const score = Math.max(
			byLabel ?? -1,
			byDetail === null ? -1 : byDetail / 2,
		);
		return score < 0 ? [] : [{ item, score, index }];
	});
	return scored
		.sort((x, y) => y.score - x.score || x.index - y.index)
		.map((entry) => entry.item);
};
