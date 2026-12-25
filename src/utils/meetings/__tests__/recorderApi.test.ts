const invoke = jest.fn();
const listen = jest.fn();

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => invoke(...args),
}));
jest.mock('@tauri-apps/api/event', () => ({
	listen: (...args: unknown[]) => listen(...args),
}));

import * as api from '../recorderApi';

beforeEach(() => {
	invoke.mockReset();
	invoke.mockResolvedValue(null);
	listen.mockReset();
});

describe('recorder api wrappers', () => {
	it.each([
		['recorderStatus', [], 'recorder_status', undefined],
		['recorderStart', [], 'recorder_start', {}],
		['recorderStart', ['Standup'], 'recorder_start', { title: 'Standup' }],
		['recorderStop', [], 'recorder_stop', undefined],
		['recorderList', [], 'recorder_list', undefined],
		['recorderGet', ['r1'], 'recorder_get', { id: 'r1' }],
		['recorderTranscribe', ['r1'], 'recorder_transcribe', { id: 'r1' }],
		[
			'recorderTranscribe',
			['r1', true],
			'recorder_transcribe',
			{ id: 'r1', resume: true },
		],
		[
			'recorderTranscribe',
			['r1', false, 'gigaam'],
			'recorder_transcribe',
			{ id: 'r1', model: 'gigaam' },
		],
		[
			'recorderTranscribe',
			['r1', true, 'external'],
			'recorder_transcribe',
			{ id: 'r1', resume: true, model: 'external' },
		],
		[
			'recorderNoteAdd',
			['hi', 'task'],
			'recorder_note_add',
			{ text: 'hi', tag: 'task' },
		],
		['recorderSetMuted', [true], 'recorder_set_muted', { muted: true }],
		['recorderSetConsent', [true], 'recorder_set_consent', { consent: true }],
		[
			'recorderExport',
			['r1', 'md'],
			'recorder_export',
			{ id: 'r1', kind: 'md' },
		],
		['recorderLlmStatus', [], 'recorder_llm_status', undefined],
		['recorderProcess', ['r1'], 'recorder_process', { id: 'r1' }],
		[
			'recorderProcess',
			['r1', 'host.example'],
			'recorder_process',
			{ id: 'r1', confirmHost: 'host.example' },
		],
		['recorderProcessCancel', [], 'recorder_process_cancel', undefined],
		['recorderCancel', [], 'recorder_cancel', undefined],
		[
			'recorderDelete',
			['r1', true],
			'recorder_delete',
			{
				id: 'r1',
				audioOnly: true,
			},
		],
		[
			'recorderDelete',
			['r1', false],
			'recorder_delete',
			{
				id: 'r1',
				audioOnly: false,
			},
		],
		['recorderSelftest', [], 'recorder_selftest', undefined],
	] as const)('%s calls %s', async (name, args, command, payload) => {
		await (api[name] as (...values: unknown[]) => Promise<unknown>)(...args);

		expect(invoke).toHaveBeenCalledTimes(1);
		expect(invoke).toHaveBeenCalledWith(command, payload);
	});

	it('returns the invoke result unchanged', async () => {
		const status = { supported: true, state: 'idle' };
		invoke.mockResolvedValueOnce(status);

		await expect(api.recorderStatus()).resolves.toBe(status);
	});
});

describe('listenProgress', () => {
	it('subscribes to the progress event and forwards payloads', async () => {
		const unlisten = jest.fn();
		let handler: ((event: { payload: unknown }) => void) | undefined;
		listen.mockImplementationOnce((_name, fn) => {
			handler = fn;
			return Promise.resolve(unlisten);
		});
		const callback = jest.fn();

		const stop = await api.listenProgress(callback);
		const payload = {
			id: 'r1',
			phase: 'transcribing',
			doneMs: 10,
			totalMs: 100,
		};
		handler?.({ payload });

		expect(listen).toHaveBeenCalledWith(
			'recorder://progress',
			expect.any(Function),
		);
		expect(callback).toHaveBeenCalledWith(payload);
		expect(stop).toBe(unlisten);
	});
});
