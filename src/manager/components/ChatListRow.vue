<template>
	<div
		:class="['crow-item', { 'menu-open': menuOpen }]"
		@contextmenu="onContextMenu"
	>
		<div
			v-if="renaming"
			role="option"
			:aria-selected="active"
			:class="[
				'crow',
				`st-${info.state ?? 'idle'}`,
				{
					on: active,
					rail: live,
					needs,
				},
			]"
		>
			<Avatar :agent="info.agent" :state="info.state" />
			<span class="cm2">
				<span class="cn">
					<input
						ref="renameInput"
						:value="renameDraft"
						class="rename-input crow-rename-input"
						type="text"
						maxlength="64"
						:aria-label="$t('manager.header.renameLabel')"
						@input="
							$emit(
								'update:renameDraft',
								($event.target as HTMLInputElement).value,
							)
						"
						@click.stop
						@keydown.enter.prevent.stop="onRenameEnter"
						@keydown.esc.prevent.stop="$emit('cancel-rename')"
						@blur="$emit('commit-rename')"
					/>
				</span>
				<span class="cp">
					<span v-if="flatBadges" class="proj mach">{{ machineBadge }}</span>
					<span v-if="info.project" class="proj">{{ info.project }}</span>
					<span class="ptxt">{{ preview }}</span>
				</span>
			</span>
		</div>
		<button
			v-else
			type="button"
			role="option"
			:aria-selected="active"
			:class="[
				'crow',
				`st-${info.state ?? 'idle'}`,
				{
					on: active,
					rail: live,
					needs,
					'popped-out': isPoppedOut,
				},
			]"
			:title="isPoppedOut ? $t('manager.list.openInSeparateWindow') : undefined"
			@click="onRowClick"
		>
			<Avatar :agent="info.agent" :state="info.state" />
			<span class="cm2">
				<span class="cn"
					><b>{{ title }}</b
					><span
						v-if="isPoppedOut"
						class="crow-popout"
						:title="$t('manager.list.openInSeparateWindow')"
						aria-hidden="true"
						><Icon name="popout" /></span
					><span
						v-if="pinned"
						class="crow-pin"
						:title="$t('manager.list.pinned')"
						aria-hidden="true"
						><Icon name="pin" /></span
				></span>
				<span class="cp">
					<span v-if="flatBadges" class="proj mach">{{ machineBadge }}</span>
					<span v-if="info.project" class="proj">{{ info.project }}</span>
					<span v-if="needs" class="stag">{{
						$t(`manager.list.stateTag.${info.state}`)
					}}</span>
					<span v-if="info.unrestricted" class="bypass">{{
						$t('manager.list.bypass')
					}}</span>
					<span
						v-if="info.limit_hit"
						class="rlimit"
						:title="info.limit_hit.line"
						>{{ $t('manager.list.rateLimit') }}</span
					>
					<span v-if="info.stuck" class="stuck">{{ info.stuck }}</span>
					<span class="ptxt">{{ preview }}</span>
				</span>
			</span>
			<span class="cside">
				<i>{{ time }}</i>
				<span v-if="unreadCount" class="ub">{{ unreadCount }}</span>
				<span
					v-else-if="info.context_tokens !== undefined || quota"
					class="cside-meters"
				>
					<span
						v-if="quota"
						:class="['qlim-pill', quota.level]"
						:title="quotaTooltip"
						data-limit-pill
						>{{ quota.lowestRemainingPct }}%</span
					>
					<span
						v-if="info.context_tokens !== undefined"
						:class="['cbar', contextLevel(info.context_pct)]"
						:title="contextFull(info.context_tokens, info.context_pct)"
						><i :style="{ width: `${info.context_pct ?? 0}%` }"></i
					></span>
				</span>
			</span>
		</button>
		<div v-if="!renaming" class="crow-acts">
			<button
				v-if="canPin"
				type="button"
				class="crow-pin-btn"
				:class="{ active: pinned }"
				:aria-pressed="pinned ? 'true' : 'false'"
				:aria-label="$t(pinned ? 'manager.header.unpin' : 'manager.header.pin')"
				:title="$t(pinned ? 'manager.header.unpin' : 'manager.header.pin')"
				data-act="row-toggle-pin"
				:data-room-key="roomKeyStr"
				@click.stop="$emit('toggle-pin')"
			>
				<Icon name="pin" />
			</button>
			<button
				type="button"
				class="crow-more"
				:class="{ active: menuOpen }"
				aria-haspopup="dialog"
				:aria-expanded="menuOpen ? 'true' : 'false'"
				:aria-label="$t('manager.header.moreActions')"
				:title="$t('manager.header.moreActions')"
				data-act="row-more-actions"
				:data-room-key="roomKeyStr"
				@click.stop="$emit('toggle-menu', $event)"
			>
				<Icon name="more" />
			</button>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { isPopoutClick } from '../chatWindow';
	import type { RoomInfo } from '../types';
	import {
		formatQuotaTooltip,
		type ProviderQuotaSummary,
	} from '../providerLimits';
	import Avatar from './Avatar.vue';
	import Icon from './Icon.vue';
	import { contextFull, contextLevel, roomCapabilities } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerChatListRow',
		components: { Avatar, Icon },
		props: {
			info: { type: Object as PropType<RoomInfo>, required: true },
			roomKeyStr: { type: String, required: true },
			title: { type: String, required: true },
			preview: { type: String, required: true },
			time: { type: String, required: true },
			unreadCount: { type: Number, default: 0 },
			active: { type: Boolean, default: false },
			live: { type: Boolean, default: false },
			needs: { type: Boolean, default: false },
			pinned: { type: Boolean, default: false },
			isPoppedOut: { type: Boolean, default: false },
			flatBadges: { type: Boolean, default: false },
			machineBadge: { type: String, default: '' },
			menuOpen: { type: Boolean, default: false },
			renaming: { type: Boolean, default: false },
			renameDraft: { type: String, default: '' },
			quota: {
				type: Object as PropType<ProviderQuotaSummary | null>,
				default: null,
			},
		},
		emits: [
			'select',
			'open-in-window',
			'toggle-menu',
			'toggle-pin',
			'context-menu',
			'update:renameDraft',
			'commit-rename',
			'cancel-rename',
		],
		computed: {
			canPin(): boolean {
				return roomCapabilities(this.info).canPin;
			},
			quotaTooltip(): string {
				if (!this.quota) return '';
				return formatQuotaTooltip(this.quota, (k, p) => this.$t(k, p ?? {}));
			},
		},
		watch: {
			renaming(val: boolean) {
				if (val) this.focusRename();
			},
		},
		mounted() {
			if (this.renaming) this.focusRename();
		},
		methods: {
			contextFull,
			contextLevel,
			onRowClick(event: MouseEvent) {
				if (this.isPoppedOut || isPopoutClick(event)) {
					event.preventDefault();
					this.$emit('open-in-window');
					return;
				}
				this.$emit('select');
			},
			onContextMenu(event: MouseEvent) {
				if (this.renaming) return;
				event.preventDefault();
				this.$emit('context-menu', event);
			},
			focusRename() {
				void this.$nextTick(() => {
					const el = this.$refs.renameInput as HTMLInputElement | undefined;
					el?.focus();
					el?.select();
				});
			},
			onRenameEnter(e: KeyboardEvent) {
				if (e.isComposing) return;
				this.$emit('commit-rename');
			},
		},
	});
</script>
