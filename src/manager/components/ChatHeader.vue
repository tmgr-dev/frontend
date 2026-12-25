<template>
	<div class="mh2-wrap">
		<div class="mh2" data-tauri-drag-region>
			<button
				v-if="showSidebarToggle"
				type="button"
				class="ibd"
				:class="{ active: sidebarOpen }"
				:aria-pressed="sidebarOpen ? 'true' : 'false'"
				:aria-label="$t('manager.header.toggleSidebar')"
				:title="$t('manager.header.toggleSidebar')"
				data-act="toggle-sidebar"
				@click="$emit('toggle-sidebar')"
			>
				<Icon name="sidebar" />
			</button>
			<Avatar :agent="info.agent" :manager="isManager" :state="info.state" />
			<div
				class="t"
				tabindex="-1"
				data-tauri-drag-region
				@keydown.f2.prevent="onTitleF2"
			>
				<input
					v-if="renaming"
					ref="renameInput"
					v-model="draft"
					class="rename-input"
					type="text"
					maxlength="64"
					:aria-label="$t('manager.header.renameLabel')"
					@keydown.enter.prevent="onRenameEnter"
					@keydown.esc.prevent="renaming = false"
					@blur="commitRename"
				/>
				<template v-else>
					<b
						:data-tauri-drag-region="canRename ? undefined : ''"
						:class="{ renameable: canRename && !busy }"
						@dblclick.stop="onTitleDblClick"
						>{{ displayTitle }}</b
					>
					<div v-if="info.state || modelText" class="mh2-status-pill">
						<StatePill v-if="info.state" :state="info.state" />
						<span
							v-if="info.state && modelText"
							class="mh2-dot-sep"
							aria-hidden="true"
							>·</span
						>
						<AgentConfigPopover
							v-if="modelText"
							:label="modelText"
							:info="info"
							:busy="busy"
							:effort-busy="effortBusy"
							:can-switch="canSwitch"
							:can-effort="canEffort"
							@switch="$emit('switch')"
							@effort="$emit('effort', $event)"
						/>
					</div>
					<span
						v-if="isManager"
						class="lockb mh2-lock-compact"
						:title="$t('manager.header.encrypted')"
						:aria-label="$t('manager.header.encrypted')"
						><Icon name="lock"
					/></span>
					<span
						v-if="info.unrestricted"
						class="unrb"
						:title="$t('manager.header.unrestrictedHint')"
						><Icon name="bolt" />{{ $t('manager.header.unrestricted') }}</span
					>
				</template>
			</div>
			<div class="mh2-acts">
				<div
					v-if="canPty"
					class="view-seg"
					role="group"
					:aria-label="$t('manager.header.viewMode')"
					:title="$t('manager.header.ptyToggleHint', { shortcut: ptyShortcut })"
				>
					<button
						type="button"
						class="view-seg-btn"
						:class="{ active: viewMode === 'chat' }"
						:aria-pressed="viewMode === 'chat' ? 'true' : 'false'"
						data-view-mode="chat"
						@click="$emit('update:view-mode', 'chat')"
					>
						{{ $t('manager.header.viewChat') }}
					</button>
					<button
						type="button"
						class="view-seg-btn"
						:class="{ active: viewMode === 'pty' }"
						:aria-pressed="viewMode === 'pty' ? 'true' : 'false'"
						data-view-mode="pty"
						@click="$emit('update:view-mode', 'pty')"
					>
						{{ $t('manager.header.viewPty') }}
					</button>
				</div>

				<VoiceBriefingButton
					:briefing="voiceBriefing"
					:loading="voiceBriefingLoading"
					:speaking="voiceBriefingSpeaking"
					:speaker-available="speakerAvailable"
					:voice-call-active="voiceCallActive"
					@open="$emit('open-voice-briefing')"
					@refresh="$emit('refresh-voice-briefing')"
					@start-call="$emit('start-voice-briefing-call')"
					@read-aloud="$emit('read-voice-briefing')"
					@stop-read-aloud="$emit('stop-voice-briefing')"
				/>

				<button
					type="button"
					:class="
						voiceCallActive
							? 'btn sm vcall-live-pill active'
							: 'ibd vcall-icon-btn'
					"
					:aria-pressed="voiceCallActive ? 'true' : 'false'"
					:aria-label="voiceCallLabel"
					:title="voiceCallLabel"
					data-act="toggle-voice-call"
					@click="$emit('toggle-voice-call')"
				>
					<span
						v-if="voiceCallActive"
						class="vcall-live-dot"
						aria-hidden="true"
					></span>
					<Icon :name="voiceCallActive ? 'phoneOff' : 'phone'" />
					<span v-if="voiceCallActive" class="vcall-live-label">{{
						$t('manager.header.callLive')
					}}</span>
				</button>

				<ChatHeaderPopover
					ref="popover"
					:info="info"
					:quota="quota"
					:title="displayTitle"
					:sub="sub"
					:busy="busy"
					:manager-start-busy="managerStartBusy"
					:open-decisions="openDecisions"
					:question-count="questionCount"
					:questions-open="questionsOpen"
					:artifact-count="artifactCount"
					:talk-active="talkActive"
					:manul-visible="manulVisible"
					:ptt-active="pttActive"
					:ptt-hotkey="pttHotkey"
					:can-switch="canSwitch"
					:can-open-files="canOpenFiles"
					:can-open-in-window="canOpenInWindow"
					:can-pin="canPin"
					:pinned="pinned"
					:can-rename="canRename"
					:can-start-manager="canStartManager"
					:can-restart-manager="canRestartManager"
					:can-interrupt="canInterrupt"
					:can-resume="canResume"
					:can-restart="canRestart"
					:can-fork="canFork"
					:can-stop="canStop"
					:can-delete="canDelete"
					:exited="exited"
					@open-in-window="$emit('open-in-window')"
					@switch="$emit('switch')"
					@open-decisions="$emit('open-decisions')"
					@toggle-questions="$emit('toggle-questions')"
					@open-artifacts="$emit('open-artifacts')"
					@open-files="$emit('open-files')"
					@search="$emit('search')"
					@toggle-talk="$emit('toggle-talk')"
					@toggle-manul="$emit('toggle-manul')"
					@toggle-pin="$emit('toggle-pin')"
					@ptt-start="$emit('ptt-start')"
					@ptt-end="$emit('ptt-end')"
					@rename-start="startRename"
					@copy-session-id="onCopySessionId"
					@start-manager="$emit('start-manager')"
					@restart-manager="$emit('restart-manager')"
					@interrupt="$emit('interrupt')"
					@resume="$emit('resume')"
					@restart="$emit('restart')"
					@fork="$emit('fork')"
					@stop="$emit('stop')"
					@force="$emit('force')"
					@delete="$emit('delete')"
				/>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { copyText } from '../format';
	import type { ProviderQuotaSummary } from '../providerLimits';
	import type { RoomViewMode } from '../ptyView';
	import { infoTitle, isRawSessionId } from '../sessionTitle';
	import { roomKey, type RoomInfo } from '../types';
	import type { VoiceBriefingResult } from '../voice/voiceBriefing';
	import AgentConfigPopover from './AgentConfigPopover.vue';
	import Avatar from './Avatar.vue';
	import ChatHeaderPopover from './ChatHeaderPopover.vue';
	import Icon from './Icon.vue';
	import StatePill from './StatePill.vue';
	import VoiceBriefingButton from './VoiceBriefingButton.vue';
	import { modelPillText, roomCapabilities } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerChatHeader',
		components: {
			AgentConfigPopover,
			Avatar,
			ChatHeaderPopover,
			Icon,
			StatePill,
			VoiceBriefingButton,
		},
		props: {
			info: { type: Object as PropType<RoomInfo>, required: true },
			quota: {
				type: Object as PropType<ProviderQuotaSummary | null>,
				default: null,
			},
			sub: { type: String, default: '' },
			busy: { type: Boolean, default: false },
			effortBusy: { type: Boolean, default: false },
			questionsOpen: { type: Boolean, default: false },
			openDecisions: { type: Number, default: 0 },
			artifactCount: { type: Number, default: 0 },
			voiceCallActive: { type: Boolean, default: false },
			voiceBriefing: {
				type: Object as PropType<VoiceBriefingResult | null>,
				default: null,
			},
			voiceBriefingLoading: { type: Boolean, default: false },
			voiceBriefingSpeaking: { type: Boolean, default: false },
			speakerAvailable: { type: Boolean, default: true },
			talkActive: { type: Boolean, default: false },
			manulVisible: { type: Boolean, default: true },
			pttActive: { type: Boolean, default: false },
			pttHotkey: { type: String, default: 'Alt+Space' },
			viewMode: { type: String as PropType<RoomViewMode>, default: 'chat' },
			canPty: { type: Boolean, default: false },
			ptyShortcut: { type: String, default: 'Cmd+Shift+T' },
			managerStartBusy: { type: Boolean, default: false },
			pinned: { type: Boolean, default: false },
			canOpenInWindow: { type: Boolean, default: true },
			showSidebarToggle: { type: Boolean, default: false },
			sidebarOpen: { type: Boolean, default: true },
		},
		emits: [
			'open-in-window',
			'toggle-sidebar',
			'search',
			'switch',
			'interrupt',
			'resume',
			'restart',
			'fork',
			'stop',
			'force',
			'delete',
			'rename',
			'effort',
			'toggle-questions',
			'open-decisions',
			'open-artifacts',
			'open-files',
			'toggle-voice-call',
			'open-voice-briefing',
			'refresh-voice-briefing',
			'start-voice-briefing-call',
			'read-voice-briefing',
			'stop-voice-briefing',
			'toggle-talk',
			'toggle-manul',
			'toggle-pin',
			'ptt-start',
			'ptt-end',
			'update:view-mode',
			'start-manager',
			'restart-manager',
		],
		data() {
			return { renaming: false, draft: '' };
		},
		watch: {
			roomKey(): void {
				this.renaming = false;
			},
		},
		computed: {
			roomKey(): string {
				return roomKey(this.info.room);
			},
			displayTitle(): string {
				return infoTitle(this.info, undefined, (k, p) => this.$t(k, p ?? {}))
					.text;
			},
			voiceCallLabel(): string {
				return this.$t(
					this.voiceCallActive
						? 'manager.voiceCall.endCall'
						: 'manager.voiceCall.startCall',
				);
			},
			caps() {
				return roomCapabilities(this.info);
			},
			canRename(): boolean {
				return this.caps.canRename;
			},
			canOpenFiles(): boolean {
				return this.info.local === true && Boolean(this.info.cwd?.trim());
			},
			questionCount(): number {
				return this.caps.questionCount;
			},
			canEffort(): boolean {
				return (
					this.info.room.kind === 'session' &&
					this.info.agent === 'codex' &&
					!!this.info.model &&
					!!this.info.effort &&
					!!this.info.effort_options?.length
				);
			},
			canSwitch(): boolean {
				return this.caps.canSwitch;
			},
			canPin(): boolean {
				return this.caps.canPin;
			},
			canStop(): boolean {
				return this.caps.canStop;
			},
			canInterrupt(): boolean {
				return this.caps.canInterrupt;
			},
			canDelete(): boolean {
				return this.caps.canDelete;
			},
			canResume(): boolean {
				return this.caps.canResume;
			},
			canRestart(): boolean {
				return this.caps.canRestart;
			},
			canFork(): boolean {
				return this.caps.canFork;
			},
			exited(): boolean {
				return this.caps.exited;
			},
			isManager(): boolean {
				return this.caps.isManager;
			},
			canStartManager(): boolean {
				return this.caps.canStartManager;
			},
			canRestartManager(): boolean {
				return this.caps.canRestartManager;
			},
			modelText(): string {
				return modelPillText(this.info);
			},
		},
		methods: {
			startRename(): void {
				this.draft = isRawSessionId(this.info.title) ? '' : this.info.title;
				this.renaming = true;
				this.$nextTick(() => {
					const el = this.$refs.renameInput as HTMLInputElement | undefined;
					el?.focus();
					el?.select();
				});
			},
			onTitleF2(): void {
				if (this.canRename && !this.renaming && !this.busy) this.startRename();
			},
			onTitleDblClick(): void {
				if (this.canRename && !this.renaming && !this.busy) this.startRename();
			},
			onCopySessionId(): void {
				void copyText(this.info.room.session ?? '');
			},
			onRenameEnter(e: KeyboardEvent): void {
				if (e.isComposing) return;
				this.commitRename();
			},
			commitRename(): void {
				if (!this.renaming) return;
				const name = this.draft.trim();
				this.renaming = false;
				if (name && name !== this.info.title) this.$emit('rename', name);
			},
			focusQuestionsTrigger(): void {
				(
					this.$refs.popover as { focusTrigger?: () => void } | undefined
				)?.focusTrigger?.();
			},
		},
	});
</script>
