// Mirrors chat.v1 from track A (crates/tmgr-ipc/src/chat.rs, schema/chat-message.v1.json, branch feat/tm-1018-manager).
// Replace with A's merged types when they land. SlashCommand is desktop-local (A has no commands method yet).

export type RoomKind = 'manager' | 'session' | 'plugin';

export interface RoomRef {
	kind: RoomKind;
	machine: string;
	session?: string;
	plugin_id?: string;
	provider_id?: string;
	external_room_id?: string;
}

export type AuthorKind = 'owner' | 'manager' | 'session' | 'system' | 'plugin';

export interface Author {
	kind: AuthorKind;
	id: string;
	name?: string;
	machine?: string;
	device?: string;
	agent?: string;
}

export type MessageKind = 'text' | 'decision' | 'system' | (string & {});

export interface Attachment {
	name: string;
	mime: string;
	size: number;
	sha256: string;
}

export interface SpawnCardWire {
	summary: string;
	request: string;
	nonce: string;
	exp_ms: number;
	target_id: string;
	target_fp: string;
	proposed_by?: string;
	prompt?: string;
}

export interface PermitCardWire {
	session: string;
	agent: string;
	tool: string;
	text: string;
	path?: string;
	reason?: string;
	from?: string;
	warning?: string;
	danger?: string[];
	always_label?: string;
	exp_ms: number;
	nonce?: string;
	desktop_ok?: boolean;
	presence_fps?: string[];
}

export interface PresenceStatus {
	available: boolean;
	set_up: boolean;
	needs_setup_again: boolean;
	key_fp?: string;
	unlocked_secs?: number;
}

export type PermitChoice = 'once' | 'always' | 'deny';

export interface PollOptionWire {
	label: string;
	description?: string;
	recommended?: boolean;
}

export interface PollQuestionWire {
	header: string;
	question: string;
	multi_select?: boolean;
	options: PollOptionWire[];
}

export interface PollWire {
	card_id: string;
	session: string;
	questions?: PollQuestionWire[];
	closed?: string;
	picked?: string;
	can_answer?: boolean;
	why_not?: string;
}

export interface PollPick {
	question_idx: number;
	choices: number[];
	other?: string;
}

/** Public card metadata only. The one-time URL arrives on a separate sealed channel. */
export interface SecretDropWire {
	v: 1;
	content_kind: 'text' | 'file';
	expires_at_ms: number;
	cap_sha256: string;
}

export type ArtifactAuthor = 'agent' | 'user';
export type ArtifactAction = 'created' | 'updated' | 'rolled_back';

export interface ArtifactCard {
	v: 1;
	name: string;
	version: number;
	action: ArtifactAction;
	author: ArtifactAuthor;
	added_lines: number;
	removed_lines: number;
	size: number;
	summary?: string;
	rolled_back_from?: number;
}

export interface ArtifactVersionMeta {
	version: number;
	mime: string;
	author: ArtifactAuthor;
	ts_ms: number;
	size: number;
	sha256: string;
	added_lines: number;
	removed_lines: number;
	summary?: string;
	rolled_back_from?: number;
}

export interface ArtifactSummary {
	name: string;
	mime: string;
	latest_version: number;
	version_count: number;
	updated_at_ms: number;
	updated_by: ArtifactAuthor;
	size: number;
	added_lines: number;
	removed_lines: number;
	summary?: string;
}

export interface ArtifactDocument {
	name: string;
	mime: string;
	version: number;
	latest_version: number;
	author: ArtifactAuthor;
	ts_ms: number;
	size: number;
	sha256: string;
	added_lines: number;
	removed_lines: number;
	summary?: string;
	rolled_back_from?: number;
	content: string;
}

export interface ArtifactVersionsResult {
	name: string;
	mime: string;
	latest_version: number;
	versions: ArtifactVersionMeta[];
}

