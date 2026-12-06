import { agentName } from './components/viewHelpers';
import type { RoomInfo } from './types';

export interface SessionTitle {
	text: string;
	fallback: boolean;
}

const RAW_ID = /^s_[a-z0-9]{6,}$/i;

export const isRawSessionId = (title: string, session?: string): boolean =>
	RAW_ID.test(title.trim()) || (!!session && title.trim() === session);

export interface TitleContext {
	agent?: string;
	machine?: string;
	session?: string;
	task?: string;
}

export const sessionTitle = (
	title: string | undefined,
	ctx: TitleContext = {},
): SessionTitle => {
	const clean = title?.trim() ?? '';
	if (clean && !isRawSessionId(clean, ctx.session)) {
		return { text: clean, fallback: false };
	}
	const name = agentName(ctx.agent);
	if (ctx.task && name)
		return { text: `${name} \u00b7 ${ctx.task}`, fallback: true };
	if (name && ctx.machine)
		return { text: `${name} \u00b7 ${ctx.machine}`, fallback: true };
	if (name) return { text: `${name} session`, fallback: true };
	return { text: 'Closed session', fallback: true };
};

export const infoTitle = (info: RoomInfo): SessionTitle =>
	sessionTitle(info.title, {
		agent: info.agent,
		machine: info.room.machine,
		session: info.room.session,
		task: info.task,
	});
