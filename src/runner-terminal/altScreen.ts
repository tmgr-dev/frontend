export type AltScreenTermLike = {
	buffer: {
		active: { type?: string };
		onBufferChange?: (callback: (buffer: { type?: string }) => void) => {
			dispose(): void;
		};
	};
	modes?: unknown;
};

const hasAlternateScreenMode = (modes: unknown): boolean =>
	typeof modes === 'object' &&
	modes !== null &&
	'alternateScreen' in modes &&
	Boolean((modes as { alternateScreen?: boolean }).alternateScreen);

export const isAlternateScreen = (term: AltScreenTermLike): boolean =>
	term.buffer.active.type === 'alternate' || hasAlternateScreenMode(term.modes);

export const watchAlternateScreen = (
	term: AltScreenTermLike,
	onChange: (active: boolean) => void,
): { dispose(): void } => {
	const disposable = term.buffer.onBufferChange?.((buf) => {
		onChange(buf.type === 'alternate' || hasAlternateScreenMode(term.modes));
	});
	onChange(isAlternateScreen(term));
	return {
		dispose() {
			disposable?.dispose();
		},
	};
};