export interface DecisionRef {
	card_id: string;
	spawn?: SpawnCardWire;
	permit?: PermitCardWire;
	closed?: string;
	poster?: string;
	live?: boolean;
}

export type MentionState =
	| 'queued'
	| 'sent'
	| 'answering'
	| 'answered'
	| 'busy'
	| 'offline'
	| 'timeout'
	| 'interrupted'
	| 'expired'
	| 'refused'
	| 'rate_limited'
	| 'cancelled'
	| 'other';

export interface MentionRef {
	id: string;
	target: RoomRef;
	target_title: string;
	state: MentionState;
	hop: number;
	reason?: string;
}

export interface MentionReq {
	target: RoomRef;
	confirmed_risky?: boolean;
}

export interface MentionTarget {
	ok: boolean;
	reason?: string;
	risky?: boolean;
}

export interface DialogRef {
	session: string;
	dialog_id: string;
}

export interface ChatMessage {
	v: 1;
	id: string;
	room: RoomRef;
	author: Author;
	ts_ms: number;
	kind: MessageKind;
	body_md: string;
	attachments?: Attachment[];
	reply_to?: string;
	decision?: DecisionRef;
	mention?: MentionRef;
	poll?: PollWire;
	secret_drop?: SecretDropWire;
	artifact?: ArtifactCard;
	dialog_ref?: DialogRef;
	user_turn?: boolean;
	fresh?: boolean;
}

export interface TerminalDraft {
	text: string;
	fingerprint: string;
	truncated?: boolean;
	clearable?: boolean;
}

export interface OpenQuestion {
	id: string;
	text: string;
	asked_s: number;
	context?: string;
}

export interface InteractiveDialogOption {
	index: number;
	key: string;
	label: string;
	selected?: boolean;
}

export interface InteractiveDialog {
	dialog_id: string;
	title: string;
	body?: string;
	warning?: string;
	question: string;
	options: InteractiveDialogOption[];
	cancelable?: boolean;
	dangerous?: boolean;
	presence?: DialogPresence;
}

export interface DialogPresence {
	runner_id: string;
	runner_fp: string;
	nonce: string;
	exp_ms: number;
	fps: string[];
}

export interface CaptureBlocked {
	agent: 'claude' | 'codex' | 'agy' | 'opencode';
	state: 'unset' | 'denied' | 'granted';
}

export interface LimitHit {
	line: string;
	at_ms: number;
}

export interface RoomInfo {
	room: RoomRef;
	title: string;
	agent?: string;
	state?: string;
	context_pct?: number;
	context_tokens?: number;
	model?: string;
	effort?: string;
	effort_options?: string[];
	last?: ChatMessage;
	local?: boolean;
	unrestricted?: boolean;
	mention?: MentionTarget;
	terminal_draft?: TerminalDraft;
	questions?: OpenQuestion[];
	artifact_count?: number;
	active_dialog?: InteractiveDialog;
	capture_blocked?: CaptureBlocked;
	limit_hit?: LimitHit;
	switch_bypass?: boolean;
	no_sandbox?: boolean;
	bypass?: boolean;
	manager_running?: boolean;
	handoff_from?: string;
	switch_available?: boolean;
	can_stop?: boolean;
	can_rename?: boolean;
	can_interrupt?: boolean;
	can_resume?: boolean;
	can_restart?: boolean;
	can_fork?: boolean;
	can_close?: boolean;
	can_pty?: boolean;
	cwd?: string;
	can_dismiss_questions?: boolean;
	can_resolve_dialog?: boolean;
	task?: string;
	stuck?: string;
	project?: string;
	branch?: string;
	plugin_id?: string;
	provider_id?: string;
	provider_title?: string;
	provider_icon?: string;
	subtitle?: string;
	read_only?: boolean;
	can_send?: boolean;
	external_url?: string;
	plugin_unread?: number;
}

