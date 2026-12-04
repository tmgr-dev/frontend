<template>
	<div class="mh2" data-tauri-drag-region>
		<Avatar :agent="info.agent" :manager="isManager" />
		<div class="t" data-tauri-drag-region>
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
			<b v-else data-tauri-drag-region
				>{{ info.title }}
				<span v-if="isManager" class="lockb"
					><Icon name="lock" />{{ $t('manager.header.encrypted') }}</span
				>
				<span
					v-if="info.unrestricted"
					class="unrb"
					:title="$t('manager.header.unrestrictedHint')"
					><Icon name="bolt" />{{ $t('manager.header.unrestricted') }}</span
				></b
			>
			<small
				v-if="modelText"
				class="mdlp"
				:title="
					info.effort ? `${info.model} · ${info.effort} effort` : info.model
				"
				data-tauri-drag-region
				>{{ modelText }}</small
			>
			<small v-if="sub" data-tauri-drag-region>{{ sub }}</small>
		</div>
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
			class="btn sm talk-toggle-btn"
			:class="{ active: talkActive }"
			:aria-pressed="talkActive ? 'true' : 'false'"
			:title="$t(talkActive ? 'manager.talk.turnOff' : 'manager.talk.turnOn')"
			@click="$emit('toggle-talk')"
		>
			<Icon :name="talkActive ? 'mic' : 'mic'" />
			<span>{{
				$t(talkActive ? 'manager.header.talkOn' : 'manager.header.talkOff')
			}}</span>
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
			<Icon name="mic" />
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
			v-if="canSwitch"
			type="button"
			class="btn sm"
			@click="$emit('switch')"
		>
			{{ $t('manager.header.switchAgent') }}
		</button>
		<label v-if="canEffort" class="effort-control">
			<span>Effort</span>
			<select
				:value="info.effort"
				:disabled="
					busy || effortBusy || !['waiting', 'idle'].includes(info.state ?? '')
				"
				aria-label="Reasoning effort"
				@change="pickEffort"
			>
				<option
					v-for="level in info.effort_options"
					:key="level"
					:value="level"
				>
					{{ level }}
				</option>
			</select>
		</label>
		<button
			v-if="canRename && !renaming"
			type="button"
			class="btn sm"
			:disabled="busy"
			@click="startRename"
		>
			{{ $t('manager.header.rename') }}
		</button>
		<template v-if="canStop && !exited">
			<button
				type="button"
				class="btn sm ctl"
				:disabled="busy"
				@click="$emit('stop')"
			>
				{{ $t('manager.header.stop') }}
			</button>
			<button
				type="button"
				class="btn sm ctl"
				:disabled="busy"
				@click="$emit('force')"
			>
				{{ $t('manager.header.forceStop') }}
			</button>
		</template>
		<button
			v-else-if="canDelete && exited"
			type="button"
			class="btn sm ctl"
			:disabled="busy"
			@click="$emit('delete')"
		>
			{{ $t('manager.header.delete') }}
		</button>
		<span v-if="info.state" class="hxx">
			<StatePill :state="info.state" />
			<span
				v-if="
					info.context_tokens !== undefined || info.context_pct !== undefined
				"
				:class="['ctx', ctxLevel]"
				><span class="bar"
					><i :style="{ width: `${info.context_pct ?? 0}%` }"></i></span
				><em>{{ ctxText }}</em></span
			>
		</span>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { RoomInfo } from '../types';
	import Avatar from './Avatar.vue';
	import Icon from './Icon.vue';
	import StatePill from './StatePill.vue';
	import { contextFull, contextLevel, modelPillText } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerChatHeader',
		components: { Avatar, Icon, StatePill },
		props: {
			info: { type: Object as PropType<RoomInfo>, required: true },
			sub: { type: String, default: '' },
			busy: { type: Boolean, default: false },
			effortBusy: { type: Boolean, default: false },
			questionsOpen: { type: Boolean, default: false },
			talkActive: { type: Boolean, default: false },
			pttActive: { type: Boolean, default: false },
			pttHotkey: { type: String, default: 'Alt+Space' },
		},
		emits: [
			'search',
			'switch',
			'stop',
			'force',
			'delete',
			'rename',
			'effort',
			'toggle-questions',
			'toggle-talk',
			'ptt-start',
			'ptt-end',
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
			canDelete(): boolean {
				return this.info.room.kind === 'session' && this.info.local !== false;
			},
			exited(): boolean {
				return this.info.state === 'exited';
			},
			isManager(): boolean {
				return this.info.room.kind === 'manager';
			},
			modelText(): string {
				return modelPillText(this.info);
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
				this.draft = this.info.title;
				this.renaming = true;
				this.$nextTick(() => {
					const el = this.$refs.renameInput as HTMLInputElement | undefined;
					el?.focus();
					el?.select();
				});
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
			pickEffort(event: Event): void {
				const select = event.target as HTMLSelectElement;
				const target = select.value;
				select.value = this.info.effort ?? '';
				if (
					!this.info.effort_options?.includes(target) ||
					target === this.info.effort
				)
					return;
				this.$emit('effort', {
					room: this.info.room,
					model: this.info.model,
					current: this.info.effort,
					target,
				});
			},
		},
	});
</script>
