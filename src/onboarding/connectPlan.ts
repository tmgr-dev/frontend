export type ConnectPlan = 'mint' | 'user-error';

export interface ConnectPlanDeps {
	getUser(): Promise<unknown>;
	fetchFacts?: (keys: string[]) => Promise<Record<string, unknown>>;
}

export async function planConnect(deps: ConnectPlanDeps): Promise<ConnectPlan> {
	try {
		await deps.getUser();
	} catch {
		return 'user-error';
	}
	return 'mint';
}