export interface ToolCall {
	n?: number;
	name: string;
	summary?: string;
	result?: string;
	diff?: string;
	running?: boolean;
	error?: boolean;
}

export interface ActivityEvent {
	v: number;
	room: RoomRef;
	state: 'working' | 'idle';
	current: string | null;
	used: string[];
	calls?: ToolCall[];
}

export interface ActivityView {
	state: 'working' | 'idle';
	current: string | null;
	used: string[];
	calls?: ToolCall[];
}

export interface HistoryParams {
	room: RoomRef;
	before?: string;
	limit?: number;
}

export interface SendParams {
	id?: string;
	ts_ms?: number;
	room: RoomRef;
	body_md: string;
	reply_to?: string;
	attachments?: Attachment[];
	mention?: MentionReq;
}

export interface SearchParams {
	query: string;
	room?: RoomRef;
	limit?: number;
}

export interface SlashCommand {
	name: string;
	description: string;
	args?: string;
	group: string;
	dangerous: boolean;
}

export interface AuditEntry {
	ts_ms: number;
	action: string;
	detail: string;
	needs_approval: boolean;
	actor?: string;
	source?: string;
	outcome?: string;
}

export const SPAWN_AGENTS = [
	'claude',
	'codex',
	'opencode',
	'agy',
	'cursor-agent',
	'aider',
] as const;
export type SpawnAgent = string;

export interface SpawnProfile {
	id: string;
	label: string;
	bypass: boolean;
	builtin: boolean;
}

export type ManagerAgentId = 'claude-code' | 'codex' | 'agy';

export interface ManagerAgentOption {
	id: ManagerAgentId;
	label: string;
	installed: boolean;
}

export interface StartManagerResult {
	session_id: string;
	name: string;
	agent: string;
	owner_message_only?: boolean;
}

export interface SpawnRequest {
	agent: SpawnAgent;
	machine: string;
	folder: string;
	name: string;
	task: string;
	prompt: string;
	model?: string;
	noSandbox?: boolean;
	bypass?: boolean;
	permissionCards?: boolean;
	checkpoints?: boolean;
}

export interface SpawnSessionResult {
	state: 'started' | 'proposed';
	session_id?: string;
	card_id?: string;
	warning?: string;
}

export const roomKey = (room: RoomRef): string =>
	room.kind === 'manager'
		? `manager:${room.machine}`
		: room.kind === 'plugin'
			? `plugin:${room.plugin_id ?? ''}:${room.external_room_id ?? ''}`
			: `session:${room.machine}:${room.session ?? ''}`;

export const MAX_BODY_BYTES = 64 * 1024;
export const MAX_ATTACHMENTS = 16;

export type TrustDeviceState = 'trusted' | 'pending' | 'revoked';

export interface TrustDevice {
	id: string;
	kind: string;
	label: string;
	fp: string;
	state: TrustDeviceState;
	is_self: boolean;
	can_confirm_kind?: boolean;
}

export interface PendingJoin {
	device_id: string;
	label: string;
	fp: string;
	requested_at_ms: number;
	kind?: string;
}

export interface PendingRevoke {
	statement_id: string;
	revoker_label: string;
	revoker_fp: string;
	target_id: string;
	target_label: string;
	target_fp: string;
}

export interface TrustAlert {
	kind: string;
	device_id: string;
	at_ms: number;
}

export interface SeqGap {
	from_device: string;
	expected: number;
	got: number;
}

export interface TrustState {
	registered: boolean;
	self_fp: string;
	devices: TrustDevice[];
	pending_joins: PendingJoin[];
	key_mismatch?: string[];
	pending_revokes?: PendingRevoke[];
	alerts?: TrustAlert[];
	seq_gaps?: SeqGap[];
	joining?: boolean;
	can_join_with_code?: boolean;
	gate_blockers?: string[];
	auto_join_error?: string | null;
}

export type PairState =
	| 'paired'
	| 'already'
	| 'pending'
	| 'blocked'
	| 'no_runner'
	| 'no_cli'
	| 'error';

