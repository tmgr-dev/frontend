import { dotForRecords, rollupProgram, sessionDot, tabDot } from '../status';
import type { ProgramRecord, ProgramStateName, ShellSession } from '../types';

const rec = (state: ProgramStateName): ProgramRecord => ({
	state,
	updatedMs: 1,
});

const session = (
	program: ProgramRecord[],
	kind: 'working' | 'exited' = 'working',
): ShellSession => ({
	id: 's',
	name: 'n',
	cwd: '/',
	state: { kind, sinceMs: 0, detail: null },
	createdMs: 0,
	program,
	shell: null,
});

describe('terminal status', () => {
	it('ranks blocked over working over error over done over idle', () => {
		expect(rollupProgram([rec('idle'), rec('done'), rec('blocked')])).toBe(
			'blocked',
		);
		expect(rollupProgram([rec('done'), rec('working'), rec('error')])).toBe(
			'working',
		);
		expect(rollupProgram([rec('done'), rec('error')])).toBe('error');
		expect(rollupProgram([rec('idle'), rec('done')])).toBe('done');
		expect(rollupProgram([rec('idle')])).toBe('idle');
		expect(rollupProgram([])).toBeNull();
	});

	it('maps the rollup to a dot', () => {
		expect(dotForRecords([rec('working')])).toBe('running');
		expect(dotForRecords([rec('blocked')])).toBe('waiting');
		expect(dotForRecords([rec('idle')])).toBe('waiting');
		expect(dotForRecords([rec('done')])).toBe('done');
		expect(dotForRecords([rec('error')])).toBe('error');
		expect(dotForRecords([])).toBe('none');
		expect(dotForRecords([rec('unknown')])).toBe('none');
	});

	it('greys out an exited shell', () => {
		expect(sessionDot(session([rec('working')], 'exited'))).toBe('exited');
		expect(sessionDot(session([rec('working')]))).toBe('running');
	});

	it('rolls a tab up over its live sessions', () => {
		expect(tabDot([])).toBe('none');
		expect(tabDot([session([rec('done')]), session([rec('blocked')])])).toBe(
			'waiting',
		);
		expect(
			tabDot([session([rec('working')], 'exited'), session([rec('done')])]),
		).toBe('done');
		expect(tabDot([session([], 'exited')])).toBe('exited');
	});
});
