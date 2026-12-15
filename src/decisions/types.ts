export type CardKind =
	| 'decision'
	| 'review'
	| 'release'
	| 'check'
	| 'question'
	| 'permission'
	| 'stopped';

export type ReplyVia = 'mcp' | 'cli' | 'hook';

export type CardState =
	'open' | 'deferred' | 'answered' | 'closed' | 'dismissed';

export type CardPriority = 'urgent' | 'high' | 'medium' | 'low';

export interface CardWithdrawn {
	reason: string;
	at_ms: number;
	actor?: string;
	superseded_by?: string;
}

export type FactState = 'ok' | 'bad' | 'wait';

export type CheckState = 'ok' | 'bad' | 'todo';

export interface CardSource {
	agent: string;
	session?: string;
	cwd?: string;
	title?: string;
	pid?: number;
	runner_session?: string;
}

export interface CardFact {
	state: FactState;
	text: string;
	link?: string;
}

export interface CardOption {
	id: string;
	label: string;
	recommended: boolean;
}

export interface CardCheck {
	state: CheckState;
	text: string;
}

export interface CardDiffRef {
	repo: string;
	base?: string;
	head?: string;
}

export type CardLinkKind = 'pr' | 'commit' | 'tag' | 'task' | 'url';

export interface CardLinkItem {
	kind: CardLinkKind;
	url: string;
	label?: string;
}

export interface CardPatchInfo {
	label: string;
	bytes: number;
}

export interface CardLinks {
	task?: string;
	pr?: string;
	items?: CardLinkItem[];
}

export interface CardMessage {
	seq: number;
	author: 'agent' | 'owner';
	text: string;
	file?: string;
	line?: number;
	side?: ThreadSide;
	action?: MessageAction;
	created_ms: number;
	delivered?: boolean;
	reply_to?: number;
}

export type ThreadSide = 'old' | 'new';

export interface LineComment {
	file: string;
	line: number;
	side?: ThreadSide;
	text: string;
}

export interface AnswerChoice {
	id: string;
	label: string;
	note?: string;
}

export interface ActionDecision {
	sha256: string;
	edit?: Record<string, string>;
}

export interface Answer {
	action?: ActionDecision;
	choice?: string;
	choices?: AnswerChoice[];
	note?: string;
	free_text?: string;
	line_comments: LineComment[];
	deferred: boolean;
	dismissed: boolean;
	seen_ms?: number;
}

export type MessageAction = 'reply' | 'fix';

export interface OutgoingMessage {
	text: string;
	file?: string;
	line?: number;
	side?: ThreadSide;
	action: MessageAction;
	reply_to?: number;
}

export type DeliveryState = 'sent' | 'delivered' | 'queued' | 'undelivered';

export interface CardDelivery {
	state: DeliveryState;
	via: string | null;
	detail: string | null;
	at_ms: number;
}

export type ActionKind = 'comment' | 'task' | 'pr' | 'tag';

export type ActionRunState =
	'executing' | 'done' | 'failed' | 'partial' | 'unknown';

export interface ActionResult {
	ok: boolean;
	url?: string | null;
	sha?: string | null;
	error?: string | null;
}

export interface ActionRun {
	run_id: string;
	state: ActionRunState;
	result?: ActionResult | null;
}

export interface ActionCommit {
	sha: string;
	subject: string;
}

export interface ActionPayload {
	origin?: string;
	user_id?: number;
	task_id?: number;
	task_label?: string;
	text?: string;
	workspace_id?: number;
	category_id?: number | null;
	status_id?: number | null;
	title?: string;
	description?: string;
	repo?: string;
	branch?: string;
	base?: string;
	base_sha?: string;
	head_sha?: string;
	body?: string;
	commits?: ActionCommit[];
	name?: string;
	target_sha?: string;
}

export interface CardAction {
	kind: ActionKind;
	payload: ActionPayload;
	sha256: string;
	editable: string[];
	run?: ActionRun | null;
	approved?: { payload: ActionPayload; sha256: string; edited: boolean } | null;
}

export interface CardReopened {
	at_ms: number;
	previous?: Answer | null;
}

export interface CardView {
	action?: CardAction | null;
	id: string;
	created_ms: number;
	state: CardState;
	session_gone: boolean;
	closed_reason?: string;
	can_reply: boolean;
	listening: boolean;
	unpicked: boolean;
	reopened?: CardReopened | null;
	answer?: Answer;
	messages: CardMessage[];
	source: CardSource;
	kind: CardKind;
	blocking: boolean;
	title: string;
	context?: string;
	question?: string;
	facts: CardFact[];
	options: CardOption[];
	diff?: CardDiffRef;
	diffs: CardDiffRef[];
	patches: CardPatchInfo[];
	updated_ms?: number;
	checks: CardCheck[];
	links: CardLinks;
	reply_via: ReplyVia;
	push?: boolean;
	priority: CardPriority;
	manual_rank?: number;
	withdrawn: CardWithdrawn | null;
	delivery?: CardDelivery | null;
}

export type DiffLineKind = 'add' | 'del' | 'ctx';

export interface DiffLine {
	kind: DiffLineKind;
	old?: number;
	new?: number;
	text: string;
}

export interface DiffHunk {
	header: string;
	lines: DiffLine[];
}

export interface DiffFile {
	path: string;
	added: number;
	removed: number;
	binary?: boolean;
	hunks: DiffHunk[];
}

export interface DiffView {
	files: DiffFile[];
	truncated: boolean;
	error?: string;
}

export interface DiffGroup {
	key: string;
	label: string;
	kind: 'repo' | 'patch';
	base?: string;
	head?: string;
	view: DiffView;
}

export interface DiffGroups {
	groups: DiffGroup[];
}
