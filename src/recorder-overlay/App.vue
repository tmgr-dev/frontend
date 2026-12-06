<template>
	<div class="shell" :class="{ pill: collapsed }" data-tauri-drag-region>
		<template v-if="collapsed">
			<button
				type="button"
				class="dot-btn"
				aria-label="Expand"
				@click="toggleCollapsed"
			>
				<span class="dot" :class="dotClass"></span>
			</button>
			<span class="label" data-tauri-drag-region>{{ pillText }}</span>
		</template>
		<template v-else>
			<div class="row" data-tauri-drag-region>
				<button
					type="button"
					class="dot-btn"
					aria-label="Collapse"
					@click="toggleCollapsed"
				>
					<span class="dot" :class="dotClass"></span>
				</button>
				<span class="label" data-tauri-drag-region>{{ title }}</span>
				<span class="grow" data-tauri-drag-region></span>
				<button type="button" class="ghost" aria-label="Close" @click="close">
					<svg viewBox="0 0 12 12" width="10" height="10" aria-hidden="true">
						<path
							d="M2 2l8 8M10 2l-8 8"
							stroke="currentColor"
							stroke-width="1.6"
							stroke-linecap="round"
							fill="none"
						/>
					</svg>
				</button>
			</div>

			<template v-if="state.kind === 'recording'">
				<div class="meters" data-tauri-drag-region>
					<div class="meter">
						<span>You</span>
						<i><b :style="{ width: meter(state.micLevel) }"></b></i>
					</div>
					<div class="meter">
						<span>Others</span>
						<i><b :style="{ width: meter(state.systemLevel) }"></b></i>
					</div>
				</div>
				<div class="row">
					<button
						type="button"
						class="chip"
						:class="{ on: state.muted }"
						title="Mutes only the TMGR recording, not the call app"
						@click="toggleMute"
					>
						<svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true">
							<path
								d="M8 1.5a2.2 2.2 0 0 0-2.2 2.2v4a2.2 2.2 0 0 0 4.4 0v-4A2.2 2.2 0 0 0 8 1.5ZM3.5 7.7a4.5 4.5 0 0 0 9 0M8 12.2v2.3"
								stroke="currentColor"
								stroke-width="1.3"
								stroke-linecap="round"
								fill="none"
							/>
							<path
								v-if="state.muted"
								d="M2.5 2.5l11 11"
								stroke="currentColor"
								stroke-width="1.5"
								stroke-linecap="round"
							/>
						</svg>
						{{ state.muted ? 'You muted' : 'Mute' }}
					</button>
					<input
						ref="noteField"
						v-model="note"
						class="note"
						type="text"
						maxlength="500"
						:placeholder="saved ? 'Saved' : 'Note'"
						@focus="focusNote(true)"
						@blur="focusNote(false)"
						@keydown.enter.prevent="saveNote"
					/>
					<button
						v-for="tag in tags"
						:key="tag"
						type="button"
						class="chip small"
						:class="{ on: activeTag === tag }"
						@click="pickTag(tag)"
					>
						{{ tag }}
					</button>
					<button type="button" class="stop" @click="stopRecording">
						Stop
					</button>
				</div>
			</template>

			<div v-else-if="state.kind === 'transcribing'" class="row">
				<span class="label">Transcribing {{ state.percent }}%</span>
				<span class="grow"></span>
				<button type="button" class="chip" @click="cancelJob">Cancel</button>
			</div>

			<div
				v-else-if="state.kind === 'done'"
				class="row"
				@pointerenter="hover = true"
				@pointerleave="hover = false"
			>
				<button type="button" class="chip" @click="openMeetings(false)">
					Open
				</button>
				<button
					v-if="state.hasTranscript"
					type="button"
					class="chip"
					@click="openMeetings(true)"
				>
					Process locally
				</button>
				<button
					v-if="state.hasTranscript"
					type="button"
					class="chip"
					@click="copyTranscript"
				>
					{{ copied ? 'Copied' : 'Copy' }}
				</button>
			</div>

			<div v-else-if="state.kind === 'error'" class="row">
				<span class="label err">{{ state.message }}</span>
				<span class="grow"></span>
				<button type="button" class="chip" @click="dismiss">Dismiss</button>
			</div>
		</template>
	</div>
</template>

