import {
	buildVoiceRoutineBody,
	createVoiceRoutine,
	readStoredToken,
} from '../routinesClient';

const input = { title: 'Скинуть логи Пете', date: '2026-12-03', time: '15:20' };

describe('routinesClient', () => {
	it('builds a one-off routine body with a 5 minute reminder', () => {
		expect(buildVoiceRoutineBody(input)).toEqual({
			title: 'Скинуть логи Пете',
			scheduled_date: '2026-12-03',
			scheduled_time: '15:20',
			recurrence: {
				frequency: 'NONE',
				interval: 1,
				time: '15:20',
				reminder_min: 5,
			},
		});
	});

	it('posts to the recurring endpoint with the bearer token', async () => {
		const fetchImpl = jest.fn().mockResolvedValue({ ok: true });
		const ok = await createVoiceRoutine(
			input,
			{ baseUrl: 'https://api.example.com/api', token: 'tok' },
			fetchImpl as unknown as typeof fetch,
		);
		expect(ok).toBe(true);
		const [url, init] = fetchImpl.mock.calls[0];
		expect(url).toBe(
			'https://api.example.com/api/daily-routines/tasks/recurring',
		);
		expect(init.method).toBe('POST');
		expect(init.headers.Authorization).toBe('Bearer tok');
		expect(JSON.parse(init.body).recurrence.reminder_min).toBe(5);
	});

	it('fails without a token, on HTTP errors and on network errors', async () => {
		const never = jest.fn();
		expect(
			await createVoiceRoutine(
				input,
				{ baseUrl: 'https://x/', token: '' },
				never as unknown as typeof fetch,
			),
		).toBe(false);
		expect(never).not.toHaveBeenCalled();
		expect(
			await createVoiceRoutine(
				input,
				{ baseUrl: 'https://x/', token: 't' },
				jest.fn().mockResolvedValue({ ok: false }) as unknown as typeof fetch,
			),
		).toBe(false);
		expect(
			await createVoiceRoutine(
				input,
				{ baseUrl: 'https://x/', token: 't' },
				jest
					.fn()
					.mockRejectedValue(new Error('net')) as unknown as typeof fetch,
			),
		).toBe(false);
	});

	it('reads the JSON-encoded token and tolerates garbage', () => {
		expect(readStoredToken({ getItem: () => '"abc"' })).toBe('abc');
		expect(readStoredToken({ getItem: () => 'not json' })).toBe('');
		expect(readStoredToken({ getItem: () => null })).toBe('');
		expect(readStoredToken(undefined)).toBe('');
	});
});
