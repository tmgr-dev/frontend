import { readPlace, writePlace } from '@/utils/placeMemory';
import { ref } from 'vue';

export type PlaceSection = 'tasks' | 'pages';

export const PLACES_STORAGE_KEY = 'tmgr.rail.places.v1';

export const restoredPath = ref<string | null>(null);

type Places = Partial<Record<PlaceSection, string>>;

const parsePlaces = (value: unknown): Places | null => {
	if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
	const { tasks, pages } = value as Record<string, unknown>;
	const places: Places = {};
	if (typeof tasks === 'string') places.tasks = tasks;
	if (typeof pages === 'string') places.pages = pages;
	return places;
};

const readAll = (): Places => readPlace(PLACES_STORAGE_KEY, parsePlaces) ?? {};

const TASK_PLACE_ROUTES: ReadonlySet<string> = new Set([
	'WorkspaceBoard',
	'WorkspaceTasksList',
	'ArchiveTasksListWithWorkspace',
	'WorkspaceCategories',
]);

export const placeSectionOf = (
	routeName: string | null | undefined,
): PlaceSection | null => {
	if (!routeName) return null;
	if (routeName.startsWith('WorkspacePage')) return 'pages';
	return TASK_PLACE_ROUTES.has(routeName) ? 'tasks' : null;
};

const inWorkspace = (path: string, workspaceCode: string): boolean =>
	path.startsWith(`/${workspaceCode}/`);

export const rememberPlace = (
	routeName: string | null | undefined,
	fullPath: string,
	workspaceCode: string | null | undefined,
): void => {
	const section = placeSectionOf(routeName);
	if (!section || !workspaceCode || !inWorkspace(fullPath, workspaceCode)) {
		return;
	}
	writePlace(PLACES_STORAGE_KEY, { ...readAll(), [section]: fullPath });
};

export const forgetPlace = (section: PlaceSection): void => {
	const { [section]: _dropped, ...rest } = readAll();
	writePlace(PLACES_STORAGE_KEY, rest);
};

export const savedPlace = (
	section: PlaceSection,
	workspaceCode: string | null | undefined,
	sectionOfPath: (path: string) => PlaceSection | null,
): string | null => {
	const path = readAll()[section];
	if (!path || !workspaceCode || !inWorkspace(path, workspaceCode)) return null;
	return sectionOfPath(path) === section ? path : null;
};
