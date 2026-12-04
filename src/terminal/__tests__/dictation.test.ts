import type { AudioCaptureCallbacks } from '@/manager/stt/audioCapture';
import {
	createDictation,
	pasteDictation,
	sanitizeDictation,
} from '../dictation';
import { pasteIntoPane, registerPane } from '../paneRegistry';

jest.mock('@tauri-apps/api/core', () => ({ invoke: jest.fn() }));

describe('sanitizeDictation', () => {
	it('strips CR, LF, ESC and other C0/C1 control characters', () => {
		expect(sanitizeDictation('ls\r\nrm -rf\n')).toBe('ls rm -rf');
		expect(sanitizeDictation('a\u001b[31mb')).toBe('a[31mb');
		expect(sanitizeDictation('a\u0003b\u0007c\u007fd\u0085e\u009bf')).toBe(
			'abcdef',
		);
		expect(sanitizeDictation('one\u2028two\u2029three')).toBe('one two three');
		expect(sanitizeDictation('tab\there')).toBe('tabhere');
	});

	it('leaves plain text untouched', () => {
		expect(sanitizeDictation('git commit -m "fix: ünïcode ✓"')).toBe(
			'git commit -m "fix: ünïcode ✓"',
		);
	});

	it('returns empty for control-only input', () => {
		expect(sanitizeDictation('\r\n\u001b \n')).toBe('');
	});
});

describe('pasteDictation', () => {
	it('does not paste an empty result', () => {
		const paste = jest.fn();
		expect(pasteDictation({ paste }, '\r\n\u001b')).toBe(false);
		expect(paste).not.toHaveBeenCalled();
	});

	it('pastes the cleaned text', () => {
		const paste = jest.fn();
		expect(pasteDictation({ paste }, 'echo hi\r')).toBe(true);
		expect(paste).toHaveBeenCalledWith('echo hi');
	});
});

const flush = async () => {
	for (let i = 0; i < 10; i++) await Promise.resolve();
};

describe('terminal dictation', () => {
	const setup = (
		opts: {
			polish?: boolean;
			polishFails?: boolean;
			llmEnabled?: boolean;
			managerPolish?: boolean;
			hotkey?: 'F9' | 'Alt+Space';
		} = {},
	) => {
		const input = jest.fn();
		const paste = jest.fn();
		const unregister = registerPane('leaf', {
			pasteText: (t) => pasteDictation({ paste }, t),
			focus: () => undefined,
		});
		let cb!: AudioCaptureCallbacks;
		const capture = {
			start: jest.fn(async () => undefined),
			flushPtt: jest.fn(() => {
				cb.onSegment({
					pcm16Base64: 'AAAA',
					sampleRate: 16000,
					durationMs: 500,
				});
			}),
			stop: jest.fn(),
		};
		const polish = jest.fn(async (t: string) => {
			if (opts.polishFails) throw new Error('llm down');
			return `${t}!`;
		});
		const states: string[] = [];
		const errors: string[] = [];
		const loadSettings = jest.fn(async () => ({
			pttHotkey: opts.hotkey ?? ('Alt+Space' as const),
			language: 'auto' as const,
			techNormalize: false,
			inputDeviceId: '',
			llm: {
				enabled: opts.llmEnabled ?? true,
				baseUrl: 'x',
				model: 'm',
				allowRemote: false,
				resolveCommands: false,
				polishDictation: opts.managerPolish ?? true,
				suggestCommands: false,
				suggestCommandsOrigin: '',
			},
		}));
		const dictation = createDictation({
			loadSettings,
			createCapture: (callbacks) => {
				cb = callbacks;
				return capture;
			},
			transcribe: async () => 'hello\nworld\r',
			polish,
			prepare: (t) => t,
			paste: pasteIntoPane,
			polishEnabled: () => opts.polish ?? false,
			onState: (s) => states.push(s),
			onError: (m) => errors.push(m),
		});
		return {
			dictation,
			paste,
			input,
			capture,
			polish,
			loadSettings,
			states,
			errors,
			unregister,
		};
	};

	it('pastes sanitized text into the target pane and never sends Enter', async () => {
		const t = setup();
		await t.dictation.start('leaf');
		t.dictation.end();
		await flush();
		expect(t.paste).toHaveBeenCalledTimes(1);
		expect(t.paste).toHaveBeenCalledWith('hello world');
		expect(t.input).not.toHaveBeenCalled();
		for (const [text] of t.paste.mock.calls) {
			expect(text).not.toMatch(/[\u0000-\u001f\u007f-\u009f]/);
		}
		expect(t.polish).not.toHaveBeenCalled();
		expect(t.states).toEqual(['recording', 'transcribing', 'idle']);
		t.unregister();
	});

	it('polishes only when enabled and keeps the raw text when polish fails', async () => {
		const on = setup({ polish: true });
		await on.dictation.start('leaf');
		on.dictation.end();
		await flush();
		expect(on.paste).toHaveBeenCalledWith('hello world!');
		on.unregister();

		const failing = setup({ polish: true, polishFails: true });
		await failing.dictation.start('leaf');
		failing.dictation.end();
		await flush();
		expect(failing.paste).toHaveBeenCalledWith('hello world');
		expect(failing.errors).toEqual([]);
		failing.unregister();
	});

	it('polishes with the terminal toggle even when Manager polish is off', async () => {
		const t = setup({ polish: true, managerPolish: false });
		await t.dictation.start('leaf');
		t.dictation.end();
		await flush();
		expect(t.polish).toHaveBeenCalledTimes(1);
		expect(t.paste).toHaveBeenCalledWith('hello world!');
		t.unregister();
	});

	it('skips polish when the LLM is not configured', async () => {
		const t = setup({ polish: true, llmEnabled: false });
		await t.dictation.start('leaf');
		t.dictation.end();
		await flush();
		expect(t.polish).not.toHaveBeenCalled();
		expect(t.dictation.llmReady()).toBe(false);
		expect(t.paste).toHaveBeenCalledWith('hello world');
		t.unregister();
	});

	it('re-reads settings on every press', async () => {
		const t = setup();
		await t.dictation.start('leaf');
		t.dictation.end();
		await flush();
		await t.dictation.start('leaf');
		t.dictation.end();
		await flush();
		expect(t.loadSettings).toHaveBeenCalledTimes(2);
		t.unregister();
	});

	it('keeps the hotkey of the press when settings change mid-press', async () => {
		const t = setup({ hotkey: 'F9' });
		expect(t.dictation.heldHotkey()).toBe('Alt+Space');
		await t.dictation.start('leaf');
		expect(t.dictation.hotkey()).toBe('F9');
		expect(t.dictation.heldHotkey()).toBe('Alt+Space');
		t.dictation.end();
		expect(t.dictation.heldHotkey()).toBe('F9');
		t.unregister();
	});

	it('does nothing when released before the microphone is ready', async () => {
		const t = setup();
		const started = t.dictation.start('leaf');
		t.dictation.end();
		await started;
		await flush();
		expect(t.paste).not.toHaveBeenCalled();
		t.unregister();
	});

	it('ignores a second press while held', async () => {
		const t = setup();
		await t.dictation.start('leaf');
		await t.dictation.start('leaf');
		expect(t.capture.start).toHaveBeenCalledTimes(1);
		t.dictation.end();
		await flush();
		t.unregister();
	});
});
