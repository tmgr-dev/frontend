import {
	cliInstall,
	cliInstallRowVisible,
	cliInstallStatus,
	cliPathHint,
	installCliTool,
	type CliInstallResult,
	type CliInstallStatus,
} from '@/utils/cliInstall';

const mockInvoke = jest.fn();
let mockIsDesktop = true;
let mockPlatform: 'macos' | 'windows' | 'linux' = 'macos';

jest.mock('@tauri-apps/api/core', () => ({
	invoke: (...args: unknown[]) => mockInvoke(...args),
}));

jest.mock('@/utils/desktop', () => ({
	isDesktopApp: () => mockIsDesktop,
	desktopPlatform: () => mockPlatform,
}));

const status = (patch: Partial<CliInstallStatus> = {}): CliInstallStatus => ({
	supported: true,
	state: 'missing',
	installedPath: '/home/example/.local/bin/tmgr',
	onPath: true,
	service: 'none',
	...patch,
});

const result = (patch: Partial<CliInstallResult> = {}): CliInstallResult => ({
	outcome: 'installed',
	message: 'Installed',
	needs: [],
	warnings: [],
	...patch,
});

beforeEach(() => {
	mockInvoke.mockReset();
	mockIsDesktop = true;
	mockPlatform = 'macos';
});

describe('cli install row visibility', () => {
	it('is hidden on web', () => {
		mockIsDesktop = false;
		expect(cliInstallRowVisible(status())).toBe(false);
	});

	it('is hidden on Windows desktop', () => {
		mockPlatform = 'windows';
		expect(cliInstallRowVisible(status())).toBe(false);
	});

	it('is hidden while the status is not loaded', () => {
		expect(cliInstallRowVisible(null)).toBe(false);
	});

	it('is shown on non-Windows desktop when supported', () => {
		expect(cliInstallRowVisible(status())).toBe(true);
	});

	it('is hidden when unsupported without a reason', () => {
		expect(
			cliInstallRowVisible(status({ supported: false, reason: undefined })),
		).toBe(false);
	});

	it('is shown with the reason when unsupported', () => {
		expect(
			cliInstallRowVisible(
				status({
					supported: false,
					reason: 'Snap builds cannot write ~/.local/bin',
				}),
			),
		).toBe(true);
	});
});

describe('cli install wrappers', () => {
	it('loads status through cli_install_status', async () => {
		mockInvoke.mockResolvedValue(status());
		await expect(cliInstallStatus()).resolves.toEqual(status());
		expect(mockInvoke).toHaveBeenCalledWith('cli_install_status');
	});

	it('passes both flags to cli_install', async () => {
		mockInvoke.mockResolvedValue(result());
		await cliInstall(true, false);
		expect(mockInvoke).toHaveBeenCalledWith('cli_install', {
			confirmReplace: true,
			registerService: false,
		});
	});
});

describe('install click', () => {
	it('installs without asking when nothing needs confirmation', async () => {
		mockInvoke.mockResolvedValueOnce(result({ outcome: 'installed' }));
		const confirm = jest.fn();

		const outcome = await installCliTool(false, confirm);

		expect(outcome.outcome).toBe('installed');
		expect(confirm).not.toHaveBeenCalled();
		expect(mockInvoke).toHaveBeenCalledTimes(1);
		expect(mockInvoke).toHaveBeenCalledWith('cli_install', {
			confirmReplace: false,
			registerService: false,
		});
	});

	it('asks for confirmation and repeats the call with confirmReplace when accepted', async () => {
		const pending = result({
			outcome: 'needsConfirm',
			needs: ['replaceBinary', 'repointService'],
		});
		mockInvoke
			.mockResolvedValueOnce(pending)
			.mockResolvedValueOnce(result({ outcome: 'updated' }));
		const confirm = jest.fn().mockResolvedValue(true);

		const outcome = await installCliTool(true, confirm);

		expect(confirm).toHaveBeenCalledWith(pending);
		expect(outcome.outcome).toBe('updated');
		expect(mockInvoke).toHaveBeenNthCalledWith(1, 'cli_install', {
			confirmReplace: false,
			registerService: true,
		});
		expect(mockInvoke).toHaveBeenNthCalledWith(2, 'cli_install', {
			confirmReplace: true,
			registerService: true,
		});
	});

	it('asks for confirmation when an installed binary still needs a service repoint', async () => {
		const pending = result({ outcome: 'updated', needs: ['repointService'] });
		mockInvoke
			.mockResolvedValueOnce(pending)
			.mockResolvedValueOnce(result({ outcome: 'updated' }));
		const confirm = jest.fn().mockResolvedValue(true);

		await installCliTool(false, confirm);

		expect(confirm).toHaveBeenCalledWith(pending);
		expect(mockInvoke).toHaveBeenNthCalledWith(2, 'cli_install', {
			confirmReplace: true,
			registerService: false,
		});
	});

	it('leaves everything untouched when the confirmation is declined', async () => {
		mockInvoke.mockResolvedValueOnce(
			result({ outcome: 'needsConfirm', needs: ['replaceBinary'] }),
		);
		const confirm = jest.fn().mockResolvedValue(false);

		const outcome = await installCliTool(false, confirm);

		expect(outcome.outcome).toBe('needsConfirm');
		expect(mockInvoke).toHaveBeenCalledTimes(1);
	});
});

describe('PATH hint', () => {
	it('shows the hint when the install folder is not on PATH', () => {
		expect(
			cliPathHint(
				status({
					onPath: false,
					pathHint: 'export PATH="$HOME/.local/bin:$PATH"',
				}),
			),
		).toBe('export PATH="$HOME/.local/bin:$PATH"');
	});

	it('shows no hint when the install folder is on PATH', () => {
		expect(
			cliPathHint(status({ onPath: true, pathHint: 'export PATH=x' })),
		).toBeNull();
	});
});
