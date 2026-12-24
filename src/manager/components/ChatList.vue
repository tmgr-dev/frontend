<template>
	<div
		class="sl"
		role="listbox"
		:aria-label="$t('manager.list.label')"
		@mouseenter="onEnter"
		@mouseleave="onLeave"
		@scroll="onListScroll"
	>
		<template v-for="(g, gi) in view" :key="g.key">
			<template v-if="gi === 0 && !!g.header">
				<div
					v-if="hasCounts"
					role="group"
					:aria-label="$t('manager.list.counts')"
					class="cnts"
				>
					<span v-for="c in countItems" :key="c.state" :class="['cnt', c.state]"
						><b>{{ c.n }}</b> {{ $t(`manager.list.count.${c.state}`) }}</span
					>
				</div>
				<div
					v-if="needs.length > 0"
					role="group"
					:aria-label="$t('manager.list.needsYou')"
				>
					<div class="gl">
						{{ $t('manager.list.needsYou') }} &middot; {{ needs.length }}
					</div>
					<button
						v-for="row in needs"
						:key="row.key"
						type="button"
						role="option"
						:aria-selected="row.key === activeKey"
						:class="['nrow', row.tag]"
						@click="onRoomClick(row.key, $event)"
					>
						<b>{{ $t(`manager.list.tag.${row.tag}`) }}</b>
						<span>{{ row.title }}</span>
					</button>
				</div>
			</template>
			<div v-if="g.header" class="gl gh">
				<button
					type="button"
					class="ghb"
					:aria-expanded="!g.collapsed"
					@click="toggleMachine(g.key)"
				>
					<span :class="['chev', { cl: g.collapsed }]" aria-hidden="true"
						>&#9662;</span
					>
					<span class="ght">{{ g.header }}</span>
					<span v-if="g.collapsed && g.hidden > 0" class="cnt">{{
						g.hidden
					}}</span>
				</button>
				<button
					type="button"
					class="gplus"
					:aria-label="$t('manager.list.newSessionOn', { label: g.name })"
					:title="$t('manager.list.newSessionOn', { label: g.name })"
					@click.stop="$emit('new-session', g.key)"
				>
					+
				</button>
			</div>
			<template v-if="g.pinned.length > 0">
				<div v-if="!g.header" class="gl">{{ $t('manager.list.pinned') }}</div>
				<template v-for="info in g.pinned" :key="keyOf(info)">
					<div
						v-if="info.room.kind === 'manager'"
						:class="['crow-item', { 'menu-open': menuKey === keyOf(info) }]"
						@contextmenu.prevent="openContextMenu(info, $event)"
					>
						<button
							type="button"
							role="option"
							:aria-selected="keyOf(info) === activeKey"
							:class="[
								'crow',
								{
									on: keyOf(info) === activeKey,
									'popped-out': isPoppedOut(keyOf(info)),
								},
							]"
							:title="
								isPoppedOut(keyOf(info))
									? $t('manager.list.openInSeparateWindow')
									: undefined
							"
							@click="onRoomClick(keyOf(info), $event)"
						>
							<Avatar manager />
							<span class="cm2">
								<span class="cn"
									><b>{{ info.title }}</b
									><span
										v-if="isPoppedOut(keyOf(info))"
										class="crow-popout"
										:title="$t('manager.list.openInSeparateWindow')"
										aria-hidden="true"
										><Icon name="popout" /></span
								></span>
								<span class="cp"
									><span class="ptxt">{{ preview(info) }}</span></span
								>
								<span class="cmeta"
									><span v-if="flatBadges" class="proj mach">{{
										machineBadge(info)
									}}</span
									><span class="lockb"
										><Icon name="lock" />{{
											$t('manager.header.encrypted')
										}}</span
									></span
								>
							</span>
							<span class="cside">
								<i>{{ time(info) }}</i>
								<span v-if="badge(info)" class="ub">{{ badge(info) }}</span>
							</span>
						</button>
						<div class="crow-acts">
							<button
								type="button"
								class="crow-more"
								:class="{ active: menuKey === keyOf(info) }"
								aria-haspopup="dialog"
								:aria-expanded="menuKey === keyOf(info) ? 'true' : 'false'"
								:aria-label="$t('manager.header.moreActions')"
								:title="$t('manager.header.moreActions')"
								data-act="row-more-actions"
								:data-room-key="keyOf(info)"
								@click.stop="toggleMenu(info, $event)"
							>
								<Icon name="more" />
							</button>
						</div>
					</div>
					<ChatListRow
						v-else
						:info="info"
						:room-key-str="keyOf(info)"
						:title="rowTitle(info, machineLabelOf(info), translate)"
						:preview="preview(info)"
						:time="time(info)"
						:unread-count="badge(info)"
						:active="keyOf(info) === activeKey"
						:live="isLive(info)"
						:needs="isNeeds(info)"
						pinned
						:is-popped-out="isPoppedOut(keyOf(info))"
						:flat-badges="flatBadges"
						:machine-badge="flatBadges ? machineBadge(info) : ''"
						:menu-open="menuKey === keyOf(info)"
						:renaming="renamingKey === keyOf(info)"
						:rename-draft="renameDraft"
						:quota="quotaByRoom[keyOf(info)] ?? null"
						@select="$emit('select', keyOf(info))"
						@open-in-window="$emit('open-in-window', keyOf(info))"
						@toggle-menu="toggleMenu(info, $event)"
						@toggle-pin="togglePinKey(keyOf(info))"
						@context-menu="openContextMenu(info, $event)"
						@update:rename-draft="renameDraft = $event"
						@commit-rename="commitRename"
						@cancel-rename="cancelRename"
					/>
				</template>
			</template>
			<template v-if="gi === 0 && !g.header">
				<div
					v-if="hasCounts"
					role="group"
					:aria-label="$t('manager.list.counts')"
					class="cnts"
				>
					<span v-for="c in countItems" :key="c.state" :class="['cnt', c.state]"
						><b>{{ c.n }}</b> {{ $t(`manager.list.count.${c.state}`) }}</span
					>
				</div>
				<div
					v-if="needs.length > 0"
					role="group"
					:aria-label="$t('manager.list.needsYou')"
				>
					<div class="gl">
						{{ $t('manager.list.needsYou') }} &middot; {{ needs.length }}
					</div>
					<button
						v-for="row in needs"
						:key="row.key"
						type="button"
						role="option"
						:aria-selected="row.key === activeKey"
						:class="['nrow', row.tag]"
						@click="onRoomClick(row.key, $event)"
					>
						<b>{{ $t(`manager.list.tag.${row.tag}`) }}</b>
						<span>{{ row.title }}</span>
					</button>
				</div>
			</template>
			<template v-for="(list, li) in [g.activeRows, g.closedRows]" :key="li">
				<div v-if="showSortRow(g, gi, li, g.sessions.length)" class="gl glsort">
					<span>{{ $t('manager.list.sessions') }}</span>
					<button
						v-if="groupable"
						type="button"
						class="sortb groupb"
						:aria-pressed="groupByMachine"
						:title="$t('manager.list.groupHint')"
						@click="toggleGrouping"
					>
						{{ $t('manager.list.groupByMachine') }}
					</button>
					<button
						type="button"
						class="sortb"
						:aria-pressed="mode === 'recent'"
						:title="$t('manager.list.sortHint')"
						@click="toggleSort"
					>
						{{
							mode === 'recent'
								? $t('manager.list.sortRecent')
								: $t('manager.list.sortDefault')
						}}
					</button>
				</div>
				<div v-if="li === 0 && g.sessions.length > 0" class="gl gh ag">
					<button
						type="button"
						class="agb"
						data-act="toggle-active"
						:aria-expanded="g.activeOpen"
						@click="toggleActive(g)"
					>
						<span :class="['chev', { cl: !g.activeOpen }]" aria-hidden="true"
							>&#9662;</span
						>
						<span class="ght">{{
							$t('manager.list.active', { n: g.sessions.length })
						}}</span>
						<span
							v-if="!g.activeOpen && g.activeUnread > 0"
							class="ub"
							:title="$t('manager.list.closedUnread', { n: g.activeUnread })"
							:aria-label="
								$t('manager.list.closedUnread', { n: g.activeUnread })
							"
							>{{ g.activeUnread }}</span
						>
					</button>
				</div>
				<div v-if="li === 1 && g.closed.length > 0" class="gl gh cg">
					<button
						type="button"
						class="ghb"
						:aria-expanded="g.closedOpen"
						:aria-disabled="g.closed.some((r) => keyOf(r) === activeKey)"
						@click="toggleClosed(g)"
					>
						<span :class="['chev', { cl: !g.closedOpen }]" aria-hidden="true"
							>&#9662;</span
						>
						<span class="ght">{{
							$t('manager.list.closed', { n: g.closed.length })
						}}</span>
						<span
							v-if="!g.closedOpen && g.closedUnread > 0"
							class="ub"
							:title="$t('manager.list.closedUnread', { n: g.closedUnread })"
							:aria-label="
								$t('manager.list.closedUnread', { n: g.closedUnread })
							"
							>{{ g.closedUnread }}</span
						>
					</button>
					<button
						v-if="deletableClosedKeys(g).length > 0"
						type="button"
						class="gclear"
						data-act="clear-closed"
						:disabled="busy"
						:title="$t('manager.list.clearClosedHint')"
						:aria-label="
							$t('manager.list.clearClosedAria', {
								n: deletableClosedKeys(g).length,
							})
						"
						@click.stop="$emit('clear-closed', deletableClosedKeys(g))"
					>
						{{ $t('manager.list.clearClosed') }}
					</button>
				</div>
				<ChatListRow
					v-for="info in list"
					:key="keyOf(info)"
					:info="info"
					:room-key-str="keyOf(info)"
					:title="rowTitle(info, machineLabelOf(info), translate)"
					:preview="preview(info)"
					:time="time(info)"
					:unread-count="badge(info)"
					:active="keyOf(info) === activeKey"
					:live="isLive(info)"
					:needs="isNeeds(info)"
					:is-popped-out="isPoppedOut(keyOf(info))"
					:flat-badges="flatBadges"
					:machine-badge="flatBadges ? machineBadge(info) : ''"
					:menu-open="menuKey === keyOf(info)"
					:renaming="renamingKey === keyOf(info)"
					:rename-draft="renameDraft"
					:quota="quotaByRoom[keyOf(info)] ?? null"
					@select="$emit('select', keyOf(info))"
					@open-in-window="$emit('open-in-window', keyOf(info))"
					@toggle-menu="toggleMenu(info, $event)"
					@toggle-pin="togglePinKey(keyOf(info))"
					@context-menu="openContextMenu(info, $event)"
					@update:rename-draft="renameDraft = $event"
					@commit-rename="commitRename"
					@cancel-rename="cancelRename"
				/>
			</template>
		</template>
		<template v-for="pg in pluginGroups" :key="pg.key">
			<div class="gl gh ag">
				<button
					type="button"
					class="agb"
					data-act="toggle-plugin-provider"
					:data-provider-key="pg.key"
					:aria-expanded="pg.open"
					@click="togglePluginProvider(pg.key)"
				>
					<span :class="['chev', { cl: !pg.open }]" aria-hidden="true"
						>&#9662;</span
					>
					<span class="ght">{{ pg.title }} ({{ pg.rooms.length }})</span>
					<span
						v-if="!pg.open && pg.unread > 0"
						class="ub"
						:title="$t('manager.list.closedUnread', { n: pg.unread })"
						:aria-label="$t('manager.list.closedUnread', { n: pg.unread })"
						>{{ pg.unread }}</span
					>
				</button>
			</div>
			<ChatListRow
				v-for="info in pg.rows"
				:key="keyOf(info)"
				:info="info"
				:room-key-str="keyOf(info)"
				:title="rowTitle(info, machineLabelOf(info), translate)"
				:preview="preview(info)"
				:time="time(info)"
				:unread-count="badge(info)"
				:active="keyOf(info) === activeKey"
				:live="false"
				:needs="false"
				:is-popped-out="isPoppedOut(keyOf(info))"
				:flat-badges="false"
				machine-badge=""
				:menu-open="menuKey === keyOf(info)"
				:renaming="false"
				rename-draft=""
				@select="$emit('select', keyOf(info))"
				@open-in-window="$emit('open-in-window', keyOf(info))"
				@toggle-menu="toggleMenu(info, $event)"
				@toggle-pin="togglePinKey(keyOf(info))"
				@context-menu="openContextMenu(info, $event)"
			/>
		</template>
		<p
			v-if="sessions.length === 0 && pluginRooms.length === 0"
			class="mgr-hint"
		>
			{{ $t('manager.list.noSessions') }}
		</p>
		<ChatHeaderPopover
			v-if="menuInfo && menuCaps"
			ref="rowPopover"
			hide-trigger
			:controlled-open="true"
			:anchor-el="menuAnchor"
			:anchor-point="menuPoint"
			:info="menuInfo"
			:quota="menuKey ? (quotaByRoom[menuKey] ?? null) : null"
			:title="menuTitle"
			:sub="menuSub"
			:busy="busy"
			:manager-start-busy="managerStartBusy"
			:open-decisions="menuIsActive ? openDecisions : 0"
			:question-count="menuCaps.questionCount"
			:questions-open="menuIsActive && questionsOpen"
			:artifact-count="menuIsActive ? artifactCount : 0"
			:talk-active="talkActive"
			:manul-visible="manulVisible"
			:ptt-active="pttActive"
			:ptt-hotkey="pttHotkey"
			:can-switch="menuCaps.canSwitch"
			:can-pin="menuCaps.canPin"
			:pinned="menuIsPinned"
			:can-rename="menuCaps.canRename"
			:can-start-manager="menuCaps.canStartManager"
			:can-restart-manager="menuCaps.canRestartManager"
			:can-interrupt="menuCaps.canInterrupt"
			:can-resume="menuCaps.canResume"
			:can-restart="menuCaps.canRestart"
			:can-fork="menuCaps.canFork"
			:can-stop="menuCaps.canStop"
			:can-delete="menuCaps.canDelete"
			:exited="menuCaps.exited"
			@close="closeMenu"
			@copy-session-id="onCopySessionId"
			@rename-start="startRename"
			@ptt-start="onPttStart"
			@ptt-end="$emit('ptt-end')"
			@open-in-window="emitMenuAction('open-in-window')"
			@switch="emitMenuAction('switch')"
			@open-decisions="emitMenuAction('open-decisions')"
			@toggle-questions="emitMenuAction('toggle-questions')"
			@open-artifacts="emitMenuAction('open-artifacts')"
			@search="emitMenuAction('search')"
			@toggle-talk="emitMenuAction('toggle-talk')"
			@toggle-manul="emitMenuAction('toggle-manul')"
			@toggle-pin="onTogglePin"
			@start-manager="emitMenuAction('start-manager')"
			@restart-manager="emitMenuAction('restart-manager')"
			@interrupt="emitMenuAction('interrupt')"
			@resume="emitMenuAction('resume')"
			@restart="emitMenuAction('restart')"
			@fork="emitMenuAction('fork')"
			@stop="emitMenuAction('stop')"
			@force="emitMenuAction('force')"
			@delete="emitMenuAction('delete')"
		/>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { isPopoutClick } from '../chatWindow';
	import { copyText } from '../format';
	import { visibleRooms } from '../handoff';
	import {
		hiddenCount,
		loadCollapsed,
		loadCollapsedActive,
		loadCollapsedPlugins,
		loadExpandedClosed,
		loadGroupByMachine,
		loadPinnedRooms,
		saveCollapsed,
		saveCollapsedActive,
		saveCollapsedPlugins,
		saveExpandedClosed,
		saveGroupByMachine,
		savePinnedRooms,
		toggleCollapsed,
	} from '../machineCollapse';
	import { splitClosed } from '../closedSessions';
	import { groupRoomsByMachine, machineBadgeLabel } from '../machineTree';
	import {
		arrangeByKeys,
		loadSortMode,
		saveSortMode,
		sortRooms,
		type SortMode,
	} from '../roomOrder';
	import { infoTitle, isRawSessionId } from '../sessionTitle';
	import { needsYou, rowTitle, stateCounts } from '../sidebar';
	import { roomKey, type ManagerMachine, type RoomInfo } from '../types';
	import type { ProviderQuotaSummary } from '../providerLimits';
	import Avatar from './Avatar.vue';
	import ChatHeaderPopover from './ChatHeaderPopover.vue';
	import ChatListRow from './ChatListRow.vue';
	import Icon from './Icon.vue';
	import {
		contextFull,
		contextLevel,
		formatClock,
		headerSubtitle,
		isOwnerMessage,
		plainPreview,
		roomCapabilities,
		type RoomCapabilities,
		type RoomMenuAction,
	} from './viewHelpers';

	const NEEDS_STATES = ['waiting', 'blocked', 'asking', 'failed'];

	interface ChatGroup {
		key: string;
		header: string | null;
		name: string;
		collapsed: boolean;
		hidden: number;
		pinned: RoomInfo[];
		sessions: RoomInfo[];
		activeOpen: boolean;
		activeUnread: number;
		activeRows: RoomInfo[];
		closed: RoomInfo[];
		closedOpen: boolean;
		closedUnread: number;
		closedRows: RoomInfo[];
	}

	type GroupBase = Omit<
		ChatGroup,
		| 'activeOpen'
		| 'activeUnread'
		| 'activeRows'
		| 'closedOpen'
		| 'closedUnread'
		| 'closedRows'
	>;

	export default defineComponent({
		name: 'ManagerChatList',
		components: { Avatar, ChatHeaderPopover, ChatListRow, Icon },
		props: {
			rooms: { type: Array as PropType<RoomInfo[]>, required: true },
			machines: {
				type: Array as PropType<ManagerMachine[]>,
				default: () => [],
			},
			activeKey: { type: String, default: null },
			unread: {
				type: Object as PropType<Record<string, number>>,
				default: () => ({}),
			},
			busy: { type: Boolean, default: false },
			managerStartBusy: { type: Boolean, default: false },
			openDecisions: { type: Number, default: 0 },
			artifactCount: { type: Number, default: 0 },
			questionsOpen: { type: Boolean, default: false },
			talkActive: { type: Boolean, default: false },
			manulVisible: { type: Boolean, default: true },
			pttActive: { type: Boolean, default: false },
			pttHotkey: { type: String, default: 'Alt+Space' },
			pinnedKeys: {
				type: Array as PropType<string[] | undefined>,
				default: undefined,
			},
			poppedOutKeys: {
				type: Array as PropType<string[]>,
				default: () => [],
			},
			quotaByRoom: {
				type: Object as PropType<Record<string, ProviderQuotaSummary>>,
				default: () => ({}),
			},
		},
		emits: [
			'select',
			'open-in-window',
			'new-session',
			'room-action',
			'rename',
			'toggle-pin',
			'clear-closed',
			'ptt-start',
			'ptt-end',
		],
		data() {
			return {
				mode: loadSortMode() as SortMode,
				collapsedIds: loadCollapsed(),
				groupByMachine: loadGroupByMachine(),
				closedOpenIds: loadExpandedClosed(),
				collapsedActiveIds: loadCollapsedActive(),
				collapsedPluginIds: loadCollapsedPlugins(),
				localPinnedKeys: loadPinnedRooms(),
				hover: false,
				keys: [] as string[],
				timer: null as ReturnType<typeof setTimeout> | null,
				menuKey: null as string | null,
				menuAnchor: null as HTMLElement | null,
				menuPoint: null as { x: number; y: number } | null,
				renamingKey: null as string | null,
				renameDraft: '',
			};
		},
		computed: {
			visible(): RoomInfo[] {
				return visibleRooms(this.rooms);
			},
			pinned(): RoomInfo[] {
				return this.visible.filter((r) => r.room.kind === 'manager');
			},
			target(): string[] {
				const all = this.visible.filter((r) => r.room.kind === 'session');
				return sortRooms(all, this.mode).map((r) => roomKey(r.room));
			},
			sessions(): RoomInfo[] {
				const all = this.visible.filter((r) => r.room.kind === 'session');
				return arrangeByKeys(all, this.keys);
			},
			pluginRooms(): RoomInfo[] {
				return this.visible.filter((r) => r.room.kind === 'plugin');
			},
			pluginGroups(): {
				key: string;
				title: string;
				rooms: RoomInfo[];
				open: boolean;
				unread: number;
				rows: RoomInfo[];
			}[] {
				const pinnedSet = new Set(this.effectivePinnedKeys);
				const byProvider = new Map<
					string,
					{ key: string; title: string; rooms: RoomInfo[] }
				>();
				for (const info of this.pluginRooms) {
					if (pinnedSet.has(roomKey(info.room))) continue;
					const key = `${info.plugin_id ?? ''}:${info.provider_id ?? ''}`;
					let group = byProvider.get(key);
					if (!group) {
						group = {
							key,
							title:
								info.provider_title ||
								info.provider_id ||
								info.plugin_id ||
								'Plugin',
							rooms: [],
						};
						byProvider.set(key, group);
					}
					group.rooms.push(info);
				}
				return [...byProvider.values()].map((g) => {
					const open = !this.collapsedPluginIds.includes(g.key);
					const unread = g.rooms.reduce((sum, r) => sum + this.badge(r), 0);
					return {
						...g,
						open,
						unread,
						rows: open ? g.rooms : [],
					};
				});
			},
			activeMachine(): string | null {
				const hit = this.rooms.find((r) => roomKey(r.room) === this.activeKey);
				return hit?.room.machine ?? null;
			},
			needs() {
				return needsYou(this.visible, this.machineLabelOf, this.translate);
			},
			countItems() {
				const c = stateCounts(this.visible);
				return (['working', 'waiting', 'failed'] as const)
					.filter((state) => c[state] > 0)
					.map((state) => ({ state, n: c[state] }));
			},
			hasCounts(): boolean {
				return this.countItems.length > 0;
			},
			groupable(): boolean {
				return (
					groupRoomsByMachine(
						[...this.pinned, ...this.sessions],
						this.machines,
					) !== null
				);
			},
			flatBadges(): boolean {
				return this.groupable && !this.groupByMachine;
			},
			menuInfo(): RoomInfo | null {
				if (!this.menuKey) return null;
				return this.rooms.find((r) => roomKey(r.room) === this.menuKey) ?? null;
			},
			menuCaps(): RoomCapabilities | null {
				return this.menuInfo ? roomCapabilities(this.menuInfo) : null;
			},
			menuTitle(): string {
				if (!this.menuInfo) return '';
				return infoTitle(
					this.menuInfo,
					this.machineLabelOf(this.menuInfo),
					this.translate,
				).text;
			},
			menuSub(): string {
				if (!this.menuInfo) return '';
				return headerSubtitle(this.menuInfo, this.rooms, (k, n) =>
					this.$t(k, n),
				);
			},
			effectivePinnedKeys(): string[] {
				return this.pinnedKeys ?? this.localPinnedKeys;
			},
			poppedOutSet(): Set<string> {
				return new Set(this.poppedOutKeys);
			},
			menuIsActive(): boolean {
				return this.menuKey !== null && this.menuKey === this.activeKey;
			},
			menuIsPinned(): boolean {
				return (
					this.menuKey !== null &&
					this.effectivePinnedKeys.includes(this.menuKey)
				);
			},
			view(): ChatGroup[] {
				const pinnedSet = new Set(this.effectivePinnedKeys);
				const pinnedPluginRooms = this.pluginRooms.filter((r) =>
					pinnedSet.has(roomKey(r.room)),
				);
				const groups = groupRoomsByMachine(
					[...this.pinned, ...this.sessions],
					this.machines,
					this.groupByMachine,
				);
				if (!groups) {
					const pinnedSessions = this.sessions.filter((r) =>
						pinnedSet.has(roomKey(r.room)),
					);
					const unpinned = this.sessions.filter(
						(r) => !pinnedSet.has(roomKey(r.room)),
					);
					const { live, closed } = splitClosed(unpinned);
					return [
						this.sectionState({
							key: '',
							header: null,
							name: '',
							collapsed: false,
							hidden: 0,
							pinned: [...this.pinned, ...pinnedSessions, ...pinnedPluginRooms],
							sessions: live,
							closed,
						}),
					];
				}
				return groups.map((g, gi) => {
					const name = g.main
						? (g.label ?? this.$t('manager.list.thisComputer'))
						: (g.label ?? '');
					const collapsed = this.collapsedIds.includes(g.machine);
					const machineSessions = g.rooms.filter(
						(r) => r.room.kind !== 'manager',
					);
					const pinnedSessions = machineSessions.filter((r) =>
						pinnedSet.has(roomKey(r.room)),
					);
					const unpinned = machineSessions.filter(
						(r) => !pinnedSet.has(roomKey(r.room)),
					);
					const { live, closed } = splitClosed(unpinned);
					return this.sectionState({
						key: g.machine,
						header: g.main
							? this.$t('manager.list.mainMachine', { label: name })
							: this.$t('manager.list.subMachine', { label: g.label }),
						name,
						collapsed,
						hidden: hiddenCount(g.rooms),
						pinned: collapsed
							? []
							: [
									...g.rooms.filter((r) => r.room.kind === 'manager'),
									...pinnedSessions,
									...(gi === 0 ? pinnedPluginRooms : []),
								],
						sessions: collapsed ? [] : live,
						closed: collapsed ? [] : closed,
					});
				});
			},
		},
		watch: {
			target() {
				this.schedule();
			},
			activeMachine: {
				immediate: true,
				handler(machine: string | null) {
					if (machine && this.collapsedIds.includes(machine))
						this.toggleMachine(machine);
				},
			},
			menuInfo(info: RoomInfo | null) {
				if (this.menuKey && !info) this.closeMenu();
			},
		},
		created() {
			this.keys = this.target;
		},
		beforeUnmount() {
			if (this.timer) clearTimeout(this.timer);
		},
		methods: {
			rowTitle,
			contextFull,
			contextLevel,
			isPoppedOut(key: string): boolean {
				return this.poppedOutSet.has(key);
			},
			onRoomClick(key: string, event: MouseEvent) {
				if (this.isPoppedOut(key) || isPopoutClick(event)) {
					event.preventDefault();
					this.$emit('open-in-window', key);
					return;
				}
				this.$emit('select', key);
			},
			translate(key: string, params?: Record<string, string>): string {
				return this.$t(key, params ?? {});
			},
			machineLabelOf(info: RoomInfo): string | undefined {
				return (
					this.machines.find((m) => m.machine === info.room.machine)?.label ??
					undefined
				);
			},
			isNeeds(info: RoomInfo): boolean {
				return NEEDS_STATES.includes(info.state ?? '');
			},
			isLive(info: RoomInfo): boolean {
				return info.state === 'working' || this.isNeeds(info);
			},
			schedule() {
				if (this.timer) clearTimeout(this.timer);
				if (this.hover || this.menuKey !== null || this.renamingKey !== null)
					return;
				this.timer = setTimeout(() => {
					this.keys = this.target;
				}, 600);
			},
			toggleMenu(info: RoomInfo, event: Event) {
				const key = roomKey(info.room);
				if (this.menuKey === key && !this.menuPoint) {
					this.closeMenu();
					return;
				}
				this.menuKey = key;
				this.menuAnchor = event.currentTarget as HTMLElement | null;
				this.menuPoint = null;
			},
			openContextMenu(info: RoomInfo, event: MouseEvent) {
				this.menuKey = roomKey(info.room);
				this.menuAnchor = null;
				this.menuPoint = { x: event.clientX, y: event.clientY };
			},
			closeMenu() {
				this.menuKey = null;
				this.menuAnchor = null;
				this.menuPoint = null;
				this.schedule();
			},
			onListScroll() {
				if (!this.menuKey) return;
				(
					this.$refs.rowPopover as { updatePosition?: () => void } | undefined
				)?.updatePosition?.();
			},
			onCopySessionId() {
				const session = this.menuInfo?.room.session;
				if (session) void copyText(session);
			},
			onPttStart() {
				if (this.menuKey) this.$emit('ptt-start', this.menuKey);
			},
			emitMenuAction(action: RoomMenuAction) {
				const key = this.menuKey;
				if (!key) return;
				this.closeMenu();
				this.$emit('room-action', { key, action });
			},
			togglePinKey(key: string) {
				if (this.menuKey === key) this.closeMenu();
				if (this.pinnedKeys === undefined) {
					this.localPinnedKeys = toggleCollapsed(this.localPinnedKeys, key);
					savePinnedRooms(this.localPinnedKeys);
				}
				this.$emit('toggle-pin', key);
			},
			onTogglePin() {
				const key = this.menuKey;
				if (!key) return;
				this.closeMenu();
				this.togglePinKey(key);
			},
			startRename() {
				const info = this.menuInfo;
				if (!info) return;
				const key = roomKey(info.room);
				this.renameDraft = isRawSessionId(info.title) ? '' : info.title;
				this.renamingKey = key;
				this.closeMenu();
			},
			cancelRename() {
				this.renamingKey = null;
				this.renameDraft = '';
				this.schedule();
			},
			commitRename() {
				const key = this.renamingKey;
				if (!key) return;
				const info = this.rooms.find((r) => roomKey(r.room) === key);
				const name = this.renameDraft.trim();
				this.renamingKey = null;
				this.renameDraft = '';
				this.schedule();
				if (name && (!info || name !== info.title)) {
					this.$emit('rename', { key, name });
				}
			},
			onEnter() {
				this.hover = true;
				if (this.timer) clearTimeout(this.timer);
			},
			onLeave() {
				this.hover = false;
				this.schedule();
			},
			toggleSort() {
				this.mode = this.mode === 'recent' ? 'default' : 'recent';
				saveSortMode(this.mode);
				this.keys = this.target;
			},
			toggleGrouping() {
				this.groupByMachine = !this.groupByMachine;
				saveGroupByMachine(this.groupByMachine);
			},
			machineBadge(info: RoomInfo): string {
				return machineBadgeLabel(
					info.room.machine,
					this.machines,
					this.$t('manager.list.thisComputer'),
				);
			},
			showSortRow(g: ChatGroup, gi: number, li: number, n: number): boolean {
				if (li !== 0 || (g.header && gi !== 0)) return false;
				return (
					n + g.closed.length > 0 ||
					g.pinned.some((r) => r.room.kind !== 'manager') ||
					(gi === 0 && this.groupable)
				);
			},
			toggleMachine(machine: string) {
				this.collapsedIds = toggleCollapsed(this.collapsedIds, machine);
				saveCollapsed(this.collapsedIds);
			},
			sectionState(g: GroupBase): ChatGroup {
				const activeOpen = !this.collapsedActiveIds.includes(g.key);
				const activeUnread = g.sessions.reduce(
					(sum, r) => sum + this.badge(r),
					0,
				);
				const forced = g.closed.some((r) => this.keyOf(r) === this.activeKey);
				const closedOpen = forced || this.closedOpenIds.includes(g.key);
				const closedUnread = g.closed.reduce(
					(sum, r) => sum + this.badge(r),
					0,
				);
				return {
					...g,
					activeOpen,
					activeUnread,
					activeRows: activeOpen ? g.sessions : [],
					closedOpen,
					closedUnread,
					closedRows: closedOpen ? g.closed : [],
				};
			},
			toggleActive(g: ChatGroup) {
				this.collapsedActiveIds = toggleCollapsed(
					this.collapsedActiveIds,
					g.key,
				);
				saveCollapsedActive(this.collapsedActiveIds);
			},
			togglePluginProvider(providerKey: string) {
				this.collapsedPluginIds = toggleCollapsed(
					this.collapsedPluginIds,
					providerKey,
				);
				saveCollapsedPlugins(this.collapsedPluginIds);
			},
			toggleClosed(g: ChatGroup) {
				if (g.closed.some((r) => this.keyOf(r) === this.activeKey)) return;
				this.closedOpenIds = toggleCollapsed(this.closedOpenIds, g.key);
				saveExpandedClosed(this.closedOpenIds);
			},
			deletableClosedKeys(g: ChatGroup): string[] {
				return g.closed
					.filter((r) => roomCapabilities(r).canDelete)
					.map((r) => roomKey(r.room));
			},
			keyOf(info: RoomInfo): string {
				return roomKey(info.room);
			},
			time(info: RoomInfo): string {
				return info.last ? formatClock(info.last.ts_ms) : '';
			},
			preview(info: RoomInfo): string {
				if (!info.last) return this.$t('manager.list.noMessages');
				const own = isOwnerMessage(info.last)
					? this.$t('manager.list.you')
					: '';
				return own + plainPreview(info.last.body_md);
			},
			badge(info: RoomInfo): number {
				return this.unread[roomKey(info.room)] ?? 0;
			},
		},
	});
</script>
