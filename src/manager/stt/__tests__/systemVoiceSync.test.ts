/** @jest-environment jsdom */
import { getUserSettings, patchUserSettings } from '@/actions/tmgr/user';
import store from '@/store';
import {
	defaultSystemVoiceSettings,
	systemVoice,
	type SystemVoiceSettings,
} from '../systemVoice';
import {
	exportSystemVoiceJson,
	extractPortableSystemVoiceSettings,
	importSystemVoiceJson,
	mergePortableSettings,
	parseSystemVoiceJson,
	PORTABLE_SYSTEM_VOICE_KEYS,
	pullAndMergeSystemVoiceSettings,
	pushSystemVoiceCloudSync,
	readSyncMeta,
	SYSTEM_VOICE_CLOUD_KEY,
	SYSTEM_VOICE_SYNC_STORAGE_KEY,
	writeSyncMeta,
	type SystemVoiceSyncEnvelope,
} from '../systemVoiceSync';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));
jest.mock('@tauri-apps/api/event', () => ({ listen: jest.fn() }));
jest.mock('@/actions/tmgr/user', () => ({
	getUserSettings: jest.fn(),
	patchUserSettings: jest.fn(),
}));
jest.mock('@/store', () => ({
	__esModule: true,
	default: {
		state: { userSettings: {} as Record<string, unknown> },
		getters: { isLoggedIn: true },
		commit: jest.fn((mutation: string, payload: unknown) => {
			if (mutation === 'setUserSettings') {
				(store.state as any).userSettings = payload;
			}
		}),
	},
}));

const mockedGetUserSettings = getUserSettings as jest.MockedFunction<
	typeof getUserSettings
>;
const mockedPatchUserSettings = patchUserSettings as jest.MockedFunction<
	typeof patchUserSettings
>;

beforeEach(() => {
	jest.clearAllMocks();
	globalThis.localStorage?.clear();
	systemVoice.settings = defaultSystemVoiceSettings();
	(store.state as any).userSettings = {};
	(store.getters as any).isLoggedIn = true;
});

describe('extractPortableSystemVoiceSettings', () => {
	it('includes only portable keys and strips machine-specific fields', () => {
		const full: SystemVoiceSettings = {
			...defaultSystemVoiceSettings(),
			enabled: true,
			hotkey: 'Command+Alt+K',
			triggerMode: 'toggle',
			inputDeviceName: 'MacBook Pro Microphone',
			blockedApps: ['com.apple.Terminal'],
			cues: false,
			pauseMediaDuringDictation: false,
			selectedTextRewriteEnabled: false,
			sendCommandEnabled: true,
			switchCommandEnabled: false,
			dictionaryTerms: ['TMGR', 'Hetzner'],
			replacements: [{ from: 'manul', to: 'Manul' }],
			snippets: [{ trigger: 'cal', content: 'https://cal.example.com' }],
			autoModesEnabled: false,
			appModeOverrides: [{ app: 'Slack', mode: 'chat' }],
			customModePrompts: { code: 'No trailing dot' },
			fillerCleanupEnabled: false,
			selfCorrectionEnabled: false,
			translateTargetLang: 'en',
			aliases: 'Telegram = tg',
		};

		const portable = extractPortableSystemVoiceSettings(full);
		expect(Object.keys(portable).sort()).toEqual(
			[...PORTABLE_SYSTEM_VOICE_KEYS].sort(),
		);
		expect((portable as any).inputDeviceName).toBeUndefined();
		expect((portable as any).hotkey).toBeUndefined();
		expect((portable as any).enabled).toBeUndefined();
		expect((portable as any).blockedApps).toBeUndefined();
		expect(portable.dictionaryTerms).toEqual(['TMGR', 'Hetzner']);
		expect(portable.replacements).toEqual([{ from: 'manul', to: 'Manul' }]);
		expect(portable.snippets).toEqual([
			{ trigger: 'cal', content: 'https://cal.example.com' },
		]);
		expect(portable.aliases).toBe('Telegram = tg');
	});
});

