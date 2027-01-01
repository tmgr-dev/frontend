jest.mock('@/plugins/axios', () => ({
	__esModule: true,
	default: { put: jest.fn() },
}));
jest.mock('@/store', () => ({
	__esModule: true,
	default: { state: { token: null as any } },
}));

import $axios from '@/plugins/axios';
import store from '@/store';
import { updateUser } from '../user';

const base = { id: 1, email: 'a@b.c', role: 1, name: 'A', settings: [] };
const storage: Record<string, string> = {};

beforeEach(() => {
	jest.clearAllMocks();
	Object.keys(storage).forEach((k) => delete storage[k]);
	(global as any).localStorage = {
		getItem: (k: string) => storage[k] ?? null,
	};
	(store.state as any).token = null;
	($axios.put as jest.Mock).mockResolvedValue({ data: { data: {} } });
});

const sent = () => ($axios.put as jest.Mock).mock.calls[0][1];

test('a name-only save sends neither session field', async () => {
	storage.token = JSON.stringify({ token: 't', refresh_token: 'r1' });
	await updateUser({ ...base, password: null });
	expect(sent()).not.toHaveProperty('logout_other_sessions');
	expect(sent()).not.toHaveProperty('current_refresh_token');
});

test('a password change defaults to signing out other sessions and sends the stored refresh token', async () => {
	storage.token = JSON.stringify({ token: 't', refresh_token: 'r1' });
	await updateUser({ ...base, password: ['new', 'val', '1'].join('-') });
	expect(sent()).toMatchObject({
		logout_other_sessions: true,
		current_refresh_token: 'r1',
	});
});

test('the flag follows the option', async () => {
	await updateUser(
		{ ...base, password: ['new', 'val', '1'].join('-') },
		{ logoutOtherSessions: false },
	);
	expect(sent().logout_other_sessions).toBe(false);
});

test('falls back to the store token and omits the refresh token when there is none', async () => {
	(store.state as any).token = { token: 't', refresh_token: 'r2' };
	await updateUser({ ...base, password: ['new', 'val', '1'].join('-') });
	expect(sent().current_refresh_token).toBe('r2');

	jest.clearAllMocks();
	(store.state as any).token = { token: 't' };
	await updateUser({ ...base, password: ['new', 'val', '1'].join('-') });
	expect(sent()).not.toHaveProperty('current_refresh_token');
});

test('current_password is sent together with a new password', async () => {
	await updateUser({
		...base,
		password: ['new', 'val', '1'].join('-'),
		current_password: ['prev', '1'].join('-'),
	});
	expect(sent().current_password).toBe(['prev', '1'].join('-'));
});

test('current_password is dropped when no new password is entered', async () => {
	await updateUser({
		...base,
		password: null,
		current_password: ['prev', '1'].join('-'),
	});
	expect(sent()).not.toHaveProperty('current_password');
});

test.each([
	['an empty string', ''],
	['null', null],
	['undefined', undefined],
])(
	'a name-only save with password %s sends no password or session fields',
	async (_label, password) => {
		storage.token = JSON.stringify({ token: 't', refresh_token: 'r1' });
		await updateUser(
			{
				...base,
				name: 'New name',
				password,
				password_confirmation: '',
				current_password: '',
				logout_other_sessions: true,
				current_refresh_token: ['old', 'val'].join('-'),
			} as any,
			{ logoutOtherSessions: true },
		);
		expect(sent().name).toBe('New name');
		for (const field of [
			'password',
			'password_confirmation',
			'current_password',
			'logout_other_sessions',
			'current_refresh_token',
		])
			expect(sent()).not.toHaveProperty(field);
	},
);

test('a password change sends the password and its confirmation', async () => {
	await updateUser({
		...base,
		password: ['new', 'val', '1'].join('-'),
		password_confirmation: ['new', 'val', '1'].join('-'),
	});
	expect(sent()).toMatchObject({
		password: ['new', 'val', '1'].join('-'),
		password_confirmation: ['new', 'val', '1'].join('-'),
	});
});

test('current_password is omitted when has_password is false', async () => {
	await updateUser({
		...base,
		has_password: false,
		password: ['new', 'val', '1'].join('-'),
		password_confirmation: ['new', 'val', '1'].join('-'),
		current_password: ['old', 'val'].join('-'),
	});
	expect(sent()).toMatchObject({
		password: ['new', 'val', '1'].join('-'),
		password_confirmation: ['new', 'val', '1'].join('-'),
	});
	expect(sent()).not.toHaveProperty('current_password');
});

test('current_password is sent when has_password is true', async () => {
	await updateUser({
		...base,
		has_password: true,
		password: ['new', 'val', '1'].join('-'),
		password_confirmation: ['new', 'val', '1'].join('-'),
		current_password: ['prev', '1'].join('-'),
	});
	expect(sent().current_password).toBe(['prev', '1'].join('-'));
});
