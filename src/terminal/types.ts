import type { RunnerState, TermFrame } from '@/runner/api';

export interface ShellCaps {
	shell: boolean;
	programStatus: boolean;
	remoteAllowed?: boolean;
	reason?: string;
}

export type ProgramStateName =
	| 'idle'
	| 'working'
	| 'done'
	| 'blocked'
	| 'error'
	| 'unknown';

export interface ProgramRecord {
	id?: string;
	state: ProgramStateName;
	kind?: 'permission' | 'question' | 'auth' | 'unknown';
	progress?: number;
	app?: string;
	title?: string;
	msg?: string;
	updatedMs: number;
}

export interface ShellCommand {
	command: string;
	cwd: string;
	exit?: number;
	startedMs: number;
	durationMs?: number;
	output?: string;
	outputTruncated?: boolean;
	interactive?: boolean;
}

export interface ShellSuggest {
	line: string;
	completion: string;
	source: 'history' | 'path' | 'git' | 'npm' | 'make';
	row: number;
	col: number;
}

export interface ShellStateView {
	integration: boolean;
	atPrompt: boolean;
	cwd?: string;
	inputLine?: string;
	running?: ShellCommand;
	last?: ShellCommand;
	suggest?: ShellSuggest;
	nativeSuggest?: boolean;
}

export interface ShellMachine {
	id: string;
	name: string;
	local: boolean;
	enabled: boolean;
	reason?: string;
	command?: string | null;
}

export interface ShellSession {
	id: string;
	machine?: string;
	name: string;
	cwd: string;
	state: RunnerState;
	createdMs: number;
	program: ProgramRecord[];
	shell: ShellStateView | null;
}

export interface ShellAttach {
	handle: string;
	session: ShellSession;
}

export type ShellFrame =
	| TermFrame
	| { type: 'program'; records: ProgramRecord[] }
	| { type: 'shell'; state: ShellStateView };

export interface ShellCreateArgs {
	machine?: string;
	cwd: string;
	command?: string;
	name?: string;
	cols: number;
	rows: number;
	pin?: string;
}
