<template>
	<div
		ref="paneEl"
		class="tp"
		:class="{ focused }"
		tabindex="-1"
		@mousedown="$emit('focus', leafId)"
		@keydown.capture="onPaneKeyDown"
	>
		<CommandBlocksBar
			v-if="showBlocksSurface"
			:blocks="blocks"
			:at-prompt="atPrompt"
			:active-block-id="activeBlockId"
			:selected-ids="selectedIds"
			@select="onSelectBlock"
			@clear-selection="clearBlockSelection"
			@copy-output="onCopyBlockOutput"
			@copy-command="onCopyBlockCommand"
			@copy-selected-outputs="onCopySelectedOutputs"
			@copy-selected-commands="onCopySelectedCommands"
			@rerun="onRerunBlock"
			@ask-wrong="openPicker($event, true)"
			@send-chat="openPicker($event, false)"
			@toggle-collapse="onToggleCollapse"
			@focus-terminal="focusActiveInput"
			@switch-raw-pty="onToggleWarpMode"
		/>
		<div
			v-show="sessionId"
			ref="host"
			class="tp-host"
			:class="{ 'tp-host-bg': showBlocksSurface }"
			:inert="showBlocksSurface"
			:aria-hidden="showBlocksSurface ? 'true' : undefined"
			data-testid="xterm-host"
		></div>
		<WarpInputEditor
			v-if="showBlocksSurface"
			ref="warpEditorRef"
			:cwd="currentCwd"
			:last-exit="lastExitCode"
			:running="!warpInputActive"
			:toggle-hint="warpToggleHint"
			:history-hint="warpHistoryHint"
			:ai-hint="warpAiHint"
			:history-nav-prev="historyNavPrev"
			:history-nav-next="historyNavNext"
			@submit="onWarpSubmit"
			@submit-ai="onWarpSubmitAi"
			@change="onWarpEditorChange"
			@toggle-mode="onToggleWarpMode"
			@open-ai="openAiBar('', false)"
			@open-history="openHistorySearch"
			@focus-pane="$emit('focus', leafId)"
			@interrupt="onWarpInterrupt"
		/>
		<div v-if="!sessionId" class="tp-empty">
			Pick a session on the left, or press {{ modKey }}T to open a new terminal.
		</div>
		<div v-if="scrollText" class="tp-scroll">{{ scrollText }}</div>
		<div v-if="notice" class="tp-notice" role="alert">{{ notice }}</div>
		<div
			v-if="blockToast"
			class="tp-toast"
			:class="{ 'above-input': showBlocksSurface }"
			role="status"
		>
			{{ blockToast }}
		</div>
		<div v-if="ended !== null" class="tp-overlay">
			<div>Session ended: {{ ended }}</div>
		</div>
		<button
			v-if="multi"
			type="button"
			class="px"
			title="Close pane (the shell keeps running)"
			@mousedown.stop
			@click.stop="$emit('close', leafId)"
		>
			×
		</button>
		<ManagerChatPicker
			v-if="picker"
			:blocks="pickerBlocks"
			:machine="machine"
			:ask-whats-wrong="picker.askWhatsWrong"
			:get-output="getBlockOutput"
			@close="picker = null"
			@sent="onPickerSent"
		/>
		<AutocompletePopup
			:visible="popup.visible && !historyOpen && !aiBar && !picker"
			:items="popup.items"
			:selected-index="popup.selectedIndex"
			:user-navigated="popup.userNavigated"
			:anchor-x="popupAnchor.x"
			:anchor-y="popupAnchor.y"
			:flip-above="popupAnchor.flipAbove"
			@select="onPopupSelect"
			@accept="onPopupAccept"
		/>
		<HistorySearchPopup
			v-if="historyOpen"
			:store="historyStore"
			:cwd="currentCwd"
			:initial-query="currentInputLine"
			@close="closeHistorySearch"
			@insert="onHistoryInsert"
		/>
		<AiCommandBar
			v-if="aiBar"
			:handle="leafId"
			:initial-prompt="aiBar.prompt"
			:auto-run="aiBar.autoRun"
			:cwd="currentCwd"
			:recent="recentCommands"
			:last-exit="lastExitCode"
			@close="closeAiBar"
			@insert="onAiInsert"
			@copied="showToast('Copied generated command')"
		/>
	</div>
</template>

