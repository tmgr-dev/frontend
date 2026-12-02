/** @jest-environment jsdom */
import { renderMarkdown } from '@/decisions/markdown';
import {
	computeLineDiff,
	formatArtifactQuote,
	formatArtifactSize,
	isConflictError,
	isMarkdownArtifact,
	pickMostRecentArtifact,
	validArtifactName,
} from '../artifacts';

describe('manager artifacts helpers', () => {
	it('validates canonical artifact names and rejects traversal/reserved/trailing dots', () => {
		expect(validArtifactName('plan.md')).toBe(true);
		expect(validArtifactName('schema_v2-final.sql')).toBe(true);
		expect(validArtifactName('notes')).toBe(true);

		for (const bad of [
			'',
			'.hidden',
			'-leading',
			'trailing.',
			'a..b',
			'../etc/passwd',
			'sub/file.md',
			'sub\\file.md',
			'has space.md',
			'CON',
			'con.md',
			'NUL.txt',
			'com1',
			'LPT9.json',
			'a'.repeat(129),
		]) {
			expect(validArtifactName(bad)).toBe(false);
		}
	});

	it('detects markdown artifacts by extension or MIME', () => {
		expect(isMarkdownArtifact('plan.md')).toBe(true);
		expect(isMarkdownArtifact('README.MARKDOWN')).toBe(true);
		expect(isMarkdownArtifact('notes.txt', 'text/markdown')).toBe(true);
		expect(isMarkdownArtifact('schema.sql', 'application/sql')).toBe(false);
	});

	it('formats artifact references and quotes for composer insertion', () => {
		expect(formatArtifactQuote('plan.md', 3, 3)).toBe('[artifact:plan.md] ');
		expect(formatArtifactQuote('plan.md', 1, 3)).toBe('[artifact:plan.md v1] ');
		expect(formatArtifactQuote('plan.md', 2, 3, 'line 1\n> nested')).toBe(
			'[artifact:plan.md v2]\n> line 1\n> \\> nested\n\n',
		);
	});

	it('computes line-by-line diffs cleanly', () => {
		const diff = computeLineDiff('a\nb\nc', 'a\nx\nc\nd');
		expect(diff).toEqual([
			{ kind: 'same', text: 'a' },
			{ kind: 'del', text: 'b' },
			{ kind: 'add', text: 'x' },
			{ kind: 'same', text: 'c' },
			{ kind: 'add', text: 'd' },
		]);
	});

	it('formats sizes and detects conflict errors', () => {
		expect(formatArtifactSize(512)).toBe('512 B');
		expect(formatArtifactSize(2048)).toBe('2.0 KiB');
		expect(
			isConflictError(new Error('conflict: expected v1, latest is v2')),
		).toBe(true);
		expect(isConflictError('not_found: missing')).toBe(false);
	});

	it('picks the most-recently-updated artifact summary', () => {
		expect(pickMostRecentArtifact([])).toBeNull();
		const picked = pickMostRecentArtifact([
			{
				name: 'older.md',
				mime: 'text/markdown',
				latest_version: 1,
				version_count: 1,
				updated_at_ms: 1000,
				updated_by: 'agent',
				size: 10,
				added_lines: 1,
				removed_lines: 0,
			},
			{
				name: 'today-features.md',
				mime: 'text/markdown',
				latest_version: 2,
				version_count: 2,
				updated_at_ms: 5000,
				updated_by: 'agent',
				size: 20,
				added_lines: 2,
				removed_lines: 0,
			},
			{
				name: 'mid.md',
				mime: 'text/markdown',
				latest_version: 1,
				version_count: 1,
				updated_at_ms: 3000,
				updated_by: 'user',
				size: 15,
				added_lines: 1,
				removed_lines: 0,
			},
		]);
		expect(picked?.name).toBe('today-features.md');
	});

	it('sanitizes hostile HTML and dangerous URLs when rendering markdown artifacts', () => {
		const hostile = [
			'# Report',
			'<script>alert(1)</script>',
			'<img src="x" onerror="alert(2)">',
			'[click me](javascript:alert(3))',
		].join('\n\n');
		const html = renderMarkdown(hostile);
		const parsed = new DOMParser().parseFromString(html, 'text/html');
		expect(parsed.querySelector('script')).toBeNull();
		expect(parsed.querySelector('img')).toBeNull();
		expect(parsed.querySelector('[onerror]')).toBeNull();
		expect(html).not.toMatch(/javascript:/i);
		expect(html).toContain('Report');
	});
});
