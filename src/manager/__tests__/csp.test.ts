import { readFileSync } from 'fs';
import { resolve } from 'path';

const root = resolve(__dirname, '../../..');

const directive = (policy: string, name: string): string[] =>
	policy
		.split(';')
		.map((d) => d.trim().split(/\s+/))
		.find((d) => d[0] === name)
		?.slice(1) ?? [];

describe('manager window CSP', () => {
	const html = readFileSync(resolve(root, 'manager.html'), 'utf8');
	const meta = /http-equiv="Content-Security-Policy"\s+content="([^"]+)"/.exec(
		html,
	);

	it('has a meta policy', () => {
		expect(meta).not.toBeNull();
	});

	it('lets attachment previews render from blob: object URLs and nothing remote', () => {
		const img = directive(meta![1], 'img-src');
		expect(img).toEqual(expect.arrayContaining(["'self'", 'data:', 'blob:']));
		expect(img.some((s) => s === '*' || s.startsWith('http'))).toBe(false);
	});

	it('keeps the window locked down otherwise', () => {
		expect(directive(meta![1], 'default-src')).toEqual(["'self'"]);
		expect(directive(meta![1], 'script-src')).toEqual(["'self'"]);
		expect(directive(meta![1], 'frame-src')).toEqual(["'none'"]);
	});

	it('is not narrower than the Tauri policy for images it must show', () => {
		const conf = JSON.parse(
			readFileSync(resolve(root, 'src-tauri/tauri.conf.json'), 'utf8'),
		);
		expect(conf.app.security.csp['img-src']).toContain('blob:');
	});

	it('allows TMGR API and OpenAI Realtime WebRTC endpoints in both manager.html and Tauri CSP without wildcards', () => {
		const connect = directive(meta![1], 'connect-src');
		expect(connect).toEqual(
			expect.arrayContaining([
				'ipc:',
				'http://ipc.localhost',
				'https://api.tmgr.dev',
				'https://api.openai.com',
			]),
		);
		expect(connect.some((s) => s === '*' || s === 'https:')).toBe(false);

		const conf = JSON.parse(
			readFileSync(resolve(root, 'src-tauri/tauri.conf.json'), 'utf8'),
		);
		const tauriConnect: string[] = conf.app.security.csp['connect-src'];
		expect(tauriConnect).toEqual(
			expect.arrayContaining([
				'https://api.tmgr.dev',
				'https://api.openai.com',
			]),
		);
		expect(tauriConnect.some((s) => s === '*' || s === 'https:')).toBe(false);
	});
});
