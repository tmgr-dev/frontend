import { Channel, invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { TERMINAL_HEADER_ACTION_EVENT } from './titlebarHeader';
import type {
	ShellAttach,
	ShellCaps,
	ShellCreateArgs,
	ShellFrame,
	ShellMachine,
	ShellSession,
} from './types';

export const shellCaps = (machine?: string): Promise<ShellCaps> =>
	invoke<ShellCaps>('shell_caps', { machine });

export const shellMachines = (): Promise<ShellMachine[]> =>
	invoke<ShellMachine[]>('shell_machines');

export const shellList = (machine?: string): Promise<ShellSession[]> =>
	invoke<ShellSession[]>('shell_list', { machine });

export const shellCreate = (args: ShellCreateArgs): Promise<ShellSession> =>
	invoke<ShellSession>('shell_create', { ...args });

export const shellAttach = (
	machine: string | undefined,
	session: string,
	cols: number,
	rows: number,
	handler: (frame: ShellFrame) => void,
): Promise<ShellAttach> => {
	const onFrame = new Channel<ShellFrame>();
	onFrame.onmessage = handler;
	return invoke<ShellAttach>('shell_attach', {
		machine,
		session,
		cols,
		rows,
		onFrame,
	});
};

export const shellInput = (
	handle: string,
	data: string,
	binary?: boolean,
): Promise<void> =>
	invoke<void>(
		'shell_input',
		binary ? { handle, data, binary } : { handle, data },
	);

export const shellResize = (
	handle: string,
	cols: number,
	rows: number,
): Promise<void> => invoke<void>('shell_resize', { handle, cols, rows });

export const shellScroll = (handle: string, offset: number): Promise<void> =>
	invoke<void>('shell_scroll', { handle, offset });

export const shellAck = (handle: string, seq: number): Promise<void> =>
	invoke<void>('shell_ack', { handle, seq });

export const shellDetach = (handle: string): Promise<void> =>
	invoke<void>('shell_detach', { handle });

export const shellKill = (
	machine: string | undefined,
	session: string,
	force?: boolean,
): Promise<void> => invoke<void>('shell_kill', { machine, session, force });

export const shellOpenLink = (url: string): Promise<void> =>
	invoke<void>('shell_open_link', { url });

export const onTerminalHeaderAction = (
	handler: (payload: unknown) => void,
): Promise<UnlistenFn> =>
	listen(TERMINAL_HEADER_ACTION_EVENT, (event) => handler(event.payload));
