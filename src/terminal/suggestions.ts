import type { IDecoration, IMarker, Terminal } from '@xterm/xterm';
import {
	AUTOCOMPLETE_EVENT,
	createAutocomplete,
	loadAutocompleteFlag,
	type AcceptKey,
	type AutocompleteEnv,
	type Ghost,
} from './autocomplete';
import type { ShellStateView } from './types';

export type SuggestTerm = Pick<
	Terminal,
	| 'cols'
	| 'buffer'
	| 'options'
	| 'write'
	| 'registerMarker'
	| 'registerDecoration'
>;

const GHOST_COLOR = 'rgba(128, 128, 128, 0.75)';

export const createSuggestions = (deps: {
	term: SuggestTerm;
	isScrolled: () => boolean;
	isEnabled?: () => boolean;
}) => {
	const { term } = deps;
	const isEnabled = deps.isEnabled ?? loadAutocompleteFlag;
	const ac = createAutocomplete();
	let marker: IMarker | null = null;
	let decoration: IDecoration | null = null;
	let shown: Ghost | null = null;
	let disposed = false;

	const env = (): AutocompleteEnv => {
		const buf = term.buffer.active;
		return {
			cursorRow: buf.cursorY,
			cursorCol: buf.cursorX,
			cols: term.cols,
			altScreen: buf.type === 'alternate',
			scrolled: deps.isScrolled(),
			enabled: isEnabled(),
		};
	};

	const erase = () => {
		decoration?.dispose();
		marker?.dispose();
		decoration = null;
		marker = null;
		shown = null;
	};

	const render = (ghost: Ghost | null) => {
		if (disposed) return;
		if (!ghost) {
			erase();
			return;
		}
		const width = Math.min(
			Array.from(ghost.text).length,
			term.cols - 1 - ghost.col,
		);
		if (width <= 0) {
			erase();
			return;
		}
		const text = Array.from(ghost.text).slice(0, width).join('');
		if (
			shown &&
			shown.row === ghost.row &&
			shown.col === ghost.col &&
			shown.text === text
		)
			return;
		erase();
		const next = term.registerMarker(0);
		if (!next) return;
		const deco = term.registerDecoration({ marker: next, x: ghost.col, width });
		if (!deco) {
			next.dispose();
			return;
		}
		marker = next;
		decoration = deco;
		shown = { row: ghost.row, col: ghost.col, text };
		deco.onRender((el) => {
			el.textContent = text;
			el.style.color = GHOST_COLOR;
			el.style.pointerEvents = 'none';
			el.style.whiteSpace = 'pre';
			el.style.overflow = 'hidden';
			el.style.fontFamily = term.options.fontFamily ?? '';
			el.style.fontSize = `${term.options.fontSize ?? 13}px`;
		});
	};

	const refresh = (settled = true) => render(ac.visible(env(), settled));

	const onToggle = () => refresh();
	globalThis.addEventListener?.(AUTOCOMPLETE_EVENT, onToggle);

	return {
		onShell(state: ShellStateView) {
			ac.update(state);
			render(null);
			term.write('', () => refresh());
		},
		onWritten() {
			refresh(false);
		},
		onTyped(data: string) {
			ac.typed(data);
			refresh(false);
		},
		accept(event: AcceptKey): string | null {
			const text = ac.accept(event, env());
			if (text !== null) render(null);
			else refresh();
			return text;
		},
		hide() {
			ac.hide();
			render(null);
		},
		dispose() {
			globalThis.removeEventListener?.(AUTOCOMPLETE_EVENT, onToggle);
			disposed = true;
			erase();
		},
	};
};
