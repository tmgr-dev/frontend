<template>
	<div class="mgr-pty" data-manager-pty>
		<div class="mgr-pty-bar">
			<span class="mgr-pty-dot" aria-hidden="true"></span>
			<span class="mgr-pty-label">{{
				$t('manager.pty.notice', { shortcut })
			}}</span>
			<span
				v-if="transportMode === 'direct'"
				class="mgr-pty-transport"
				data-pty-transport="direct"
				>Direct</span
			>
			<span v-if="scrollText" class="mgr-pty-scroll">{{ scrollText }}</span>
			<span v-if="noticeText" class="mgr-pty-notice" role="alert">{{
				noticeText
			}}</span>
			<button type="button" class="btn sm mgr-pty-back" @click="$emit('back')">
				{{ $t('manager.pty.backToChat') }}
			</button>
		</div>
		<div ref="host" class="mgr-pty-host"></div>
		<div v-if="closedReason !== null" class="mgr-pty-overlay">
			<p class="mgr-pty-closed">
				{{ $t('manager.pty.closed', { reason: closedReason }) }}
			</p>
			<div class="mgr-pty-overlay-acts">
				<button type="button" class="btn sm pri" @click="reconnect">
					{{ $t('manager.pty.reconnect') }}
				</button>
				<button type="button" class="btn sm" @click="$emit('back')">
					{{ $t('manager.pty.backToChat') }}
				</button>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import {
		createController,
		type KeyEventLike,
	} from '@/runner-terminal/controller';
	import { createXterm, wireTerminal } from '@/runner-terminal/xterm';
	import type { TermFrame } from '@/runner/api';
	import { defineComponent, type PropType } from 'vue';
	import {
		managerOpenExternalUrl,
		managerPtyAck,
		managerPtyAttach,
		managerPtyDetach,
		managerPtyInput,
		managerPtyResize,
		managerPtyScroll,
	} from '../api';
	import { isPtyToggleShortcut, isTransientPtyCloseReason } from '../ptyView';

	const ACK_BATCH_MS = 150;
	const MAX_AUTO_REATTACH = 3;
	const AUTO_REATTACH_BASE_MS = 500;
	const AUTO_REATTACH_STABLE_MS = 10_000;

	type XtermHandle = ReturnType<typeof createXterm>;
	type PtyController = ReturnType<typeof createController>;

	export default defineComponent({
		name: 'ManagerPtyView',
		props: {
			sessionId: { type: String, default: '' },
			machine: { type: String, default: '' },
			roomKind: {
				type: String as PropType<'session' | 'manager'>,
				default: 'session',
			},
			shortcut: { type: String, default: 'Cmd+Shift+T' },
		},
		emits: ['back'],
		data() {
			return {
				scrollText: null as string | null,
				noticeText: null as string | null,
				closedReason: null as string | null,
				transportMode: null as 'direct' | 'ws' | null,
				xterm: null as XtermHandle | null,
				controller: null as PtyController | null,
				observer: null as ResizeObserver | null,
				resizeDisposable: null as { dispose(): void } | null,
				disposed: false,
				attachId: null as number | null,
				attachGen: 0,
				ackTimer: null as ReturnType<typeof setTimeout> | null,
				pendingAckSeq: 0,
				lastAckSentAt: 0,
				reattachTimer: null as ReturnType<typeof setTimeout> | null,
				stableTimer: null as ReturnType<typeof setTimeout> | null,
				autoReattachAttempts: 0,
			};
		},
		computed: {
			hasAttachTarget(): boolean {
				return this.roomKind === 'manager' || Boolean(this.sessionId);
			},
			attachTarget(): string {
				return `${this.roomKind}\0${this.machine}\0${this.sessionId}`;
			},
		},
		watch: {
			attachTarget(next: string, prev: string) {
				if (next === prev || this.disposed) return;
				this.detachCurrent();
				this.resetUiState();
				this.xterm?.term.reset();
				if (this.hasAttachTarget) {
					void this.attach(this.sessionId, this.machine, this.roomKind);
				}
			},
		},
		mounted() {
			const host = this.$refs.host as HTMLElement | undefined;
			if (!host) return;

			const xterm = createXterm((uri) => {
				if (!this.disposed) void managerOpenExternalUrl(uri).catch(() => {});
			});
			this.xterm = xterm;

			wireTerminal(xterm.term, host, {
				handleKey: (event: KeyEventLike) => {
					if (isPtyToggleShortcut(event)) return true;
					return this.controller?.handleKey(event) ?? false;
				},
				wheel: (deltaY: number) => {
					this.controller?.wheel(deltaY);
				},
				onInput: (data: string) => {
					this.controller?.onInput(data);
				},
				onBinary: (data: string) => {
					this.controller?.onBinary(data);
				},
				mouseTracking: () => this.controller?.mouseTracking() ?? false,
			});

			this.resizeDisposable = xterm.term.onResize(({ cols, rows }) => {
				const id = this.attachId;
				if (id !== null && !this.disposed) {
					void managerPtyResize(id, cols, rows).catch(() => {});
				}
			});

			xterm.term.open(host);
			if (host.clientWidth > 0 && host.clientHeight > 0) {
				xterm.fit.fit();
			}
			if (typeof ResizeObserver !== 'undefined') {
				this.observer = new ResizeObserver(() => {
					if (!this.disposed && host.clientWidth > 0 && host.clientHeight > 0) {
						xterm.fit.fit();
					}
				});
				this.observer.observe(host);
			}
			xterm.term.focus();
			window.addEventListener('beforeunload', this.onBeforeUnload);

			if (this.hasAttachTarget) {
				void this.attach(this.sessionId, this.machine, this.roomKind);
			}
		},
		beforeUnmount() {
			this.teardown();
		},
		methods: {
			onBeforeUnload() {
				this.detachCurrent();
			},
			clearTimers() {
				if (this.ackTimer !== null) {
					clearTimeout(this.ackTimer);
					this.ackTimer = null;
				}
				this.pendingAckSeq = 0;
				this.lastAckSentAt = 0;
				if (this.reattachTimer !== null) {
					clearTimeout(this.reattachTimer);
					this.reattachTimer = null;
				}
				if (this.stableTimer !== null) {
					clearTimeout(this.stableTimer);
					this.stableTimer = null;
				}
			},
			resetUiState() {
				this.closedReason = null;
				this.scrollText = null;
				this.noticeText = null;
				this.transportMode = null;
				this.autoReattachAttempts = 0;
			},
			scheduleQuietReattach(reason: string): boolean {
				if (
					this.disposed ||
					!this.hasAttachTarget ||
					!isTransientPtyCloseReason(reason) ||
					this.autoReattachAttempts >= MAX_AUTO_REATTACH
				) {
					return false;
				}
				const attempt = this.autoReattachAttempts;
				this.autoReattachAttempts += 1;
				const delay = AUTO_REATTACH_BASE_MS * Math.pow(2, attempt);
				if (this.reattachTimer !== null) {
					clearTimeout(this.reattachTimer);
				}
				this.reattachTimer = setTimeout(() => {
					this.reattachTimer = null;
					if (this.disposed || !this.hasAttachTarget) return;
					void this.attach(this.sessionId, this.machine, this.roomKind);
				}, delay);
				return true;
			},
			createBoundController(
				boundAttachId: number,
				gen: number,
				isRemote: boolean,
			): PtyController {
				const xterm = this.xterm!;
				const isCurrent = () =>
					!this.disposed &&
					gen === this.attachGen &&
					this.attachId === boundAttachId;
				const flushAck = () => {
					this.ackTimer = null;
					if (!isCurrent() || this.pendingAckSeq === 0) return;
					const seq = this.pendingAckSeq;
					this.pendingAckSeq = 0;
					this.lastAckSentAt = Date.now();
					void managerPtyAck(boundAttachId, seq).catch(() => {});
				};
				return createController({
					term: xterm.term,
					api: {
						ack: (seq) => {
							if (!isCurrent()) return;
							if (!isRemote) {
								return managerPtyAck(boundAttachId, seq).catch(() => {});
							}
							if (seq > this.pendingAckSeq) {
								this.pendingAckSeq = seq;
							}
							const elapsed = Date.now() - this.lastAckSentAt;
							if (this.ackTimer === null && elapsed >= ACK_BATCH_MS) {
								flushAck();
								return;
							}
							if (this.ackTimer === null) {
								this.ackTimer = setTimeout(
									flushAck,
									Math.max(0, ACK_BATCH_MS - elapsed),
								);
							}
						},
						input: (data, binary) => {
							if (!isCurrent()) return;
							return managerPtyInput(boundAttachId, data, binary);
						},
						scroll: (offset) => {
							if (!isCurrent()) return;
							return managerPtyScroll(boundAttachId, offset).catch(() => {});
						},
						detach: () => {
							if (this.attachId === boundAttachId) {
								this.clearTimers();
								this.attachId = null;
								this.controller = null;
							}
							return managerPtyDetach(boundAttachId).catch(() => {});
						},
						openLink: (url) => managerOpenExternalUrl(url).catch(() => {}),
					},
					view: {
						setHeader() {},
						setScrollText: (text) => {
							if (isCurrent()) this.scrollText = text;
						},
						setNotice: (text) => {
							if (isCurrent()) this.noticeText = text;
						},
						showClosed: (reason) => {
							if (isCurrent()) {
								this.clearTimers();
								this.attachId = null;
								this.controller = null;
								if (!this.scheduleQuietReattach(reason)) {
									this.closedReason = reason;
								}
							}
						},
						hideClosed: () => {
							if (isCurrent()) this.closedReason = null;
						},
						closeWindow: () => {
							this.$emit('back');
						},
						setTransport: (mode) => {
							if (isCurrent()) this.transportMode = mode;
						},
					},
				});
			},
			detachCurrent() {
				const id = this.attachId;
				this.clearTimers();
				this.attachGen += 1;
				this.attachId = null;
				this.controller = null;
				if (id !== null) {
					void managerPtyDetach(id).catch(() => {});
				}
			},
			async attach(
				sid: string,
				machine = '',
				roomKind: 'session' | 'manager' = 'session',
			) {
				const xterm = this.xterm;
				if (!xterm || this.disposed || (roomKind !== 'manager' && !sid)) return;
				const gen = ++this.attachGen;
				this.attachId = null;
				this.controller = null;
				const pendingFrames: TermFrame[] = [];
				let boundController: PtyController | null = null;
				const attachCols = xterm.term.cols;
				const attachRows = xterm.term.rows;
				try {
					const onFrame = (frame: TermFrame) => {
						if (this.disposed || gen !== this.attachGen) return;
						if (!boundController) {
							pendingFrames.push(frame);
							return;
						}
						boundController.handleFrame(frame);
					};
					const info = await (roomKind === 'manager'
						? managerPtyAttach(
								sid,
								onFrame,
								attachCols,
								attachRows,
								machine || undefined,
								'manager',
							)
						: machine
							? managerPtyAttach(sid, onFrame, attachCols, attachRows, machine)
							: managerPtyAttach(sid, onFrame, attachCols, attachRows));
					if (this.disposed || gen !== this.attachGen) {
						void managerPtyDetach(info.attachId).catch(() => {});
						return;
					}
					this.attachId = info.attachId;
					this.closedReason = null;
					if (this.stableTimer !== null) {
						clearTimeout(this.stableTimer);
					}
					const attachedId = info.attachId;
					this.stableTimer = setTimeout(() => {
						this.stableTimer = null;
						if (
							!this.disposed &&
							gen === this.attachGen &&
							this.attachId === attachedId
						) {
							this.autoReattachAttempts = 0;
						}
					}, AUTO_REATTACH_STABLE_MS);
					boundController = this.createBoundController(
						info.attachId,
						gen,
						Boolean(machine),
					);
					this.controller = boundController;
					for (const frame of pendingFrames) {
						if (this.disposed || gen !== this.attachGen) return;
						boundController.handleFrame(frame);
					}
					if (
						this.attachId === info.attachId &&
						(xterm.term.cols !== attachCols || xterm.term.rows !== attachRows)
					) {
						void managerPtyResize(
							info.attachId,
							xterm.term.cols,
							xterm.term.rows,
						).catch(() => {});
					}
					xterm.term.focus();
				} catch (error) {
					if (this.disposed || gen !== this.attachGen) return;
					this.clearTimers();
					this.attachId = null;
					this.controller = null;
					const reason = error instanceof Error ? error.message : String(error);
					if (!this.scheduleQuietReattach(reason)) {
						this.closedReason = reason;
					}
				}
			},
			reconnect() {
				if (!this.hasAttachTarget || this.disposed) return;
				this.detachCurrent();
				this.resetUiState();
				this.xterm?.term.reset();
				void this.attach(this.sessionId, this.machine, this.roomKind);
			},
			teardown() {
				if (this.disposed) return;
				this.disposed = true;
				window.removeEventListener('beforeunload', this.onBeforeUnload);
				this.detachCurrent();
				this.observer?.disconnect();
				this.observer = null;
				this.resizeDisposable?.dispose();
				this.resizeDisposable = null;
				this.xterm?.dispose();
				this.xterm = null;
				this.controller = null;
			},
		},
	});
</script>
