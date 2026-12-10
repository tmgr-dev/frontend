import { reactive } from 'vue';
import * as realApi from './api';
import type { DesktopPermitPolicy, PermitPolicyInfo } from './types';

export interface PermitPolicyApi {
	policy: () => Promise<PermitPolicyInfo>;
	set: (desktop: string) => Promise<PermitPolicyInfo>;
}

const OUTDATED = 'runner_outdated';
const CHOSEN_KEY = 'manager.permitPolicy.chosen';

export interface ChosenStorage {
	getItem(key: string): string | null;
	setItem(key: string, value: string): void;
}

const defaultStorage = (): ChosenStorage | null => {
	try {
		return localStorage;
	} catch {
		return null;
	}
};

const readChosen = (storage: ChosenStorage | null): boolean => {
	try {
		return storage?.getItem(CHOSEN_KEY) === '1';
	} catch {
		return false;
	}
};

const writeChosen = (storage: ChosenStorage | null) => {
	try {
		storage?.setItem(CHOSEN_KEY, '1');
	} catch {
		return;
	}
};

const message = (e: unknown): string =>
	e instanceof Error ? e.message : String(e);

export const createPermitPolicyStore = (
	api: PermitPolicyApi,
	storage: ChosenStorage | null = defaultStorage(),
) => {
	const store = reactive({
		desktop: 'presence' as DesktopPermitPolicy,
		warning: '',
		outdated: false,
		busy: false,
		error: '',
		chosen: readChosen(storage),

		get needsAnswer(): boolean {
			return !store.chosen && store.desktop === 'presence';
		},

		get showInline(): boolean {
			return (
				store.needsAnswer ||
				store.outdated ||
				store.warning !== '' ||
				store.error !== ''
			);
		},

		apply(info: PermitPolicyInfo) {
			store.desktop = info.desktop;
			if (info.desktop !== 'presence' && !store.chosen) {
				store.chosen = true;
				writeChosen(storage);
			}
			store.warning = info.warning ?? '';
			store.outdated = false;
		},

		async refresh() {
			try {
				store.apply(await api.policy());
			} catch (e) {
				if (message(e) === OUTDATED) store.outdated = true;
			}
		},

		async setDesktop(desktop: DesktopPermitPolicy) {
			if (store.busy) return;
			store.busy = true;
			store.error = '';
			try {
				store.apply(await api.set(desktop));
				store.chosen = true;
				writeChosen(storage);
			} catch (e) {
				const text = message(e);
				if (text === OUTDATED) store.outdated = true;
				else store.error = text;
			} finally {
				store.busy = false;
			}
		},
	});
	return store;
};

export type PermitPolicyStore = ReturnType<typeof createPermitPolicyStore>;

let singleton: PermitPolicyStore | null = null;

export const usePermitPolicyStore = () => {
	singleton ??= createPermitPolicyStore({
		policy: realApi.managerPermitPolicy,
		set: realApi.managerPermitPolicySet,
	});
	return singleton;
};
