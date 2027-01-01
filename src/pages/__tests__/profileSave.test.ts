import { compileScript, parse } from '@vue/compiler-sfc';
import { readFileSync } from 'fs';
import { join } from 'path';
import ts from 'typescript';

import { bindUserEmail, updateUser } from '@/actions/tmgr/user';
import { toast } from '@/components/ui/toast';
import { t } from '@/i18n';

jest.mock('@/actions/tmgr/user', () => ({
	bindUserEmail: jest.fn(),
	getUser: jest.fn(),
	hasPlaceholderEmail: (user?: {
		has_placeholder_email?: boolean;
		email?: string | null;
	}) =>
		Boolean(
			user?.has_placeholder_email ||
			user?.email?.endsWith('.placeholder.email'),
		),
	updateUser: jest.fn(),
}));
jest.mock('@/actions/tmgr/avatars', () => ({}));
jest.mock('@/actions/tmgr/files', () => ({}));
jest.mock('@/actions/tmgr/personas', () => ({}));
jest.mock('@/components/ui/toast', () => ({ toast: jest.fn() }));
jest.mock('@/composable/useDocumentTitle', () => ({
	setDocumentTitle: jest.fn(),
}));
for (const path of [
	'@/components/devices/SignedInDevices.vue',
	'@/components/general/UserAvatar.vue',
	'@/components/layouts/PageContainer.vue',
	'@/components/layouts/PageHeader.vue',
	'@/components/layouts/SettingsSection.vue',
	'@/components/profile/AvatarCropModal.vue',
])
	jest.mock(path, () => ({ __esModule: true, default: {} }));
jest.mock('@/components/ui/button', () => ({ Button: {} }));
jest.mock('@/components/ui/input', () => ({ Input: {} }));
jest.mock('@/components/ui/label', () => ({ Label: {} }));
jest.mock('@/components/ui/skeleton', () => ({ Skeleton: {} }));

const filename = join(__dirname, '../Profile.vue');
const { descriptor } = parse(readFileSync(filename, 'utf8'), { filename });

const loadOptions = (): Record<string, any> => {
	const script = compileScript(descriptor, { id: 'profile' });
	const code = ts.transpileModule(script.content, {
		compilerOptions: {
			module: ts.ModuleKind.CommonJS,
			target: ts.ScriptTarget.ES2020,
		},
	}).outputText;
	const module = { exports: {} as Record<string, any> };
	new Function('require', 'module', 'exports', code)(
		require,
		module,
		module.exports,
	);
	return module.exports.default;
};

const options = loadOptions();

const instance = (user: Record<string, unknown> = {}) => {
	const vm: Record<string, any> = {
		...options.data(),
		$emit: jest.fn(),
		tokensRevokedNotice: '',
	};
	vm.user = { name: 'A', ...user };
	for (const [name, fn] of Object.entries(options.computed ?? {})) {
		if (name in vm) continue;
		Object.defineProperty(vm, name, {
			get: () => (fn as Function).call(vm),
			enumerable: true,
		});
	}
	for (const [name, fn] of Object.entries(options.methods))
		vm[name] = (fn as Function).bind(vm);
	return vm;
};

const rejectWith = (error: unknown) =>
	(updateUser as jest.Mock).mockRejectedValueOnce(error);

beforeEach(() => jest.clearAllMocks());

describe('saveUser errors', () => {
	test('a response with only a message shows it in a destructive toast', async () => {
		rejectWith({
			response: { status: 403, data: { message: 'Forbidden here' } },
		});
		const vm = instance();
		await vm.saveUser();
		expect(toast).toHaveBeenCalledWith({
			title: t('settingsPages.profile.errorTitle'),
			description: 'Forbidden here',
			variant: 'destructive',
		});
		expect(vm.saving).toBe(false);
	});

	test('a network error shows the generic message', async () => {
		rejectWith(new Error('Network Error'));
		const vm = instance();
		await vm.saveUser();
		expect(toast).toHaveBeenCalledWith({
			title: t('settingsPages.profile.errorTitle'),
			description: t('settingsPages.profile.saveFailed'),
			variant: 'destructive',
		});
	});

	test('field errors render inline without a toast', async () => {
		rejectWith({
			response: {
				status: 422,
				data: { message: 'Invalid', errors: { name: ['Name is required'] } },
			},
		});
		const vm = instance();
		await vm.saveUser();
		expect(vm.errors).toEqual({ name: ['Name is required'] });
		expect(toast).not.toHaveBeenCalled();
	});

	test('a wrong current password still maps to the field without a toast', async () => {
		rejectWith({
			response: {
				status: 422,
				data: { message: 'Current password is incorrect' },
			},
		});
		const vm = instance({ password: ['new', 'val', '1'].join('-') });
		await vm.saveUser();
		expect(vm.errors).toEqual({
			current_password: ['Current password is incorrect'],
		});
		expect(toast).not.toHaveBeenCalled();
	});
});

