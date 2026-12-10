import type { IDecoration, IMarker, Terminal } from '@xterm/xterm';
import {
	AUTOCOMPLETE_EVENT,
	createAutocomplete,
	loadAutocompleteFlag,
	type Accepted,
	type AcceptKey,
	type AutocompleteEnv,
	type Ghost,
} from './autocomplete';
import type { HistoryStore } from './historyStore';
import {
	createLlmSuggest,
	defaultAsk,
	defaultLoadFlag,
	type LlmCursor,
	type LlmRequest,
} from './llmSuggest';
import {
	createPredictions,
	type PopupKeyResult,
	type PopupState,
} from './predictions';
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
	handle?: () => string | null;
	local?: () => boolean;
	history?: HistoryStore;
	onPopup?: (state: PopupState) => void;
	llm?: {
		ask?: (request: LlmRequest) => Promise<string | null>;
		loadFlag?: () => Promise<boolean>;
	};
}) => {
	const { term } = deps;
	const isEnabled = deps.isEnabled ?? loadAutocompleteFlag;
	const ac = createAutocomplete();
	const predictions = createPredictions({ history: deps.history });
	let marker: IMarker | null = null;
	let decoration: IDecoration | null = null;
	let shown: Ghost | null = null;
	let disposed = false;
	let editorActive = false;
	let editorAtEnd = true;
	let lastShell: ShellStateView | null = null;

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

	const emitPopup = () => {
		if (disposed || !deps.onPopup) return;
		deps.onPopup(predictions.state(env()));
	};

	const cursor = (): LlmCursor => {
		if (editorActive) {
			return {
				row: 0,
				col: 0,
				cols: term.cols,
				atEnd: editorAtEnd,
			};
		}
		const buf = term.buffer.active;
		const line =
			buf.getLine(buf.baseY + buf.cursorY)?.translateToString(false) ?? '';
		return {
			row: buf.cursorY,
			col: buf.cursorX,
			cols: term.cols,
			atEnd: line.slice(buf.cursorX).trimEnd() === '',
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

	const refresh = (settled = true) => {
		render(editorActive ? null : ac.visible(env(), settled));
		emitPopup();
	};

	const llm = createLlmSuggest({
		ask: deps.llm?.ask ?? defaultAsk,
		loadFlag: deps.llm?.loadFlag ?? defaultLoadFlag,
		handle: deps.handle ?? (() => null),
		local: deps.local ?? (() => false),
		cursor,
		offer: (offer) => {
			ac.offer(offer);
			predictions.offerLlm(offer);
			refresh();
		},
	});

	const onToggle = () => refresh();
	globalThis.addEventListener?.(AUTOCOMPLETE_EVENT, onToggle);

	return {
		onShell(state: ShellStateView) {
			lastShell = state;
			ac.update(state);
			predictions.update(state);
			render(null);
			emitPopup();
			if (!editorActive) {
				llm.onShell(state);
			}
			term.write('', () => refresh());
		},
		onEditorInput(line: string, atEnd: boolean, cwd?: string) {
			editorActive = true;
			editorAtEnd = atEnd;
			ac.hide();
			render(null);
			predictions.setEditorInput(line, atEnd, cwd);
			emitPopup();
			if (
				lastShell &&
				lastShell.integration &&
				lastShell.atPrompt &&
				atEnd &&
				!line.includes('\n')
			) {
				llm.onShell({
					...lastShell,
					cwd: cwd || lastShell.cwd,
					inputLine: line,
					suggest: undefined,
					nativeSuggest: false,
				});
			} else {
				llm.onTyped();
			}
		},
		clearEditorInput() {
			if (!editorActive) return;
			editorActive = false;
			editorAtEnd = true;
			predictions.clearEditorInput();
			emitPopup();
		},
		onWritten() {
			refresh(false);
		},
		onTyped(data: string) {
			ac.typed(data);
			predictions.typed(data);
			refresh(false);
			llm.onTyped();
		},
		onReplaced(nextLine: string) {
			ac.hide();
			predictions.replaced(nextLine);
			render(null);
			emitPopup();
			llm.onTyped();
		},
		accept(event: AcceptKey): Accepted | null {
			const hit = ac.accept(event, env());
			if (hit) {
				predictions.hide();
				render(null);
				emitPopup();
			} else {
				refresh();
			}
			return hit;
		},
		handlePopupKey(event: AcceptKey): PopupKeyResult | null {
			const res = predictions.handleKey(event, env());
			if (res) {
				if (res.kind === 'accept') {
					ac.hide();
					render(null);
				}
				emitPopup();
			}
			return res;
		},
		selectPopupIndex(index: number) {
			predictions.setSelected(index);
			emitPopup();
		},
		acceptPopupIndex(index: number): Accepted | null {
			const hit = predictions.acceptIndex(index, env());
			if (hit) {
				ac.hide();
				render(null);
				emitPopup();
			}
			return hit;
		},
		popupState(): PopupState {
			return predictions.state(env());
		},
		hide() {
			ac.hide();
			predictions.hide();
			render(null);
			emitPopup();
		},
		reset() {
			editorActive = false;
			editorAtEnd = true;
			lastShell = null;
			llm.reset();
			ac.hide();
			predictions.reset();
			render(null);
			emitPopup();
		},
		dispose() {
			globalThis.removeEventListener?.(AUTOCOMPLETE_EVENT, onToggle);
			disposed = true;
			llm.dispose();
			erase();
		},
	};
};
