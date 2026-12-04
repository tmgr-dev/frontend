import { isRunnerSupported } from '@/runner/api';
import { invoke } from '@tauri-apps/api/core';

export type CliInstallState =
	| 'unsupported'
	| 'notBundled'
	| 'missing'
	| 'upToDate'
	| 'updateAvailable'
	| 'newerInstalled'
	| 'foreign';

export type CliServiceState = 'none' | 'ok' | 'repointNeeded' | 'foreign';

export type CliInstallNeed = 'replaceBinary' | 'repointService';

export interface CliInstallStatus {
	supported: boolean;
	reason?: string;
	state: CliInstallState;
	bundledVersion?: string;
	installedPath: string;
	installedVersion?: string;
	onPath: boolean;
	shadowedBy?: string;
	service: CliServiceState;
	servicePath?: string;
	pathHint?: string;
}

export interface CliInstallResult {
	outcome: 'installed' | 'updated' | 'unchanged' | 'needsConfirm' | 'failed';
	message: string;
	needs: CliInstallNeed[];
	warnings: string[];
	pathHint?: string;
}

export const cliInstallStatus = (): Promise<CliInstallStatus> =>
	invoke<CliInstallStatus>('cli_install_status');

export const cliInstall = (
	confirmReplace: boolean,
	registerService: boolean,
): Promise<CliInstallResult> =>
	invoke<CliInstallResult>('cli_install', { confirmReplace, registerService });

export const cliInstallRowVisible = (
	status: CliInstallStatus | null,
): boolean => {
	if (!isRunnerSupported() || !status) return false;
	return status.supported || Boolean(status.reason);
};

export const cliPathHint = (status: CliInstallStatus): string | null =>
	status.onPath ? null : status.pathHint ?? null;

export const installCliTool = async (
	registerService: boolean,
	confirm: (pending: CliInstallResult) => Promise<boolean>,
): Promise<CliInstallResult> => {
	const first = await cliInstall(false, registerService);
	if (first.outcome !== 'needsConfirm') return first;
	if (!(await confirm(first))) return first;
	return cliInstall(true, registerService);
};
