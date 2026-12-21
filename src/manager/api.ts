import type { TermAttachResult, TermFrame } from '@/runner/api';
import { Channel, invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { AlarmHistoryEntry } from './alarmHistory';
import type { Receipt } from './delivery';
import { DEFAULT_SPAWN_PROFILES } from './newSession';
import type { OpenApps } from './openInApp';
import type {
	ActivityEvent,
	ArtifactDocument,
	ArtifactSummary,
	ArtifactVersionsResult,
	AuditEntry,
	ChatMessage,
	FolderBrowseResult,
	FolderCreateWorktreeResult,
	FolderMkdirResult,
	FolderPinResult,
	FolderProjectsResult,
	FolderWorktreesResult,
	FollowerInfo,
	FollowerResult,
	HistoryParams,
	MachineLine,
	ManagerAgentOption,
	ManagerMachine,
	ModelChoice,
	PairResult,
	PermitChoice,
	PermitPolicyInfo,
	PollPick,
	PresenceStatus,
	RemotePolicyInfo,
	RoomInfo,
	RoomRef,
	SearchParams,
	SendParams,
	SessionFileContent,
	SessionFileEntry,
	SessionFileWriteResult,
	SlashCommand,
	SpawnCardStatus,
	SpawnDecision,
	SpawnEdit,
	SpawnProfile,
	SpawnRequest,
	SpawnSessionResult,
	SpawnTargets,
	StartManagerResult,
	SubagentNode,
	TrustState,
} from './types';

export const managerRooms = () => invoke<RoomInfo[]>('manager_rooms');

export const managerActivitySnapshot = () =>
	invoke<ActivityEvent[]>('manager_activity_snapshot');

export const managerHistory = (params: HistoryParams) =>
	invoke<ChatMessage[]>('manager_history', { params });

export const managerSend = (params: SendParams) =>
	invoke<ChatMessage>('manager_send', { params });

export const managerPutBlob = (
	room: RoomRef,
	sha256: string,
	bytes: Uint8Array,
) =>
	invoke<void>('manager_put_blob', bytes, {
		headers: { 'x-tmgr-blob': JSON.stringify({ room, sha256 }) },
	});

export const managerGetBlob = (room: RoomRef, sha256: string) =>
	invoke<ArrayBuffer>('manager_get_blob', { room, sha256 });

export const managerSearch = (params: SearchParams) =>
	invoke<ChatMessage[]>('manager_search', { params });

export const managerCommands = (room: RoomRef) =>
	invoke<SlashCommand[]>('manager_commands', { room });

export const managerQueued = (room: RoomRef) =>
	invoke<string[]>('manager_queued', { room });

export const managerQueuedWhy = (room: RoomRef) =>
	invoke<Record<string, string>>('manager_queued_why', { room });

export const managerCancel = (room: RoomRef, id: string) =>
	invoke<boolean>('manager_cancel', { room, id });

export const managerSubmitDraft = (
	room: RoomRef,
	expectedFingerprint: string,
) => invoke<void>('manager_submit_draft', { room, expectedFingerprint });

export const managerClearDraft = (room: RoomRef, expectedFingerprint: string) =>
	invoke<void>('manager_clear_draft', { room, expectedFingerprint });

export const managerDismissQuestion = (room: RoomRef, questionId: string) =>
	invoke<void>('manager_dismiss_question', { room, questionId });

export const managerDismissAllQuestions = (room: RoomRef) =>
	invoke<number>('manager_dismiss_all_questions', { room });

export const managerResolveDialog = (
	room: RoomRef,
	dialogId: string,
	optionIndex?: number | null,
	cancel?: boolean | null,
) =>
	invoke<void>('manager_resolve_dialog', {
		room,
		dialogId,
		optionIndex: optionIndex ?? null,
		cancel: cancel ?? null,
	});
export const managerAllowCapture = (room: RoomRef) =>
	invoke<void>('manager_allow_capture', { room });

export const managerArtifactList = (room: RoomRef) =>
	invoke<ArtifactSummary[]>('manager_artifact_list', { room });

export const managerArtifactRead = (
	room: RoomRef,
	name: string,
	version?: number,
) =>
	invoke<ArtifactDocument>('manager_artifact_read', {
		room,
		name,
		version: version ?? null,
	});

export const managerArtifactWrite = (params: {
	room: RoomRef;
	name: string;
	content: string;
	mime?: string;
	summary?: string;
	expectedVersion?: number;
}) =>
	invoke<ArtifactDocument>('manager_artifact_write', {
		room: params.room,
		name: params.name,
		content: params.content,
		mime: params.mime ?? null,
		summary: params.summary ?? null,
		expectedVersion: params.expectedVersion ?? null,
	});

export const managerArtifactVersions = (room: RoomRef, name: string) =>
	invoke<ArtifactVersionsResult>('manager_artifact_versions', { room, name });

export const managerArtifactRollback = (params: {
	room: RoomRef;
	name: string;
	targetVersion: number;
	expectedVersion?: number;
	summary?: string;
}) =>
	invoke<ArtifactDocument>('manager_artifact_rollback', {
		room: params.room,
		name: params.name,
		targetVersion: params.targetVersion,
		expectedVersion: params.expectedVersion ?? null,
		summary: params.summary ?? null,
	});

export const managerFolderProjects = (machine: string) =>
	invoke<FolderProjectsResult>('manager_folder_projects', { machine });

export const managerFolderBrowse = (machine: string, dir: string) =>
	invoke<FolderBrowseResult>('manager_folder_browse', { machine, dir });

export const managerFolderWorktrees = (machine: string, repo?: string) =>
	invoke<FolderWorktreesResult>('manager_folder_worktrees', {
		machine,
		repo: repo ?? null,
	});

export const managerFolderPin = (machine: string, path: string) =>
	invoke<FolderPinResult>('manager_folder_pin', { machine, path });

export const managerFolderUnpin = (machine: string, path: string) =>
	invoke<FolderPinResult>('manager_folder_unpin', { machine, path });

export const managerFolderMkdir = (
	machine: string,
	parent: string,
	name: string,
) =>
	invoke<FolderMkdirResult>('manager_folder_mkdir', { machine, parent, name });

export const managerFolderCreateWorktree = (
	machine: string,
	repo: string,
	branch: string,
) =>
	invoke<FolderCreateWorktreeResult>('manager_folder_create_worktree', {
		machine,
		repo,
		branch,
	});

export const managerMentionInject = (
	room: RoomRef,
	mentionId: string,
	confirmedRisky: boolean,
) =>
	invoke<void>('manager_mention_inject', { room, mentionId, confirmedRisky });

export const managerAgentModels = (agent: string, room?: RoomRef) =>
	invoke<ModelChoice[]>(
		'manager_agent_models',
		room ? { agent, room } : { agent },
	);

export const managerAlarmsList = () =>
	invoke<AlarmHistoryEntry[]>('manager_alarms_list');

export const managerAlarmsDelete = (id: string) =>
	invoke<boolean>('manager_alarms_delete', { id });

export const managerAlarmsClear = () => invoke<number>('manager_alarms_clear');

export const managerStop = (room: RoomRef, force: boolean) =>
	invoke<{ exited: boolean }>('manager_stop', { room, force });

export const managerRemove = (room: RoomRef) =>
	invoke<void>('manager_remove', { room });

export const managerInterrupt = (room: RoomRef) =>
	invoke<void>('manager_interrupt', { room });

export interface LifecycleOpts {
	no_sandbox?: boolean;
	bypass?: boolean;
}

export const managerLifecycle = (
	room: RoomRef,
	op: 'resume' | 'restart' | 'fork',
	opts?: LifecycleOpts,
) =>
	invoke<RoomRef>('manager_lifecycle', {
		room,
		op,
		...(opts?.no_sandbox ? { noSandbox: true } : {}),
		...(opts?.bypass ? { bypass: true } : {}),
	});

export const managerRename = (room: RoomRef, name: string) =>
	invoke<void>('manager_rename', { room, name });

export const spawnCard = (cardId: string) =>
	invoke<SpawnCardStatus>('manager_spawn_card', { cardId });

export const spawnDecide = (
	cardId: string,
	request: string,
	decision: 'approve' | 'reject' | 'edit',
	edit?: SpawnEdit,
) =>
	invoke<SpawnDecision>('manager_spawn_decide', {
		cardId,
		request,
		decision,
		edit,
	});

export const spawnSign = (cardId: string) =>
	invoke<void>('manager_spawn_sign', { cardId });

export const permitRefresh = (cardId: string) =>
	invoke<void>('manager_permit_refresh', { cardId });

export const permitAnswer = (
	cardId: string,
	choice: PermitChoice,
	confirmed: boolean,
) => invoke<void>('manager_permit_answer', { cardId, choice, confirmed });

export const pollAnswer = (
	room: RoomRef,
	cardId: string,
	answers: PollPick[],
) => invoke<void>('manager_poll_answer', { room, cardId, answers });

export const presenceStatus = () =>
	invoke<PresenceStatus | null>('manager_presence_status');

export const presenceSetup = () => invoke<number>('manager_presence_setup');

export const presencePublish = () => invoke<number>('manager_presence_publish');

export const presenceLock = () => invoke<void>('manager_presence_lock');

export type SecretDropStatus =
	| 'preparing'
	| 'ready'
	| 'expired'
	| 'opened'
	| 'uncertain'
	| 'save_pending'
	| 'save_failed';
export type SecretDropReveal =
	{ kind: 'text'; text: string } | { kind: 'file'; saved_path: string };

export interface CreatedSecret {
	url: string;
	note?: string;
	expires_at_ms: number;
}

export const secretCreate = (text: string, note?: string) =>
	invoke<CreatedSecret>('manager_secret_create', {
		text,
		note: note?.trim() ? note.trim() : undefined,
	});

export const secretDropStatus = (cardId: string, room: RoomRef) =>
	invoke<SecretDropStatus>('manager_secret_drop_status', { cardId, room });

export const secretDropReveal = (cardId: string, room: RoomRef) =>
	invoke<SecretDropReveal>('manager_secret_drop_reveal', { cardId, room });

export const secretDropReauth = () =>
	invoke<void>('manager_secret_drop_reauth');

export const secretDropRetrySave = (cardId: string, room: RoomRef) =>
	invoke<SecretDropReveal>('manager_secret_drop_retry_save', { cardId, room });

export const runnerStatus = () =>
	invoke<{ state: string; caps: string[] }>('runner_status');

export const runnerCaps = () => runnerStatus().then((s) => s.caps);

export const onManagerMessage = (
	handler: (message: ChatMessage) => void,
): Promise<UnlistenFn> =>
	listen<ChatMessage>('manager://message', (event) => handler(event.payload));

export const onManagerActivity = (
	handler: (event: ActivityEvent) => void,
): Promise<UnlistenFn> =>
	listen<ActivityEvent>('manager://activity', (event) =>
		handler(event.payload),
	);

export const onManagerReceipt = async (
	handler: (receipt: Receipt) => void,
): Promise<UnlistenFn> => {
	try {
		return await listen<Receipt>('manager://receipt', (event) =>
			handler(event.payload),
		);
	} catch {
		return () => undefined;
	}
};

export const onManagerResync = (handler: () => void): Promise<UnlistenFn> =>
	listen('manager://resync', () => handler());

export const decisionsOpenForSession = (session: string) =>
	invoke<string[]>('decisions_open_for_session', { session });

export const decisionsFocusCard = (id: string) =>
	invoke<void>('decisions_focus_card', { id });

export type { FocusRoomTarget } from './focusJump';

export const managerTakeFocusRoom = () =>
	invoke<import('./focusJump').FocusRoomTarget | string | null>(
		'manager_take_focus_room',
	);

export const onManagerFocusRoom = (
	handler: (payload?: unknown) => void,
): Promise<UnlistenFn> =>
	listen('manager://focus-room', (event) => handler(event.payload));

export interface StagedDraft {
	room: RoomRef;
	text: string;
}

export const managerFocusRoom = (
	session: string,
	options?: { cardId?: string; createdAtMs?: number },
) =>
	invoke<void>('manager_focus_room', {
		session,
		...(options?.cardId ? { cardId: options.cardId } : {}),
		...(options?.createdAtMs !== undefined
			? { createdAtMs: options.createdAtMs }
			: {}),
	});

export const managerStageDraft = (room: RoomRef, text: string) =>
	invoke<void>('manager_stage_draft', { room, text });

export const managerTakeStagedDraft = () =>
	invoke<StagedDraft | null>('manager_take_staged_draft');

export const onManagerStageDraft = (handler: () => void): Promise<UnlistenFn> =>
	listen('manager://stage-draft', () => handler());

export const managerTrustState = () =>
	invoke<TrustState>('manager_trust_state');

export const managerJoinDecide = (deviceId: string, accept: boolean) =>
	invoke<void>('manager_join_decide', { deviceId, accept });

export const managerRevokeDecide = (id: string, accept: boolean) =>
	invoke<void>('manager_revoke_decide', { id, accept });

export const managerRevoke = (deviceId: string) =>
	invoke<void>('manager_revoke', { deviceId });

export const managerConfirmDeviceKind = (
	deviceId: string,
	kind: 'desktop' | 'mobile',
) => invoke<void>('manager_confirm_device_kind', { deviceId, kind });

export const managerResetIdentity = () =>
	invoke<void>('manager_reset_identity');

export interface JoinCodeView {
	code: string;
	qr: string;
	expires_at_ms: number;
}

export const managerOpenJoinCode = () =>
	invoke<JoinCodeView>('manager_open_join_code');

export const managerCloseJoinCode = (expiresAtMs: number) =>
	invoke<void>('manager_close_join_code', { expiresAtMs });

export const managerJoinWithCode = (code: string) =>
	invoke<void>('manager_join_with_code', { code });

export const onManagerTrust = (handler: () => void): Promise<UnlistenFn> =>
	listen('manager://trust', () => handler());

export const managerAudit = async (): Promise<AuditEntry[]> => {
	try {
		const list = await invoke<AuditEntry[]>('manager_audit');
		return Array.isArray(list) ? list : [];
	} catch (e) {
		if (commandMissing(e)) return [];
		throw e;
	}
};

export const managerAvailableAgents = async (): Promise<
	ManagerAgentOption[]
> => {
	try {
		const list = await invoke<ManagerAgentOption[]>('manager_available_agents');
		return Array.isArray(list) ? list : [];
	} catch (e) {
		if (commandMissing(e)) return [];
		throw e;
	}
};

export const managerStart = (
	agent: string,
	top?: boolean,
	restart?: boolean,
): Promise<StartManagerResult> =>
	invoke<StartManagerResult>('manager_start', {
		agent,
		...(top !== undefined ? { top } : {}),
		...(restart ? { restart: true } : {}),
	});

export const managerSpawnProfiles = async (): Promise<SpawnProfile[]> => {
	try {
		const list = await invoke<SpawnProfile[]>('manager_spawn_profiles');
		return list && list.length > 0 ? list : DEFAULT_SPAWN_PROFILES;
	} catch (e) {
		if (commandMissing(e)) return DEFAULT_SPAWN_PROFILES;
		throw e;
	}
};

export const managerSpawnSession = (
	req: SpawnRequest,
): Promise<SpawnSessionResult> =>
	invoke<SpawnSessionResult>('manager_spawn_session', { req });

export const managerSpawnTargets = async (): Promise<SpawnTargets | null> => {
	try {
		return (await invoke<SpawnTargets | null>('manager_spawn_targets')) ?? null;
	} catch (e) {
		if (commandMissing(e)) return null;
		throw e;
	}
};

export const managerMachineShow = (): Promise<MachineLine> =>
	invoke<MachineLine>('manager_machine_show');

export const managerMachineAdd = (line: string, label: string): Promise<void> =>
	invoke<void>('manager_machine_add', { line, label });

export const managerSwitchAgent = (
	room: RoomRef,
	agent: string,
	model: string,
	keepBypass?: boolean,
): Promise<{ new_session: { id: string } }> =>
	invoke<{ new_session: { id: string } }>('manager_switch_agent', {
		room,
		agent,
		model,
		...(keepBypass ? { keepBypass: true } : {}),
	});

const commandMissing = (e: unknown) =>
	/not found|unknown command|not allowed|did not find/i.test(
		e instanceof Error ? e.message : String(e),
	);

export const managerPairLocalRunner = async (): Promise<PairResult | null> => {
	try {
		return await invoke<PairResult>('manager_pair_local_runner');
	} catch (e) {
		if (commandMissing(e)) return null;
		throw e;
	}
};

export const managerMachines = async (): Promise<ManagerMachine[]> => {
	try {
		return (await invoke<ManagerMachine[]>('manager_machines')) ?? [];
	} catch (e) {
		if (commandMissing(e)) return [];
		throw e;
	}
};

export const managerSessionSubagents = async (
	session: string,
): Promise<SubagentNode[]> => {
	try {
		const list = await invoke<SubagentNode[]>('manager_session_subagents', {
			session,
		});
		return Array.isArray(list) ? list : [];
	} catch (e) {
		if (commandMissing(e)) return [];
		throw e;
	}
};

export const managerFollowers = async (): Promise<FollowerInfo[]> => {
	try {
		return (await invoke<FollowerInfo[]>('manager_followers')) ?? [];
	} catch (e) {
		if (commandMissing(e)) return [];
		throw e;
	}
};

export const managerConnectFollowers = async (): Promise<
	FollowerResult[] | null
> => {
	try {
		return await invoke<FollowerResult[]>('manager_connect_followers');
	} catch (e) {
		if (commandMissing(e)) return null;
		throw e;
	}
};

export const managerRemotePolicy =
	async (): Promise<RemotePolicyInfo | null> => {
		try {
			return await invoke<RemotePolicyInfo>('manager_remote_policy');
		} catch (e) {
			if (commandMissing(e)) return null;
			throw e;
		}
	};

export const managerRemotePolicySet = (leader: string, ask: boolean) =>
	invoke<RemotePolicyInfo>('manager_remote_policy_set', { leader, ask });

export const managerPermitPolicy = () =>
	invoke<PermitPolicyInfo>('manager_permit_policy');

export const managerPermitPolicySet = (desktop: string) =>
	invoke<PermitPolicyInfo>('manager_permit_policy_set', { desktop });

export const managerOpenExternalUrl = (url: string) =>
	invoke<void>('manager_open_external_url', { url });

export const managerOpenAppLink = (url: string) =>
	invoke<void>('manager_open_app_link', { url });

export const managerOpenApps = async (): Promise<OpenApps | null> => {
	try {
		return await invoke<OpenApps>('manager_open_apps');
	} catch (e) {
		if (commandMissing(e)) return null;
		throw e;
	}
};

export const managerOpenUrlIn = (url: string, appId: string) =>
	invoke<void>('manager_open_url_in', { url, appId });

export interface ManagerOpenPathArgs {
	path: string;
	action: 'reveal' | 'open_default' | 'open_in';
	appId?: string;
	scope?: 'item' | 'parent' | 'folder';
}

export const managerOpenPath = (args: ManagerOpenPathArgs) =>
	invoke<void>('manager_open_path', { ...args });

export interface ManagerPtyAttachResult extends TermAttachResult {
	attachId: number;
}

export const managerPtyAttach = (
	session: string,
	handler: (frame: TermFrame) => void,
	cols: number,
	rows: number,
	machine?: string,
	roomKind?: 'session' | 'manager',
): Promise<ManagerPtyAttachResult> => {
	const onFrame = new Channel<TermFrame>();
	onFrame.onmessage = handler;
	const payload: Record<string, unknown> = { onFrame, session, cols, rows };
	if (machine) payload.machine = machine;
	if (roomKind) payload.roomKind = roomKind;
	return invoke<ManagerPtyAttachResult>('manager_pty_attach', payload);
};

export const managerPtyAck = (attachId: number, seq: number): Promise<void> =>
	invoke<void>('manager_pty_ack', { attachId, seq });

export const managerPtyInput = (
	attachId: number,
	data: string,
	binary?: boolean,
): Promise<void> =>
	invoke<void>(
		'manager_pty_input',
		binary ? { attachId, data, binary } : { attachId, data },
	);

export const managerPtyResize = (
	attachId: number,
	cols: number,
	rows: number,
): Promise<void> =>
	invoke<void>('manager_pty_resize', { attachId, cols, rows });

export const managerPtyScroll = (
	attachId: number,
	offset: number,
): Promise<void> => invoke<void>('manager_pty_scroll', { attachId, offset });

export const managerPtyDetach = (attachId: number): Promise<void> =>
	invoke<void>('manager_pty_detach', { attachId });

export const managerSessionListFiles = (
	cwd: string,
	query?: string,
	limit?: number,
): Promise<SessionFileEntry[]> =>
	invoke<SessionFileEntry[]>('manager_session_list_files', {
		cwd,
		query: query ?? null,
		limit: limit ?? null,
	});

export const managerSessionReadFile = (
	cwd: string,
	path: string,
): Promise<SessionFileContent> =>
	invoke<SessionFileContent>('manager_session_read_file', { cwd, path });

export const managerSessionWriteFile = (params: {
	cwd: string;
	path: string;
	content: string;
	expectedModifiedMs?: number;
	force?: boolean;
}): Promise<SessionFileWriteResult> =>
	invoke<SessionFileWriteResult>('manager_session_write_file', {
		cwd: params.cwd,
		path: params.path,
		content: params.content,
		expectedModifiedMs: params.expectedModifiedMs ?? null,
		force: params.force ?? null,
	});
