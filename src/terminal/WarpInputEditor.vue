<template>
	<div
		class="wi-wrap"
		data-testid="warp-input-editor"
		@mousedown.stop="$emit('focus-pane')"
	>
		<div class="wi-ctx">
			<span class="wi-cwd" :title="cwd || '~'">{{ displayCwd }}</span>
			<span
				v-if="gitBranch"
				class="wi-branch"
				:title="`Git branch: ${gitBranch}`"
			>
				{{ gitBranch }}
			</span>
			<span
				v-if="lastExit !== null"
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
				:title="`AI command generator (${aiHint} or # prompt)`"
				@mousedown.prevent
				@click="$emit('open-ai')"
			>
				# AI
			</button>
			<button
				type="button"
				class="wi-chip"
				title="Fuzzy command history (Ctrl+R)"
				@mousedown.prevent
				@click="$emit('open-history')"
			>
				History
			</button>
			<button
				type="button"
				class="wi-chip wi-mode"
				:title="`Switch to Classic PTY (${toggleHint})`"
				data-testid="warp-mode-toggle"
				@mousedown.prevent
				@click="$emit('toggle-mode')"
			>
				Warp Input
			</button>
		</div>
		<div class="wi-row">
			<span class="wi-prompt" aria-hidden="true">❯</span>
			<div ref="editorHost" class="wi-cm"></div>
			<button
				type="button"
				class="wi-run"
				title="Run command (Enter; Shift+Enter for newline)"
				@mousedown.prevent
				@click="submitCurrent"
			>
				↵
			</button>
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

	const shellHighlight = HighlightStyle.define([
		{
			tag: [tags.keyword, tags.controlKeyword],
			color: 'var(--tm-blue)',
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
			color: 'var(--tm-ink)',
			fontSize: '13px',
			fontFamily: 'Menlo, Monaco, "JetBrains Mono", "Courier New", monospace',
			maxHeight: '140px',
			width: '100%',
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
			padding: '2px 0',
			caretColor: 'var(--tm-ink)',
		},
		'.cm-line': {
			padding: '0 2px',
		},
		'.cm-placeholder': {
			color: 'var(--tm-muted)',
		},
		'.cm-cursor, .cm-dropCursor': {
			borderLeftColor: 'var(--tm-ink)',
		},
		'&.cm-focused .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection':
			{
				backgroundColor: 'color-mix(in srgb, var(--tm-blue) 28%, transparent)',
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
			toggleHint: { type: String, default: '⌘⇧I' },
			aiHint: { type: String, default: '⌘K' },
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
			change: (_payload: WarpEditorChange) => true,
			'toggle-mode': () => true,
			'open-ai': () => true,
			'open-history': () => true,
			'focus-pane': () => true,
			interrupt: () => true,
		},
		setup(props, { emit, expose }) {
			const editorHost = ref<HTMLElement | null>(null);
			const languageCompartment = new Compartment();
			let view: EditorView | null = null;
			let disposed = false;

			const displayCwd = computed(() => formatPromptCwd(props.cwd));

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

			const submitCurrent = () => {
				if (!view) return;
				const text = view.state.doc.toString();
				emit('submit', text);
			};

			onMounted(() => {
				const host = editorHost.value;
				if (!host) return;

				const terminalKeys = Prec.highest(
					keymap.of([
						{
							key: 'Enter',
							run: (ed) => {
								emit('submit', ed.state.doc.toString());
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
							key: 'ArrowUp',
							run: (ed) => {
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
								const sel = ed.state.selection.main;
								if (!sel.empty) return false;
								if (ed.state.doc.length > 0) {
									replaceDoc('', true);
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
						placeholder(
							'Type a command… (Shift+Enter for newline, # for AI, Ctrl+R for history)',
						),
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
				displayCwd,
				submitCurrent,
				...api,
			};
		},
	});
</script>
