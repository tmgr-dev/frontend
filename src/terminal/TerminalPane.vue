<template>
	<div
		class="tp"
		:class="{ focused }"
		@mousedown="$emit('focus', leafId)"
		@keydown.capture="onPaneKeyDown"
	>
		<CommandBlocksBar
			v-if="sessionId && blocks.length > 0"
			:blocks="blocks"
			:expanded="blocksExpanded"
			:at-prompt="atPrompt"
			:active-block-id="activeBlockId"
			:selected-ids="selectedIds"
			:nav-hint="navHint"
			@toggle-open="blocksExpanded = !blocksExpanded"
			@select="onSelectBlock"
			@select-all="onSelectAllBlocks"
			@clear-selection="clearBlockSelection"
			@copy-output="onCopyBlockOutput"
			@copy-command="onCopyBlockCommand"
			@copy-selected-outputs="onCopySelectedOutputs"
			@copy-selected-commands="onCopySelectedCommands"
			@rerun="onRerunBlock"
			@ask-wrong="openPicker($event, true)"
			@send-chat="openPicker($event, false)"
			@toggle-collapse="onToggleCollapse"
		/>
		<div v-show="sessionId" ref="host" class="tp-host"></div>
		<div v-if="!sessionId" class="tp-empty">
			Pick a session on the left, or press {{ modKey }}T to open a new terminal.
		</div>
		<div v-if="scrollText" class="tp-scroll">{{ scrollText }}</div>
		<div v-if="notice" class="tp-notice" role="alert">{{ notice }}</div>
		<div v-if="blockToast" class="tp-toast" role="status">{{ blockToast }}</div>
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
	</div>
</template>

<script lang="ts">
	import { createController } from '@/runner-terminal/controller';
	import { createXterm, wireTerminal } from '@/runner-terminal/xterm';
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
	import {
		createBlockTracker,
		isBlockNavKey,
		selectBlocks,
		type BlockTracker,
		type CommandBlock,
		type SelectModifiers,
	} from './blocks';
	import CommandBlocksBar from './CommandBlocksBar.vue';
	import { pasteDictation } from './dictation';
	import { LOCAL_ID } from './machines';
	import ManagerChatPicker from './ManagerChatPicker.vue';
	import { registerPane } from './paneRegistry';
	import { createSuggestions } from './suggestions';
	import type { ProgramRecord } from './types';

	const TOAST_MS = 2500;

	export default defineComponent({
		name: 'TerminalPane',
		components: { CommandBlocksBar, ManagerChatPicker },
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
			const host = ref<HTMLElement | null>(null);
			const ended = ref<string | null>(null);
			const notice = ref<string | null>(null);
			const scrollText = ref<string | null>(null);
			const modKey = mac ? '⌘' : 'Ctrl+Alt+';
			const navHint = mac ? '⌘↑/↓' : 'Ctrl+Alt+↑/↓';

			const blocks = ref<CommandBlock[]>([]);
			const atPrompt = ref(false);
			const blocksExpanded = ref(true);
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
			let suggestions: ReturnType<typeof createSuggestions> | null = null;
			let blockTracker: BlockTracker | null = null;
			let observer: ResizeObserver | null = null;
			let handle: string | null = null;
			let ready: Promise<string> = Promise.reject(new Error('detached'));
			ready.catch(() => undefined);
			let token = 0;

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

			const onSelectAllBlocks = () => {
				const ids = orderedBlockIds();
				selectedIds.value = ids;
				selectionAnchor.value = ids[0] ?? null;
			};

			const clearBlockSelection = () => {
				selectedIds.value = [];
				selectionAnchor.value = null;
				activeBlockId.value = null;
				xterm?.term.focus();
			};

			const onCopyBlockOutput = (id: string) => {
				const block = blocks.value.find((b) => b.id === id);
				if (!block) return;
				void copyText(getBlockOutput(block), 'Copied clean output');
			};

			const onCopyBlockCommand = (id: string) => {
				const block = blocks.value.find((b) => b.id === id);
				if (!block) return;
				void copyText(block.command, 'Copied command');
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
				void shellInput(handle, `${block.command}\r`).catch((err) => {
					notice.value = String(err);
				});
				xterm?.term.focus();
			};

			const onToggleCollapse = (id: string) => {
				blockTracker?.toggleCollapse(id);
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
				if (picker.value) return;
				if (blocks.value.length === 0) return;

				const nav = isBlockNavKey(event, mac);
				if (nav) {
					event.preventDefault();
					event.stopPropagation();
					blocksExpanded.value = true;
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
					showClosed: (reason) => (ended.value = reason),
					hideClosed: () => (ended.value = null),
					closeWindow: () => undefined,
				},
			});

			const detach = () => {
				token += 1;
				const current = handle;
				suggestions?.reset();
				blockTracker?.reset();
				picker.value = null;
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
								emit('program', sessionId, frame.records);
								return;
							}
							if (frame.type === 'shell') {
								suggestions?.onShell(frame.state);
								blockTracker?.onShell(frame.state);
								return;
							}
							if (frame.type === 'closed') emit('ended', sessionId);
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
					if (info.session.shell) {
						blockTracker?.onShell(info.session.shell);
					}
					if (term.cols !== cols || term.rows !== rows) {
						void shellResize(info.handle, term.cols, term.rows).catch(() => {});
					}
				} catch (error) {
					settle.reject(error);
					if (mine === token) ended.value = String(error);
				}
			};

			const unregister = registerPane(props.leafId, {
				pasteText: (text) => (xterm ? pasteDictation(xterm.term, text) : false),
				focus: () => xterm?.term.focus(),
			});

			onMounted(() => {
				const el = host.value;
				if (!el) return;
				xterm = createXterm((uri) => controller.openLink(uri));
				wireTerminal(xterm.term, el, controller);
				suggestions = createSuggestions({
					term: xterm.term,
					isScrolled: () => scrollText.value !== null,
					handle: () => handle,
					local: () => !props.machine || props.machine === LOCAL_ID,
				});
				blockTracker = createBlockTracker({
					term: xterm.term,
					onChange: syncBlocks,
				});
				xterm.term.onData((data) => suggestions?.onTyped(data));
				xterm.term.onWriteParsed(() => {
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
				if (props.focused) xterm.term.focus();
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
					if (focused && props.sessionId) xterm?.term.focus();
				},
			);

			onBeforeUnmount(() => {
				if (toastTimer) clearTimeout(toastTimer);
				unregister();
				detach();
				observer?.disconnect();
				suggestions?.dispose();
				suggestions = null;
				blockTracker?.dispose();
				blockTracker = null;
				xterm?.dispose();
				xterm = null;
			});

			return {
				host,
				ended,
				notice,
				scrollText,
				modKey,
				navHint,
				blocks,
				atPrompt,
				blocksExpanded,
				activeBlockId,
				selectedIds,
				blockToast,
				picker,
				pickerBlocks,
				getBlockOutput,
				onSelectBlock,
				onSelectAllBlocks,
				clearBlockSelection,
				onCopyBlockOutput,
				onCopyBlockCommand,
				onCopySelectedOutputs,
				onCopySelectedCommands,
				onRerunBlock,
				onToggleCollapse,
				openPicker,
				onPickerSent,
				onPaneKeyDown,
			};
		},
	});
</script>