<script lang="ts">
	import type { UnlistenFn } from '@tauri-apps/api/event';
	import { defineComponent } from 'vue';
	import * as api from './api';
	import {
		copyText,
		formatClock,
		initialState,
		reduce,
		toggleTag,
		type NoteTag,
		type OverlayEvent,
		type OverlayState,
	} from './overlayState';

	const POLL_MS = 1000;
	const DONE_HIDE_MS = 10_000;

	export default defineComponent({
		name: 'RecorderOverlay',
		data() {
			return {
				state: initialState as OverlayState,
				collapsed: false,
				visible: false,
				note: '',
				activeTag: null as NoteTag | null,
				saved: false,
				copied: false,
				hover: false,
				tags: ['clarify', 'task', 'dig'] as NoteTag[],
				timer: 0 as number,
				doneTimer: 0 as number,
				unlisten: [] as UnlistenFn[],
			};
		},
		computed: {
			dotClass(): string {
				return this.state.kind === 'recording'
					? 'rec'
					: this.state.kind === 'error'
						? 'bad'
						: this.state.kind === 'done'
							? 'ok'
							: 'busy';
			},
			title(): string {
				switch (this.state.kind) {
					case 'recording':
						return formatClock(this.state.elapsedMs);
					case 'transcribing':
						return 'Transcribing';
					case 'done':
						return 'Recording saved';
					case 'error':
						return 'Something went wrong';
					default:
						return 'Recorder';
				}
			},
			pillText(): string {
				return this.state.kind === 'recording'
					? formatClock(this.state.elapsedMs)
					: this.state.kind === 'transcribing'
						? `${this.state.percent}%`
						: this.title;
			},
		},
		watch: {
			'state.kind'(next: string, prev: string) {
				window.clearTimeout(this.doneTimer);
				if (next === 'done') {
					this.armDone();
				} else if (next === 'idle' && prev === 'transcribing') {
					void api.hide();
				}
			},
			hover(value: boolean) {
				window.clearTimeout(this.doneTimer);
				if (!value && this.state.kind === 'done') {
					this.armDone();
				}
			},
			visible(value: boolean) {
				window.clearInterval(this.timer);
				if (value) {
					void this.poll();
					this.timer = window.setInterval(() => void this.poll(), POLL_MS);
				}
			},
		},
		async mounted() {
			this.unlisten = await Promise.all([
				api.onVisible((visible) => {
					this.visible = visible;
				}),
				api.onProgress((progress) =>
					this.apply({ type: 'progress', progress }),
				),
			]);
		},
		beforeUnmount() {
			window.clearInterval(this.timer);
			window.clearTimeout(this.doneTimer);
			this.unlisten.forEach((off) => off());
		},
		methods: {
			apply(event: OverlayEvent) {
				this.state = reduce(this.state, event);
			},
			async poll() {
				try {
					this.apply({ type: 'status', status: await api.status() });
				} catch {
					return;
				}
			},
			armDone() {
				this.doneTimer = window.setTimeout(() => {
					this.dismiss();
					void api.hide();
				}, DONE_HIDE_MS);
			},
			meter(level: number): string {
				return `${Math.round(Math.sqrt(level) * 100)}%`;
			},
			async toggleCollapsed() {
				this.collapsed = !this.collapsed;
				await api.resize(this.collapsed).catch(() => undefined);
			},
			async toggleMute() {
				await api.setMuted(!this.state.muted).catch(() => undefined);
				await this.poll();
			},
			focusNote(focus: boolean) {
				void api.focusNote(focus).catch(() => undefined);
			},
			pickTag(tag: NoteTag) {
				this.activeTag = toggleTag(this.activeTag, tag);
			},
			async saveNote() {
				const text = this.note.trim();
				const field = this.$refs.noteField as HTMLInputElement | undefined;
				field?.blur();
				if (!text) {
					return;
				}
				try {
					await api.addNote(text, this.activeTag);
				} catch {
					return;
				}
				this.note = '';
				this.activeTag = null;
				this.saved = true;
				window.setTimeout(() => {
					this.saved = false;
				}, 1200);
			},
			async stopRecording() {
				try {
					const result = await api.stop();
					this.apply({ type: 'stopped', ...result });
				} catch {
					await this.poll();
				}
			},
			async cancelJob() {
				await api.cancel().catch(() => undefined);
			},
			dismiss() {
				this.apply({ type: 'dismiss' });
			},
			close() {
				if (this.state.kind === 'done' || this.state.kind === 'error') {
					this.dismiss();
				}
				void api.hide();
			},
			openMeetings(insights: boolean) {
				if (this.state.recordingId) {
					void api.open(this.state.recordingId, insights);
				}
			},
			async copyTranscript() {
				if (!this.state.recordingId) {
					return;
				}
				try {
					const text = copyText(await api.segments(this.state.recordingId));
					await navigator.clipboard.writeText(text);
					this.copied = true;
					window.setTimeout(() => {
						this.copied = false;
					}, 1500);
				} catch {
					this.copied = false;
				}
			},
		},
	});
