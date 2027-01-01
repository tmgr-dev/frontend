import type {
	RoutineEntry,
	RoutineLabel,
	ViewId,
	YearStats,
} from '@/types/dailyRoutine';
import type { TaskPriority } from '@/types/dashboard';
import type { LocalProfile } from '@/utils/localProfile';
import { Store } from 'vuex';

export interface UserSetting {
	id: number;
	key: string;
	name: string;
	value: string | number;
	description: string;
}

export interface User {
	desktop_app_seen_at?: string | null;
	has_avatar?: boolean;
	has_password?: boolean;
	has_placeholder_email?: boolean;
	is_local?: boolean;
	id: number;
	email: string;
	role: number;
	name: string;
	settings: UserSetting[];
}

export interface Workspace {
	id: number;
	name: string;
	code: string;
	is_default: boolean;
	type: string;
	user_id: number;
	is_local?: boolean;
	path?: string;
}

export interface WorkspaceStatus {
	id: number;
	name: string;
	color?: string;
	order?: number;
}

export interface UserSettings {
	showTooltips: boolean;
	colorScheme?: string;
}

export interface RootState {
	sessionGeneration: number;
	metaTitle: string;
	pagesEvent: { type: string; page: any; seq: number } | null;
	token: string | null;
	user: User | Record<string, never>;
	colorScheme: string;
	currentTaskIdForModal: number | null;
	createTaskInProjectCategoryId: number | null;
	taskStatusId: number | null;
	showCreatingTaskModal: boolean;
	taskPrefill: { title: string; description: string } | null;
	reloadActiveTasksKey: number;
	reloadTasksKey: number;
	appRerenderKey: number;
	workspaceStatuses: WorkspaceStatus[];
	workspaceStatusesById: Record<number, WorkspaceStatus>;
	workspaces: Workspace[];
	workspacesById: Record<number, Workspace>;
	userSettingsMap: Record<string, UserSetting>;
	userSettings: UserSettings;
	openModals: number;
	modalStack: string[];
	urlManuallyChanged: boolean;
	updatedTaskData: any | null;
	updatedTaskKey: number;
	localProfile: LocalProfile | null;
}

export interface StoreState extends RootState {
	filter: BoardFilterState;
	dailyRoutines: DailyRoutinesState;
	routineLabels: RoutineLabelsState;
}

export interface RoutineLabelsState {
	labels: RoutineLabel[];
	loaded: boolean;
}

export interface BoardFilterState {
	selectedPriorities: TaskPriority[];
	prioritySort: boolean;
	selectedCategory: number;
	searchText: string | null;
	selectedUser: number;
	selectedPersona: string;
	/** TM-1142: only blocked tasks. */
	onlyBlocked?: boolean;
}

export interface DailyRoutinesState {
	view: ViewId;
	cursor: string;
	entries: RoutineEntry[];
	yearStats: YearStats;
	isLoading: boolean;
	rangeLoading: boolean;
	yearLoading: boolean;
	rangeError: unknown;
	yearError: unknown;
	lastRange: { from: string | null; to: string | null };
}

export type AccountMode = 'cloud' | 'local' | 'none';

export interface RootGetters {
	isLoggedIn: boolean;
	accountMode: AccountMode;
	canUseApp: boolean;
	isLocalOnly: boolean;
	workspaceById: (id: number) => Workspace | undefined;
	workspaceStatusById: (id: number) => WorkspaceStatus | undefined;
	userSettingByKey: (key: string) => UserSetting | undefined;
	currentWorkspaceId: number | null;
	currentWorkspace: Workspace | null;
}

declare module 'vuex' {
	export function useStore(): Store<StoreState>;
}

declare module '@vue/runtime-core' {
	interface ComponentCustomProperties {
		$store: Store<StoreState>;
	}
}

export {};
