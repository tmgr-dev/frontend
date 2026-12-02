/**
 * @jest-environment jsdom
 */
import {
	applyLiveBlockHighlights,
	computeChangedLinesAndBlocks,
} from '../artifactLiveEdit';

describe('artifactLiveEdit', () => {
	test('computes changed lines and stripped block texts for agent updates', () => {
		const prev = '# Title\n\nFirst paragraph.\n- Old item';
		const next =
			'# Title\n\nFirst paragraph.\n- New item\n\n## Added Section\nSome details.';
		const diff = computeChangedLinesAndBlocks(prev, next);

		expect(diff.changedLineIndices.has(3)).toBe(true);
		expect(diff.changedLineIndices.has(5)).toBe(true);
		expect(diff.changedLineIndices.has(6)).toBe(true);
		expect(diff.changedLineIndices.has(0)).toBe(false);
		expect(diff.changedBlockTexts).toEqual([
			'New item',
			'Added Section',
			'Some details.',
		]);
	});

	test('returns empty diff when content is unchanged', () => {
		const diff = computeChangedLinesAndBlocks('same\nlines', 'same\nlines');
		expect(diff.changedLineIndices.size).toBe(0);
		expect(diff.changedBlockTexts).toEqual([]);
	});

	test('applies and cleans up live block highlight classes on matching blocks', () => {
		const container = document.createElement('div');
		container.innerHTML =
			'<h1>Title</h1><p>Unchanged</p><p>New agent paragraph</p><ul><li>New item</li></ul>';

		const cleanup = applyLiveBlockHighlights(container, [
			'New agent paragraph',
			'New item',
		]);

		const children = Array.from(container.children);
		expect(children[0].classList.contains('artifact-live-highlight')).toBe(
			false,
		);
		expect(children[1].classList.contains('artifact-live-highlight')).toBe(
			false,
		);
		expect(children[2].classList.contains('artifact-live-highlight')).toBe(
			true,
		);
		expect(children[3].classList.contains('artifact-live-highlight')).toBe(
			true,
		);

		cleanup();
		expect(children[2].classList.contains('artifact-live-highlight')).toBe(
			false,
		);
		expect(children[3].classList.contains('artifact-live-highlight')).toBe(
			false,
		);
	});
});
