import type { ShellCreateArgs, ShellMachine, ShellSession } from './types';

export const LOCAL_ID = 'local';

export const LOCAL_MACHINE: ShellMachine = {
	id: LOCAL_ID,
	name: 'This Mac',
	local: true,
	enabled: true,
};

export const loadMachines = async (
	fetch: () => Promise<ShellMachine[]>,
): Promise<ShellMachine[]> => {
	try {
		const list = await fetch();
		return list.some((m) => m.local) ? list : [LOCAL_MACHINE, ...list];
	} catch {
		return [LOCAL_MACHINE];
	}
};

export const REMOTE_LIST_MIN_MS = 30000;

export interface ListGuard {
	begin: (id: string, throttled: boolean) => number | null;
	isLatest: (id: string, token: number) => boolean;
	end: (id: string) => void;
}

export const createListGuard = (
	minMs: number = REMOTE_LIST_MIN_MS,
	now: () => number = Date.now,
): ListGuard => {
	const seq = new Map<string, number>();
	const running = new Set<string>();
	const startedAt = new Map<string, number>();
	return {
		begin: (id, throttled) => {
			const at = startedAt.get(id);
			if (
				throttled &&
				(running.has(id) || (at !== undefined && now() - at < minMs))
			) {
				return null;
			}
			if (throttled) {
				running.add(id);
				startedAt.set(id, now());
			}
			const token = (seq.get(id) ?? 0) + 1;
			seq.set(id, token);
			return token;
		},
		isLatest: (id, token) => seq.get(id) === token,
		end: (id) => {
			running.delete(id);
		},
	};
};

export const remoteMachine = (id?: string): string | undefined =>
	id && id !== LOCAL_ID ? id : undefined;

export interface MachineGroup {
	machine: ShellMachine;
	sessions: ShellSession[];
	plusTitle: string;
	hint: string | null;
	command: string | null;
}

export const isLiveShell = (session: ShellSession): boolean =>
	session.state.kind !== 'exited';

export const isAlreadyGoneError = (error: unknown): boolean =>
	/not_running|session is not running|session not found/i.test(String(error));

const hintForMachine = (
	machine: ShellMachine,
	command: string | null,
): string | null => {
	if (machine.enabled) return null;
	const reason = machine.reason ?? null;
	if (!reason || !command) return reason;
	if (reason.endsWith(command)) {
		const stripped = reason.slice(0, -command.length).trimEnd();
		return stripped || reason;
	}
	return reason;
};

export const groupMachines = (
	machines: ShellMachine[],
	sessions: ShellSession[],
): MachineGroup[] =>
	machines.map((machine) => {
		const command =
			!machine.enabled && machine.command?.trim()
				? machine.command.trim()
				: null;
		return {
			machine,
			sessions: sessions.filter(
				(s) => (s.machine ?? LOCAL_ID) === machine.id && isLiveShell(s),
			),
			plusTitle: machine.enabled
				? `New terminal on ${machine.name}`
				: (machine.reason ?? `${machine.name} is unavailable`),
			hint: hintForMachine(machine, command),
			command,
		};
	});

export interface NewTerminalForm {
	machine: string;
	cwd: string;
	command: string;
	pin: string;
	error: string | null;
	busy: boolean;
}

export const submitNewTerminal = async (
	form: NewTerminalForm,
	machines: ShellMachine[],
	size: { cols: number; rows: number },
	create: (args: ShellCreateArgs) => Promise<ShellSession>,
): Promise<ShellSession | null> => {
	const pin = form.pin;
	form.pin = '';
	if (form.busy) return null;
	form.error = null;
	const machine = machines.find((m) => m.id === form.machine);
	if (!machine) {
		form.error = 'That machine is no longer available. Pick another one.';
		return null;
	}
	const remote = !machine.local;
	if (!machine.enabled) {
		form.error = machine.reason ?? `${machine.name} is unavailable`;
		return null;
	}
	const cwd = form.cwd.trim();
	if (remote && !cwd) {
		form.error = `Enter an absolute path on ${machine.name}.`;
		return null;
	}
	if (remote && !pin) {
		form.error = `Enter the PIN of ${machine.name}.`;
		return null;
	}
	form.busy = true;
	try {
		const created = await create({
			...(remote ? { machine: machine.id, pin } : {}),
			cwd: remote ? cwd : cwd || '~',
			command: form.command.trim() || undefined,
			...size,
		});
		return { ...created, machine: machine.id };
	} catch (error) {
		form.error = String(error);
		form.busy = false;
		return null;
	}
};