describe('mergePortableSettings', () => {
	const base = () =>
		extractPortableSystemVoiceSettings(defaultSystemVoiceSettings());

	it('fast-forwards to remote when local has no unsynced edits', () => {
		const local = {
			data: { ...base(), dictionaryTerms: ['OldTerm'] },
			updatedAt: 1000,
		};
		const remote: SystemVoiceSyncEnvelope = {
			version: 1,
			updatedAt: 2000,
			data: {
				...base(),
				dictionaryTerms: ['NewTerm'],
				translateTargetLang: 'en',
			},
		};
		const res = mergePortableSettings(local, remote, 1000);
		expect(res.direction).toBe('pull');
		expect(res.updatedAt).toBe(2000);
		expect(res.merged.dictionaryTerms).toEqual(['NewTerm']);
		expect(res.merged.translateTargetLang).toBe('en');
	});

	it('pushes local when remote has not changed since last sync', () => {
		const local = {
			data: { ...base(), dictionaryTerms: ['MacBookTerm'] },
			updatedAt: 3000,
		};
		const remote: SystemVoiceSyncEnvelope = {
			version: 1,
			updatedAt: 1000,
			data: { ...base(), dictionaryTerms: ['OldTerm'] },
		};
		const res = mergePortableSettings(local, remote, 1000);
		expect(res.direction).toBe('push');
		expect(res.updatedAt).toBe(3000);
		expect(res.merged.dictionaryTerms).toEqual(['MacBookTerm']);
	});

	it('merges concurrent edits from two Macs without losing either side', () => {
		const local = {
			data: {
				...base(),
				dictionaryTerms: ['MacBookTerm', 'Shared'],
				replacements: [
					{ from: 'k8s', to: 'Kubernetes' },
					{ from: 'tmgr', to: 'TMGR-local' },
				],
				snippets: [{ trigger: 'addr', content: 'Local Addr' }],
				customModePrompts: { code: 'Local code prompt' },
				translateTargetLang: 'ru',
			},
			updatedAt: 2000,
		};
		const remote: SystemVoiceSyncEnvelope = {
			version: 1,
			updatedAt: 2500,
			data: {
				...base(),
				dictionaryTerms: ['MacStudioTerm', 'shared'],
				replacements: [
					{ from: 'tmgr', to: 'TMGR-remote' },
					{ from: 'pg', to: 'PostgreSQL' },
				],
				snippets: [{ trigger: 'cal', content: 'https://cal.example.com' }],
				customModePrompts: { formal: 'Remote formal prompt' },
				translateTargetLang: 'en',
			},
		};
		const res = mergePortableSettings(local, remote, 1000);
		expect(res.direction).toBe('merge');
		expect(res.updatedAt).toBe(2500);
		expect(res.merged.dictionaryTerms).toEqual([
			'MacStudioTerm',
			'shared',
			'MacBookTerm',
		]);
		expect(res.merged.replacements).toEqual([
			{ from: 'tmgr', to: 'TMGR-remote' },
			{ from: 'pg', to: 'PostgreSQL' },
			{ from: 'k8s', to: 'Kubernetes' },
		]);
		expect(res.merged.snippets).toEqual([
			{ trigger: 'cal', content: 'https://cal.example.com' },
			{ trigger: 'addr', content: 'Local Addr' },
		]);
		expect(res.merged.customModePrompts).toEqual({
			code: 'Local code prompt',
			formal: 'Remote formal prompt',
		});
		expect(res.merged.translateTargetLang).toBe('en');
	});

	it('returns noop when timestamps match', () => {
		const local = { data: base(), updatedAt: 5000 };
		const remote: SystemVoiceSyncEnvelope = {
			version: 1,
			updatedAt: 5000,
			data: base(),
		};
		expect(mergePortableSettings(local, remote, 5000).direction).toBe('noop');
	});
});