export interface PairResult {
	state: PairState;
	machine?: string;
	device_id?: string;
	message?: string;
	blockers?: string[];
}

export type FollowerState =
	'enrolled' | 'already' | 'refused' | 'unreachable' | 'pending' | 'error';

export interface FollowerInfo {
	follower: string;
	chat_enroll: boolean | null;
}

export interface RemotePolicyLeader {
	machine: string;
	ask: boolean;
	ops: string[];
}

export interface RemotePolicyInfo {
	leaders: RemotePolicyLeader[];
	legacy: boolean;
}

export type DesktopPermitPolicy = 'none' | 'safe' | 'presence' | 'all';

export interface PermitPolicyInfo {
	desktop: DesktopPermitPolicy;
	warning?: string | null;
}

export interface FollowerResult {
	follower: string;
	state: FollowerState;
	machine?: string;
	message?: string;
}

export interface ManagerMachine {
	machine: string;
	label?: string | null;
	role?: 'top' | 'sub' | null;
	followers?: string[];
	local?: boolean;
	supports_folders?: boolean;
}

export interface FolderProject {
	path: string;
	name: string;
	pinned: boolean;
	live: number;
	last_ms: number;
	branch?: string;
	dirty?: boolean;
	has_children?: boolean;
}

export interface FolderProjectsResult {
	home: string;
	pins: string[];
	projects: FolderProject[];
	truncated?: boolean;
}

export interface BrowseEntry {
	name: string;
	path: string;
	has_children?: boolean;
	is_git?: boolean;
	branch?: string;
	dirty?: boolean;
	live?: number;
	pinned?: boolean;
}

export interface FolderBrowseResult {
	dir: string;
	parent?: string | null;
	exists: boolean;
	entries: BrowseEntry[];
	truncated?: boolean;
}

export interface FolderWorktree {
	path: string;
	name: string;
	parent: string;
	parent_path: string;
	branch: string;
	dirty?: boolean;
	live?: number;
	pinned?: boolean;
}

export interface FolderWorktreesResult {
	worktrees: FolderWorktree[];
	truncated?: boolean;
}

export interface FolderPinResult {
	pins: string[];
}

export interface FolderMkdirResult {
	path: string;
	name: string;
	created: boolean;
}

export interface FolderCreateWorktreeResult {
	worktree: FolderWorktree;
}

export const RESET_PHRASE = 'RESET';

export type SpawnCardState =
	'issued' | 'approved' | 'claimed' | 'spawned' | 'refused';

export interface SpawnEdit {
	cwd: string;
	mode: string;
	name?: string;
	task?: string;
}

export interface SpawnDecision {
	state: string;
	card_id?: string;
}

export interface SpawnCardStatus {
	state: SpawnCardState;
	exp_ms?: number;
	session?: string;
	reason?: string;
}

export interface ModelChoice {
	value: string;
	label: string;
}

export interface SpawnTargets {
	machine: string;
	relay_ready: boolean;
	machines: { id: string; label: string }[];
}

export interface MachineLine {
	id: string;
	device_id: string;
	fp: string;
}

export interface SessionFileEntry {
	rel_path: string;
	size_bytes: number;
	modified_ms: number;
}

export interface SessionFileContent {
	path: string;
	rel_path: string;
	content: string;
	size_bytes: number;
	modified_ms: number;
	read_only: boolean;
}

export interface SessionFileWriteResult {
	path: string;
	rel_path: string;
	size_bytes: number;
	modified_ms: number;
}

export type SubagentStatus = 'running' | 'idle' | 'done' | 'error';

export interface SubagentNode {
	id: string;
	parent_id?: string;
	role: string;
	agent: string;
	status: SubagentStatus;
	model?: string;
	started_at_ms?: number;
	last_step_ms?: number;
	last_summary?: string;
}