describe('sign out of other devices checkbox', () => {
	const findCheckbox = (node: any): any => {
		if (
			node.props?.some(
				(p: any) =>
					p.name === 'data-testid' &&
					p.value?.content === 'logout-other-sessions',
			)
		)
			return node;
		for (const child of node.children ?? []) {
			const found = findCheckbox(child);
			if (found) return found;
		}
		return undefined;
	};

	const findLabel = (node: any): any => {
		if (
			node.tag === 'label' &&
			node.props?.some(
				(p: any) =>
					p.name === 'for' &&
					p.value?.content === 'profile-logout-other-sessions',
			)
		)
			return node;
		for (const child of node.children ?? []) {
			const found = findLabel(child);
			if (found) return found;
		}
		return undefined;
	};

	test('keeps its test id', () => {
		expect(findCheckbox(descriptor.template!.ast)).toBeDefined();
	});

	test('is shown only while a new password is typed', () => {
		const label = findLabel(descriptor.template!.ast);
		const vIf = label.props.find((p: any) => p.type === 7 && p.name === 'if');
		expect(vIf?.exp?.content).toBe('user.password');
	});
});

const findByTestId = (node: any, testId: string): any => {
	if (
		node.props?.some(
			(p: any) => p.name === 'data-testid' && p.value?.content === testId,
		)
	)
		return node;
	for (const child of node.children ?? []) {
		const found = findByTestId(child, testId);
		if (found) return found;
	}
	return undefined;
};

describe('social account set-password mode', () => {
	test('hides current_password field when isSettingPassword is true', () => {
		const field = findByTestId(
			descriptor.template!.ast,
			'current-password-field',
		);
		expect(field).toBeDefined();
		const vIf = field.props.find((p: any) => p.type === 7 && p.name === 'if');
		expect(vIf?.exp?.content).toBe('!isSettingPassword');
	});

	test('isSettingPassword is true only when has_password is false', () => {
		expect(
			options.computed.isSettingPassword.call({
				user: { has_password: false },
			}),
		).toBe(true);
		expect(
			options.computed.isSettingPassword.call({
				user: { has_password: true },
			}),
		).toBe(false);
		expect(options.computed.isSettingPassword.call({ user: {} })).toBe(false);
	});

	test('setting a password for a social account flips has_password and shows passwordSet toast', async () => {
		(updateUser as jest.Mock).mockResolvedValueOnce({ name: 'A' });
		const vm = instance({
			has_password: false,
			password: ['new', 'val', '1'].join('-'),
			password_confirmation: ['new', 'val', '1'].join('-'),
		});
		await vm.saveUser();
		expect(vm.user.has_password).toBe(true);
		expect(toast).toHaveBeenCalledWith({
			title: t('settingsPages.profile.passwordSet'),
			description: '',
		});
	});
});

describe('placeholder email binding UI', () => {
	test('renders bind-email section only for placeholder email users', () => {
		const section = findByTestId(
			descriptor.template!.ast,
			'bind-email-section',
		);
		expect(section).toBeDefined();
		const vIf = section.props.find((p: any) => p.type === 7 && p.name === 'if');
		expect(vIf?.exp?.content).toBe('isPlaceholderEmail');
	});

	test('detects placeholder email via flag or domain suffix', () => {
		expect(instance({ has_placeholder_email: true }).isPlaceholderEmail).toBe(
			true,
		);
		expect(
			instance({ email: '12345@telegram.placeholder.email' })
				.isPlaceholderEmail,
		).toBe(true);
		expect(
			instance({ has_placeholder_email: false, email: 'real@example.com' })
				.isPlaceholderEmail,
		).toBe(false);
	});

	test('sends confirmation link and shows banner state and toast', async () => {
		(bindUserEmail as jest.Mock).mockResolvedValueOnce({
			pending_email: 'real@example.com',
			sent: true,
		});
		const vm = instance({
			has_placeholder_email: true,
			email: '12345@telegram.placeholder.email',
		});
		vm.bindEmailInput = ' real@example.com ';

		await vm.sendBindEmail();

		expect(bindUserEmail).toHaveBeenCalledWith('real@example.com');
		expect(vm.bindEmailSentTo).toBe('real@example.com');
		expect(vm.bindEmailError).toBeNull();
		expect(vm.bindEmailSending).toBe(false);
		expect(toast).toHaveBeenCalledWith({
			title: t('settingsPages.profile.bindEmailSentTitle'),
			description: t('settingsPages.profile.bindEmailSent', {
				email: 'real@example.com',
			}),
		});
	});

	test.each([
		['email_taken', 'settingsPages.profile.bindEmailErrors.email_taken'],
		['invalid_email', 'settingsPages.profile.bindEmailErrors.invalid_email'],
		['reserved_email', 'settingsPages.profile.bindEmailErrors.reserved_email'],
		[
			'email_already_bound',
			'settingsPages.profile.bindEmailErrors.email_already_bound',
		],
	])('maps %s error to localized message', async (errorCode, key) => {
		(bindUserEmail as jest.Mock).mockRejectedValueOnce({
			response: { status: 422, data: { error: errorCode } },
		});
		const vm = instance({ has_placeholder_email: true });
		vm.bindEmailInput = 'taken@example.com';

		await vm.sendBindEmail();

		expect(vm.bindEmailError).toBe(t(key));
		expect(vm.bindEmailSending).toBe(false);
	});

	test('rejects empty email without calling the API', async () => {
		const vm = instance({ has_placeholder_email: true });
		vm.bindEmailInput = '   ';

		await vm.sendBindEmail();

		expect(bindUserEmail).not.toHaveBeenCalled();
		expect(vm.bindEmailError).toBe(
			t('settingsPages.profile.bindEmailErrors.invalid_email'),
		);
	});
});
