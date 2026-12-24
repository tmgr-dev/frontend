import {
	roomKey,
	type ChatMessage,
	type ManagerMachine,
	type SpawnProfile,
	type SpawnRequest,
} from './types';

export interface MachineOption {
	id: string;
	label: string;
	linked: boolean;
}

export interface SessionTemplate {
	id: string;
	prompt: string;
}

const SHORT_ID = 12;

export const DEFAULT_SPAWN_PROFILES: SpawnProfile[] = [
	{ id: 'claude-code', label: 'Claude Code', bypass: true, builtin: true },
	{ id: 'codex', label: 'Codex', bypass: true, builtin: true },
	{ id: 'opencode', label: 'opencode', bypass: true, builtin: true },
	{ id: 'agy', label: 'Antigravity CLI', bypass: true, builtin: true },
	{ id: 'cursor-agent', label: 'Cursor CLI', bypass: false, builtin: true },
	{ id: 'aider', label: 'Aider', bypass: false, builtin: true },
];

export const AGENT_LABELS: Record<string, string> = {
	claude: 'Claude Code',
	'claude-code': 'Claude Code',
	codex: 'Codex',
	opencode: 'opencode',
	agy: 'Antigravity CLI',
	'cursor-agent': 'Cursor CLI',
	aider: 'Aider',
};

export const canonicalAgentId = (id: string): string =>
	id === 'claude' ? 'claude-code' : id;

export const profilesForMachine = (
	profiles: SpawnProfile[],
	isRemote: boolean,
): SpawnProfile[] => {
	const base = profiles.length > 0 ? profiles : DEFAULT_SPAWN_PROFILES;
	return isRemote ? base.filter((p) => p.builtin) : base;
};

export const supportsBypass = (
	profiles: SpawnProfile[],
	agent: string,
): boolean => {
	const id = canonicalAgentId(agent);
	const base = profiles.length > 0 ? profiles : DEFAULT_SPAWN_PROFILES;
	return base.find((p) => p.id === id)?.bypass ?? false;
};

export const SESSION_TEMPLATES: SessionTemplate[] = [
	{ id: 'blank', prompt: '' },
	{
		id: 'fixBug',
		prompt:
			'Find and fix the bug described in the task. Reproduce it with a failing test first.',
	},
	{
		id: 'feature',
		prompt:
			'Implement the task end to end. Plan first, then write tests and code.',
	},
	{
		id: 'reviewPr',
		prompt:
			'Review the pull request: read the diff, flag bugs and risks, and list what to change.',
	},
	{
		id: 'releaseNotes',
		prompt: 'Draft release notes from the commits since the last release.',
	},
];

export const machineOptions = (
	ids: string[],
	machines: ManagerMachine[],
): MachineOption[] =>
	ids.map((id) => {
		const known = machines.find((m) => m.machine === id);
		if (known?.local) return { id, label: 'This Mac', linked: false };
		return {
			id,
			label: known?.label || id.slice(0, SHORT_ID),
			linked: known ? !known.local : false,
		};
	});

const shellQuote = (s: string): string => `'${s.replace(/'/g, `'\\''`)}'`;

export const pairLabel = (label: string): string =>
	Array.from(label).slice(0, 64).join('');

export const addMachineCommand = (line: string, label: string): string =>
	`tmgr manager machine add ${shellQuote(line)} --label=${shellQuote(
		pairLabel(label),
	)}`;

export const remotePolicySnippet = (callerId: string): string =>
	`accept_from = ["${callerId}"]\nallow = ["list", "read", "room", "spawn_challenge", "spawn"]`;

const SHELL_SAFE = /^[A-Za-z0-9_@%+=:,./-]+$/;

const shellArg = (v: string): string =>
	SHELL_SAFE.test(v) || (v.startsWith('~/') && SHELL_SAFE.test(v.slice(1)))
		? v
		: shellQuote(v);

export const localRunCommand = (
	req: SpawnRequest,
	opts: { bypass: boolean },
): string => {
	const parts = [
		'tmgr run',
		`--agent ${shellArg(canonicalAgentId(req.agent))}`,
	];
	const folder = req.folder.trim();
	if (folder) parts.push(`--cwd ${shellArg(folder)}`);
	const model = req.model?.trim();
	if (model) parts.push(`--model ${shellArg(model)}`);
	const name = req.name.trim();
	if (name) parts.push(`--name ${shellArg(name)}`);
	if (opts.bypass) parts.push('--mode bypass');
	parts.push('--no-sandbox');
	if (req.permissionCards && !opts.bypass) parts.push('--permission-cards');
	return parts.join(' ');
};

export const applyTemplate = (
	form: SpawnRequest,
	templateId: string,
): SpawnRequest => {
	const tpl = SESSION_TEMPLATES.find((t) => t.id === templateId);
	return tpl ? { ...form, prompt: tpl.prompt } : form;
};

export const distinctChats = (hits: ChatMessage[]): number =>
	new Set(hits.map((h) => roomKey(h.room))).size;

export const NEW_SESSION_DRAFT_KEY = 'tmgr.manager.newSessionDraft.v1';

export interface NewSessionDraft {
	form: SpawnRequest;
	template: string;
}

const defaultStorage = (): Storage | null => {
	try {
		return typeof localStorage !== 'undefined' ? localStorage : null;
	} catch {
		return null;
	}
};

export const loadNewSessionDraft = (
	storage: Storage | null = defaultStorage(),
): NewSessionDraft | null => {
	if (!storage) return null;
	try {
		const raw = storage.getItem(NEW_SESSION_DRAFT_KEY);
		if (!raw) return null;
		const parsed = JSON.parse(raw) as Partial<NewSessionDraft> | null;
		if (!parsed || typeof parsed !== 'object' || !parsed.form) return null;
		const f = parsed.form as Partial<SpawnRequest>;
		return {
			form: {
				machine: typeof f.machine === 'string' ? f.machine : '',
				agent: typeof f.agent === 'string' ? f.agent : 'claude-code',
				model: typeof f.model === 'string' ? f.model : '',
				folder: typeof f.folder === 'string' ? f.folder : '',
				task: typeof f.task === 'string' ? f.task : '',
				name: typeof f.name === 'string' ? f.name : '',
				prompt: typeof f.prompt === 'string' ? f.prompt : '',
				noSandbox: !!f.noSandbox,
				bypass: !!f.bypass,
				permissionCards:
					typeof f.permissionCards === 'boolean' ? f.permissionCards : true,
				checkpoints: typeof f.checkpoints === 'boolean' ? f.checkpoints : false,
			},
			template: typeof parsed.template === 'string' ? parsed.template : 'blank',
		};
	} catch {
		return null;
	}
};

export const saveNewSessionDraft = (
	draft: NewSessionDraft,
	storage: Storage | null = defaultStorage(),
): void => {
	if (!storage) return;
	try {
		storage.setItem(NEW_SESSION_DRAFT_KEY, JSON.stringify(draft));
	} catch {
		return;
	}
};

export const clearNewSessionDraft = (
	storage: Storage | null = defaultStorage(),
): void => {
	if (!storage) return;
	try {
		storage.removeItem(NEW_SESSION_DRAFT_KEY);
	} catch {
		return;
	}
};
