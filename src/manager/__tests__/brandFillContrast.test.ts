import { readFileSync } from 'fs';
import { join } from 'path';

const files = [
	'manager/manager.css',
	'decisions/decisions.css',
	'outbox/outbox.css',
];

describe('text on brand-filled backgrounds', () => {
	it.each(files)(
		'%s never pairs a brand fill with the brand text token',
		(file) => {
			const css = readFileSync(join(__dirname, '..', '..', file), 'utf8');
			const rules = css.match(/[^{}]+\{[^{}]*\}/g) ?? [];
			const offenders = rules.filter(
				(r) =>
					/background(-color)?:\s*var\(--(ob-)?brand\)/.test(r) &&
					/[^-]color:\s*var\(--(ob-)?brand-fg\)/.test(r),
			);
			expect(offenders).toEqual([]);
		},
	);

	it('trust primary button uses the on-accent token', () => {
		const css = readFileSync(join(__dirname, '..', 'manager.css'), 'utf8');
		expect(css).toMatch(
			/\.manager \.trust-actions \.btn\.primary \{[^}]*color:\s*var\(--on-accent-color/,
		);
	});
});
