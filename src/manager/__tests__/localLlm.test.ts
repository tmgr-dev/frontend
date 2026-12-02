import { DEFAULT_BUILTIN_MODEL, localLlm, statusLabel } from '../stt/localLlm';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));
jest.mock('../../utils/desktop', () => ({ isDesktopApp: () => true }));

const { invoke } = require('@tauri-apps/api/core') as { invoke: jest.Mock };
const { listen } = require('@tauri-apps/api/event') as { listen: jest.Mock };

const item = (id: string, over: Record<string, unknown> = {}) => ({
	id,
	label: id,
	badge: 'balanced',
	fileName: `${id}.gguf`,
	sizeBytes: 2_500_000_000,
	installed: false,
	installing: false,
	custom: false,
	...over,
});

const status = (over: Record<string, unknown> = {}) => ({
	state: 'stopped',
	supported: true,
	binaryInstalled: false,
	activeModelId: null,
	activeModelLabel: null,
	port: null,
	lastError: null,
	...over,
});

let catalog: ReturnType<typeof item>[];
let current: ReturnType<typeof status>;
let progressHandler: ((e: { payload: unknown }) => void) | null;

beforeEach(() => {
	catalog = [item(DEFAULT_BUILTIN_MODEL), item('gemma-4-e4b')];
	current = status();
	progressHandler = null;
	localLlm.items = [];
	localLlm.progress = {};
	localLlm.error = null;
	localLlm.loaded = false;
	localLlm.downloading = false;
	localLlm.busy = false;
	invoke.mockReset();
	listen.mockReset();
	listen.mockImplementation(async (_e: string, cb: typeof progressHandler) => {
		progressHandler = cb;
		return () => undefined;
	});
	invoke.mockImplementation(async (cmd: string) => {
		if (cmd === 'manager_llm_catalog') return catalog;
		if (cmd === 'manager_llm_status') return current;
		return undefined;
	});
});

describe('statusLabel', () => {
	it('labels each state', () => {
		expect(
			statusLabel(
				status({ state: 'running', activeModelLabel: 'Qwen 3.5 4B' }) as any,
			),
		).toBe('Running · Qwen 3.5 4B');
		expect(statusLabel(status({ state: 'starting' }) as any)).toBe('Starting…');
		expect(statusLabel(status() as any)).toBe('Stopped');
		expect(
			statusLabel(status({ state: 'error', lastError: 'boom' }) as any),
		).toBe('Error: boom');
	});
});

describe('localLlm store', () => {
	it('loads the catalog and status', async () => {
		await localLlm.refresh();
		expect(localLlm.items.map((m) => m.id)).toEqual([
			DEFAULT_BUILTIN_MODEL,
			'gemma-4-e4b',
		]);
		expect(localLlm.status.supported).toBe(true);
		expect(localLlm.loaded).toBe(true);
	});

	it('tracks download progress and refreshes when done', async () => {
		await localLlm.refresh();
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_llm_download') {
				progressHandler!({
					payload: { target: DEFAULT_BUILTIN_MODEL, received: 50, total: 200 },
				});
				expect(localLlm.progress[DEFAULT_BUILTIN_MODEL]).toBe(0.25);
				catalog[0].installed = true;
				return '/models/q.gguf';
			}
			if (cmd === 'manager_llm_catalog') return catalog;
			if (cmd === 'manager_llm_status') return current;
		});
		const ok = await localLlm.download({ modelId: DEFAULT_BUILTIN_MODEL });
		expect(ok).toBe(true);
		expect(invoke).toHaveBeenCalledWith('manager_llm_download', {
			modelId: DEFAULT_BUILTIN_MODEL,
		});
		expect(localLlm.downloading).toBe(false);
		expect(localLlm.isInstalled(DEFAULT_BUILTIN_MODEL)).toBe(true);
	});

	it('passes a custom url through', async () => {
		await localLlm.download({ customUrl: 'https://hf.co/x/y.gguf' });
		expect(invoke).toHaveBeenCalledWith('manager_llm_download', {
			customUrl: 'https://hf.co/x/y.gguf',
		});
	});

	it('does not report cancellation as an error but shows real errors', async () => {
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_llm_download') throw 'download cancelled';
			if (cmd === 'manager_llm_catalog') return catalog;
			if (cmd === 'manager_llm_status') return current;
		});
		expect(await localLlm.download({ modelId: 'gemma-4-e4b' })).toBe(false);
		expect(localLlm.error).toBeNull();
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_llm_download') throw 'disk full';
			if (cmd === 'manager_llm_catalog') return catalog;
			if (cmd === 'manager_llm_status') return current;
		});
		await localLlm.download({ modelId: 'gemma-4-e4b' });
		expect(localLlm.error).toBe('disk full');
	});

	it('cancels a download', async () => {
		await localLlm.cancel();
		expect(invoke).toHaveBeenCalledWith('manager_llm_cancel_download');
	});

	it('removes a model and refreshes', async () => {
		catalog[0].installed = true;
		await localLlm.refresh();
		catalog[0].installed = false;
		await localLlm.remove(DEFAULT_BUILTIN_MODEL);
		expect(invoke).toHaveBeenCalledWith('manager_llm_remove', {
			modelId: DEFAULT_BUILTIN_MODEL,
		});
		expect(localLlm.isInstalled(DEFAULT_BUILTIN_MODEL)).toBe(false);
	});

	it('start sets the running status', async () => {
		const running = status({
			state: 'running',
			activeModelId: DEFAULT_BUILTIN_MODEL,
			activeModelLabel: 'Qwen 3.5 4B',
		});
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_llm_start') {
				current = running;
				return running;
			}
			if (cmd === 'manager_llm_status') return current;
		});
		const ok = await localLlm.start({ modelId: DEFAULT_BUILTIN_MODEL });
		expect(ok).toBe(true);
		expect(invoke).toHaveBeenCalledWith('manager_llm_start', {
			modelId: DEFAULT_BUILTIN_MODEL,
		});
		expect(localLlm.status.state).toBe('running');
		expect(localLlm.busy).toBe(false);
	});

	it('start failure surfaces the error', async () => {
		invoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_llm_start') throw 'port busy';
			if (cmd === 'manager_llm_status')
				return status({ state: 'error', lastError: 'port busy' });
		});
		expect(await localLlm.start({ modelId: 'gemma-4-e4b' })).toBe(false);
		expect(localLlm.error).toBe('port busy');
		expect(localLlm.status.state).toBe('error');
	});

	it('stop updates the status', async () => {
		invoke.mockImplementation(async (cmd: string) =>
			cmd === 'manager_llm_stop' ? status() : undefined,
		);
		await localLlm.stop();
		expect(localLlm.status.state).toBe('stopped');
	});
});
