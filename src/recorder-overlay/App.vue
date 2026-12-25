<template>
	<div
		class="shell"
		:class="{
			pill: !expanded,
			hud: expanded,
			hovered: !expanded && pillHover,
			clickable: !expanded && state.kind === 'done',
		}"
		:data-tauri-drag-region="!expanded || undefined"
		@pointerenter="onPointerEnter"
		@pointerleave="onPointerLeave"
		@click="onPillClick"
	>
		<!-- COLLAPSED PILL STATE -->
		<template v-if="!expanded">
			<template v-if="state.kind === 'recording'">
				<button
					type="button"
					class="manul-btn"
					:title="$t('meetings.recorder.overlay.expand')"
					:aria-label="$t('meetings.recorder.overlay.expand')"
					@click.stop="toggleExpanded(true)"
				>
					<img :src="listeningImg" alt="" class="manul-img" draggable="false" />
					<span class="dot rec badge-dot" aria-hidden="true"></span>
				</button>

				<div v-if="!pillHover" class="pill-metrics" data-tauri-drag-region>
					<span class="clock" data-tauri-drag-region>{{
						formatClock(state.elapsedMs)
					}}</span>
					<div class="mini-meters" data-tauri-drag-region>
						<div class="mini-meter" :title="$t('meetings.recorder.you')">
							<span>{{ $t('meetings.recorder.you') }}</span>
							<i><b :style="{ width: meter(state.micLevel) }"></b></i>
						</div>
						<div class="mini-meter" :title="$t('meetings.recorder.others')">
							<span>{{ $t('meetings.recorder.others') }}</span>
							<i
								><b
									class="others"
									:style="{ width: meter(state.systemLevel) }"
								></b
							></i>
						</div>
					</div>
				</div>

				<div v-else class="pill-actions">
					<button
						type="button"
						class="pill-action"
						@click.stop="toggleExpanded(true)"
					>
						<svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true">
							<path
								d="M6 2.5H2.5V6M10 2.5h3.5V6M6 13.5H2.5V10M10 13.5h3.5V10"
								stroke="currentColor"
								stroke-width="1.5"
								stroke-linecap="round"
								stroke-linejoin="round"
								fill="none"
							/>
						</svg>
						<span>{{ $t('meetings.recorder.overlay.expand') }}</span>
					</button>
					<button
						type="button"
						class="pill-action"
						:class="{ muted: state.muted }"
						:title="$t('meetings.recorder.muteHint')"
						@click.stop="toggleMute"
					>
						<svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true">
							<path
								d="M8 1.5a2.2 2.2 0 0 0-2.2 2.2v4a2.2 2.2 0 0 0 4.4 0v-4A2.2 2.2 0 0 0 8 1.5ZM3.5 7.7a4.5 4.5 0 0 0 9 0M8 12.2v2.3"
								stroke="currentColor"
								stroke-width="1.4"
								stroke-linecap="round"
								fill="none"
							/>
							<path
								v-if="state.muted"
								d="M2.5 2.5l11 11"
								stroke="currentColor"
								stroke-width="1.6"
								stroke-linecap="round"
							/>
						</svg>
						<span>{{
							state.muted
								? $t('meetings.recorder.overlay.muted')
								: $t('meetings.recorder.overlay.mute')
						}}</span>
					</button>
					<button
						type="button"
						class="pill-action stop"
						@click.stop="stopRecording"
					>
						<svg viewBox="0 0 12 12" width="10" height="10" aria-hidden="true">
							<rect
								x="2"
								y="2"
								width="8"
								height="8"
								rx="1.8"
								fill="currentColor"
							/>
						</svg>
						<span>{{ $t('meetings.recorder.overlay.stop') }}</span>
					</button>
				</div>
			</template>

			<template v-else-if="state.kind === 'transcribing'">
				<div class="manul-avatar" data-tauri-drag-region>
					<img
						:src="transcribingImg"
						alt=""
						class="manul-img"
						draggable="false"
					/>
					<span class="dot busy badge-dot" aria-hidden="true"></span>
				</div>
				<div class="transcribe-meta" data-tauri-drag-region>
					<span class="label" data-tauri-drag-region>{{
						$t('meetings.recorder.overlay.transcribing', {
							percent: state.percent,
						})
					}}</span>
					<div class="progress-track">
						<b :style="{ width: `${state.percent}%` }"></b>
					</div>
				</div>
				<button type="button" class="pill-action" @click.stop="cancelJob">
					{{ $t('meetings.recorder.overlay.cancel') }}
				</button>
			</template>

			<template v-else-if="state.kind === 'done'">
				<div class="manul-avatar">
					<img :src="listeningImg" alt="" class="manul-img" draggable="false" />
					<span class="dot ok badge-dot" aria-hidden="true"></span>
				</div>
				<span class="label grow">{{
					$t('meetings.recorder.overlay.recordingSaved')
				}}</span>
				<span class="open-hint">{{
					$t('meetings.recorder.overlay.open')
				}}</span>
			</template>

			<template v-else-if="state.kind === 'error'">
				<span class="dot bad" aria-hidden="true"></span>
				<span class="label err grow">{{
					state.message || $t('meetings.recorder.overlay.somethingWrong')
				}}</span>
				<button type="button" class="pill-action" @click.stop="dismissAndHide">
					{{ $t('meetings.recorder.overlay.dismiss') }}
				</button>
			</template>

			<template v-else>
				<div class="manul-avatar" data-tauri-drag-region>
					<img :src="listeningImg" alt="" class="manul-img" draggable="false" />
				</div>
				<span class="label" data-tauri-drag-region>TMGR</span>
			</template>
		</template>

		<!-- EXPANDED HUD STATE (380x440) -->
		<template v-else>
			<header class="hud-header" data-tauri-drag-region>
				<div class="hud-brand" data-tauri-drag-region>
					<div class="manul-avatar small" data-tauri-drag-region>
						<img
							:src="
								state.kind === 'transcribing' ? transcribingImg : listeningImg
							"
							alt=""
							class="manul-img"
							draggable="false"
						/>
						<span
							class="dot badge-dot"
							:class="dotClass"
							aria-hidden="true"
						></span>
					</div>
					<span class="clock" data-tauri-drag-region>{{
						formatClock(state.elapsedMs)
					}}</span>
					<div class="hud-mini-bars" data-tauri-drag-region>
						<i :title="$t('meetings.recorder.you')"
							><b :style="{ width: meter(state.micLevel) }"></b
						></i>
						<i :title="$t('meetings.recorder.others')"
							><b
								class="others"
								:style="{ width: meter(state.systemLevel) }"
							></b
						></i>
					</div>
				</div>

				<div class="hud-controls">
					<button
						type="button"
						class="icon-pill"
						:class="{ muted: state.muted }"
						:title="$t('meetings.recorder.muteHint')"
						@click="toggleMute"
					>
						<svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true">
							<path
								d="M8 1.5a2.2 2.2 0 0 0-2.2 2.2v4a2.2 2.2 0 0 0 4.4 0v-4A2.2 2.2 0 0 0 8 1.5ZM3.5 7.7a4.5 4.5 0 0 0 9 0M8 12.2v2.3"
								stroke="currentColor"
								stroke-width="1.4"
								stroke-linecap="round"
								fill="none"
							/>
							<path
								v-if="state.muted"
								d="M2.5 2.5l11 11"
								stroke="currentColor"
								stroke-width="1.6"
								stroke-linecap="round"
							/>
						</svg>
					</button>
					<button
						type="button"
						class="icon-pill stop"
						:title="$t('meetings.recorder.overlay.stop')"
						@click="stopRecording"
					>
						<svg viewBox="0 0 12 12" width="10" height="10" aria-hidden="true">
							<rect
								x="2"
								y="2"
								width="8"
								height="8"
								rx="1.8"
								fill="currentColor"
							/>
						</svg>
						<span>{{ $t('meetings.recorder.overlay.stop') }}</span>
					</button>
					<button
						type="button"
						class="icon-pill"
						:title="$t('meetings.recorder.overlay.collapse')"
						:aria-label="$t('meetings.recorder.overlay.collapse')"
						@click="toggleExpanded(false)"
					>
						<svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true">
							<path
								d="M2.5 6H6V2.5M13.5 6H10V2.5M2.5 10H6v3.5M13.5 10H10v3.5"
								stroke="currentColor"
								stroke-width="1.5"
								stroke-linecap="round"
								stroke-linejoin="round"
								fill="none"
							/>
						</svg>
					</button>
				</div>
			</header>

			<nav class="hud-tabs">
				<button
					type="button"
					class="tab-btn"
					:class="{ active: activeTab === 'notes' }"
					@click="activeTab = 'notes'"
				>
					{{ $t('meetings.recorder.overlay.tabNotes') }}
					<span v-if="notes.length" class="tab-badge">{{ notes.length }}</span>
				</button>
				<button
					type="button"
					class="tab-btn"
					:class="{ active: activeTab === 'chat' }"
					@click="openChatTab"
				>
					{{ $t('meetings.recorder.overlay.tabChat') }}
					<span v-if="chatPendingCount" class="tab-badge accent">{{
						chatPendingCount
					}}</span>
				</button>
			</nav>

			<!-- TAB 1: LIVE CAPTIONS + NOTES & BOOKMARKS -->
			<section v-if="activeTab === 'notes'" class="hud-body">
				<div class="panel captions-panel">
					<div class="panel-bar">
						<button
							type="button"
							class="live-toggle"
							:class="{
								on: state.modelInstalled && state.liveCaptionsEnabled,
							}"
							:disabled="!state.modelInstalled"
							:title="
								state.modelInstalled
									? $t('meetings.recorder.overlay.liveCaptions')
									: $t('meetings.recorder.overlay.liveCaptionsNoModel')
							"
							@click="toggleLiveCaptions"
						>
							<span class="live-dot"></span>
							<span>{{
								state.modelInstalled && state.liveCaptionsEnabled
									? $t('meetings.recorder.overlay.liveCaptionsOn')
									: $t('meetings.recorder.overlay.liveCaptionsOff')
							}}</span>
						</button>

						<button type="button" class="bookmark-btn" @click="markMoment">
							<span>🔖</span>
							<span>{{ $t('meetings.recorder.overlay.markMoment') }}</span>
						</button>
					</div>

					<div ref="captionsList" class="captions-scroll">
						<div v-if="!state.modelInstalled" class="empty-hint">
							{{ $t('meetings.recorder.overlay.liveCaptionsNoModel') }}
						</div>
						<div v-else-if="!state.liveCaptionsEnabled" class="empty-hint">
							{{ $t('meetings.recorder.overlay.liveCaptionsPaused') }}
						</div>
						<div v-else-if="captions.length === 0" class="empty-hint">
							{{ $t('meetings.recorder.overlay.liveCaptionsListening') }}
						</div>
						<div
							v-for="cap in captions"
							:key="cap.id"
							class="caption-row"
							:class="{ highlighted: highlightedCaptionId === cap.id }"
						>
							<span class="ts">[{{ formatClock(cap.startMs) }}]</span>
							<span class="spk" :class="cap.speaker"
								>{{
									cap.speaker === 'you'
										? $t('meetings.recorder.you')
										: $t('meetings.recorder.others')
								}}:</span
							>
							<span class="cap-text">{{ cap.text }}</span>
						</div>
					</div>
				</div>

				<div class="panel notes-panel">
					<div ref="notesListEl" class="notes-scroll">
						<div v-if="notes.length === 0" class="empty-hint">
							{{ $t('meetings.recorder.overlay.notesEmpty') }}
						</div>
						<div
							v-for="(item, idx) in notes"
							:key="`${item.tMs}-${idx}`"
							class="note-row"
						>
							<button
								type="button"
								class="ts-btn"
								:title="
									copiedNoteIdx === idx
										? $t('meetings.recorder.overlay.copiedTimestamp')
										: formatNoteLine(item)
								"
								@click="onNoteTimestampClick(item, idx)"
							>
								[{{ formatClock(item.tMs) }}]
							</button>
							<span class="note-icon" aria-hidden="true">{{
								noteTagIcon(item.tag)
							}}</span>
							<span class="note-text">{{ item.text }}</span>
						</div>
					</div>

					<div class="composer">
						<div class="tag-chips">
							<button
								v-for="chip in noteChips"
								:key="chip.tag"
								type="button"
								class="tag-chip"
								:class="{ on: activeTag === chip.tag }"
								:title="$t(chip.tooltipKey)"
								@click="pickTag(chip.tag)"
							>
								<span aria-hidden="true">{{ chip.icon }}</span>
								<span>{{ $t(chip.labelKey) }}</span>
							</button>
						</div>

						<div class="input-row">
							<input
								ref="noteField"
								v-model="note"
								class="text-input"
								type="text"
								maxlength="500"
								:placeholder="
									saved
										? $t('meetings.recorder.overlay.noteSaved')
										: $t('meetings.recorder.overlay.notePlaceholder')
								"
								@focus="focusInput(true)"
								@blur="focusInput(false)"
								@keydown.enter.prevent="saveNote"
							/>
							<button
								type="button"
								class="send-btn"
								:disabled="!note.trim()"
								@click="saveNote"
							>
								+
							</button>
						</div>
					</div>
				</div>
			</section>

			<!-- TAB 2: ASK ACTIVE CHAT COPILOT -->
			<section v-else class="hud-body chat-body">
				<div class="chat-session-row">
					<select
						v-model="selectedSessionId"
						class="session-select"
						:aria-label="$t('meetings.recorder.overlay.chat.sessionLabel')"
						:disabled="chatSessions.length === 0"
						@focus="focusInput(true)"
						@blur="focusInput(false)"
					>
						<option v-if="chatSessions.length === 0" value="">
							{{ $t('meetings.recorder.overlay.chat.noSessions') }}
						</option>
						<option v-for="s in chatSessions" :key="s.id" :value="s.id">
							{{ s.isManager ? '★ ' : '' }}{{ s.title
							}}{{ s.agent ? ` (${s.agent})` : '' }}
						</option>
					</select>
					<button
						type="button"
						class="icon-pill"
						:title="$t('meetings.recorder.overlay.chat.refresh')"
						@click="refreshChatSessions"
					>
						↻
					</button>
				</div>

				<div class="chat-context-bar">
					<span class="context-pill">{{ chatModeLabel }}</span>
					<label class="full-toggle">
						<input v-model="chatFullMeeting" type="checkbox" />
						<span>{{ $t('meetings.recorder.overlay.chat.fullMeeting') }}</span>
					</label>
				</div>

				<div ref="chatLogEl" class="panel chat-log-panel">
					<div
						v-if="chatLog.length === 0 && !isSelectedSessionWaiting"
						class="empty-hint"
					>
						{{ chatModeLabel }}
					</div>
					<div
						v-for="(entry, i) in chatLog"
						:key="entry.id || i"
						class="chat-log-row"
						:class="entry.role"
					>
						<template v-if="entry.role === 'reply'">
							<div class="chat-reply-head">
								<span class="chat-reply-author">✨ {{ entry.author }}</span>
								<span class="ts">[{{ entry.at }}]</span>
							</div>
							<div class="chat-reply-body">{{ entry.text }}</div>
						</template>
						<template v-else>
							<span class="ts">[{{ entry.at }}]</span>
							<span class="chat-log-msg">{{ entry.text }}</span>
						</template>
					</div>
					<div v-if="isSelectedSessionWaiting" class="chat-log-row thinking">
						<span class="thinking-dot" aria-hidden="true"></span>
						<span>{{ $t('meetings.recorder.overlay.chat.thinking') }}</span>
					</div>
				</div>

				<div class="input-row">
					<input
						ref="chatField"
						v-model="chatQuestion"
						class="text-input"
						type="text"
						maxlength="1000"
						:placeholder="
							$t('meetings.recorder.overlay.chat.questionPlaceholder')
						"
						@focus="focusInput(true)"
						@blur="focusInput(false)"
						@keydown.enter.prevent="sendChat"
					/>
					<button
						type="button"
						class="send-btn primary"
						:disabled="!canSendChat || chatSending"
						@click="sendChat"
					>
						{{
							chatSending
								? $t('meetings.recorder.overlay.chat.sending')
								: $t('meetings.recorder.overlay.chat.send')
						}}
					</button>
				</div>
			</section>
		</template>
	</div>
