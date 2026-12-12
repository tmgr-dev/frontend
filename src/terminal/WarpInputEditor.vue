<template>
	<div
		class="wi-wrap"
		:class="{ 'ai-mode': inputMode === 'ai' }"
		data-testid="warp-input-editor"
		@mousedown.stop="$emit('focus-pane')"
	>
		<div class="wi-ctx">
			<div
				class="wi-seg"
				role="group"
				aria-label="Input mode"
				data-testid="warp-input-mode-seg"
			>
				<button
					type="button"
					class="wi-seg-btn"
					:class="{ on: inputMode === 'shell' }"
					:aria-pressed="inputMode === 'shell'"
					data-testid="warp-mode-shell"
					@mousedown.prevent
					@click="setInputMode('shell')"
				>
					$ Shell
				</button>
				<button
					type="button"
					class="wi-seg-btn ai-btn"
					:class="{ on: inputMode === 'ai' }"
					:aria-pressed="inputMode === 'ai'"
					:title="`Natural-language AI command mode (${aiHint} or # prompt)`"
					data-testid="warp-mode-ai"
					@mousedown.prevent
					@click="setInputMode('ai')"
				>
					# AI
				</button>
			</div>
			<span class="wi-cwd" :title="cwd || '~'">{{ displayCwd }}</span>
			<span
				v-if="gitBranch"
				class="wi-branch"
				:title="`Git branch: ${gitBranch}`"
			>
				git:({{ gitBranch }})
			</span>
			<span
				v-if="running"
				class="wi-running"
				data-testid="warp-running-hint"
				title="Command running — press Ctrl+C to interrupt, or switch to Raw PTY for stdin prompts"
			>
				● running · ^C
			</span>
			<button
				v-if="running"
				type="button"
				class="wi-chip"
				title="Switch to interactive Raw PTY for stdin prompts or REPLs"
				data-testid="warp-running-raw-pty"
				@mousedown.prevent
				@click="$emit('toggle-mode')"
			>
				Raw PTY
			</button>
			<span
				v-else-if="lastExit !== null"
				class="wi-exit"
				:class="lastExit === 0 ? 'ok' : 'err'"
				:title="`Last exit code: ${lastExit}`"
			>
				{{ lastExit === 0 ? '✓ 0' : `✗ ${lastExit}` }}
			</span>
			<span class="wi-spacer"></span>
			<button
				type="button"
				class="wi-chip"
				title="Fuzzy command history (Ctrl+R)"
				data-testid="warp-history-chip"
				@mousedown.prevent
				@click="$emit('open-history')"
			>
				{{ historyHint }}
			</button>
			<button
				type="button"
				class="wi-chip"
				:title="`Switch to Classic xterm (${toggleHint})`"
				data-testid="warp-mode-toggle"
				@mousedown.prevent
				@click="$emit('toggle-mode')"
			>
				{{ toggleHint }}
			</button>
		</div>
		<div class="wi-row">
			<span
				class="wi-prompt"
				:class="inputMode === 'ai' ? 'ai' : 'shell'"
				aria-hidden="true"
			>
				{{ inputMode === 'ai' ? '#' : '❯' }}
			</span>
			<div ref="editorHost" class="wi-cm"></div>
		</div>
	</div>
</template>

