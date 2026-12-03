import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { reactive } from 'vue';
import { isDesktopApp } from '../../utils/desktop';
import { resetLlmWarmup, warmUpLlm } from './voiceLlm';

export const DEFAULT_BUILTIN_MODEL = 'qwen-3.5-4b';
export const SERVER_TARGET = 'llama-server';

const PROGRESS_EVENT = 'manager://llm-progress';
const CANCELLED = /cancel/i;

export type LlmBadge = 'fast' | 'balanced' | 'quality' | 'custom';

export interface LlmCatalogItem {
	id: string;
	label: string;
	badge: LlmBadge;
	fileName: string;
	sizeBytes: number;
	installed: boolean;
	installing: boolean;
	custom: boolean;
}

export type LlmServerState = 'stopped' | 'starting' | 'running' | 'error';

export interface LlmStatus {
	state: LlmServerState;
	supported: boolean;
	binaryInstalled: boolean;
	activeModelId: string | null;
	activeModelLabel: string | null;
	port: number | null;
	lastError: string | null;
}

interface ProgressPayload {
	target: string;
	received: number;
	total: number;
}

export type LlmTranslate = (
	key: 'running' | 'starting' | 'stopped' | 'error',
	params?: { model: string },
) => string;

const english: LlmTranslate = (key, params) => {
	if (key === 'running') return `Running · ${params?.model ?? ''}`;
	if (key === 'starting') return 'Starting…';
	if (key === 'error') return 'Error';
	return 'Stopped';
};

export const statusLabel = (
	status: LlmStatus,
	translate: LlmTranslate = english,
): string => {
	if (status.state === 'running') {
		return translate('running', {
			model: status.activeModelLabel ?? status.activeModelId ?? '',
		});
	}
	if (status.state === 'starting') return translate('starting');
	if (status.state === 'error') {
		return status.lastError
			? `${translate('error')}: ${status.lastError}`
			: translate('error');
	}
	return translate('stopped');
};

const emptyStatus = (): LlmStatus => ({
	state: 'stopped',
	supported: false,
	binaryInstalled: false,
	activeModelId: null,
	activeModelLabel: null,
	port: null,
	lastError: null,
});

const createLocalLlmStore = () => {
	const store = reactive({
		items: [] as LlmCatalogItem[],
		progress: {} as Record<string, number>,
		status: emptyStatus(),
		loaded: false,
		downloading: false,
		busy: false,
		error: null as string | null,
		isInstalled(id: string): boolean {
			return store.items.some((m) => m.id === id && m.installed);
		},
		async refresh(): Promise<void> {
			if (!isDesktopApp()) {
				store.status = emptyStatus();
				store.loaded = true;
				return;
			}
			try {
				store.items = await invoke<LlmCatalogItem[]>('manager_llm_catalog');
			} catch {
				store.items = [];
			}
			try {
				store.status = await invoke<LlmStatus>('manager_llm_status');
			} catch {
				store.status = emptyStatus();
			}
			store.loaded = true;
		},
		async withProgress<T>(fn: () => Promise<T>): Promise<T> {
			const unlisten = await listen<ProgressPayload>(PROGRESS_EVENT, (e) => {
				const { target, received, total } = e.payload;
				store.progress[target] = total > 0 ? received / total : 0;
			}).catch(() => undefined);
			try {
				return await fn();
			} finally {
				unlisten?.();
			}
		},
		async download(
			source: { modelId: string } | { customUrl: string },
		): Promise<boolean> {
			if (store.downloading) return false;
			store.downloading = true;
			store.error = null;
			if ('modelId' in source) store.progress[source.modelId] = 0;
			try {
				await store.withProgress(() =>
					invoke('manager_llm_download', { ...source }),
				);
				return true;
			} catch (e) {
				const reason = String(e);
				if (!CANCELLED.test(reason)) store.error = reason;
				return false;
			} finally {
				store.downloading = false;
				store.progress = {};
				await store.refresh();
			}
		},
		async cancel(): Promise<void> {
			try {
				await invoke('manager_llm_cancel_download');
			} catch (e) {
				store.error = String(e);
			}
		},
		async remove(modelId: string): Promise<void> {
			store.error = null;
			try {
				await invoke('manager_llm_remove', { modelId });
			} catch (e) {
				store.error = String(e);
			}
			await store.refresh();
		},
		async start(args: {
			modelId?: string;
			customPath?: string;
		}): Promise<boolean> {
			if (store.busy) return false;
			store.busy = true;
			store.error = null;
			store.status = { ...store.status, state: 'starting' };
			try {
				store.status = await store.withProgress(() =>
					invoke<LlmStatus>('manager_llm_start', { ...args }),
				);
				const running = store.status.state === 'running';
				if (running) {
					resetLlmWarmup();
					void warmUpLlm().catch(() => undefined);
				}
				return running;
			} catch (e) {
				store.error = String(e);
				return false;
			} finally {
				store.busy = false;
				store.progress = {};
				try {
					store.status = await invoke<LlmStatus>('manager_llm_status');
				} catch {
					store.status = { ...store.status, state: 'error' };
				}
			}
		},
		async stop(): Promise<void> {
			store.error = null;
			try {
				store.status = await invoke<LlmStatus>('manager_llm_stop');
			} catch (e) {
				store.error = String(e);
			}
		},
	});
	return store;
};

export const localLlm = createLocalLlmStore();