describe('Export / Import JSON round-trip', () => {
	it('round-trips portable settings and ignores machine-specific fields on import', () => {
		systemVoice.update({
			inputDeviceName: 'Studio Display Microphone',
			hotkey: 'Option+Space',
			dictionaryTerms: ['GigaAM', 'DPDFNet'],
			replacements: [{ from: 'гетцнер', to: 'Hetzner' }],
			snippets: [{ trigger: 'sig', content: 'Best,\nAlex' }],
			translateTargetLang: 'en',
			aliases: 'Cursor = курсор',
		});

		const exported = exportSystemVoiceJson(systemVoice.settings, 123456);
		const parsed = JSON.parse(exported);
		expect(parsed.version).toBe(1);
		expect(parsed.updatedAt).toBe(123456);
		expect(parsed.data.inputDeviceName).toBeUndefined();
		expect(parsed.data.hotkey).toBeUndefined();

		// Inject a machine-specific field into the JSON to verify import ignores it
		parsed.data.inputDeviceName = 'Foreign Mic';
		parsed.data.hotkey = 'Control+X';
		parsed.data.enabled = true;

		// Simulate another Mac with its own local mic & hotkey
		systemVoice.settings = {
			...defaultSystemVoiceSettings(),
			inputDeviceName: 'MacBook Pro Microphone',
			hotkey: 'Control+Shift+Space',
		};

		const imported = importSystemVoiceJson(JSON.stringify(parsed), 200000);
		expect(imported.dictionaryTerms).toEqual(['GigaAM', 'DPDFNet']);
		expect(systemVoice.settings.dictionaryTerms).toEqual(['GigaAM', 'DPDFNet']);
		expect(systemVoice.settings.replacements).toEqual([
			{ from: 'гетцнер', to: 'Hetzner' },
		]);
		expect(systemVoice.settings.snippets).toEqual([
			{ trigger: 'sig', content: 'Best,\nAlex' },
		]);
		// Local machine-specific settings MUST remain untouched
		expect(systemVoice.settings.inputDeviceName).toBe('MacBook Pro Microphone');
		expect(systemVoice.settings.hotkey).toBe('Control+Shift+Space');
		expect(systemVoice.settings.enabled).toBe(false);
	});

	it('rejects malformed or unsupported backup JSON', () => {
		expect(() => parseSystemVoiceJson('not json')).toThrow('Invalid JSON');
		expect(() =>
			parseSystemVoiceJson(JSON.stringify({ version: 99, data: {} })),
		).toThrow('Unsupported');
	});
});

describe('Cloud sync via TMGR user settings', () => {
	it('pushes portable settings to patchUserSettings', async () => {
		systemVoice.update({ dictionaryTerms: ['Infisical'] });
		writeSyncMeta({ updatedAt: 4000, lastSyncedAt: 0 });
		mockedPatchUserSettings.mockResolvedValue({});

		const res = await pushSystemVoiceCloudSync(4000);
		expect(res).toEqual({ status: 'pushed', updatedAt: 4000 });
		expect(mockedPatchUserSettings).toHaveBeenCalledWith({
			[SYSTEM_VOICE_CLOUD_KEY]: expect.objectContaining({
				version: 1,
				updatedAt: 4000,
				data: expect.objectContaining({ dictionaryTerms: ['Infisical'] }),
			}),
		});
		expect(readSyncMeta()).toEqual({ updatedAt: 4000, lastSyncedAt: 4000 });
	});

	it('pulls newer remote settings and applies them locally', async () => {
		mockedGetUserSettings.mockImplementation(async () => {
			(store.state as any).userSettings = {
				[SYSTEM_VOICE_CLOUD_KEY]: {
					version: 1,
					updatedAt: 9000,
					data: {
						...extractPortableSystemVoiceSettings(defaultSystemVoiceSettings()),
						dictionaryTerms: ['SyncedTerm'],
						snippets: [{ trigger: 'hi', content: 'Hello!' }],
					},
				},
			};
		});

		const res = await pullAndMergeSystemVoiceSettings(9500);
		expect(res).toEqual({ status: 'pulled', updatedAt: 9000 });
		expect(systemVoice.settings.dictionaryTerms).toEqual(['SyncedTerm']);
		expect(systemVoice.settings.snippets).toEqual([
			{ trigger: 'hi', content: 'Hello!' },
		]);
		expect(
			JSON.parse(
				globalThis.localStorage.getItem(SYSTEM_VOICE_SYNC_STORAGE_KEY) || '{}',
			),
		).toEqual({ updatedAt: 9000, lastSyncedAt: 9000 });
	});

	it('returns offline without hitting network when logged out', async () => {
		(store.getters as any).isLoggedIn = false;
		const res = await pullAndMergeSystemVoiceSettings();
		expect(res.status).toBe('offline');
		expect(mockedGetUserSettings).not.toHaveBeenCalled();
	});
});