<script lang="ts">
	import {
		defaultKeymap,
		history,
		historyKeymap,
		insertNewlineAndIndent,
	} from '@codemirror/commands';
	import {
		HighlightStyle,
		LanguageDescription,
		syntaxHighlighting,
	} from '@codemirror/language';
	import { languages } from '@codemirror/language-data';
	import { Compartment, EditorState, Prec } from '@codemirror/state';
	import {
		drawSelection,
		EditorView,
		keymap,
		placeholder,
	} from '@codemirror/view';
	import { tags } from '@lezer/highlight';
	import {
		computed,
		defineComponent,
		onBeforeUnmount,
		onMounted,
		ref,
		type PropType,
	} from 'vue';
	import { formatPromptCwd } from './warpInput';

	export interface WarpEditorChange {
		text: string;
		atEnd: boolean;
		cursorCoords: { left: number; top: number } | null;
	}

	export type WarpEditorInputMode = 'shell' | 'ai';

	const SHELL_PLACEHOLDER =
		'Type a command (Tab for specs, Shift+Enter newline)...';
	const AI_PLACEHOLDER = 'Describe what you want to do in plain language...';

	const shellHighlight = HighlightStyle.define([
		{
			tag: [tags.keyword, tags.controlKeyword],
			color: 'var(--tm-warp-accent)',
			fontWeight: '600',
		},
		{ tag: [tags.string, tags.special(tags.string)], color: 'var(--tm-green)' },
		{ tag: [tags.variableName, tags.propertyName], color: 'var(--tm-amber)' },
		{ tag: [tags.number, tags.atom], color: 'var(--tm-amber)' },
		{ tag: [tags.comment], color: 'var(--tm-muted)', fontStyle: 'italic' },
		{ tag: [tags.operator, tags.punctuation], color: 'var(--tm-muted)' },
		{ tag: [tags.invalid], color: 'var(--tm-red)' },
	]);

	const editorTheme = EditorView.theme({
		'&': {
			backgroundColor: 'transparent',
			color: 'var(--tm-warp-cmd)',
			fontSize: '13px',
			fontFamily: 'Menlo, Monaco, "JetBrains Mono", "Courier New", monospace',
			maxHeight: '140px',
			width: '100%',
			border: 'none',
			outline: 'none',
		},
		'&.cm-focused': {
			outline: 'none',
		},
		'.cm-scroller': {
			overflow: 'auto',
			fontFamily: 'inherit',
			lineHeight: '1.45',
		},
		'.cm-content': {
			padding: '1px 0',
			caretColor: 'var(--tm-warp-cmd)',
		},
		'.cm-line': {
			padding: '0',
		},
		'.cm-placeholder': {
			color: 'var(--tm-warp-muted)',
		},
		'.cm-cursor, .cm-dropCursor': {
			borderLeftColor: 'var(--tm-warp-cmd)',
		},
		'&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection':
			{
				backgroundColor:
					'color-mix(in srgb, var(--tm-warp-accent) 28%, transparent)',
			},
	});

	export default defineComponent({
		name: 'WarpInputEditor',
		props: {
			cwd: { type: String, default: '' },
			gitBranch: { type: String, default: '' },
			lastExit: {
				type: Number as PropType<number | null>,
				default: null,
			},
			running: { type: Boolean, default: false },
			toggleHint: { type: String, default: '⌘⇧I' },
			historyHint: { type: String, default: '⌘R' },
			aiHint: { type: String, default: '# prompt' },
			historyNavPrev: {
				type: Function as PropType<(current: string) => string | null>,
				default: undefined,
			},
			historyNavNext: {
				type: Function as PropType<() => string | null>,
				default: undefined,
			},
		},
		emits: {
			submit: (_command: string) => true,
			'submit-ai': (_prompt: string) => true,
			change: (_payload: WarpEditorChange) => true,
			'toggle-mode': () => true,
			'open-ai': () => true,
			'open-history': () => true,
			'focus-pane': () => true,
			interrupt: () => true,
		},
		setup(props, { emit, expose }) {
			const editorHost = ref<HTMLElement | null>(null);
			const inputMode = ref<WarpEditorInputMode>('shell');
			const languageCompartment = new Compartment();
			const placeholderCompartment = new Compartment();
			let view: EditorView | null = null;
			let disposed = false;

			const displayCwd = computed(() => formatPromptCwd(props.cwd));

			const setInputMode = (mode: WarpEditorInputMode) => {
				if (inputMode.value !== mode) {
					inputMode.value = mode;
					if (view) {
						view.dispatch({
							effects: placeholderCompartment.reconfigure(
								placeholder(mode === 'ai' ? AI_PLACEHOLDER : SHELL_PLACEHOLDER),
							),
						});
					}
				}
				view?.focus();
			};

			const readCursorCoords = (
				ed: EditorView,
			): { left: number; top: number } | null => {
				try {
					const pos = ed.state.selection.main.head;
					const coords = ed.coordsAtPos(pos);
					if (coords) {
						return { left: coords.left, top: coords.top };
					}
				} catch {}
				const rect = editorHost.value?.getBoundingClientRect();
				return rect ? { left: rect.left, top: rect.top } : null;
			};

			const emitChange = (ed: EditorView) => {
				const text = ed.state.doc.toString();
				const sel = ed.state.selection.main;
				const atEnd = sel.empty && sel.head === text.length;
				emit('change', {
					text,
					atEnd,
					cursorCoords: readCursorCoords(ed),
				});
			};

			const replaceDoc = (text: string, placeAtEnd = true) => {
				if (!view) return;
				const anchor = placeAtEnd ? text.length : 0;
				view.dispatch({
					changes: { from: 0, to: view.state.doc.length, insert: text },
					selection: { anchor },
					scrollIntoView: true,
				});
			};

			const submitText = (text: string) => {
				if (props.running) return;
				if (inputMode.value === 'ai') {
					const trimmed = text.trim();
					if (!trimmed) {
						emit('open-ai');
						return;
					}
					emit('submit-ai', trimmed);
					return;
				}
				emit('submit', text);
			};

			const submitCurrent = () => {
				if (!view) return;
				submitText(view.state.doc.toString());
			};

			onMounted(() => {
				const host = editorHost.value;
				if (!host) return;

				const terminalKeys = Prec.highest(
					keymap.of([
						{
							key: 'Enter',
							run: (ed) => {
								submitText(ed.state.doc.toString());
								return true;
							},
						},
						{
							key: 'Shift-Enter',
							run: insertNewlineAndIndent,
						},
						{
							key: 'Tab',
							run: () => true,
						},
						{
							key: 'Escape',
							run: (ed) => {
								if (inputMode.value === 'ai' && ed.state.doc.length === 0) {
									setInputMode('shell');
									return true;
								}
								return false;
							},
						},
						{
							key: 'ArrowUp',
							run: (ed) => {
								if (inputMode.value === 'ai') return false;
								if (!props.historyNavPrev) return false;
								const sel = ed.state.selection.main;
								if (!sel.empty) return false;
								const line = ed.state.doc.lineAt(sel.head);
								if (line.number !== 1) return false;
								const next = props.historyNavPrev(ed.state.doc.toString());
								if (next === null) return false;
								replaceDoc(next, true);
								return true;
							},
						},
						{
							key: 'ArrowDown',
							run: (ed) => {
								if (inputMode.value === 'ai') return false;
								if (!props.historyNavNext) return false;
								const sel = ed.state.selection.main;
								if (!sel.empty) return false;
								const line = ed.state.doc.lineAt(sel.head);
								if (line.number !== ed.state.doc.lines) return false;
								const next = props.historyNavNext();
								if (next === null) return false;
								replaceDoc(next, true);
								return true;
							},
						},
						{
							key: 'Ctrl-c',
							run: (ed) => {
								if (props.running) {
									emit('interrupt');
									return true;
								}
								const sel = ed.state.selection.main;
								if (!sel.empty) return false;
								if (ed.state.doc.length > 0) {
									replaceDoc('', true);
								} else if (inputMode.value === 'ai') {
									setInputMode('shell');
								} else {
									emit('interrupt');
								}
								return true;
							},
						},
					]),
				);

				const updateListener = EditorView.updateListener.of((update) => {
					if (update.docChanged || update.selectionSet) {
						emitChange(update.view);
					}
				});

				const state = EditorState.create({
					doc: '',
					extensions: [
						terminalKeys,
						history(),
						drawSelection(),
						keymap.of([...historyKeymap, ...defaultKeymap]),
						EditorView.lineWrapping,
						editorTheme,
						syntaxHighlighting(shellHighlight),
						languageCompartment.of([]),
						placeholderCompartment.of(placeholder(SHELL_PLACEHOLDER)),
						updateListener,
					],
				});

				view = new EditorView({ state, parent: host });

				const shellDesc = LanguageDescription.matchLanguageName(
					languages,
					'shell',
				);
				if (shellDesc) {
					void shellDesc
						.load()
						.then((support) => {
							if (disposed || !view) return;
							view.dispatch({
								effects: languageCompartment.reconfigure(support),
							});
						})
						.catch(() => {});
				}
			});

			onBeforeUnmount(() => {
				disposed = true;
				view?.destroy();
				view = null;
			});

			const api = {
				focus: () => {
					view?.focus();
				},
				getValue: (): string => view?.state.doc.toString() ?? '',
				setValue: (text: string, placeAtEnd = true) => {
					replaceDoc(text, placeAtEnd);
				},
				setMode: (mode: WarpEditorInputMode) => {
					setInputMode(mode);
				},
				insertText: (text: string) => {
					if (!view) return;
					const sel = view.state.selection.main;
					view.dispatch({
						changes: { from: sel.from, to: sel.to, insert: text },
						selection: { anchor: sel.from + text.length },
						scrollIntoView: true,
					});
				},
				appendText: (text: string) => {
					if (!view) return;
					const end = view.state.doc.length;
					view.dispatch({
						changes: { from: end, to: end, insert: text },
						selection: { anchor: end + text.length },
						scrollIntoView: true,
					});
				},
				clear: () => {
					replaceDoc('', true);
				},
				cursorCoords: (): { left: number; top: number } | null =>
					view ? readCursorCoords(view) : null,
			};

			expose(api);

			return {
				editorHost,
				inputMode,
				displayCwd,
				setInputMode,
				submitCurrent,
				...api,
			};
		},
	});
</script>
