<template>
	<div class="tp" :class="{ focused }" @mousedown="$emit('focus', leafId)">
		<div v-show="sessionId" ref="host" class="tp-host"></div>
		<div v-if="!sessionId" class="tp-empty">
			Pick a session on the left, or press {{ modKey }}T to open a new terminal.
		</div>
		<div v-if="scrollText" class="tp-scroll">{{ scrollText }}</div>
		<div v-if="notice" class="tp-notice" role="alert">{{ notice }}</div>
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
	</div>
</template>

<script lang="ts">
	import { createController } from '@/runner-terminal/controller';
	import { createXterm, wireTerminal } from '@/runner-terminal/xterm';
	import { desktopPlatform, isMacLike } from '@/utils/desktop';
	import {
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
	import { pasteDictation } from './dictation';
	import { LOCAL_ID } from './machines';
	import { registerPane } from './paneRegistry';
	import { createSuggestions } from './suggestions';
	import type { ProgramRecord } from './types';

	export default defineComponent({
		name: 'TerminalPane',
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
			const host = ref<HTMLElement | null>(null);
			const ended = ref<string | null>(null);
			const notice = ref<string | null>(null);
			const scrollText = ref<string | null>(null);
			const modKey = isMacLike(desktopPlatform()) ? '⌘' : 'Ctrl+Alt+';

			let xterm: ReturnType<typeof createXterm> | null = null;
			let suggestions: ReturnType<typeof createSuggestions> | null = null;
			let observer: ResizeObserver | null = null;
			let handle: string | null = null;
			let ready: Promise<string> = Promise.reject(new Error('detached'));
			ready.catch(() => undefined);
			let token = 0;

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
				xterm.term.onData((data) => suggestions?.onTyped(data));
				xterm.term.onWriteParsed(() => suggestions?.onWritten());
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
				unregister();
				detach();
				observer?.disconnect();
				suggestions?.dispose();
				suggestions = null;
				xterm?.dispose();
				xterm = null;
			});

			return { host, ended, notice, scrollText, modKey };
		},
	});
</script>
