import { readFileSync } from 'fs';
import { join } from 'path';

const css = readFileSync(join(__dirname, '..', 'terminal.css'), 'utf8');
const main = readFileSync(join(__dirname, '..', 'main.ts'), 'utf8');

describe('embedded terminal page', () => {
	it('applies the embedded class and drops drag regions', () => {
		expect(main).toContain('applyEmbeddedClass();');
		expect(main).toContain('disableDragRegions();');
	});
	it('hides its own titlebar when embedded', () => {
		expect(css).toMatch(/html\.embedded \.tm-titlebar\s*{\s*display: none;/);
	});
});