<script lang="ts">
	import { createController } from '@/runner-terminal/controller';
	import {
		createXterm,
		isAlternateScreen,
		watchAlternateScreen,
		wireTerminal,
	} from '@/runner-terminal/xterm';
	import { desktopPlatform, isMacLike } from '@/utils/desktop';
	import {
		computed,
		defineComponent,
		nextTick,
		onBeforeUnmount,
		onMounted,
		ref,
		watch,
		type PropType,
	} from 'vue';
	import {
		shellAck,
		shellAttach,
		shellDetach,
		shellInput,
		shellOpenLink,
		shellResize,
		shellScroll,
	} from './api';
	import AiCommandBar from './AiCommandBar.vue';
	import AutocompletePopup from './AutocompletePopup.vue';
	import { isSafeCompletion, type Accepted } from './autocomplete';
	import {
		createBlockTracker,
		isBlockNavKey,
		parseOsc133,
		selectBlocks,
		type BlockTracker,
		type CommandBlock,
		type SelectModifiers,
	} from './blocks';
	import CommandBlocksBar from './CommandBlocksBar.vue';
	import { pasteDictation } from './dictation';
	import HistorySearchPopup from './HistorySearchPopup.vue';
	import { getSharedHistoryStore, isSafeHistoryCommand } from './historyStore';
	import { LOCAL_ID } from './machines';
	import ManagerChatPicker from './ManagerChatPicker.vue';
	import { registerPane } from './paneRegistry';
	import { createPromptMirror, type PopupState } from './predictions';
	import { createSuggestions } from './suggestions';
	import type { ProgramRecord, ShellStateView } from './types';
	import WarpInputEditor, {
		type WarpEditorChange,
	} from './WarpInputEditor.vue';
	import {
		createEditorHistoryNav,
		createWarpInputMachine,
		evaluateTerminalSurface,
		formatCommandForPty,
		isAiPromptTrigger,
		isWarpClearKey,
		isWarpClearLineKey,
		isWarpInputToggleKey,
		loadWarpInputFlag,
		saveWarpInputFlag,
		subscribeWarpInputFlag,
		type TerminalSurfaceMode,
		type WarpInputDecision,
		type WarpInputSnapshot,
	} from './warpInput';

	const TOAST_MS = 2500;
	// Ctrl+E moves cursor to end-of-line so Ctrl+U clears both sides of a mid-line cursor
	const CLEAR_LINE = '\x05\x15';
	const EMPTY_POPUP: PopupState = {
		visible: false,
		items: [],
		selectedIndex: 0,
		userNavigated: false,
		cursorRow: 0,
		cursorCol: 0,
	};

	export default defineComponent({
		name: 'TerminalPane',
		components: {
			AiCommandBar,
			AutocompletePopup,
			CommandBlocksBar,
			HistorySearchPopup,
			ManagerChatPicker,
			WarpInputEditor,
		},
		props: {
			leafId: { type: String, required: true },
			sessionId: { type: String as PropType<string | null>, default: null },
			machine: {
				type: String as PropType<string | undefined>,
				default: undefined,
			},
			focused: { type: Boolean, default: false },
			multi: { type: Boolean, default: false },
		},
		emits: {
			focus: (_leafId: string) => true,
			close: (_leafId: string) => true,
			ended: (_sessionId: string) => true,
			program: (_sessionId: string, _records: ProgramRecord[]) => true,
		},
		setup(props, { emit }) {
			const mac = isMacLike(desktopPlatform());
			const paneEl = ref<HTMLElement | null>(null);
			const host = ref<HTMLElement | null>(null);
			const ended = ref<string | null>(null);
			const notice = ref<string | null>(null);
			const scrollText = ref<string | null>(null);
			const modKey = mac ? '⌘' : 'Ctrl+Alt+';
			const warpToggleHint = mac ? '⌘⇧I' : 'Ctrl+Alt+Shift+I';
			const warpHistoryHint = mac ? '⌘R' : '^R';
			const warpAiHint = mac ? '# prompt' : `${modKey}K`;

			const historyStore = getSharedHistoryStore();
			const warpEditorRef = ref<InstanceType<typeof WarpInputEditor> | null>(
				null,
			);
			const warpMachine = createWarpInputMachine(loadWarpInputFlag());
			const warpDecision = ref<WarpInputDecision>(warpMachine.decision());
			const warpSnapshot = ref<WarpInputSnapshot>(warpMachine.snapshot());
			const warpInputActive = computed(() => warpDecision.value.active);
			const popup = ref<PopupState>({ ...EMPTY_POPUP });
			const popupAnchor = ref({ x: 12, y: 36, flipAbove: false });
			const historyOpen = ref(false);
			const aiBar = ref<{ prompt: string; autoRun: boolean } | null>(null);
			const shellIntegration = ref(false);
			const currentCwd = ref('');
			const currentInputLine = ref('');
			const promptMirror = createPromptMirror();
			const editorHistoryNav = createEditorHistoryNav({
				history: historyStore,
				cwd: () => currentCwd.value,
			});
			let ignoreNextPasteMirror = false;
			const recentCommands = ref<string[]>([]);
			const lastExitCode = ref<number | null>(null);
			let lastRecordedShellKey = '';
			const recordedBlockIds = new Set<string>();

			const focusActiveInput = () => {
				if (showBlocksSurface.value) {
					if (warpEditorRef.value) {
						warpEditorRef.value.focus();
					} else {
						paneEl.value?.focus({ preventScroll: true });
					}
				} else {
					xterm?.term.focus();
				}
			};

			const syncWarp = (next: WarpInputDecision) => {
				const prevBlocksSurface =
					evaluateTerminalSurface(warpSnapshot.value) === 'warp-blocks';
				warpDecision.value = next;
				const nextSnap = warpMachine.snapshot();
				warpSnapshot.value = nextSnap;
				const nextBlocksSurface =
					evaluateTerminalSurface(nextSnap) === 'warp-blocks';
				if (xterm) {
					xterm.term.options.disableStdin = nextBlocksSurface;
				}
				if (prevBlocksSurface === nextBlocksSurface) return;
				editorHistoryNav.reset();
				if (!nextBlocksSurface) {
					suggestions?.clearEditorInput();
					if (
						props.focused &&
						!picker.value &&
						!historyOpen.value &&
						!aiBar.value
					) {
						void nextTick(() => {
							if (showBlocksSurface.value) return;
							xterm?.term.focus();
						});
					}
				} else {
					void nextTick(() => {
						if (
							showBlocksSurface.value &&
							props.focused &&
							!picker.value &&
							!historyOpen.value &&
							!aiBar.value
						) {
							warpEditorRef.value?.focus();
						}
					});
				}
			};

			const canPromptEdit = (): boolean =>
				!!props.sessionId &&
				!!handle &&
				shellIntegration.value &&
				atPrompt.value &&
				xterm?.term.buffer.active.type !== 'alternate';

			const resetSessionContext = () => {
				shellIntegration.value = false;
				atPrompt.value = false;
				currentCwd.value = '';
				currentInputLine.value = '';
				promptMirror.reset();
				editorHistoryNav.reset();
				ignoreNextPasteMirror = false;
				recentCommands.value = [];
				lastExitCode.value = null;
				lastRecordedShellKey = '';
				recordedBlockIds.clear();
				historyOpen.value = false;
				aiBar.value = null;
				popup.value = { ...EMPTY_POPUP };
				syncWarp(warpMachine.resetSession());
			};

			const blocks = ref<CommandBlock[]>([]);
			const atPrompt = ref(false);
			const surfaceMode = computed<TerminalSurfaceMode>(() =>
				evaluateTerminalSurface(warpSnapshot.value, blocks.value.length),
			);
			const showBlocksSurface = computed(
				() => Boolean(props.sessionId) && surfaceMode.value === 'warp-blocks',
			);
			const activeBlockId = ref<string | null>(null);
			const selectedIds = ref<string[]>([]);
			const selectionAnchor = ref<string | null>(null);
			const blockToast = ref<string | null>(null);
			const picker = ref<{
				blockIds: string[];
				askWhatsWrong: boolean;
			} | null>(null);
			const pickerBlocks = computed(() =>
				picker.value ? selectedBlocksInOrder(picker.value.blockIds) : [],
			);

			let toastTimer: ReturnType<typeof setTimeout> | null = null;
			let xterm: ReturnType<typeof createXterm> | null = null;
			let warpOscDisposable: { dispose(): void } | null = null;
			let altScreenDisposable: { dispose(): void } | null = null;
			let suggestions: ReturnType<typeof createSuggestions> | null = null;
			let blockTracker: BlockTracker | null = null;
			let observer: ResizeObserver | null = null;
			let handle: string | null = null;
			let ready: Promise<string> = Promise.reject(new Error('detached'));
			ready.catch(() => undefined);
			let token = 0;

			const fitAndResize = () => {
				const el = host.value;
				if (!xterm || !el) return;
				if (el.clientWidth <= 0 || el.clientHeight <= 0) return;
				xterm.fit.fit();
				if (handle) {
					void shellResize(handle, xterm.term.cols, xterm.term.rows).catch(
						() => {},
					);
				}
			};

			const scheduleFitAndResize = () => {
				void nextTick(() => {
					requestAnimationFrame(fitAndResize);
				});
			};

			const handleAltScreen = (active: boolean) => {
				blockTracker?.onAltScreen(active);
				if (active) {
					selectedIds.value = [];
					selectionAnchor.value = null;
					activeBlockId.value = null;
				}
				if (active !== warpMachine.snapshot().altScreen) {
					syncWarp(warpMachine.onAltScreen(active));
					scheduleFitAndResize();
				}
			};

			const showToast = (msg: string) => {
				blockToast.value = msg;
				if (toastTimer) clearTimeout(toastTimer);
				toastTimer = setTimeout(() => {
					blockToast.value = null;
				}, TOAST_MS);
			};

			const syncBlocks = () => {
				if (!blockTracker) return;
				const next = blockTracker.blocks().map((b) => ({ ...b }));
				blocks.value = next;
				atPrompt.value = blockTracker.atPrompt();
				for (const b of next) {
					if (b.status === 'done' && b.command && !recordedBlockIds.has(b.id)) {
						recordedBlockIds.add(b.id);
						historyStore.record({
							command: b.command,
							cwd: b.cwd,
							exitCode: b.exitCode,
							timestampMs: b.finishedAt ?? b.startedAt,
							durationMs: b.durationMs,
						});
					}
				}
				const liveIds = new Set(next.map((b) => b.id));
				if (activeBlockId.value && !liveIds.has(activeBlockId.value)) {
					activeBlockId.value = null;
				}
				if (selectedIds.value.some((id) => !liveIds.has(id))) {
					selectedIds.value = selectedIds.value.filter((id) => liveIds.has(id));
				}
				if (selectionAnchor.value && !liveIds.has(selectionAnchor.value)) {
					selectionAnchor.value = null;
				}
			};

			const computePopupAnchor = (row: number, col: number) => {
				const pane = paneEl.value;
				const hostNode = host.value;
				const term = xterm?.term;
				if (!pane || !hostNode || !term) return;
				const screen = hostNode.querySelector('.xterm-screen') ?? hostNode;
				const paneRect = pane.getBoundingClientRect();
				const screenRect = screen.getBoundingClientRect();
				if (screenRect.width <= 0 || screenRect.height <= 0) return;
				const cellW = screenRect.width / Math.max(1, term.cols);
				const cellH = screenRect.height / Math.max(1, term.rows);
				const rawX = screenRect.left - paneRect.left + col * cellW;
				const rawY = screenRect.top - paneRect.top + (row + 1) * cellH + 4;
				const maxX = Math.max(8, paneRect.width - 360);
				const flipAbove = rawY + 240 > paneRect.height && row > 4;
				popupAnchor.value = {
					x: Math.max(8, Math.min(rawX, maxX)),
					y: flipAbove
						? Math.max(8, screenRect.top - paneRect.top + row * cellH - 4)
						: rawY,
					flipAbove,
				};
			};

			const computeEditorPopupAnchor = (
				coords: { left: number; top: number } | null,
			) => {
				const pane = paneEl.value;
				if (!pane) return;
				const paneRect = pane.getBoundingClientRect();
				const maxX = Math.max(8, paneRect.width - 360);
				if (coords) {
					popupAnchor.value = {
						x: Math.max(8, Math.min(coords.left - paneRect.left, maxX)),
						y: Math.max(8, coords.top - paneRect.top - 8),
						flipAbove: true,
					};
				} else {
					popupAnchor.value = {
						x: 12,
						y: Math.max(8, paneRect.height - 96),
						flipAbove: true,
					};
				}
			};

			const onWarpEditorChange = (payload: WarpEditorChange) => {
				currentInputLine.value = payload.text;
				suggestions?.onEditorInput(
					payload.text,
					payload.atEnd,
					currentCwd.value,
				);
				computeEditorPopupAnchor(payload.cursorCoords);
			};

			const onWarpSubmit = (command: string) => {
				if (!warpInputActive.value) return;
				if (isAiPromptTrigger(command)) {
					openAiBar(command, true);
					return;
				}
				if (!handle) return;
				const bracketedPaste = !!xterm?.term.modes.bracketedPasteMode;
				const payload = formatCommandForPty(command, {
					bracketedPaste,
					clearLine: true,
				});
				warpEditorRef.value?.clear();
				currentInputLine.value = '';
				editorHistoryNav.reset();
				suggestions?.hide();
				blockTracker?.onSubmittedCommand(command);
				syncWarp(warpMachine.onSubmitCommand(command));
				controller.onInput(payload);
			};

			const onWarpSubmitAi = (prompt: string) => {
				const trimmed = prompt.trim();
				if (!trimmed) {
					openAiBar('', false);
					return;
				}
				warpEditorRef.value?.clear();
				warpEditorRef.value?.setMode('shell');
				currentInputLine.value = '';
				suggestions?.hide();
				openAiBar(trimmed.startsWith('#') ? trimmed : `# ${trimmed}`, true);
			};

			const onWarpInterrupt = () => {
				controller.onInput('\x03');
			};

			const clearTerminal = (): boolean => {
				if (!props.sessionId) return false;
				blockTracker?.clearBlocks();
				selectedIds.value = [];
				selectionAnchor.value = null;
				activeBlockId.value = null;
				xterm?.term.clear();
				if (handle && canPromptEdit()) {
					controller.onInput('\x0c');
				}
				return true;
			};

			const onToggleWarpMode = () => {
				historyOpen.value = false;
				aiBar.value = null;
				picker.value = null;
				suggestions?.hide();
				const nextEnabled = !warpDecision.value.enabled;
				const next = warpMachine.setGlobalEnabled(nextEnabled);
				syncWarp(next);
				saveWarpInputFlag(nextEnabled);
				showToast(
					next.enabled
						? `Blocks Mode enabled (${warpToggleHint})`
						: `Classic xterm mode (${warpToggleHint})`,
				);
				void nextTick(() => focusActiveInput());
			};

			const openHistorySearch = () => {
				if (!canPromptEdit()) return;
				suggestions?.hide();
				historyOpen.value = true;
			};

			const historyNavPrev = (current: string) =>
				editorHistoryNav.prev(current);

			const historyNavNext = () => editorHistoryNav.next();

			const replacePromptLine = (text: string) => {
				if (showBlocksSurface.value && warpEditorRef.value) {
					warpEditorRef.value.setValue(text, true);
					currentInputLine.value = text;
					suggestions?.onEditorInput(text, true, currentCwd.value);
					computeEditorPopupAnchor(warpEditorRef.value.cursorCoords());
					return;
				}
				currentInputLine.value = promptMirror.onReplace(text);
				suggestions?.onReplaced(text);
				ignoreNextPasteMirror = true;
				controller.onInput(CLEAR_LINE);
				xterm?.term.paste(text);
				ignoreNextPasteMirror = false;
			};

			const applyAccepted = (accepted: Accepted) => {
				if (!isSafeCompletion(accepted.text)) return;
				if (showBlocksSurface.value && warpEditorRef.value) {
					if (accepted.mode === 'replace') {
						warpEditorRef.value.setValue(accepted.text, true);
					} else {
						warpEditorRef.value.appendText(accepted.text);
					}
					const next = warpEditorRef.value.getValue();
					currentInputLine.value = next;
					suggestions?.hide();
					warpEditorRef.value.focus();
					return;
				}
				if (accepted.mode === 'replace') {
					replacePromptLine(accepted.text);
				} else {
					const next = promptMirror.onAppend(accepted.text);
					currentInputLine.value = next;
					suggestions?.onReplaced(next);
					controller.onInput(accepted.text);
				}
			};

			const onPopupSelect = (idx: number) => {
				suggestions?.selectPopupIndex(idx);
			};

			const onPopupAccept = (idx: number) => {
				const hit = suggestions?.acceptPopupIndex(idx);
				if (hit) applyAccepted(hit);
				focusActiveInput();
			};

			const closeHistorySearch = () => {
				historyOpen.value = false;
				focusActiveInput();
			};

			const onHistoryInsert = (command: string, run: boolean) => {
				historyOpen.value = false;
				if (!isSafeHistoryCommand(command) || !canPromptEdit() || !handle) {
					focusActiveInput();
					return;
				}
				const safe = command.trim();
				if (run) {
					if (showBlocksSurface.value) {
						onWarpSubmit(safe);
						return;
					}
					currentInputLine.value = promptMirror.onReplace('');
					suggestions?.onReplaced('');
					void shellInput(handle, `${CLEAR_LINE}${safe}\r`).catch((err) => {
						notice.value = String(err);
					});
				} else {
					replacePromptLine(safe);
				}
				focusActiveInput();
			};

			const openAiBar = (initialPrompt = '', autoRun = false): boolean => {
				if (!canPromptEdit()) return false;
				suggestions?.hide();
				historyOpen.value = false;
				aiBar.value = { prompt: initialPrompt, autoRun };
				return true;
			};

			const closeAiBar = () => {
				aiBar.value = null;
				focusActiveInput();
			};

			const onAiInsert = (command: string) => {
				aiBar.value = null;
				if (!isSafeHistoryCommand(command) || !canPromptEdit()) {
					focusActiveInput();
					return;
				}
				const safe = command.trim();
				replacePromptLine(safe);
				focusActiveInput();
			};

			const noteShellState = (state: ShellStateView) => {
				shellIntegration.value = !!state.integration;
				atPrompt.value = !!state.atPrompt;
				if (state.cwd) currentCwd.value = state.cwd;
				const mirrored = promptMirror.onShell(state);
				if (!showBlocksSurface.value) {
					currentInputLine.value = mirrored;
				}
				syncWarp(warpMachine.onShell(state));
				if (state.last?.command) {
					lastExitCode.value = state.last.exit ?? null;
					const key = `${state.last.startedMs}:${state.last.command}`;
					if (key !== lastRecordedShellKey) {
						lastRecordedShellKey = key;
						if (!/^\s/.test(state.last.command)) {
							if (
								recentCommands.value[recentCommands.value.length - 1] !==
								state.last.command
							) {
								recentCommands.value = [
									...recentCommands.value.slice(-4),
									state.last.command,
								];
							}
						}
						historyStore.record({
							command: state.last.command,
							cwd: state.last.cwd || state.cwd,
							exitCode: state.last.exit ?? null,
							timestampMs: state.last.startedMs,
							durationMs: state.last.durationMs ?? null,
						});
					}
				}
			};

			const getBlockOutput = (block: CommandBlock): string =>
				blockTracker?.getOutput(block.id) ?? block.output;

			const copyText = async (text: string, label: string) => {
				try {
					await navigator.clipboard.writeText(text);
					showToast(label);
				} catch {
					showToast('Clipboard unavailable');
				}
			};

			const orderedBlockIds = () => blocks.value.map((b) => b.id);

			const onSelectBlock = (id: string, mods: SelectModifiers) => {
				const res = selectBlocks(
					selectedIds.value,
					orderedBlockIds(),
					id,
					mods,
					selectionAnchor.value,
				);
				selectedIds.value = res.selected;
				selectionAnchor.value = res.anchor;
				activeBlockId.value = res.selected.includes(id)
					? id
					: (res.selected[res.selected.length - 1] ?? null);
				blockTracker?.scrollToBlock(id);
			};

			const clearBlockSelection = () => {
				selectedIds.value = [];
				selectionAnchor.value = null;
				activeBlockId.value = null;
				focusActiveInput();
			};

			const onCopyBlockOutput = (id: string) => {
				const block = blocks.value.find((b) => b.id === id);
				if (!block) return;
				void copyText(getBlockOutput(block), 'Copied clean output');
				focusActiveInput();
			};

			const onCopyBlockCommand = (id: string) => {
				const block = blocks.value.find((b) => b.id === id);
				if (!block) return;
				void copyText(block.command, 'Copied command');
				focusActiveInput();
			};

			const selectedBlocksInOrder = (ids: string[]) => {
				const set = new Set(ids);
				return blocks.value.filter((b) => set.has(b.id));
			};

			const onCopySelectedOutputs = () => {
				const list = selectedBlocksInOrder(selectedIds.value);
				if (list.length === 0) return;
				const text = list.map((b) => getBlockOutput(b)).join('\n\n');
				void copyText(
					text,
					`Copied output of ${list.length} ${list.length === 1 ? 'block' : 'blocks'}`,
				);
			};

			const onCopySelectedCommands = () => {
				const list = selectedBlocksInOrder(selectedIds.value);
				if (list.length === 0) return;
				const text = list.map((b) => b.command).join('\n');
				void copyText(
					text,
					`Copied ${list.length} ${list.length === 1 ? 'command' : 'commands'}`,
				);
			};

			const onRerunBlock = (id: string) => {
				const block = blocks.value.find((b) => b.id === id);
				if (!block || !block.command || !atPrompt.value || !handle) return;
				if (showBlocksSurface.value) {
					onWarpSubmit(block.command);
					return;
				}
				void shellInput(handle, `${block.command}\r`).catch((err) => {
					notice.value = String(err);
				});
				xterm?.term.focus();
			};

			const onToggleCollapse = (id: string) => {
				blockTracker?.toggleCollapse(id);
				focusActiveInput();
			};

			const openPicker = (ids: string[], askWhatsWrong: boolean) => {
				const list = selectedBlocksInOrder(ids);
				if (list.length === 0) return;
				picker.value = {
					blockIds: list.map((b) => b.id),
					askWhatsWrong,
				};
			};

			const onPickerSent = (message: string) => {
				picker.value = null;
				clearBlockSelection();
				showToast(message);
			};

			const onPaneKeyDown = (event: KeyboardEvent) => {
				// Instant escape hatch: toggle Warp Input / Classic PTY even when overlays are open
				if (props.sessionId && isWarpInputToggleKey(event, mac)) {
					event.preventDefault();
					event.stopPropagation();
					onToggleWarpMode();
					return;
				}

				if (picker.value || historyOpen.value || aiBar.value) return;

				if (props.sessionId && isWarpClearKey(event, mac)) {
					event.preventDefault();
					event.stopPropagation();
					clearTerminal();
					return;
				}

				if (
					showBlocksSurface.value &&
					canPromptEdit() &&
					isWarpClearLineKey(event)
				) {
					event.preventDefault();
					event.stopPropagation();
					clearTerminal();
					return;
				}

				// Allow Ctrl+C to interrupt a running foreground command while on the blocks surface
				if (
					!event.defaultPrevented &&
					showBlocksSurface.value &&
					!warpInputActive.value &&
					event.ctrlKey &&
					!event.metaKey &&
					!event.altKey &&
					!event.shiftKey &&
					!event.isComposing &&
					event.key.toLowerCase() === 'c'
				) {
					const selectedText = !mac ? window.getSelection?.()?.toString() : '';
					const editorEl = warpEditorRef.value?.$el as HTMLElement | undefined;
					const inEditor =
						!!editorEl &&
						event.target instanceof Node &&
						editorEl.contains(event.target);
					if (inEditor || !selectedText) {
						event.preventDefault();
						event.stopPropagation();
						onWarpInterrupt();
						return;
					}
				}

				// Fuzzy Ctrl+R history search (requires shell prompt in normal screen so REPLs/vim keep Ctrl+R)
				if (
					event.ctrlKey &&
					!event.metaKey &&
					!event.altKey &&
					!event.shiftKey &&
					!event.isComposing &&
					event.key.toLowerCase() === 'r' &&
					canPromptEdit()
				) {
					event.preventDefault();
					event.stopPropagation();
					openHistorySearch();
					return;
				}

				// Explicit # ... + Enter AI command generation at prompt (never auto-executes)
				if (
					event.key === 'Enter' &&
					!event.shiftKey &&
					!event.ctrlKey &&
					!event.metaKey &&
					!event.altKey &&
					!event.isComposing &&
					canPromptEdit() &&
					isAiPromptTrigger(currentInputLine.value)
				) {
					event.preventDefault();
					event.stopPropagation();
					openAiBar(currentInputLine.value, true);
					return;
				}

				// Autocomplete popup keyboard handling (Tab / Up / Down / Enter when navigated / Esc)
				const popRes = suggestions?.handlePopupKey(event);
				if (popRes) {
					event.preventDefault();
					event.stopPropagation();
					if (popRes.kind === 'accept') {
						applyAccepted(popRes.accepted);
					}
					return;
				}

				if (!showBlocksSurface.value || blocks.value.length === 0) return;

				const nav = isBlockNavKey(event, mac);
				if (nav) {
					event.preventDefault();
					event.stopPropagation();
					const list = blocks.value;
					const curIdx = activeBlockId.value
						? list.findIndex((b) => b.id === activeBlockId.value)
						: -1;
					const nextIdx =
						curIdx === -1
							? nav === 'up'
								? list.length - 1
								: 0
							: Math.max(
									0,
									Math.min(list.length - 1, curIdx + (nav === 'up' ? -1 : 1)),
								);
					const target = list[nextIdx];
					if (target) {
						activeBlockId.value = target.id;
						selectedIds.value = [target.id];
						selectionAnchor.value = target.id;
						blockTracker?.scrollToBlock(target.id);
					}
					return;
				}

				if (
					event.key === 'Escape' &&
					(selectedIds.value.length > 0 || activeBlockId.value !== null)
				) {
					event.preventDefault();
					event.stopPropagation();
					clearBlockSelection();
				}
			};

			const controller = createController({
				term: {
					write: (data, done) => xterm?.term.write(data, done),
					get modes() {
						return xterm?.term.modes;
					},
					get buffer() {
						return xterm?.term.buffer;
					},
					get rows() {
						return xterm?.term.rows ?? 24;
					},
				},
				acceptSuggestion: (event) => suggestions?.accept(event) ?? null,
				paste: (text) => xterm?.term.paste(text),
				api: {
					ack: (seq) => ready.then((h) => shellAck(h, seq)).catch(() => {}),
					input: (data, binary) =>
						ready.then((h) =>
							binary ? shellInput(h, data, true) : shellInput(h, data),
						),
					scroll: (offset) => ready.then((h) => shellScroll(h, offset)),
					detach: () => Promise.resolve(),
					openLink: (url) => shellOpenLink(url),
				},
				view: {
					setHeader: () => undefined,
					setScrollText: (text) => (scrollText.value = text),
					setNotice: (text) => (notice.value = text),
					showClosed: (reason) => {
						ended.value = reason;
						syncWarp(warpMachine.setEnded(true));
					},
					hideClosed: () => {
						ended.value = null;
						syncWarp(warpMachine.setEnded(false));
					},
					closeWindow: () => undefined,
				},
			});

			const detach = () => {
				token += 1;
				const current = handle;
				suggestions?.reset();
				blockTracker?.reset();
				picker.value = null;
				resetSessionContext();
				syncWarp(warpMachine.setSession(false));
				selectedIds.value = [];
				selectionAnchor.value = null;
				activeBlockId.value = null;
				handle = null;
				ready = Promise.reject(new Error('detached'));
				ready.catch(() => undefined);
				if (current) void shellDetach(current).catch(() => {});
			};

			const attach = async (sessionId: string) => {
				if (!xterm) return;
				const mine = ++token;
				const { term, fit } = xterm;
				fit.fit();
				controller.reopened();
				suggestions?.reset();
				blockTracker?.reset();
				resetSessionContext();
				term.reset();
				let settle!: {
					resolve: (h: string) => void;
					reject: (e: unknown) => void;
				};
				ready = new Promise<string>((resolve, reject) => {
					settle = { resolve, reject };
				});
				ready.catch(() => undefined);
				const cols = term.cols;
				const rows = term.rows;
				try {
					const info = await shellAttach(
						props.machine,
						sessionId,
						cols,
						rows,
						(frame) => {
							if (mine !== token) return;
							if (frame.type === 'program') {
								syncWarp(warpMachine.onProgram(frame.records));
								emit('program', sessionId, frame.records);
								return;
							}
							if (frame.type === 'shell') {
								noteShellState(frame.state);
								suggestions?.onShell(frame.state);
								blockTracker?.onShell(frame.state);
								return;
							}
							if (frame.type === 'closed') {
								syncWarp(warpMachine.setEnded(true));
								emit('ended', sessionId);
							}
							controller.handleFrame(frame);
						},
					);
					if (mine !== token) {
						settle.reject(new Error('detached'));
						void shellDetach(info.handle).catch(() => {});
						return;
					}
					handle = info.handle;
					settle.resolve(info.handle);
					syncWarp(warpMachine.setSession(true));
					if (info.session.program?.length) {
						syncWarp(warpMachine.onProgram(info.session.program));
					}
					if (info.session.shell) {
						noteShellState(info.session.shell);
						suggestions?.onShell(info.session.shell);
						blockTracker?.onShell(info.session.shell);
					}
					if (term.cols !== cols || term.rows !== rows) {
						void shellResize(info.handle, term.cols, term.rows).catch(() => {});
					}
					if (
						props.focused &&
						!picker.value &&
						!historyOpen.value &&
						!aiBar.value
					) {
						void nextTick(() => focusActiveInput());
					}
				} catch (error) {
					settle.reject(error);
					if (mine === token) {
						ended.value = String(error);
						syncWarp(warpMachine.setEnded(true));
					}
				}
			};

			const unregister = registerPane(props.leafId, {
				pasteText: (text) => {
					if (showBlocksSurface.value && warpEditorRef.value) {
						warpEditorRef.value.insertText(text);
						warpEditorRef.value.focus();
						return true;
					}
					return xterm ? pasteDictation(xterm.term, text) : false;
				},
				focus: () => focusActiveInput(),
				openAiCommand: () =>
					openAiBar(
						currentInputLine.value.trimStart().startsWith('#')
							? currentInputLine.value
							: '',
						false,
					),
				clearTerminal: () => clearTerminal(),
			});

			let unsubscribeWarpFlag: (() => void) | null = null;

			onMounted(() => {
				unsubscribeWarpFlag = subscribeWarpInputFlag((enabled) => {
					syncWarp(warpMachine.setGlobalEnabled(enabled));
				});
				const el = host.value;
				if (!el) return;
				xterm = createXterm((uri) => controller.openLink(uri));
				xterm.term.options.disableStdin = showBlocksSurface.value;
				wireTerminal(xterm.term, el, controller);
				suggestions = createSuggestions({
					term: xterm.term,
					isScrolled: () => scrollText.value !== null,
					handle: () => handle,
					local: () => !props.machine || props.machine === LOCAL_ID,
					history: historyStore,
					onPopup: (next) => {
						popup.value = next;
						if (next.visible) {
							if (showBlocksSurface.value) {
								computeEditorPopupAnchor(
									warpEditorRef.value?.cursorCoords() ?? null,
								);
							} else {
								computePopupAnchor(next.cursorRow, next.cursorCol);
							}
						}
					},
				});
				blockTracker = createBlockTracker({
					term: xterm.term,
					onChange: syncBlocks,
				});
				warpOscDisposable = xterm.term.parser.registerOscHandler(
					133,
					(data) => {
						if (parseOsc133(data)?.kind === 'A') {
							syncWarp(warpMachine.onPromptOsc133A());
						}
						return false;
					},
				);
				altScreenDisposable = watchAlternateScreen(xterm.term, handleAltScreen);
				xterm.term.onData((data) => {
					if (ignoreNextPasteMirror) return;
					if (canPromptEdit() && !showBlocksSurface.value) {
						currentInputLine.value = promptMirror.onTyped(data);
					}
					if (!showBlocksSurface.value) {
						suggestions?.onTyped(data);
					}
				});
				xterm.term.onWriteParsed(() => {
					const isAlt = xterm ? isAlternateScreen(xterm.term) : false;
					if (isAlt !== warpMachine.snapshot().altScreen) {
						handleAltScreen(isAlt);
					}
					suggestions?.onWritten();
					blockTracker?.onWritten();
				});
				xterm.term.onResize(({ cols, rows }) => {
					suggestions?.hide();
					if (handle) void shellResize(handle, cols, rows).catch(() => {});
				});
				xterm.term.open(el);
				observer = new ResizeObserver(() => {
					if (el.clientWidth > 0 && el.clientHeight > 0) xterm?.fit.fit();
				});
				observer.observe(el);
				requestAnimationFrame(() => xterm?.fit.fit());
				if (props.sessionId) void attach(props.sessionId);
				if (props.focused) focusActiveInput();
			});

			watch(
				() => props.sessionId,
				(next) => {
					detach();
					ended.value = null;
					notice.value = null;
					scrollText.value = null;
					if (xterm) xterm.term.reset();
					if (next) void nextTick(() => attach(next));
				},
			);

			watch(scrollText, (text) => {
				if (text !== null) suggestions?.hide();
			});

			watch(
				() => props.focused,
				(focused) => {
					if (focused && props.sessionId) {
						void nextTick(() => focusActiveInput());
					}
				},
			);

			watch(warpEditorRef, (editor) => {
				if (
					editor &&
					props.focused &&
					!picker.value &&
					!historyOpen.value &&
					!aiBar.value
				) {
					editor.focus();
				}
			});

			watch(surfaceMode, (mode) => {
				scheduleFitAndResize();
				if (
					mode === 'raw-pty' &&
					!showBlocksSurface.value &&
					props.focused &&
					props.sessionId &&
					!picker.value &&
					!historyOpen.value &&
					!aiBar.value
				) {
					void nextTick(() => {
						if (!showBlocksSurface.value) {
							xterm?.term.focus();
						}
					});
				}
			});

			onBeforeUnmount(() => {
				unsubscribeWarpFlag?.();
				unsubscribeWarpFlag = null;
				if (toastTimer) clearTimeout(toastTimer);
				unregister();
				detach();
				observer?.disconnect();
				suggestions?.dispose();
				suggestions = null;
				warpOscDisposable?.dispose();
				warpOscDisposable = null;
				altScreenDisposable?.dispose();
				altScreenDisposable = null;
				blockTracker?.dispose();
				blockTracker = null;
				xterm?.dispose();
				xterm = null;
			});

			return {
				paneEl,
				host,
				warpEditorRef,
				warpInputActive,
				warpToggleHint,
				warpHistoryHint,
				warpAiHint,
				ended,
				notice,
				scrollText,
				modKey,
				blocks,
				atPrompt,
				showBlocksSurface,
				activeBlockId,
				selectedIds,
				blockToast,
				picker,
				pickerBlocks,
				historyStore,
				popup,
				popupAnchor,
				historyOpen,
				aiBar,
				currentCwd,
				currentInputLine,
				recentCommands,
				lastExitCode,
				onPopupSelect,
				onPopupAccept,
				closeHistorySearch,
				onHistoryInsert,
				openAiBar,
				closeAiBar,
				onAiInsert,
				openHistorySearch,
				onWarpEditorChange,
				onWarpSubmit,
				onWarpSubmitAi,
				onWarpInterrupt,
				onToggleWarpMode,
				historyNavPrev,
				historyNavNext,
				showToast,
				getBlockOutput,
				onSelectBlock,
				clearBlockSelection,
				onCopyBlockOutput,
				onCopyBlockCommand,
				onCopySelectedOutputs,
				onCopySelectedCommands,
				onRerunBlock,
				onToggleCollapse,
				focusActiveInput,
				openPicker,
				onPickerSent,
				onPaneKeyDown,
			};
		},
	});
</script>