</script>

<style>
	html,
	body {
		background: transparent;
		margin: 0;
		overflow: hidden;
	}

	body {
		font-family:
			system-ui,
			-apple-system,
			'Segoe UI',
			sans-serif;
		font-size: 12px;
		-webkit-font-smoothing: antialiased;
		user-select: none;
	}

	.shell {
		box-sizing: border-box;
		width: 100vw;
		height: 100vh;
		display: flex;
		flex-direction: column;
		justify-content: center;
		gap: 6px;
		padding: 8px 10px;
		border-radius: 12px;
		color: #ededf0;
		background: rgba(24, 24, 28, 0.88);
		backdrop-filter: blur(14px);
		box-shadow: 0 0 0 1px rgba(255, 255, 255, 0.08);
	}

	.shell.pill {
		flex-direction: row;
		align-items: center;
		gap: 6px;
		padding: 0 10px;
		border-radius: 999px;
	}

	.row {
		display: flex;
		align-items: center;
		gap: 6px;
		min-width: 0;
	}

	.grow {
		flex: 1;
	}

	.label {
		font-weight: 600;
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}

	.label.err {
		color: #ff8a80;
		overflow: hidden;
		text-overflow: ellipsis;
	}

	.dot-btn,
	.ghost,
	.chip,
	.stop {
		font: inherit;
		color: inherit;
		border: 0;
		cursor: pointer;
	}

	.dot-btn {
		display: flex;
		padding: 4px;
		background: none;
	}

	.dot {
		width: 9px;
		height: 9px;
		border-radius: 50%;
		background: #8d8d97;
	}

	.dot.rec {
		background: #ff453a;
		animation: pulse 1.4s ease-in-out infinite;
	}

	.dot.ok {
		background: #3ecf8e;
	}

	.dot.bad {
		background: #ff8a80;
	}

	.dot.busy {
		background: #ffb454;
	}

	@keyframes pulse {
		50% {
			opacity: 0.4;
		}
	}

	.ghost {
		display: flex;
		padding: 4px;
		border-radius: 6px;
		background: none;
		opacity: 0.6;
	}

	.ghost:hover {
		opacity: 1;
		background: rgba(255, 255, 255, 0.08);
	}

	.meters {
		display: flex;
		flex-direction: column;
		gap: 3px;
	}

	.meter {
		display: flex;
		align-items: center;
		gap: 6px;
		font-size: 10px;
		color: #8d8d97;
	}

	.meter span {
		width: 34px;
	}

	.meter i {
		flex: 1;
		height: 3px;
		border-radius: 2px;
		background: rgba(255, 255, 255, 0.1);
		overflow: hidden;
	}

	.meter b {
		display: block;
		height: 100%;
		background: #3ecf8e;
		transition: width 0.2s;
	}

	.chip {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		padding: 3px 8px;
		border-radius: 7px;
		background: rgba(255, 255, 255, 0.08);
		white-space: nowrap;
	}

	.chip:hover {
		background: rgba(255, 255, 255, 0.14);
	}

	.chip.on {
		background: rgba(255, 69, 58, 0.28);
		color: #ffb3ad;
	}

	.chip.small {
		padding: 3px 5px;
		font-size: 10px;
	}

	.note {
		flex: 1;
		min-width: 0;
		padding: 3px 7px;
		border: 0;
		border-radius: 7px;
		font: inherit;
		color: inherit;
		background: rgba(255, 255, 255, 0.06);
		outline: none;
		user-select: text;
	}

	.stop {
		padding: 3px 10px;
		border-radius: 7px;
		font-weight: 600;
		background: #ff453a;
		color: #fff;
	}
</style>
