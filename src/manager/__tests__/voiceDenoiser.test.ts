jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));

import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { defaultSttSettings, sttDenoiser, sttSettings } from '../stt/talkMode';

const mockInvoke = invoke as jest.Mock;
const mockListen = listen as jest.Mock;

describe('sttDenoiser and denoiseEnabled setting', () => {
	beforeEach(() => {
		jest.clearAllMocks();
	});

	it('refreshes, installs with progress events, cancels, and removes the denoiser model', async () => {
		let progressCb:
			((e: { payload: { received: number; total: number } }) => void) | null =
			null;
		mockListen.mockImplementation(async (_event, cb) => {
			progressCb = cb;
			return () => undefined;
		});

		let installed = false;
		mockInvoke.mockImplementation(async (cmd: string) => {
			if (cmd === 'manager_stt_denoiser_status') {
				return {
					model: 'dpdfnet-baseline',
					label: 'DPDFNet',
					supported: true,
					installed,
					installing: false,
					sizeBytes: 8_791_035,
				};
			}
			if (cmd === 'manager_stt_denoiser_install') {
				progressCb?.({ payload: { received: 4_395_518, total: 8_791_035 } });
				expect(sttDenoiser.info.progress).toBeCloseTo(0.5, 2);
				installed = true;
				return undefined;
			}
			if (cmd === 'manager_stt_denoiser_remove') {
				installed = false;
				return undefined;
			}
			if (cmd === 'manager_stt_denoiser_cancel_install') {
				return undefined;
			}
			return undefined;
		});

		await sttDenoiser.refresh();
		expect(sttDenoiser.info.installed).toBe(false);
		expect(sttDenoiser.info.supported).toBe(true);

		await sttDenoiser.install();
		expect(mockInvoke).toHaveBeenCalledWith('manager_stt_denoiser_install');
		expect(sttDenoiser.info.installed).toBe(true);

		await sttDenoiser.cancel();
		expect(mockInvoke).toHaveBeenCalledWith(
			'manager_stt_denoiser_cancel_install',
		);

		await sttDenoiser.remove();
		expect(mockInvoke).toHaveBeenCalledWith('manager_stt_denoiser_remove');
		expect(sttDenoiser.info.installed).toBe(false);
	});

	it('persists denoiseEnabled via sttSettings.patch', async () => {
		const base = {
			...defaultSttSettings(),
			hasApiKey: false,
			hasLlmApiKey: false,
		};
		mockInvoke.mockImplementation(
			async (cmd: string, args?: { input?: Record<string, unknown> }) => {
				if (cmd === 'manager_stt_settings_get') return base;
				if (cmd === 'manager_stt_settings_set') {
					return { ...base, ...(args?.input ?? {}) };
				}
				return undefined;
			},
		);

		const ok = await sttSettings.patch({ denoiseEnabled: true });
		expect(ok).toBe(true);
		expect(sttSettings.settings.denoiseEnabled).toBe(true);
		expect(mockInvoke).toHaveBeenCalledWith(
			'manager_stt_settings_set',
			expect.objectContaining({
				input: expect.objectContaining({ denoiseEnabled: true }),
			}),
		);
	});
});
