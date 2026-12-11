import { FitAddon } from '@xterm/addon-fit';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import { WebLinksAddon } from '@xterm/addon-web-links';
import { Terminal } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';
import type { KeyEventLike } from './controller';

const LIGHT = {
	background: '#ffffff',
	foreground: '#1b1f24',
	cursor: '#1b1f24',
	selectionBackground: '#b6d4fe',
};
const DARK = {
	background: '#14171b',
	foreground: '#e6e9ed',
	cursor: '#e6e9ed',
	selectionBackground: '#2f4a77',
};

export const createXterm = (onLink: (uri: string) => void) => {
	const dark = window.matchMedia('(prefers-color-scheme: dark)');
	const term = new Terminal({
		scrollback: 0,
		convertEol: false,
		allowProposedApi: true,
		cursorBlink: true,
		fontSize: 13,
		fontFamily: 'Menlo, Monaco, "Courier New", monospace',
		theme: dark.matches ? DARK : LIGHT,
	});
	const fit = new FitAddon();
	term.loadAddon(fit);
	term.loadAddon(new Unicode11Addon());
	term.unicode.activeVersion = '11';
	term.loadAddon(new WebLinksAddon((_event, uri) => onLink(uri)));
	term.parser.registerOscHandler(52, () => true);
	const onScheme = (event: MediaQueryListEvent) => {
		term.options.theme = event.matches ? DARK : LIGHT;
	};
	dark.addEventListener('change', onScheme);
	return {
		term,
		fit,
		dispose() {
			dark.removeEventListener('change', onScheme);
			term.dispose();
		},
	};
};

export {
	isAlternateScreen,
	watchAlternateScreen,
	type AltScreenTermLike,
} from './altScreen';

export const wireTerminal = (
	term: Terminal,
	host: HTMLElement,
	controller: {
		handleKey(event: KeyEventLike): boolean;
		wheel(deltaY: number): void;
		onInput(data: string): void;
		onBinary(data: string): void;
		mouseTracking(): boolean;
	},
) => {
	term.attachCustomKeyEventHandler(
		(event) => !(event.type === 'keydown' && controller.handleKey(event)),
	);
	host.addEventListener(
		'wheel',
		(event) => {
			if (controller.mouseTracking()) return;
			event.preventDefault();
			event.stopPropagation();
			controller.wheel(event.deltaY);
		},
		{ capture: true, passive: false },
	);
	term.onData((data) => controller.onInput(data));
	term.onBinary((data) => controller.onBinary(data));
};
