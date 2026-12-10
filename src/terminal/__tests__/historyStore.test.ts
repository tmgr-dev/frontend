import { createHistoryStore, isSafeHistoryCommand } from '../historyStore';

const makeStore = () => {
	let backing: string | null = null;
	return {
		store: createHistoryStore({
			load: () => backing,
			save: (json) => {
				backing = json;
			},
		}),
		raw: () => backing,
	};
};

describe('historyStore', () => {
	it('records commands, deduplicates by (command, cwd), and increments count', () => {
		const { store } = makeStore();
		store.record({
			command: 'git status',
			cwd: '/repo/a/',
			exitCode: 0,
			timestampMs: 1000,
		});
		store.record({
			command: 'npm test',
			cwd: '/repo/a',
			exitCode: 1,
			timestampMs: 2000,
		});
		store.record({
			command: 'git status',
			cwd: '/repo/a',
			exitCode: 0,
			timestampMs: 3000,
		});

		const all = store.all();
		expect(all).toHaveLength(2);
		expect(all[0]).toMatchObject({
			command: 'git status',
			cwd: '/repo/a',
			count: 2,
			lastUsedMs: 3000,
		});
	});

	it('never stores commands containing secrets or leading whitespace', () => {
		const { store } = makeStore();
		const fakeGh = ['ghp', 'abcdefghijklmnopqrstuvwxyz0123456789'].join('_');
		const fakeBearer = ['tok', '1234567890abcdefghij'].join('-');
		store.record({ command: '   secret-cmd', cwd: '/repo' });
		store.record({
			command: `export GITHUB_TOKEN=${fakeGh}`,
			cwd: '/repo',
		});
		store.record({
			command: `curl -H "Authorization: Bearer ${fakeBearer}" https://api.test`,
			cwd: '/repo',
		});
		store.record({ command: 'git status', cwd: '/repo' });

		expect(store.all().map((e) => e.command)).toEqual(['git status']);
	});

	it('supports fuzzy search and cwd-only filtering', () => {
		const { store } = makeStore();
		store.record({
			command: 'kubectl get pods -n prod',
			cwd: '/infra',
			exitCode: 0,
			timestampMs: 1000,
		});
		store.record({
			command: 'cargo test --test acl',
			cwd: '/app',
			exitCode: 0,
			timestampMs: 2000,
		});

		const allMatch = store.search('kpods');
		expect(allMatch.map((r) => r.entry.command)).toEqual([
			'kubectl get pods -n prod',
		]);

		const cwdOnly = store.search('', { cwd: '/app', cwdOnly: true });
		expect(cwdOnly.map((r) => r.entry.command)).toEqual([
			'cargo test --test acl',
		]);
	});

	it('rejects control characters, ESC sequences, NUL, and BiDi overrides on record and hydration', () => {
		const poisoned = JSON.stringify([
			{ command: 'echo \u001b[31mred', cwd: '/repo', lastUsedMs: 1 },
			{ command: 'ls\u0000foo', cwd: '/repo', lastUsedMs: 2 },
			{ command: 'git\u202estatus', cwd: '/repo', lastUsedMs: 3 },
			{ command: '   leading-space', cwd: '/repo', lastUsedMs: 4 },
			{ command: 'echo safe', cwd: '/repo', lastUsedMs: 5 },
		]);
		let backing: string | null = poisoned;
		const store = createHistoryStore({
			load: () => backing,
			save: (json) => {
				backing = json;
			},
		});
		expect(store.all().map((e) => e.command)).toEqual(['echo safe']);

		store.record({ command: 'echo \u001b[2J', cwd: '/repo' });
		store.record({ command: 'cmd\u0000arg', cwd: '/repo' });
		store.record({ command: 'cmd\r\nevil', cwd: '/repo' });
		store.record({ command: 'cmd\u200bhidden', cwd: '/repo' });
		expect(store.all().map((e) => e.command)).toEqual(['echo safe']);

		// Trailing CR/LF on untrimmed strings must also be rejected (prevents accidental execute on paste)
		expect(isSafeHistoryCommand('echo safe\n')).toBe(false);
		expect(isSafeHistoryCommand('echo safe\r')).toBe(false);
		expect(isSafeHistoryCommand('\necho safe')).toBe(false);
		expect(isSafeHistoryCommand('echo safe')).toBe(true);
	});

	it('returns prefix matches boosted by current cwd', () => {
		const { store } = makeStore();
		store.record({
			command: 'git push origin main',
			cwd: '/other',
			timestampMs: 5000,
		});
		store.record({
			command: 'git push origin feature',
			cwd: '/here',
			timestampMs: 1000,
		});

		const matches = store.prefixMatches('git p', { cwd: '/here' });
		expect(matches[0].command).toBe('git push origin feature');
	});
});
