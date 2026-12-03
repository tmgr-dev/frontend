import { reactive } from 'vue';

export interface TalkV4Settings {
	selfCorrection: boolean;
	smartFormat: boolean;
	dictionary: string;
	quietWhisper: boolean;
	bargeIn: boolean;
	standbyRescue: boolean;
	standbyThud: boolean;
	walkIdleMinutes: number;
	confirmDelayMs: number;
}

export const CONFIRM_DELAY_OFF = -1;
export const CONFIRM_DELAY_PRESETS_MS = [1500, 3000, 5000, 10000] as const;

const STORAGE_KEY = 'tmgr.talkV4.settings';

export const defaultTalkV4Settings = (): TalkV4Settings => ({
	selfCorrection: true,
	smartFormat: true,
	dictionary: '',
	quietWhisper: false,
	bargeIn: false,
	standbyRescue: true,
	standbyThud: true,
	walkIdleMinutes: 10,
	confirmDelayMs: 0,
});

export const sanitizeTalkV4Settings = (raw: unknown): TalkV4Settings => {
	const base = defaultTalkV4Settings();
	if (!raw || typeof raw !== 'object') return base;
	const src = raw as Partial<Record<keyof TalkV4Settings, unknown>>;
	return {
		selfCorrection:
			typeof src.selfCorrection === 'boolean'
				? src.selfCorrection
				: base.selfCorrection,
		smartFormat:
			typeof src.smartFormat === 'boolean' ? src.smartFormat : base.smartFormat,
		dictionary:
			typeof src.dictionary === 'string'
				? src.dictionary.slice(0, 20_000)
				: base.dictionary,
		quietWhisper:
			typeof src.quietWhisper === 'boolean'
				? src.quietWhisper
				: base.quietWhisper,
		bargeIn: typeof src.bargeIn === 'boolean' ? src.bargeIn : base.bargeIn,
		standbyRescue:
			typeof src.standbyRescue === 'boolean'
				? src.standbyRescue
				: base.standbyRescue,
		standbyThud:
			typeof src.standbyThud === 'boolean' ? src.standbyThud : base.standbyThud,
		walkIdleMinutes:
			typeof src.walkIdleMinutes === 'number' &&
			Number.isFinite(src.walkIdleMinutes)
				? Math.min(30, Math.max(5, Math.round(src.walkIdleMinutes)))
				: base.walkIdleMinutes,
		confirmDelayMs:
			src.confirmDelayMs === CONFIRM_DELAY_OFF ||
			(CONFIRM_DELAY_PRESETS_MS as readonly unknown[]).includes(
				src.confirmDelayMs,
			)
				? (src.confirmDelayMs as number)
				: base.confirmDelayMs,
	};
};

const readStored = (): TalkV4Settings => {
	try {
		const raw = globalThis.localStorage?.getItem(STORAGE_KEY);
		return sanitizeTalkV4Settings(raw ? JSON.parse(raw) : null);
	} catch {
		return defaultTalkV4Settings();
	}
};

export const talkV4 = reactive({
	settings: readStored(),
	update(patch: Partial<TalkV4Settings>): void {
		talkV4.settings = sanitizeTalkV4Settings({ ...talkV4.settings, ...patch });
		try {
			globalThis.localStorage?.setItem(
				STORAGE_KEY,
				JSON.stringify(talkV4.settings),
			);
		} catch {
			return;
		}
	},
});
