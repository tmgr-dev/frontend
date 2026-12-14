<template>
	<div class="mh2-wrap">
		<div class="mh2" data-tauri-drag-region>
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
					<b data-tauri-drag-region>{{ displayTitle }}</b>
					<button
						v-if="canRename"
						type="button"
						class="pen"
						:disabled="busy"
						:aria-label="$t('manager.header.rename')"
						:title="$t('manager.header.rename')"
						@click="startRename"
					>
						<svg
							viewBox="0 0 24 24"
							width="1em"
							height="1em"
							fill="none"
							stroke="currentColor"
							stroke-width="2"
							stroke-linecap="round"
							stroke-linejoin="round"
							aria-hidden="true"
						>
							<path d="M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z" />
						</svg>
					</button>
				</template>
				<span v-if="isManager" class="lockb"
					><Icon name="lock" />{{ $t('manager.header.encrypted') }}</span
				>
				<span
					v-if="info.unrestricted"
					class="unrb"
					:title="$t('manager.header.unrestrictedHint')"
					><Icon name="bolt" />{{ $t('manager.header.unrestricted') }}</span
				>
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
				<button
					v-if="openDecisions > 0"
					type="button"
					class="btn sm decisions-badge"
					data-decisions-badge
					:title="$t('manager.decision.openCount', openDecisions)"
					@click="$emit('open-decisions')"
				>
					{{ $t('manager.decision.openCount', openDecisions) }}
				</button>
				<button
					v-if="questionCount > 0"
					ref="questionsTrigger"
					type="button"
					class="btn sm qpocket-trigger"
					:class="{ active: questionsOpen }"
					aria-haspopup="dialog"
					:aria-expanded="questionsOpen ? 'true' : 'false'"
					:aria-label="
						$t('manager.questionsPocket.badgeLabel', { count: questionCount })
					"
					:title="
						$t('manager.questionsPocket.badgeLabel', { count: questionCount })
					"
					@click="$emit('toggle-questions')"
				>
					?{{ questionCount }}
				</button>
				<button
					type="button"
					class="ibd"
					:aria-label="$t('manager.header.search')"
					:title="$t('manager.header.search')"
					@click="$emit('search')"
				>
					<Icon name="search" />
				</button>
				<button
					type="button"
					class="btn sm vcall-toggle-btn"
					:class="{ active: voiceCallActive }"
					:aria-pressed="voiceCallActive ? 'true' : 'false'"
					:aria-label="voiceCallLabel"
					:title="voiceCallLabel"
					data-act="toggle-voice-call"
					@click="$emit('toggle-voice-call')"
				>
					<Icon :name="voiceCallActive ? 'phoneOff' : 'phone'" />
					<span class="vcall-toggle-label">{{ voiceCallLabel }}</span>
				</button>
				<button
					type="button"
					class="btn sm talk-toggle-btn"
					:class="{ active: talkActive }"
					:aria-pressed="talkActive ? 'true' : 'false'"
					:aria-label="talkLabel"
					:title="
						$t(talkActive ? 'manager.talk.turnOff' : 'manager.talk.turnOn')
					"
					@click="$emit('toggle-talk')"
				>
					<Icon name="mic" />
					<span class="talk-label">{{ talkLabel }}</span>
				</button>
				<button
					type="button"
					class="ibd talk-ptt-btn"
					:class="{ active: pttActive }"
					:aria-pressed="pttActive ? 'true' : 'false'"
					:aria-label="$t('manager.header.pushToTalk', { hotkey: pttHotkey })"
					:title="$t('manager.header.pushToTalk', { hotkey: pttHotkey })"
					@pointerdown.prevent="$emit('ptt-start')"
					@pointerup="$emit('ptt-end')"
					@pointercancel="$emit('ptt-end')"
					@pointerleave="$emit('ptt-end')"
				>
					<Icon name="wave" />
				</button>
				<button
					v-if="canStartManager"
					type="button"
					class="btn sm pri ctl"
					data-act="start-manager"
					:disabled="managerStartBusy"
					@click="$emit('start-manager')"
				>
					<Icon name="play" />{{
						managerStartBusy
							? $t('manager.startManager.starting')
							: $t('manager.startManager.startButton')
					}}
				</button>
				<button
					v-else-if="showRestartManagerButton"
					type="button"
					class="btn sm ctl"
					data-act="restart-manager"
					:disabled="managerStartBusy"
					@click="$emit('restart-manager')"
				>
					<Icon name="play" />{{
						managerStartBusy
							? $t('manager.startManager.restarting')
							: $t('manager.startManager.restartButton')
					}}
				</button>
				<button
					v-if="canInterrupt"
					type="button"
					class="btn sm ctl"
					:disabled="busy"
					:title="$t('manager.header.interruptHint')"
					@click="$emit('interrupt')"
				>
					<Icon name="pause" />{{ $t('manager.header.interrupt') }}
				</button>
				<button
					v-if="canResume"
					type="button"
					class="btn sm ctl"
					:disabled="busy"
					:title="$t('manager.header.resumeHint')"
					@click="$emit('resume')"
				>
					<Icon name="play" />{{ $t('manager.header.resume') }}
				</button>
				<button
					v-if="canStop && !exited"
					type="button"
					class="btn sm ctl"
					:disabled="busy"
					@click="$emit('stop')"
				>
					<Icon name="stop" />{{ $t('manager.header.stop') }}
				</button>
				<button
					v-else-if="canDelete && exited"
					type="button"
					class="btn sm ctl"
					:disabled="busy"
					@click="$emit('delete')"
				>
					<Icon name="trash" />{{ $t('manager.header.delete') }}
				</button>
				<HeaderMenu
					v-if="menuItems.length"
					:label="$t('manager.header.moreActions')"
					:items="menuItems"
					@select="onMenuSelect"
				/>
			</div>
		</div>
		<div class="mh2-bar">
			<StatePill v-if="info.state" :state="info.state" />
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
			<span v-if="info.project" class="mh2-chip" :title="info.project">{{
				info.project
			}}</span>
			<span v-if="info.branch" class="mh2-chip" :title="info.branch">{{
				info.branch
			}}</span>
			<span v-if="sub" class="mh2-sub">{{ sub }}</span>
			<span
				v-if="
					info.context_tokens !== undefined || info.context_pct !== undefined
				"
				:class="['ctx', ctxLevel]"
				><span class="bar"
					><i :style="{ width: `${info.context_pct ?? 0}%` }"></i></span
				><em>{{ ctxText }}</em></span
			>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { copyText } from '../format';
	import type { RoomViewMode } from '../ptyView';
	import type { RoomInfo } from '../types';
	import { infoTitle, isRawSessionId } from '../sessionTitle';
	import AgentConfigPopover from './AgentConfigPopover.vue';
	import Avatar from './Avatar.vue';
	import HeaderMenu, { type HeaderMenuItem } from './HeaderMenu.vue';
	import Icon from './Icon.vue';
	import StatePill from './StatePill.vue';
	import { contextFull, contextLevel, modelPillText } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerChatHeader',
		components: {
			AgentConfigPopover,
			Avatar,
			HeaderMenu,
			Icon,
			StatePill,
		},
		props: {
			info: { type: Object as PropType<RoomInfo>, required: true },
			sub: { type: String, default: '' },
			busy: { type: Boolean, default: false },
			effortBusy: { type: Boolean, default: false },
			questionsOpen: { type: Boolean, default: false },
			openDecisions: { type: Number, default: 0 },
			voiceCallActive: { type: Boolean, default: false },
			talkActive: { type: Boolean, default: false },
			pttActive: { type: Boolean, default: false },
			pttHotkey: { type: String, default: 'Alt+Space' },
			viewMode: { type: String as PropType<RoomViewMode>, default: 'chat' },
			canPty: { type: Boolean, default: false },
			ptyShortcut: { type: String, default: 'Cmd+Shift+T' },
			managerStartBusy: { type: Boolean, default: false },
		},
		emits: [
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
			'toggle-voice-call',
			'toggle-talk',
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
				const r = this.info.room;
				return `${r.kind}/${r.machine}/${r.session ?? ''}`;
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
			talkLabel(): string {
				return this.$t(
					this.talkActive ? 'manager.header.talkOn' : 'manager.header.talkOff',
				);
			},
			canRename(): boolean {
				return (
					this.info.room.kind === 'session' &&
					(this.info.local !== false || this.info.can_rename === true)
				);
			},
			questionCount(): number {
				return this.info.questions?.length ?? 0;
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
				return (
					!this.isManager &&
					(this.info.local === true || this.info.switch_available === true)
				);
			},
			canStop(): boolean {
				return (
					this.info.room.kind === 'session' &&
					(this.info.local !== false || this.info.can_stop === true)
				);
			},
			canInterrupt(): boolean {
				return (
					this.info.room.kind === 'session' &&
					this.info.can_interrupt === true &&
					this.info.state === 'working'
				);
			},
			canDelete(): boolean {
				return (
					this.info.room.kind === 'session' &&
					(this.info.local !== false || this.info.can_close === true)
				);
			},
			canResume(): boolean {
				return this.info.can_resume === true && this.exited;
			},
			canRestart(): boolean {
				return this.info.can_restart === true && !this.exited;
			},
			canFork(): boolean {
				return this.info.can_fork === true;
			},
			exited(): boolean {
				return this.info.state === 'exited';
			},
			isManager(): boolean {
				return this.info.room.kind === 'manager';
			},
			canStartManager(): boolean {
				return (
					this.isManager &&
					this.info.local === true &&
					(this.info.manager_running === false || this.exited)
				);
			},
			canRestartManager(): boolean {
				return (
					this.isManager &&
					this.info.local === true &&
					this.info.manager_running === true &&
					!this.exited
				);
			},
			showRestartManagerButton(): boolean {
				return this.canRestartManager && this.info.state === 'blocked';
			},
			modelText(): string {
				return modelPillText(this.info);
			},
			menuItems(): HeaderMenuItem[] {
				const items: HeaderMenuItem[] = [];
				if (this.canRename)
					items.push({
						id: 'rename',
						label: this.$t('manager.header.rename'),
						disabled: this.busy,
					});
				if (this.canSwitch)
					items.push({
						id: 'switch',
						label: this.$t('manager.header.switchAgent'),
					});
				if (this.canRestartManager)
					items.push({
						id: 'restart-manager',
						label: this.$t('manager.startManager.restartButton'),
						disabled: this.managerStartBusy,
					});
				if (this.canRestart)
					items.push({
						id: 'restart',
						label: this.$t('manager.header.restart'),
						disabled: this.busy,
					});
				if (this.canFork)
					items.push({
						id: 'fork',
						label: this.$t('manager.header.fork'),
						disabled: this.busy,
					});
				if (this.info.room.session)
					items.push({
						id: 'copy',
						label: this.$t('manager.header.copySessionId'),
					});
				if (this.canStop && !this.exited)
					items.push({
						id: 'force',
						label: this.$t('manager.header.forceStop'),
						danger: true,
						disabled: this.busy,
					});
				return items;
			},
			ctxLevel(): string {
				return contextLevel(this.info.context_pct);
			},
			ctxText(): string {
				return contextFull(this.info.context_tokens, this.info.context_pct);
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
			onMenuSelect(id: string): void {
				if (id === 'rename') this.startRename();
				else if (id === 'switch') this.$emit('switch');
				else if (id === 'copy') void copyText(this.info.room.session ?? '');
				else if (id === 'force') this.$emit('force');
				else if (id === 'restart') this.$emit('restart');
				else if (id === 'restart-manager') this.$emit('restart-manager');
				else if (id === 'fork') this.$emit('fork');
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
					this.$refs.questionsTrigger as HTMLButtonElement | undefined
				)?.focus?.();
			},
		},
	});
</script>
