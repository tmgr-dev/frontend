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

export const remoteMachine = (id?: string): string | undefined =>
	id && id !== LOCAL_ID ? id : undefined;

export interface MachineGroup {
	machine: ShellMachine;
	sessions: ShellSession[];
	plusTitle: string;
	hint: string | null;
}

export const groupMachines = (
	machines: ShellMachine[],
	sessions: ShellSession[],
): MachineGroup[] =>
	machines.map((machine) => ({
		machine,
		sessions: sessions.filter((s) => (s.machine ?? LOCAL_ID) === machine.id),
		plusTitle: machine.enabled
			? `New terminal on ${machine.name}`
			: (machine.reason ?? `${machine.name} is unavailable`),
		hint: machine.enabled ? null : (machine.reason ?? null),
	}));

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
	if (form.busy) return null;
	const machine = machines.find((m) => m.id === form.machine) ?? LOCAL_MACHINE;
	const remote = !machine.local;
	const pin = form.pin;
	form.pin = '';
	form.error = null;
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
