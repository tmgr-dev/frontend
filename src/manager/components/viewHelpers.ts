import type {
	Author,
	ChatMessage,
	RoomInfo,
	RoomRef,
	SlashCommand,
} from '../types';

const AGENT_CLASS: Record<string, string> = {
	claude: 'claude',
	'claude-code': 'claude',
	codex: 'codex',
	opencode: 'opencode',
	agy: 'agy',
};

export const agentClass = (agent?: string): string =>
	(agent && AGENT_CLASS[agent]) || 'other';

export const isManagerAuthor = (author: Author): boolean =>
	author.kind === 'manager';

const AGENT_GLYPHS: Record<string, string> = {
	claude: 'CC',
	codex: 'CX',
	opencode: 'OC',
	agy: 'AG',
};

export const avatarGlyph = (agent?: string, manager = false): string => {
	if (manager) return 'M';
	if (!agent) return '>_';
	return AGENT_GLYPHS[agentClass(agent)] ?? agent.slice(0, 2).toUpperCase();
};

export const roomAgent = (info: RoomInfo): string | undefined =>
	info.room.kind === 'manager' ? undefined : info.agent;

const AGENT_NAMES: Record<string, string> = {
	claude: 'Claude Code',
	'claude-code': 'Claude Code',
	codex: 'Codex',
	opencode: 'OpenCode',
	agy: 'Antigravity',
};

export const agentName = (agent?: string): string =>
	agent ? (AGENT_NAMES[agent] ?? agent) : '';

export const modelFamily = (agent?: string, model?: string): string => {
	if (!model) return '';
	const family = /opus|sonnet|haiku|fable/.exec(model.toLowerCase());
	return agent?.startsWith('claude') && family ? family[0] : model;
};

export const modelPillText = (info: RoomInfo): string => {
	if (info.room.kind === 'manager' || !info.model) return '';
	const model = modelFamily(info.agent, info.model);
	const name = agentName(info.agent);
	const detail = info.effort ? `${model} · ${info.effort}` : model;
	return name ? `${name} · ${detail}` : detail;
};

export const formatContext = (tokens?: number): string =>
	tokens === undefined ? '' : `${Math.round(tokens / 1000)}k`;

export const contextLevel = (pct?: number): '' | 'warn' | 'crit' =>
	pct === undefined ? '' : pct > 90 ? 'crit' : pct > 80 ? 'warn' : '';