</template>

<script lang="ts">
	import type { UnlistenFn } from '@tauri-apps/api/event';
	import { defineComponent, nextTick } from 'vue';
	import listeningImg from '../manager/assets/manul/manul_dictate_listening.webp';
	import transcribingImg from '../manager/assets/manul/manul_dictate_transcribing.webp';
	import * as api from './api';
	import type { OverlayChatReply, OverlayChatSession } from './api';
	import {
		buildChatPayload,
		COPILOT_NOTE_TAG,
		formatBookmarkContext,
		formatCopilotNoteText,
		selectContextCaptions,
		type WatermarkMap,
	} from './chatCopilot';
	import {
		formatClock,
		formatNoteLine,
		initialState,
		NOTE_CHIPS,
		noteTagIcon,
		reduce,
		sortLiveCaptions,
		toggleTag,
		type LiveCaption,
		type NoteTag,
		type OverlayEvent,
		type OverlayNote,
		type OverlayState,
	} from './overlayState';

	const POLL_MS = 1000;
	const DONE_HIDE_MS = 10_000;

	interface ChatLogEntry {
		id?: string;
		at: string;
		role: 'sent' | 'reply' | 'error';
		author?: string;
		text: string;
		sessionId?: string;
	}

	export default defineComponent({
		name: 'RecorderOverlay',
		data() {
			return {
				listeningImg,
				transcribingImg,
				noteChips: NOTE_CHIPS,
				state: initialState as OverlayState,
				expanded: false,
				visible: false,
				pillHover: false,
				activeTab: 'notes' as 'notes' | 'chat',
				note: '',
				activeTag: null as NoteTag | null,
				saved: false,
				copiedNoteIdx: -1,
				highlightedCaptionId: null as number | null,
				captions: [] as LiveCaption[],
				notes: [] as OverlayNote[],
				chatSessions: [] as OverlayChatSession[],
				selectedSessionId: '',
				chatQuestion: '',
				chatFullMeeting: false,
				chatSending: false,
				chatWatermarks: {} as WatermarkMap,
				chatLog: [] as ChatLogEntry[],
				chatPendingSince: {} as Record<string, number>,
				seenReplyIds: {} as Record<string, boolean>,
				persistedReplyIds: {} as Record<string, boolean>,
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
			selectedSession(): OverlayChatSession | null {
				return (
					this.chatSessions.find((s) => s.id === this.selectedSessionId) ??
					this.chatSessions[0] ??
					null
				);
			},
			chatPreview() {
				return selectContextCaptions(
					this.selectedSession?.id ?? '',
					this.captions,
					this.chatWatermarks,
					this.chatFullMeeting,
					undefined,
					this.notes,
				);
			},
			chatPendingCount(): number {
				return this.chatPreview.captions.length + this.chatPreview.notes.length;
			},
			chatModeLabel(): string {
				const p = this.chatPreview;
				if (p.captions.length === 0 && p.notes.length === 0) {
					return this.captions.length > 0 || this.notes.length > 0
						? this.$t('meetings.recorder.overlay.chat.modeUpToDate')
						: this.$t('meetings.recorder.overlay.chat.modeNoCaptions');
				}
				if (p.captions.length === 0) {
					return p.mode === 'delta'
						? this.$t('meetings.recorder.overlay.chat.modeNotesDelta', {
								count: p.notes.length,
							})
						: this.$t('meetings.recorder.overlay.chat.modeNotes', {
								count: p.notes.length,
							});
				}
				const range = `${formatClock(p.fromMs ?? 0)}–${formatClock(p.toMs ?? 0)}`;
				const count = p.captions.length;
				const base =
					p.mode === 'delta'
						? this.$t('meetings.recorder.overlay.chat.modeDelta', {
								range,
								count,
							})
						: p.mode === 'full'
							? this.$t('meetings.recorder.overlay.chat.modeFull', {
									range,
									count,
								})
							: this.$t('meetings.recorder.overlay.chat.modeRecent', {
									range,
									count,
								});
				if (p.notes.length > 0) {
					return this.$t('meetings.recorder.overlay.chat.modeWithNotes', {
						base,
						count: p.notes.length,
					});
				}
				return base;
			},
			canSendChat(): boolean {
				if (!this.selectedSession) return false;
				return (
					this.chatPreview.captions.length > 0 ||
					this.chatPreview.notes.length > 0 ||
					this.chatQuestion.trim().length > 0
				);
			},
			isSelectedSessionWaiting(): boolean {
				const id = this.selectedSession?.id;
				return id ? this.chatPendingSince[id] !== undefined : false;
			},
		},
		watch: {
			'state.kind'(next: string, prev: string) {
				window.clearTimeout(this.doneTimer);
				if (next === 'transcribing' || next === 'done') {
					if (this.expanded) {
						void this.toggleExpanded(false);
					}
				}
				if (next === 'done') {
					this.armDone();
				} else if (next === 'idle' && prev === 'transcribing') {
					void api.hide();
				}
			},
			'state.recordingId'(next: string | null, prev: string | null) {
				if (next && next !== prev) {
					this.captions = [];
					this.notes = [];
					this.chatWatermarks = {};
					this.chatLog = [];
					this.chatPendingSince = {};
					this.seenReplyIds = {};
					this.persistedReplyIds = {};
					this.chatFullMeeting = false;
					this.activeTab = 'notes';
					void this.syncLiveData();
				}
			},
			pillHover(value: boolean) {
				window.clearTimeout(this.doneTimer);
				if (!value && this.state.kind === 'done') {
					this.armDone();
				}
			},
			visible(value: boolean) {
				window.clearInterval(this.timer);
				if (value) {
					this.pillHover = false;
					void this.poll();
					void this.syncLiveData();
					this.timer = window.setInterval(() => void this.poll(), POLL_MS);
				}
			},
		},
		async mounted() {
			this.unlisten = await Promise.all([
				api.onVisible((visible) => {
					this.visible = visible;
				}),
				api.onExpanded((expanded) => {
					this.expanded = expanded;
					if (expanded) {
						this.pillHover = false;
						void this.syncLiveData();
						void this.refreshChatSessions();
					}
				}),
				api.onProgress((progress) =>
					this.apply({ type: 'progress', progress }),
				),
				api.onLiveCaption((caption) => {
					if (
						this.state.recordingId &&
						caption.recordingId !== this.state.recordingId
					) {
						return;
					}
					if (!this.captions.some((c) => c.id === caption.id)) {
						this.captions = sortLiveCaptions([...this.captions, caption]).slice(
							-400,
						);
						this.scrollCaptionsToBottom();
					}
				}),
				api.onChatReply((reply) => {
					void this.handleChatReply(reply);
				}),
			]);
		},
		beforeUnmount() {
			window.clearInterval(this.timer);
			window.clearTimeout(this.doneTimer);
			this.unlisten.forEach((off) => off());
		},
		methods: {
			formatClock,
			formatNoteLine,
			noteTagIcon,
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
			async syncLiveData() {
				const expectedId = this.state.recordingId;
				try {
					const [caps, notes] = await Promise.all([
						api.liveCaptions().catch(() => [] as LiveCaption[]),
						api.notesList().catch(() => [] as OverlayNote[]),
					]);
					if (this.state.recordingId !== expectedId) {
						return;
					}
					const filtered = expectedId
						? caps.filter((c) => c.recordingId === expectedId)
						: caps;
					if (filtered.length) {
						const byId = new Map<number, LiveCaption>();
						for (const c of filtered) byId.set(c.id, c);
						for (const c of this.captions) byId.set(c.id, c);
						this.captions = sortLiveCaptions([...byId.values()]).slice(-400);
						this.scrollCaptionsToBottom();
					}
					this.notes = notes;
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
			onPointerEnter() {
				this.pillHover = true;
			},
			onPointerLeave() {
				this.pillHover = false;
			},
			onPillClick() {
				if (!this.expanded && this.state.kind === 'done') {
					this.openMeetings(false);
				}
			},
			async toggleExpanded(next: boolean) {
				this.expanded = next;
				this.pillHover = false;
				await api.setExpanded(next).catch(() => undefined);
				if (next) {
					void this.syncLiveData();
					void this.refreshChatSessions();
				}
			},
			async toggleMute() {
				await api.setMuted(!this.state.muted).catch(() => undefined);
				await this.poll();
			},
			async toggleLiveCaptions() {
				if (!this.state.modelInstalled) return;
				const next = !this.state.liveCaptionsEnabled;
				const applied = await api.setLiveCaptions(next).catch(() => next);
				this.state = { ...this.state, liveCaptionsEnabled: applied };
			},
			focusInput(focus: boolean) {
				void api.focusNote(focus).catch(() => undefined);
			},
			pickTag(tag: NoteTag) {
				this.activeTag = toggleTag(this.activeTag, tag);
			},
			async saveNote() {
				const text = this.note.trim();
				const field = this.$refs.noteField as HTMLInputElement | undefined;
				field?.blur();
				if (!text) return;
				try {
					const created = await api.addNote(text, this.activeTag);
					this.notes.push(created);
					this.scrollNotesToBottom();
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
			async markMoment() {
				const text = formatBookmarkContext(
					this.captions,
					this.state.elapsedMs,
					this.$t('meetings.recorder.overlay.momentDefault'),
				);
				try {
					const created = await api.addNote(text, null);
					this.notes.push(created);
					this.scrollNotesToBottom();
				} catch {
					return;
				}
			},
			onNoteTimestampClick(item: OverlayNote, idx: number) {
				const line = formatNoteLine(item);
				void navigator.clipboard?.writeText(line).catch(() => undefined);
				this.copiedNoteIdx = idx;
				window.setTimeout(() => {
					if (this.copiedNoteIdx === idx) this.copiedNoteIdx = -1;
				}, 1200);

				if (this.captions.length) {
					let best = this.captions[0];
					let bestDist = Math.abs(best.startMs - item.tMs);
					for (const cap of this.captions) {
						const dist = Math.abs(cap.startMs - item.tMs);
						if (dist < bestDist) {
							best = cap;
							bestDist = dist;
						}
					}
					this.highlightedCaptionId = best.id;
					window.setTimeout(() => {
						if (this.highlightedCaptionId === best.id) {
							this.highlightedCaptionId = null;
						}
					}, 2000);
				}
			},
			openChatTab() {
				this.activeTab = 'chat';
				void this.refreshChatSessions();
			},
			async refreshChatSessions() {
				try {
					const sessions = await api.listChatSessions();
					this.chatSessions = sessions;
					if (
						sessions.length &&
						!sessions.some((s) => s.id === this.selectedSessionId)
					) {
						this.selectedSessionId = sessions[0].id;
					}
				} catch {
					return;
				}
			},
			async sendChat() {
				const session = this.selectedSession;
				if (!session || this.chatSending) return;
				const payload = buildChatPayload({
					sessionId: session.id,
					captions: this.captions,
					notes: this.notes,
					watermarks: this.chatWatermarks,
					question: this.chatQuestion,
					fullMeeting: this.chatFullMeeting,
				});
				if (!payload.bodyMd) return;

				const sentAtMs = Date.now();
				const hadPending = this.chatPendingSince[session.id];
				this.chatPendingSince = {
					...this.chatPendingSince,
					[session.id]: sentAtMs,
				};
				this.chatSending = true;
				try {
					const trimmedQuestion = this.chatQuestion.trim();
					await api.sendToChat(session.room, payload.bodyMd, {
						sessionLabel: session.title,
						question: trimmedQuestion || undefined,
					});
					if (payload.nextWatermark) {
						this.chatWatermarks = {
							...this.chatWatermarks,
							[session.id]: payload.nextWatermark,
						};
					}
					this.chatQuestion = '';
					this.chatFullMeeting = false;
					this.chatLog.push({
						at: formatClock(this.state.elapsedMs),
						role: 'sent',
						sessionId: session.id,
						text: this.$t('meetings.recorder.overlay.chat.sent', {
							title: session.title,
						}),
					});
					if (this.chatLog.length > 40) this.chatLog.shift();
					this.scrollChatLogToBottom();
				} catch {
					if (this.chatPendingSince[session.id] === sentAtMs) {
						const nextPending = { ...this.chatPendingSince };
						if (hadPending !== undefined) {
							nextPending[session.id] = hadPending;
						} else {
							delete nextPending[session.id];
						}
						this.chatPendingSince = nextPending;
					}
					this.chatLog.push({
						at: formatClock(this.state.elapsedMs),
						role: 'error',
						text: this.$t('meetings.recorder.overlay.chat.sendFailed'),
					});
					if (this.chatLog.length > 40) this.chatLog.shift();
					this.scrollChatLogToBottom();
				} finally {
					this.chatSending = false;
				}
			},
			async handleChatReply(reply: OverlayChatReply) {
				const pendingSince = this.chatPendingSince[reply.sessionId];
				if (pendingSince === undefined) return;
				if (reply.tsMs > 0 && reply.tsMs + 5_000 < pendingSince) return;

				const nextPending = { ...this.chatPendingSince };
				delete nextPending[reply.sessionId];
				this.chatPendingSince = nextPending;

				const sessionTitle =
					this.chatSessions.find((s) => s.id === reply.sessionId)?.title ||
					reply.author;
				if (!this.seenReplyIds[reply.id]) {
					this.seenReplyIds[reply.id] = true;
					this.chatLog.push({
						id: reply.id,
						at: formatClock(this.state.elapsedMs),
						role: 'reply',
						author: sessionTitle,
						text: reply.bodyMd,
						sessionId: reply.sessionId,
					});
					if (this.chatLog.length > 40) this.chatLog.shift();
					this.scrollChatLogToBottom();
				}

				if (
					this.state.kind !== 'recording' ||
					this.persistedReplyIds[reply.id]
				) {
					return;
				}
				const noteText = formatCopilotNoteText(sessionTitle, reply.bodyMd);
				if (!noteText) return;
				try {
					const created = await api.addNote(noteText, COPILOT_NOTE_TAG);
					this.persistedReplyIds[reply.id] = true;
					const duplicate = this.notes.some(
						(n) =>
							n.tMs === created.tMs &&
							n.text === created.text &&
							n.tag === created.tag,
					);
					if (!duplicate) {
						this.notes.push(created);
						this.scrollNotesToBottom();
					}
				} catch {
					return;
				}
			},
			async stopRecording() {
				if (this.expanded) {
					this.expanded = false;
					await api.setExpanded(false).catch(() => undefined);
				}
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
			dismissAndHide() {
				this.dismiss();
				void api.hide();
			},
			openMeetings(insights: boolean) {
				if (this.state.recordingId) {
					void api.open(this.state.recordingId, insights);
				}
			},
			scrollCaptionsToBottom() {
				void nextTick(() => {
					const el = this.$refs.captionsList as HTMLElement | undefined;
					if (el) el.scrollTop = el.scrollHeight;
				});
			},
			scrollNotesToBottom() {
				void nextTick(() => {
					const el = this.$refs.notesListEl as HTMLElement | undefined;
					if (el) el.scrollTop = el.scrollHeight;
				});
			},
			scrollChatLogToBottom() {
				void nextTick(() => {
					const el = this.$refs.chatLogEl as HTMLElement | undefined;
					if (el) el.scrollTop = el.scrollHeight;
				});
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
		color: #ededf0;
		background: rgba(20, 21, 26, 0.92);
		backdrop-filter: blur(16px);
		box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.1);
		overflow: hidden;
	}

	.shell.pill {
		flex-direction: row;
		align-items: center;
		gap: 8px;
		padding: 0 10px 0 6px;
		border-radius: 999px;
	}

	.shell.pill.clickable {
		cursor: pointer;
	}

	.shell.hud {
		border-radius: 14px;
		padding: 8px 10px 10px;
		gap: 8px;
	}

	.manul-btn,
	.manul-avatar {
		position: relative;
		width: 34px;
		height: 34px;
		flex: 0 0 34px;
		border-radius: 50%;
		display: flex;
		align-items: center;
		justify-content: center;
		background: rgba(255, 255, 255, 0.06);
		border: 0;
		padding: 0;
	}

	.manul-btn {
		cursor: pointer;
	}

	.manul-btn:hover {
		background: rgba(255, 255, 255, 0.14);
	}

	.manul-avatar.small {
		width: 28px;
		height: 28px;
		flex: 0 0 28px;
	}

	.manul-img {
		width: 28px;
		height: 28px;
		image-rendering: pixelated;
		object-fit: contain;
		pointer-events: none;
	}

	.manul-avatar.small .manul-img {
		width: 22px;
		height: 22px;
	}

	.badge-dot {
		position: absolute;
		right: 0;
		bottom: 0;
		box-shadow: 0 0 0 2px rgba(20, 21, 26, 0.95);
	}

	.dot {
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: #8d8d97;
		flex: 0 0 auto;
	}

	.dot.rec {
		background: #ff453a;
		animation: pulse 1.3s ease-in-out infinite;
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
			opacity: 0.38;
		}
	}

	.pill-metrics {
		flex: 1;
		min-width: 0;
		display: flex;
		align-items: center;
		gap: 10px;
	}

	.clock {
		font-weight: 700;
		font-size: 13px;
		font-variant-numeric: tabular-nums;
		letter-spacing: 0.01em;
		white-space: nowrap;
	}

	.mini-meters {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 4px;
	}

	.mini-meter {
		display: flex;
		align-items: center;
		gap: 6px;
		font-size: 9.5px;
		color: #9b9ca6;
	}

	.mini-meter span {
		width: 36px;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.mini-meter i,
	.hud-mini-bars i {
		flex: 1;
		height: 3px;
		border-radius: 2px;
		background: rgba(255, 255, 255, 0.12);
		overflow: hidden;
	}

	.mini-meter b,
	.hud-mini-bars b {
		display: block;
		height: 100%;
		background: #3ecf8e;
		transition: width 0.18s ease-out;
	}

	.mini-meter b.others,
	.hud-mini-bars b.others {
		background: #58a6ff;
	}

	.pill-actions {
		flex: 1;
		min-width: 0;
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: 5px;
	}

	.pill-action,
	.icon-pill,
	.tab-btn,
	.live-toggle,
	.bookmark-btn,
	.tag-chip,
	.send-btn,
	.ts-btn {
		font: inherit;
		color: inherit;
		border: 0;
		cursor: pointer;
	}

	.pill-action {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		padding: 5px 8px;
		border-radius: 999px;
		font-size: 11px;
		font-weight: 600;
		background: rgba(255, 255, 255, 0.1);
		white-space: nowrap;
		transition: background 0.15s;
	}

	.pill-action:hover {
		background: rgba(255, 255, 255, 0.18);
	}

	.pill-action.muted,
	.icon-pill.muted {
		background: rgba(255, 180, 84, 0.22);
		color: #ffd08a;
	}

	.pill-action.stop,
	.icon-pill.stop {
		background: #ff453a;
		color: #fff;
	}

	.pill-action.stop:hover,
	.icon-pill.stop:hover {
		background: #ff5b52;
	}

	.transcribe-meta {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 4px;
	}

	.progress-track {
		height: 3px;
		border-radius: 2px;
		background: rgba(255, 255, 255, 0.12);
		overflow: hidden;
	}

	.progress-track b {
		display: block;
		height: 100%;
		background: #ffb454;
		transition: width 0.25s;
	}

	.label {
		font-weight: 600;
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}

	.label.err {
		color: #ff8a80;
	}

	.grow {
		flex: 1;
	}

	.open-hint {
		font-size: 11px;
		font-weight: 600;
		color: #3ecf8e;
		padding: 3px 8px;
		border-radius: 999px;
		background: rgba(62, 207, 142, 0.14);
	}

	/* EXPANDED HUD */
	.hud-header {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		padding-bottom: 6px;
		border-bottom: 1px solid rgba(255, 255, 255, 0.08);
	}

	.hud-brand {
		display: flex;
		align-items: center;
		gap: 8px;
		min-width: 0;
		flex: 1;
	}

	.hud-mini-bars {
		width: 56px;
		display: flex;
		flex-direction: column;
		gap: 3px;
	}

	.hud-controls {
		display: flex;
		align-items: center;
		gap: 5px;
	}

	.icon-pill {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		padding: 4px 7px;
		border-radius: 7px;
		font-size: 11px;
		font-weight: 600;
		background: rgba(255, 255, 255, 0.08);
	}

	.icon-pill:hover {
		background: rgba(255, 255, 255, 0.16);
	}

	.hud-tabs {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 4px;
		padding: 2px;
		border-radius: 8px;
		background: rgba(255, 255, 255, 0.05);
	}

	.tab-btn {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 5px;
		padding: 5px 8px;
		border-radius: 6px;
		font-size: 11px;
		font-weight: 600;
		color: #a6a7b3;
		background: transparent;
	}

	.tab-btn.active {
		color: #fff;
		background: rgba(255, 255, 255, 0.12);
	}

	.tab-badge {
		font-size: 10px;
		padding: 0 5px;
		border-radius: 999px;
		background: rgba(255, 255, 255, 0.14);
	}

	.tab-badge.accent {
		background: rgba(62, 207, 142, 0.22);
		color: #6ce8b2;
	}

	.hud-body {
		flex: 1;
		min-height: 0;
		display: flex;
		flex-direction: column;
		gap: 8px;
	}

	.panel {
		display: flex;
		flex-direction: column;
		background: rgba(255, 255, 255, 0.04);
		border: 1px solid rgba(255, 255, 255, 0.07);
		border-radius: 10px;
		overflow: hidden;
	}

	.captions-panel {
		flex: 1.05;
		min-height: 0;
	}

	.notes-panel {
		flex: 1.2;
		min-height: 0;
	}

	.panel-bar {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 6px;
		padding: 5px 8px;
		border-bottom: 1px solid rgba(255, 255, 255, 0.06);
	}

	.live-toggle {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		padding: 2px 7px;
		border-radius: 999px;
		font-size: 10.5px;
		font-weight: 600;
		color: #9b9ca6;
		background: rgba(255, 255, 255, 0.06);
	}

	.live-toggle.on {
		color: #6ce8b2;
		background: rgba(62, 207, 142, 0.16);
	}

	.live-toggle:disabled {
		opacity: 0.45;
		cursor: not-allowed;
	}

	.live-dot {
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: currentColor;
	}

	.bookmark-btn {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		padding: 2px 8px;
		border-radius: 999px;
		font-size: 10.5px;
		font-weight: 600;
		background: rgba(88, 166, 255, 0.16);
		color: #99cbff;
	}

	.bookmark-btn:hover {
		background: rgba(88, 166, 255, 0.26);
	}

	.captions-scroll,
	.notes-scroll,
	.chat-log-panel {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		padding: 6px 8px;
		display: flex;
		flex-direction: column;
		gap: 4px;
		user-select: text;
	}

	.empty-hint {
		color: #828391;
		font-size: 11px;
		line-height: 1.4;
		padding: 4px 2px;
	}

	.caption-row,
	.note-row,
	.chat-log-row {
		display: flex;
		align-items: baseline;
		gap: 5px;
		font-size: 11.5px;
		line-height: 1.38;
		padding: 2px 4px;
		border-radius: 5px;
	}

	.caption-row.highlighted {
		background: rgba(88, 166, 255, 0.18);
	}

	.ts {
		font-size: 10px;
		font-variant-numeric: tabular-nums;
		color: #848594;
		flex: 0 0 auto;
	}

	.ts-btn {
		font-size: 10px;
		font-variant-numeric: tabular-nums;
		color: #7eb8ff;
		background: none;
		padding: 0;
		flex: 0 0 auto;
	}

	.ts-btn:hover {
		text-decoration: underline;
	}

	.spk {
		font-weight: 600;
		flex: 0 0 auto;
	}

	.spk.you {
		color: #6ce8b2;
	}

	.spk.others {
		color: #89c4ff;
	}

	.cap-text,
	.note-text,
	.chat-log-msg {
		word-break: break-word;
		color: #e6e7ec;
	}

	.note-icon {
		flex: 0 0 auto;
		font-size: 11px;
	}

	.composer {
		padding: 6px 8px;
		border-top: 1px solid rgba(255, 255, 255, 0.07);
		display: flex;
		flex-direction: column;
		gap: 6px;
	}

	.tag-chips {
		display: flex;
		flex-wrap: wrap;
		gap: 4px;
	}

	.tag-chip {
		display: inline-flex;
		align-items: center;
		gap: 3px;
		padding: 2px 6px;
		border-radius: 6px;
		font-size: 10.5px;
		font-weight: 600;
		background: rgba(255, 255, 255, 0.07);
		color: #c7c8d2;
	}

	.tag-chip:hover {
		background: rgba(255, 255, 255, 0.14);
	}

	.tag-chip.on {
		background: rgba(88, 166, 255, 0.26);
		color: #fff;
		box-shadow: inset 0 0 0 1px rgba(88, 166, 255, 0.55);
	}

	.input-row {
		display: flex;
		align-items: center;
		gap: 5px;
	}

	.text-input,
	.session-select {
		flex: 1;
		min-width: 0;
		padding: 5px 8px;
		border-radius: 7px;
		border: 1px solid rgba(255, 255, 255, 0.1);
		background: rgba(0, 0, 0, 0.28);
		color: #ededf0;
		font: inherit;
		outline: none;
		user-select: text;
	}

	.text-input:focus,
	.session-select:focus {
		border-color: rgba(88, 166, 255, 0.6);
	}

	.send-btn {
		padding: 5px 10px;
		border-radius: 7px;
		font-weight: 600;
		background: rgba(255, 255, 255, 0.14);
		color: #fff;
		white-space: nowrap;
	}

	.send-btn.primary {
		background: #2f81f7;
	}

	.send-btn.primary:hover:not(:disabled) {
		background: #428ef9;
	}

	.send-btn:disabled {
		opacity: 0.4;
		cursor: not-allowed;
	}

	.chat-body {
		gap: 8px;
	}

	.chat-session-row {
		display: flex;
		align-items: center;
		gap: 5px;
	}

	.chat-context-bar {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 6px;
		font-size: 10.5px;
		color: #9b9ca6;
	}

	.context-pill {
		padding: 2px 7px;
		border-radius: 999px;
		background: rgba(255, 255, 255, 0.06);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.full-toggle {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		cursor: pointer;
		white-space: nowrap;
	}

	.chat-log-row.error .chat-log-msg {
		color: #ff8a80;
	}

	.chat-log-row.reply {
		flex-direction: column;
		gap: 3px;
		padding: 6px 8px;
		border-radius: 8px;
		background: rgba(88, 166, 255, 0.11);
		border-left: 2px solid rgba(88, 166, 255, 0.7);
		user-select: text;
	}

	.chat-reply-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 6px;
	}

	.chat-reply-author {
		font-size: 10.5px;
		font-weight: 600;
		color: #9ecbff;
	}

	.chat-reply-body {
		white-space: pre-wrap;
		word-break: break-word;
		color: #f0f2f7;
		line-height: 1.4;
	}

	.chat-log-row.thinking {
		align-items: center;
		color: #9b9ca6;
		font-style: italic;
	}

	.thinking-dot {
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: #58a6ff;
		animation: pulse 1.1s ease-in-out infinite;
	}
</style>
