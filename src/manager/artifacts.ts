import type { ArtifactSummary } from './types';

export type ArtifactMode = 'view' | 'edit' | 'diff';

export const MAX_ARTIFACT_NAME_LEN = 128;
export const MAX_ARTIFACT_CONTENT_BYTES = 512 * 1024;

export function pickMostRecentArtifact(
	items: readonly ArtifactSummary[],
): ArtifactSummary | null {
	if (items.length === 0) return null;
	let best = items[0];
	for (let i = 1; i < items.length; i++) {
		if (items[i].updated_at_ms > best.updated_at_ms) {
			best = items[i];
		}
	}
	return best;
}

const WINDOWS_RESERVED = new Set([
	'CON',
	'PRN',
	'AUX',
	'NUL',
	'COM1',
	'COM2',
	'COM3',
	'COM4',
	'COM5',
	'COM6',
	'COM7',
	'COM8',
	'COM9',
	'LPT1',
	'LPT2',
	'LPT3',
	'LPT4',
	'LPT5',
	'LPT6',
	'LPT7',
	'LPT8',
	'LPT9',
]);

export function validArtifactName(name: string): boolean {
	if (!name || name.length > MAX_ARTIFACT_NAME_LEN) return false;
	if (
		name.startsWith('.') ||
		name.startsWith('-') ||
		name.endsWith('.') ||
		name.includes('..')
	) {
		return false;
	}
	if (!/^[A-Za-z0-9._-]+$/.test(name)) return false;
	const stem = (name.split('.')[0] ?? name).toUpperCase();
	return !WINDOWS_RESERVED.has(stem);
}

export function isMarkdownArtifact(name: string, mime?: string): boolean {
	if (mime === 'text/markdown') return true;
	const lower = name.toLowerCase();
	return lower.endsWith('.md') || lower.endsWith('.markdown');
}

export function utf8ByteLength(text: string): number {
	return new TextEncoder().encode(text).length;
}

export function formatArtifactSize(bytes: number): string {
	if (bytes < 1024) return `${bytes} B`;
	if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
	return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`;
}

function escapeQuoteLine(line: string): string {
	return line
		.replace(/([\\`*_{}[\]])/g, '\\$1')
		.replace(/^(\s*)([>#])/, '$1\\$2')
		.replace(/^(\s*)(\d+)\./, '$1$2\\.')
		.replace(/^(\s*)([-+]) /, '$1\\$2 ');
}

export function formatArtifactQuote(
	name: string,
	version: number,
	latestVersion: number,
	selectedText?: string,
): string {
	const cleaned = (selectedText ?? '').replace(/\r\n?/g, '\n').trim();
	if (cleaned) {
		const clipped =
			cleaned.length > 1500 ? `${cleaned.slice(0, 1500)}…` : cleaned;
		const body = clipped
			.split('\n')
			.map((line) => `> ${escapeQuoteLine(line)}`)
			.join('\n');
		return `[artifact:${name} v${version}]\n${body}\n\n`;
	}
	return version < latestVersion
		? `[artifact:${name} v${version}] `
		: `[artifact:${name}] `;
}

export interface DiffLine {
	kind: 'same' | 'add' | 'del';
	text: string;
}

const MAX_LCS_LINES = 1200;

export function computeLineDiff(oldText: string, newText: string): DiffLine[] {
	const a = oldText === '' ? [] : oldText.replace(/\r\n?/g, '\n').split('\n');
	const b = newText === '' ? [] : newText.replace(/\r\n?/g, '\n').split('\n');
	if (a.length === 0) {
		return b.map((text) => ({ kind: 'add', text }));
	}
	if (b.length === 0) {
		return a.map((text) => ({ kind: 'del', text }));
	}
	if (a.length > MAX_LCS_LINES || b.length > MAX_LCS_LINES) {
		const out: DiffLine[] = [];
		const maxLen = Math.max(a.length, b.length);
		for (let i = 0; i < maxLen; i++) {
			if (i < a.length && i < b.length && a[i] === b[i]) {
				out.push({ kind: 'same', text: a[i] });
			} else {
				if (i < a.length) out.push({ kind: 'del', text: a[i] });
				if (i < b.length) out.push({ kind: 'add', text: b[i] });
			}
		}
		return out;
	}

	const m = a.length;
	const n = b.length;
	const dp: Uint32Array[] = Array.from(
		{ length: m + 1 },
		() => new Uint32Array(n + 1),
	);
	for (let i = m - 1; i >= 0; i--) {
		for (let j = n - 1; j >= 0; j--) {
			dp[i][j] =
				a[i] === b[j]
					? dp[i + 1][j + 1] + 1
					: Math.max(dp[i + 1][j], dp[i][j + 1]);
		}
	}
	const out: DiffLine[] = [];
	let i = 0;
	let j = 0;
	while (i < m && j < n) {
		if (a[i] === b[j]) {
			out.push({ kind: 'same', text: a[i] });
			i++;
			j++;
		} else if (dp[i + 1][j] >= dp[i][j + 1]) {
			out.push({ kind: 'del', text: a[i] });
			i++;
		} else {
			out.push({ kind: 'add', text: b[j] });
			j++;
		}
	}
	while (i < m) out.push({ kind: 'del', text: a[i++] });
	while (j < n) out.push({ kind: 'add', text: b[j++] });
	return out;
}

export function isConflictError(err: unknown): boolean {
	const msg = err instanceof Error ? err.message : String(err ?? '');
	return /\bconflict\b/i.test(msg);
}
