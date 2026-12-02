import { reactive } from 'vue';

export interface TalkV4Settings {
	selfCorrection: boolean;
	smartFormat: boolean;
	dictionary: string;
}

const STORAGE_KEY = 'tmgr.talkV4.settings';

export const defaultTalkV4Settings = (): TalkV4Settings => ({
	selfCorrection: true,
	smartFormat: true,
	dictionary: '',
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
