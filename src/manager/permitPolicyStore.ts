import { reactive } from 'vue';
import * as realApi from './api';
import type { DesktopPermitPolicy, PermitPolicyInfo } from './types';

export interface PermitPolicyApi {
	policy: () => Promise<PermitPolicyInfo>;
	set: (desktop: string) => Promise<PermitPolicyInfo>;
}

const OUTDATED = 'runner_outdated';

const message = (e: unknown): string =>
	e instanceof Error ? e.message : String(e);

export const createPermitPolicyStore = (api: PermitPolicyApi) => {
	const store = reactive({
		desktop: 'presence' as DesktopPermitPolicy,
		warning: '',
		outdated: false,
		busy: false,
		error: '',

		apply(info: PermitPolicyInfo) {
			store.desktop = info.desktop;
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
