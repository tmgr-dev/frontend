import type { ToolCall } from './types';

export type DiffKind = 'add' | 'del' | 'hunk' | 'ctx';

export interface DiffLine {
	text: string;
	kind: DiffKind;
}

const kindOf = (line: string): DiffKind => {
	if (line.startsWith('@@')) return 'hunk';
	if (line.startsWith('+')) return 'add';
	if (line.startsWith('-')) return 'del';
	return 'ctx';
};

export const diffLines = (diff: string): DiffLine[] =>
	diff.split('\n').map((text) => ({ text, kind: kindOf(text) }));

export const hasOutput = (call: ToolCall): boolean =>
	!!call.diff || !!call.result;

export const outputText = (call: ToolCall): string =>
	[call.diff, call.result].filter(Boolean).join('\n\n');
