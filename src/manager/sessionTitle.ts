import { agentName } from './components/viewHelpers';
import type { RoomInfo } from './types';

export interface SessionTitle {
	text: string;
	fallback: boolean;
}

export type Translate = (
	key: string,
	params?: Record<string, string>,
) => string;

const RAW_ID = /^s_[a-z0-9]{6,}$/i;

export const isRawSessionId = (title: string): boolean =>
	RAW_ID.test(title.trim());

export interface TitleContext {
	agent?: string;
	machine?: string;
	task?: string;
}

const defaultTranslate: Translate = (key, params) =>
	key === 'manager.sessionTitle.session'
		? `${params?.agent ?? ''} session`
		: 'Closed session';

export const sessionTitle = (
	title: string | undefined,
	ctx: TitleContext = {},
	t: Translate = defaultTranslate,
): SessionTitle => {
	const clean = title?.trim() ?? '';
	if (clean && !isRawSessionId(clean)) {
		return { text: clean, fallback: false };
	}
	const name = agentName(ctx.agent);
	if (name && ctx.task) {
		return { text: `${name} \u00b7 ${ctx.task}`, fallback: true };
	}
	if (name && ctx.machine) {
		return { text: `${name} \u00b7 ${ctx.machine}`, fallback: true };
	}
	if (name) {
		return {
			text: t('manager.sessionTitle.session', { agent: name }),
			fallback: true,
		};
	}
	return { text: t('manager.sessionTitle.closed'), fallback: true };
};

export const infoTitle = (
	info: RoomInfo,
	machineLabel?: string,
	t?: Translate,
): SessionTitle =>
	sessionTitle(
		info.title,
		{
			agent: info.agent,
			machine: machineLabel ?? info.room.machine,
			task: info.task,
		},
		t,
	);
