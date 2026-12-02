export interface VoiceRoutineInput {
	title: string;
	date: string;
	time: string;
}

export interface RoutinesAuth {
	baseUrl: string;
	token: string;
}

export const ROUTINE_REMINDER_MIN = 5;

export const buildVoiceRoutineBody = (input: VoiceRoutineInput) => ({
	title: input.title,
	scheduled_date: input.date,
	scheduled_time: input.time,
	recurrence: {
		frequency: 'NONE',
		interval: 1,
		time: input.time,
		reminder_min: ROUTINE_REMINDER_MIN,
	},
});

export const readStoredToken = (
	storage: Pick<Storage, 'getItem'> | undefined,
): string => {
	try {
		const raw = storage?.getItem('token');
		if (!raw) return '';
		const parsed: unknown = JSON.parse(raw);
		return typeof parsed === 'string' ? parsed : '';
	} catch {
		return '';
	}
};

export const createVoiceRoutine = async (
	input: VoiceRoutineInput,
	auth: RoutinesAuth,
	fetchImpl: typeof fetch = fetch,
): Promise<boolean> => {
	if (!auth.token || !auth.baseUrl) return false;
	try {
		const base = auth.baseUrl.endsWith('/') ? auth.baseUrl : `${auth.baseUrl}/`;
		const response = await fetchImpl(`${base}daily-routines/tasks/recurring`, {
			method: 'POST',
			headers: {
				'Content-Type': 'application/json',
				Accept: 'application/json',
				Authorization: `Bearer ${auth.token}`,
			},
			body: JSON.stringify(buildVoiceRoutineBody(input)),
		});
		return response.ok;
	} catch {
		return false;
	}
};
