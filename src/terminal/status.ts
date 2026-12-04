import type { ProgramRecord, ProgramStateName, ShellSession } from './types';

export type StatusDot =
	'running' | 'waiting' | 'done' | 'error' | 'exited' | 'none';

const PRIORITY: ProgramStateName[] = [
	'blocked',
	'working',
	'error',
	'done',
	'idle',
];

export const rollupProgram = (
	records: ProgramRecord[],
): ProgramStateName | null =>
	PRIORITY.find((state) => records.some((r) => r.state === state)) ?? null;

const DOT: Partial<Record<ProgramStateName, StatusDot>> = {
	blocked: 'waiting',
	idle: 'waiting',
	working: 'running',
	done: 'done',
	error: 'error',
};

export const dotForRecords = (records: ProgramRecord[]): StatusDot => {
	const top = rollupProgram(records);
	return (top && DOT[top]) || 'none';
};

const isExited = (session: ShellSession): boolean =>
	session.state.kind === 'exited';

export const sessionDot = (session: ShellSession): StatusDot =>
	isExited(session) ? 'exited' : dotForRecords(session.program);

export const tabDot = (sessions: ShellSession[]): StatusDot => {
	if (sessions.length === 0) return 'none';
	const live = sessions.filter((s) => !isExited(s));
	if (live.length === 0) return 'exited';
	return dotForRecords(live.flatMap((s) => s.program));
};
