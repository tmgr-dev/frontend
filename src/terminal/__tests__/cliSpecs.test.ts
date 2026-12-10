import { CLI_SPECS, getSpecCandidates } from '../cliSpecs';

describe('cliSpecs', () => {
	it('includes curated specs for all core CLIs', () => {
		const names = new Set(CLI_SPECS.map((s) => s.name));
		for (const cli of [
			'git',
			'docker',
			'kubectl',
			'gh',
			'npm',
			'pnpm',
			'yarn',
			'cargo',
			'tmgr',
			'ssh',
			'systemctl',
			'brew',
		]) {
			expect(names.has(cli)).toBe(true);
		}
	});

	it('completes top-level commands with descriptions and never emits non-prefix append suffixes', () => {
		const res = getSpecCandidates('kub');
		expect(res[0]).toMatchObject({
			displayText: 'kubectl',
			insertText: 'ectl ',
			kind: 'command',
		});
		expect(res[0].description.length).toBeGreaterThan(0);

		// Non-prefix fuzzy input like 'gt' must not emit 'git ' as an append suffix
		expect(getSpecCandidates('gt')).toEqual([]);
	});

	it('completes subcommands after space and filters by prefix', () => {
		const all = getSpecCandidates('git ');
		expect(all.length).toBeGreaterThan(0);
		expect(all.some((c) => c.displayText === 'status')).toBe(true);

		const filtered = getSpecCandidates('git ch');
		expect(filtered.map((c) => c.displayText)).toEqual(
			expect.arrayContaining(['checkout', 'cherry-pick']),
		);
		expect(filtered.find((c) => c.displayText === 'checkout')?.insertText).toBe(
			'eckout ',
		);
	});

	it('completes nested subcommands like docker compose up and gh pr create', () => {
		const docker = getSpecCandidates('docker compose u');
		expect(docker[0]).toMatchObject({
			displayText: 'up',
			insertText: 'p ',
			kind: 'subcommand',
		});

		const gh = getSpecCandidates('gh pr cr');
		expect(gh[0]).toMatchObject({
			displayText: 'create',
			insertText: 'eate ',
		});
	});

	it('completes flags and hides already-used non-repeatable flags', () => {
		const flags = getSpecCandidates('git commit --am');
		expect(flags[0]).toMatchObject({
			insertText: 'end ',
			kind: 'option',
		});

		const afterUsed = getSpecCandidates('git commit --amend --am');
		expect(afterUsed.some((c) => c.displayText.includes('--amend'))).toBe(
			false,
		);
	});

	it('completes option values and curated resource args for kubectl', () => {
		const resources = getSpecCandidates('kubectl get po');
		expect(resources[0]).toMatchObject({
			displayText: 'pods',
			insertText: 'ds ',
			kind: 'arg',
		});

		const formats = getSpecCandidates('kubectl get pods -o y');
		expect(formats[0]).toMatchObject({
			displayText: 'yaml',
			insertText: 'aml ',
		});
	});

	it('completes the last command in a pipe or && chain', () => {
		const res = getSpecCandidates('git fetch && git reb');
		expect(res[0]).toMatchObject({
			displayText: 'rebase',
			insertText: 'ase ',
		});
	});

	it('returns nothing for # AI prompts or leading whitespace', () => {
		expect(getSpecCandidates('# find big files')).toEqual([]);
		expect(getSpecCandidates('   git st')).toEqual([]);
		expect(getSpecCandidates('')).toEqual([]);
	});

	it('runs synchronously in well under 5 ms', () => {
		const start = performance.now();
		for (let i = 0; i < 100; i++) {
			getSpecCandidates('kubectl get po');
			getSpecCandidates('git commit --am');
			getSpecCandidates('docker compose u');
		}
		const elapsed = performance.now() - start;
		expect(elapsed / 300).toBeLessThan(5);
	});
});
