import { Unicode11Addon } from '@xterm/addon-unicode11';

describe('Unicode11Addon', () => {
	it('registers unicode version 11 with width 2 for modern emoji', () => {
		const providers = new Map<string, { wcwidth(codepoint: number): number }>();
		const fakeTerm = {
			unicode: {
				register(provider: {
					version: string;
					wcwidth(codepoint: number): number;
				}) {
					providers.set(provider.version, provider);
				},
			},
		};
		const addon = new Unicode11Addon();
		addon.activate(fakeTerm as never);
		const v11 = providers.get('11');
		expect(v11).toBeDefined();
		for (const ch of ['✅', '🔴', '🤖', '✨', '⚡']) {
			expect(v11!.wcwidth(ch.codePointAt(0)!)).toBe(2);
		}
		addon.dispose();
	});
});