export const plainPreview = (md: string, max = 60): string =>
	md
		.replace(/[#*`|>]/g, '')
		.replace(/(^|\s)-\s/g, '$1')
		.replace(/\s+/g, ' ')
		.trim()
		.slice(0, max);

export const formatClock = (tsMs: number): string => {
	const d = new Date(tsMs);
	return `${String(d.getHours()).padStart(2, '0')}:${String(
		d.getMinutes(),
	).padStart(2, '0')}`;
};

export const dayKey = (tsMs: number): string => {
	const d = new Date(tsMs);
	return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
};

export const formatDay = (
	tsMs: number,
	now: number,
	labels: { today: string; yesterday: string },
): string => {
	if (dayKey(tsMs) === dayKey(now)) return labels.today;
	if (dayKey(tsMs) === dayKey(now - 86_400_000)) return labels.yesterday;
	return new Date(tsMs).toLocaleDateString(undefined, {
		month: 'short',
		day: 'numeric',
	});
};

const isTextual = (m: ChatMessage): boolean =>
	m.author.kind !== 'system' && (m.kind === 'text' || m.kind === 'decision');

const GROUP_WINDOW_MS = 5 * 60_000;

export const isGrouped = (
	prev: ChatMessage | undefined,
	cur: ChatMessage,
): boolean =>
	!!prev &&
	isTextual(prev) &&
	isTextual(cur) &&
	prev.author.kind === cur.author.kind &&
	prev.author.id === cur.author.id &&
	!!prev.user_turn === !!cur.user_turn &&
	dayKey(prev.ts_ms) === dayKey(cur.ts_ms) &&
	cur.ts_ms - prev.ts_ms < GROUP_WINDOW_MS;

export const truncate = (text: string, max: number): string =>
	text.length > max ? `${text.slice(0, max)}…` : text;

export const highlightParts = (
	text: string,
	query: string,
): { text: string; hit: boolean }[] => {
	const needle = query.trim();
	if (!needle) return [{ text, hit: false }];
	const re = new RegExp(
		`(${needle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')})`,
		'ig',
	);
	return text
		.split(re)
		.filter((part) => part !== '')
		.map((part) => ({
			text: part,
			hit: part.toLowerCase() === needle.toLowerCase(),
		}));
};

export const snippetAround = (text: string, query: string): string => {
	const flat = text
		.replace(/[#*`|]/g, '')
		.replace(/\s+/g, ' ')
		.trim();
	const at = Math.max(
		0,
		flat.toLowerCase().indexOf(query.trim().toLowerCase()) - 28,
	);
	return (at ? '…' : '') + flat.slice(at, at + 110);
};

export const ICONS: Record<
	string,
	{ body: string; fill?: boolean; sw?: number }
> = {
	wave: { body: '<path d="M3 12h2M7 8v8M11 5v14M15 8v8M19 10v4"/>' },
	chevronDown: { body: '<path d="M6 9l6 6 6-6"/>', sw: 2.5 },
	lock: {
		body: '<rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>',
	},
	eye: {
		body: '<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>',
	},
	eyeOff: {
		body: '<path d="M17.94 17.94A10.94 10.94 0 0 1 12 19c-6.5 0-10-7-10-7a21.8 21.8 0 0 1 5.06-5.94M9.9 4.24A9.12 9.12 0 0 1 12 4c6.5 0 10 7 10 7a21.8 21.8 0 0 1-2.16 3.19M14.12 14.12a3 3 0 1 1-4.24-4.24"/><path d="M2 2l20 20"/>',
	},
	gear: {
		body: '<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M19.1 4.9L17 7M7 17l-2.1 2.1"/>',
	},
	check: { body: '<path d="M5 12l5 5 9-10"/>', sw: 2.5 },
	plus: { body: '<path d="M12 5v14M5 12h14"/>', sw: 2.25 },
	x: { body: '<path d="M6 6l12 12M18 6L6 18"/>', sw: 2.5 },
	trash: {
		body: '<path d="M3 6h18M8 6V4a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/>',
	},
	bolt: { body: '<path d="M13 2L4 14h6l-1 8 9-12h-6z"/>', fill: true },
	shield: {
		body: '<path d="M12 3l7 3v5c0 4.5-3 8-7 10-4-2-7-5.5-7-10V6z"/><path d="M12 8v4M12 15v.5"/>',
	},
	alert: {
		body: '<path d="M12 3l10 18H2z"/><path d="M12 10v5M12 18v.5"/>',
	},
	info: {
		body: '<circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 7.5v.5"/>',
	},
	hand: {
		body: '<circle cx="12" cy="12" r="9"/><path d="M12 7v6M12 16.5v.5"/>',
	},
	dot: { body: '<circle cx="12" cy="12" r="5"/>', fill: true },
	send: { body: '<path d="M3 11l18-8-8 18-2-8z"/>', fill: true },
	file: {
		body: '<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/>',
	},
	folder: {
		body: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
	},
	eyeOff: {
		body: '<path d="M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94M9.9 4.24A9.12 9.12 0 0 1 12 4c7 0 11 8 11 8a18.5 18.5 0 0 1-2.16 3.19m-6.72-1.07a3 3 0 1 1-4.24-4.24"/><path d="M1 1l22 22"/>',
	},
	clip: {
		body: '<path d="M20 11l-8.5 8.5a5 5 0 0 1-7-7L13 4a3.5 3.5 0 0 1 5 5l-8.5 8.5a2 2 0 0 1-3-3L14 7"/>',
	},
	copy: {
		body: '<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 0 1 2-2h8"/>',
	},
	expand: {
		body: '<path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7"/>',
	},
	reply: {
		body: '<path d="M10 8L4 13l6 5v-3.5c5 0 8 1 10 4-.5-5-3.5-8.5-10-8.5z"/>',
	},
	speak: {
		body: '<path d="M11 5L6 9H3v6h3l5 4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"/>',
	},
	mic: {
		body: '<rect x="9" y="2" width="6" height="12" rx="3"/><path d="M5 10a7 7 0 0 0 14 0M12 19v3M8 22h8"/>',
	},
	micOff: {
		body: '<path d="M9 9v2a3 3 0 0 0 5.12 2.12M15 9.34V5a3 3 0 0 0-5.94-.6M17 16.95A7 7 0 0 1 5 11M19 11a7 7 0 0 1-.11 1.23M12 19v3M8 22h8M2 2l20 20"/>',
	},
	phone: {
		body: '<path d="M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72c.12.96.36 1.9.7 2.81a2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45c.91.34 1.85.58 2.81.7A2 2 0 0 1 22 16.92z"/>',
	},
	phoneOff: {
		body: '<path d="M10.68 13.31a16 16 0 0 0 3.41 2.6l1.27-1.27a2 2 0 0 1 2.11-.45c.91.34 1.85.58 2.81.7A2 2 0 0 1 22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.42 19.42 0 0 1-3.33-2.67m-2.67-3.34a19.79 19.79 0 0 1-3.07-8.63A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72c.12.96.36 1.9.7 2.81a2 2 0 0 1-.45 2.11L8.09 9.91"/><path d="M2 2l20 20"/>',
	},
	help: {
		body: '<circle cx="12" cy="12" r="9"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3M12 17h.01"/>',
	},
	stop: {
		body: '<rect x="6" y="6" width="12" height="12" rx="2"/>',
	},
	play: { body: '<path d="M7 5l12 7-12 7z"/>' },
	pause: { body: '<path d="M8 5v14M16 5v14"/>' },
	search: { body: '<circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4"/>' },
	term: {
		body: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 10l3 2-3 2M12 15h5"/>',
	},
	more: {
		body: '<circle cx="5" cy="12" r="1.75"/><circle cx="12" cy="12" r="1.75"/><circle cx="19" cy="12" r="1.75"/>',
		fill: true,
	},
	edit: {
		body: '<path d="M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z"/>',
	},
	refresh: {
		body: '<path d="M21 12a9 9 0 1 1-2.64-6.36L21 8"/><path d="M21 3v5h-5"/>',
	},
	fork: {
		body: '<circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="6" r="2.5"/><circle cx="12" cy="18" r="2.5"/><path d="M6 8.5v2a3 3 0 0 0 3 3h6a3 3 0 0 0 3-3v-2M12 13.5v2"/>',
	},
	swap: {
		body: '<path d="M7 16V4m0 0L3 8m4-4l4 4M17 8v12m0 0l4-4m-4 4l-4-4"/>',
	},
	manul: {
		body: '<path d="M4.5 9.5L6 5l3.2 2.2a7.5 7.5 0 0 1 5.6 0L18 5l1.5 4.5a6.5 6.5 0 0 1-1.2 7.2c-1.5 1.5-3.8 2.3-6.3 2.3s-4.8-.8-6.3-2.3a6.5 6.5 0 0 1-1.2-7.2z"/><circle cx="9.2" cy="12" r="1"/><circle cx="14.8" cy="12" r="1"/><path d="M10.5 15.2c.8.6 2.2.6 3 0"/>',
	},
	pin: {
		body: '<path d="M12 17v5M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/>',
	},
	popout: {
		body: '<path d="M14 3h7v7M10 14L21 3M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>',
	},
	sidebar: {
		body: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16"/>',
	},
	sparkle: {
		body: '<path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9z"/>',
	},
	forward: {
		body: '<path d="M14 8l6 5-6 5v-3.5c-5 0-8 1-10 4 .5-5 3.5-8.5 10-8.5z"/>',
	},
	task: {
		body: '<rect x="4" y="4" width="16" height="16" rx="2"/><path d="M8.5 12l2.3 2.3L15.5 9.5"/>',
	},
};

export const contextFull = (tokens?: number, pct?: number): string => {
	const used = formatContext(tokens);
	if (tokens === undefined) return pct !== undefined ? `${pct}%` : '';
	if (pct === undefined || pct <= 0) return used;
	return `${used} / ${Math.round(tokens / (pct / 100) / 1000)}k · ${pct}%`;
};

export const formatSize = (bytes: number): string =>
	bytes < 1024
		? `${bytes} B`
		: bytes < 1024 * 1024
			? `${Math.round(bytes / 1024)} KB`
			: `${(bytes / 1024 / 1024).toFixed(1)} MB`;

export const authorLabel = (
	author: Author,
	t: (key: string) => string,
	userTurn?: boolean,
	roomKind?: RoomRef['kind'],
): string => {
	if (
		author.kind === 'owner' ||
		(author.kind === 'session' && roomKind === 'session' && userTurn)
	)
		return t('manager.messages.you');
	if (author.kind === 'manager') return t('manager.messages.manager');
	if (author.kind === 'session') return author.agent ?? author.id;
	if (author.kind === 'plugin') return author.name || author.id;
	return t('manager.messages.system');
};

export const isOwnerMessage = (m: {
	author: Author;
	room: { kind: RoomRef['kind'] };
	user_turn?: boolean;
}): boolean =>
	m.author.kind === 'owner' ||
	(m.author.kind === 'session' && m.room.kind === 'session' && !!m.user_turn);

export const headerSubtitle = (
	info: RoomInfo,
	rooms: RoomInfo[],
	count: (key: string, n: number) => string,
): string => {
	if (info.room.kind === 'session') return info.task ?? '';
	if (info.room.kind === 'plugin')
		return info.subtitle || info.provider_title || '';
	const sessions = rooms.filter((r) => r.room.kind === 'session');
	if (sessions.length === 0) return '';
	const machines = new Set(rooms.map((r) => r.room.machine));
	const parts = [count('manager.header.sessionCount', sessions.length)];
	if (machines.size > 1)
		parts.push(count('manager.header.machineCount', machines.size));
	return parts.join(' \u00b7 ');
};

export const agentShortName = (agent?: string): string =>
	agent ? agent.replace(/-code$/, '') : '';

export const composerPlaceholder = (
	info: RoomInfo | undefined,
	t: (key: string, params?: Record<string, string>) => string,
): string =>
	info?.room.kind === 'session' && info.agent
		? t('manager.composer.placeholderSession', {
				agent: agentShortName(info.agent),
			})
		: info?.room.kind === 'plugin'
			? t('manager.composer.placeholderPlugin', {
					title: info.title,
				})
			: t('manager.composer.placeholder');

export const slashHint = (
	picked: SlashCommand | null,
	text: string,
): SlashCommand | null => {
	if (!picked?.args) return null;
	const name = `/${picked.name.replace(/^\//, '')}`;
	return text === `${name} ` || text.startsWith(`${name} `) ? picked : null;
};

export type RoomMenuAction =
	| 'open-in-window'
	| 'switch'
	| 'open-decisions'
	| 'toggle-questions'
	| 'open-artifacts'
	| 'open-files'
	| 'search'
	| 'toggle-talk'
	| 'toggle-manul'
	| 'toggle-pin'
	| 'rename-start'
	| 'copy-session-id'
	| 'start-manager'
	| 'restart-manager'
	| 'interrupt'
	| 'resume'
	| 'restart'
	| 'fork'
	| 'stop'
	| 'force'
	| 'delete';

export interface RoomCapabilities {
	isManager: boolean;
	exited: boolean;
	questionCount: number;
	canSwitch: boolean;
	canPin: boolean;
	canRename: boolean;
	canStartManager: boolean;
	canRestartManager: boolean;
	canInterrupt: boolean;
	canResume: boolean;
	canRestart: boolean;
	canFork: boolean;
	canStop: boolean;
	canDelete: boolean;
}

export const roomCapabilities = (info: RoomInfo): RoomCapabilities => {
	const isManager = info.room.kind === 'manager';
	const isSession = info.room.kind === 'session';
	const isPlugin = info.room.kind === 'plugin';
	const exited = info.state === 'exited';
	return {
		isManager,
		exited,
		questionCount: info.questions?.length ?? 0,
		canSwitch:
			isSession && (info.local === true || info.switch_available === true),
		canPin: isSession || isPlugin,
		canRename: isSession && (info.local !== false || info.can_rename === true),
		canStartManager:
			isManager &&
			info.local === true &&
			(info.manager_running === false || exited),
		canRestartManager:
			isManager &&
			info.local === true &&
			info.manager_running === true &&
			!exited,
		canInterrupt:
			isSession && info.can_interrupt === true && info.state === 'working',
		canResume: isSession && info.can_resume === true && exited,
		canRestart: isSession && info.can_restart === true && !exited,
		canFork: isSession && info.can_fork === true,
		canStop: isSession && (info.local !== false || info.can_stop === true),
		canDelete: isSession && (info.local !== false || info.can_close === true),
	};
};
