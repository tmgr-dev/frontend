import {
	addMachineCommand,
	applyTemplate,
	canonicalAgentId,
	clearNewSessionDraft,
	DEFAULT_SPAWN_PROFILES,
	distinctChats,
	loadNewSessionDraft,
	machineOptions,
	NEW_SESSION_DRAFT_KEY,
	pairLabel,
	profilesForMachine,
	remotePolicySnippet,
	saveNewSessionDraft,
	SESSION_TEMPLATES,
	supportsBypass,
} from '../newSession';
import type { ChatMessage, SpawnProfile, SpawnRequest } from '../types';

const form: SpawnRequest = {
	agent: 'claude',
	machine: 'mac',
	folder: '',
	name: '',
	task: '',
	prompt: 'old',
};

describe('machineOptions', () => {
	it('labels the local machine This Mac and marks others linked', () => {
		const out = machineOptions(
			['mac', 'abcdefghijklmnop', 'studio'],
			[
				{ machine: 'mac', local: true },
				{ machine: 'studio', label: 'Studio' },
			],
		);
		expect(out).toEqual([
			{ id: 'mac', label: 'This Mac', linked: false },
			{ id: 'abcdefghijklmnop', label: 'abcdefghijkl', linked: false },
			{ id: 'studio', label: 'Studio', linked: true },
		]);
	});

	it('falls back to ids without pairing data', () => {
		expect(machineOptions(['mac'], [])).toEqual([
			{ id: 'mac', label: 'mac', linked: false },
		]);
	});
});

describe('applyTemplate', () => {
	it('blank clears the prompt, others fill it, unknown keeps the form', () => {
		expect(applyTemplate(form, 'blank').prompt).toBe('');
		for (const t of SESSION_TEMPLATES.slice(1))
			expect(applyTemplate(form, t.id).prompt).toBe(t.prompt);
		expect(applyTemplate(form, 'nope')).toBe(form);
	});
});

describe('distinctChats', () => {
	it('counts distinct rooms among hits', () => {
		const hit = (session?: string) =>
			({
				room: session
					? { kind: 'session', machine: 'mac', session }
					: { kind: 'manager', machine: 'mac' },
			}) as ChatMessage;
		expect(distinctChats([hit(), hit(), hit('a'), hit('a'), hit('b')])).toBe(3);
		expect(distinctChats([])).toBe(0);
	});
});

describe('spawn profiles and capabilities', () => {
	const withCustom: SpawnProfile[] = [
		...DEFAULT_SPAWN_PROFILES,
		{ id: 'my-agent', label: 'My Agent', bypass: true, builtin: false },
	];

	it('exposes all six built-ins plus user profiles locally, and all six built-ins remotely', () => {
		const local = profilesForMachine(withCustom, false);
		const remote = profilesForMachine(withCustom, true);
		expect(local.map((p) => p.id)).toEqual([
			'claude-code',
			'codex',
			'opencode',
			'agy',
			'cursor-agent',
			'aider',
			'my-agent',
		]);
		expect(remote.map((p) => p.id)).toEqual([
			'claude-code',
			'codex',
			'opencode',
			'agy',
			'cursor-agent',
			'aider',
		]);
	});

	it('maps legacy claude alias and checks per-profile bypass capability', () => {
		expect(canonicalAgentId('claude')).toBe('claude-code');
		expect(canonicalAgentId('agy')).toBe('agy');
		expect(supportsBypass(withCustom, 'claude')).toBe(true);
		expect(supportsBypass(withCustom, 'agy')).toBe(true);
		expect(supportsBypass(withCustom, 'opencode')).toBe(true);
		expect(supportsBypass(withCustom, 'cursor-agent')).toBe(false);
		expect(supportsBypass(withCustom, 'aider')).toBe(false);
		expect(supportsBypass(withCustom, 'my-agent')).toBe(true);
	});
});

describe('pairing helpers', () => {
	it('quotes the line and label for a shell', () => {
		expect(addMachineCommand('{"id":"mx_1"}', "Bob's Mac")).toBe(
			`tmgr manager machine add '{"id":"mx_1"}' --label='Bob'\\''s Mac'`,
		);
		expect(addMachineCommand('{}', '--help')).toContain("--label='--help'");
	});

	it('cuts a pairing label by characters, not UTF-16 units', () => {
		expect(Array.from(pairLabel('😀'.repeat(70)))).toHaveLength(64);
	});

	it('builds the policy snippet for the caller id', () => {
		expect(remotePolicySnippet('mx_1')).toBe(
			'accept_from = ["mx_1"]\nallow = ["list", "read", "room", "spawn_challenge", "spawn"]',
		);
	});
});

describe('new session draft storage', () => {
	const makeStorage = () => {
		const map = new Map<string, string>();
		return {
			getItem: (k: string) => map.get(k) ?? null,
			setItem: (k: string, v: string) => {
				map.set(k, v);
			},
			removeItem: (k: string) => {
				map.delete(k);
			},
		} as unknown as Storage;
	};

	it('saves, loads, and clears the draft cleanly', () => {
		const storage = makeStorage();
		expect(loadNewSessionDraft(storage)).toBeNull();
		const draft = {
			form: {
				machine: 'mx_1',
				agent: 'agy',
				model: 'gemini-4',
				folder: '/projects/app',
				task: 'TM-42',
				name: 'polish',
				prompt: 'do the thing',
				noSandbox: true,
				bypass: false,
				permissionCards: false,
				checkpoints: true,
			},
			template: 'feature',
		};
		saveNewSessionDraft(draft, storage);
		expect(loadNewSessionDraft(storage)).toEqual(draft);
		clearNewSessionDraft(storage);
		expect(loadNewSessionDraft(storage)).toBeNull();
	});

	it('returns null on malformed storage data', () => {
		const storage = makeStorage();
		storage.setItem(NEW_SESSION_DRAFT_KEY, '{bad json');
		expect(loadNewSessionDraft(storage)).toBeNull();
	});
});
