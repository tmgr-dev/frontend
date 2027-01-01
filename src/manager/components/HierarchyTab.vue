<template>
	<div class="hier">
		<div v-if="nodes.length || chain.activeRoom" class="hier-bar">
			<div class="hier-seg" role="group">
				<button
					type="button"
					:class="['hier-seg-btn', { on: effectiveMode === 'session' }]"
					:aria-pressed="effectiveMode === 'session'"
					:disabled="!chain.activeRoom"
					@click="mode = 'session'"
				>
					{{ $t('manager.hierarchy.thisSession') }}
				</button>
				<button
					type="button"
					:class="['hier-seg-btn', { on: effectiveMode === 'all' }]"
					:aria-pressed="effectiveMode === 'all'"
					@click="mode = 'all'"
				>
					{{ $t('manager.hierarchy.allMachines') }}
				</button>
			</div>
			<button
				v-if="effectiveMode === 'session' && activeSessionId"
				type="button"
				class="hier-ref"
				:title="$t('manager.hierarchy.refresh')"
				:aria-label="$t('manager.hierarchy.refresh')"
				:disabled="subagentsLoading"
				@click="loadSubagents(true)"
			>
				<Icon name="refresh" :class="{ spin: subagentsLoading }" />
			</button>
		</div>

		<template v-if="effectiveMode === 'session' && chain.activeRoom">
			<div class="hnode">
				<button
					v-if="chain.mainNode?.manager"
					type="button"
					:class="[
						'hn',
						'top',
						{ on: keyOf(chain.mainNode.manager) === activeKey },
					]"
					@click="$emit('select', keyOf(chain.mainNode.manager))"
				>
					<Avatar manager />
					<div>
						<b>{{ chain.mainNode.manager.title }}</b>
						<small>{{ roleLine(chain.mainNode) }}</small>
					</div>
				</button>

				<div
					v-if="chain.subNode"
					:class="chain.mainNode?.manager ? 'hb hsub' : 'hsub'"
				>
					<button
						v-if="chain.subNode.manager"
						type="button"
						:class="[
							'hn',
							'mid',
							{ on: keyOf(chain.subNode.manager) === activeKey },
						]"
						@click="$emit('select', keyOf(chain.subNode.manager))"
					>
						<Avatar manager />
						<div>
							<b>{{ chain.subNode.manager.title }}</b>
							<small>{{ roleLine(chain.subNode) }}</small>
						</div>
					</button>
					<div v-else class="hl">{{ chain.subNode.label }}</div>
					<div
						v-if="chain.subNode.manager && chain.subNode.roles"
						class="scope"
					>
						<Icon name="shield" /><span>{{
							$t('manager.hierarchy.localScope', {
								machine: chain.subNode.label,
							})
						}}</span>
					</div>

					<div v-if="chain.activeSession" class="hb">
						<button
							type="button"
							:class="['hs', `st-${chain.activeSession.state ?? 'idle'}`, 'on']"
							:title="sessionLabel(chain.activeSession)"
							@click="$emit('select', keyOf(chain.activeSession))"
						>
							<Avatar :agent="chain.activeSession.agent" size="xs" /><b>{{
								sessionName(chain.activeSession)
							}}</b
							><em v-if="idSuffix(chain.activeSession)"
								>({{ idSuffix(chain.activeSession) }})</em
							><i v-if="chain.activeSession.task">{{
								chain.activeSession.task
							}}</i
							><span class="dt"></span>
						</button>

						<SubagentList
							:active="partitionedSubagents.active"
							:expired="partitionedSubagents.expired"
							:loading="subagentsLoading"
							:show-expired="showExpired"
							:expanded-ids="expandedIds"
							:now-ms="nowMs"
							@toggle-expand="toggleExpand"
							@toggle-expired="showExpired = !showExpired"
						/>
					</div>
				</div>

				<div
					v-else-if="chain.activeSession"
					:class="chain.mainNode?.manager ? 'hb' : 'hbs'"
				>
					<button
						type="button"
						:class="['hs', `st-${chain.activeSession.state ?? 'idle'}`, 'on']"
						:title="sessionLabel(chain.activeSession)"
						@click="$emit('select', keyOf(chain.activeSession))"
					>
						<Avatar :agent="chain.activeSession.agent" size="xs" /><b>{{
							sessionName(chain.activeSession)
						}}</b
						><em v-if="idSuffix(chain.activeSession)"
							>({{ idSuffix(chain.activeSession) }})</em
						><i v-if="chain.activeSession.task">{{
							chain.activeSession.task
						}}</i
						><span class="dt"></span>
					</button>

					<SubagentList
						:active="partitionedSubagents.active"
						:expired="partitionedSubagents.expired"
						:loading="subagentsLoading"
						:show-expired="showExpired"
						:expanded-ids="expandedIds"
						:now-ms="nowMs"
						@toggle-expand="toggleExpand"
						@toggle-expired="showExpired = !showExpired"
					/>
				</div>
			</div>
		</template>

		<template v-else>
			<template v-for="node in nodes" :key="node.machine">
				<div :class="node.main ? 'hnode' : 'hb hsub'">
					<button
						v-if="node.manager"
						type="button"
						:class="[
							'hn',
							node.main ? 'top' : 'mid',
							{ on: keyOf(node.manager) === activeKey },
						]"
						@click="$emit('select', keyOf(node.manager))"
					>
						<Avatar manager />
						<div>
							<b>{{ node.manager.title }}</b>
							<small>{{ roleLine(node) }}</small>
						</div>
					</button>
					<div v-if="node.manager && node.roles && !node.main" class="scope">
						<Icon name="shield" /><span>{{
							$t('manager.hierarchy.localScope', { machine: node.label })
						}}</span>
					</div>
					<div v-if="node.sessions.length" :class="node.main ? 'hb' : 'hbs'">
						<div class="hl">
							{{
								node.main && node.manager && node.roles
									? $t('manager.hierarchy.controlsOwn')
									: node.label
							}}
						</div>
						<div class="hss">
							<button
								v-for="session in node.sessions"
								:key="keyOf(session)"
								type="button"
								:class="[
									'hs',
									`st-${session.state ?? 'idle'}`,
									{ on: keyOf(session) === activeKey },
								]"
								:title="sessionLabel(session)"
								@click="$emit('select', keyOf(session))"
							>
								<Avatar :agent="session.agent" size="xs" /><b>{{
									sessionName(session)
								}}</b
								><em v-if="idSuffix(session)">({{ idSuffix(session) }})</em
								><i v-if="session.task">{{ session.task }}</i
								><span class="dt"></span>
							</button>
						</div>
					</div>
				</div>
			</template>
			<p v-if="!nodes.length" class="hint">
				{{ $t('manager.panel.noSessions') }}
			</p>
		</template>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { managerSessionSubagents } from '../api';
	import {
		buildHierarchy,
		buildSessionChain,
		partitionSubagents,
		type HierarchyNode,
		type PartitionedSubagents,
		type SessionChain,
	} from '../hierarchy';
	import { sessionTitle } from '../sessionTitle';
	import {
		roomKey,
		type ManagerMachine,
		type RoomInfo,
		type SubagentNode,
	} from '../types';
	import Avatar from './Avatar.vue';
	import Icon from './Icon.vue';
	import SubagentList from './SubagentList.vue';
	import { agentName, modelFamily } from './viewHelpers';

	const AUTO_REFRESH_MS = 10_000;

	export default defineComponent({
		name: 'ManagerHierarchyTab',
		components: { Avatar, Icon, SubagentList },
		props: {
			rooms: { type: Array as PropType<RoomInfo[]>, required: true },
			machines: {
				type: Array as PropType<ManagerMachine[]>,
				default: () => [],
			},
			info: { type: Object as PropType<RoomInfo>, default: undefined },
			activeKey: { type: String, default: null },
		},
		emits: ['select'],
		data: () => ({
			mode: 'session' as 'session' | 'all',
			subagents: [] as SubagentNode[],
			subagentsLoading: false,
			showExpired: false,
			expandedIds: {} as Record<string, boolean>,
			nowMs: Date.now(),
			pollTimer: null as ReturnType<typeof setInterval> | null,
			loadSeq: 0,
		}),
		computed: {
			nodes(): HierarchyNode[] {
				return buildHierarchy(this.rooms, this.machines);
			},
			chain(): SessionChain {
				return buildSessionChain(
					this.rooms,
					this.machines,
					this.activeKey,
					this.info,
				);
			},
			effectiveMode(): 'session' | 'all' {
				return this.chain.activeRoom ? this.mode : 'all';
			},
			activeSessionId(): string | null {
				return this.chain.activeSession?.room.session ?? null;
			},
			partitionedSubagents(): PartitionedSubagents {
				return partitionSubagents(this.subagents, this.nowMs);
			},
		},
		watch: {
			activeSessionId: {
				immediate: true,
				handler(id: string | null) {
					this.expandedIds = {};
					this.showExpired = false;
					if (!id) {
						this.subagents = [];
						this.subagentsLoading = false;
						return;
					}
					void this.loadSubagents(true);
				},
			},
		},
		mounted() {
			this.pollTimer = setInterval(() => {
				this.nowMs = Date.now();
				if (this.effectiveMode === 'session' && this.activeSessionId) {
					void this.loadSubagents(false);
				}
			}, AUTO_REFRESH_MS);
		},
		beforeUnmount() {
			if (this.pollTimer) {
				clearInterval(this.pollTimer);
				this.pollTimer = null;
			}
			this.loadSeq += 1;
		},
		methods: {
			keyOf: (info: RoomInfo) => roomKey(info.room),
			async loadSubagents(showSpinner: boolean) {
				const session = this.activeSessionId;
				if (!session) return;
				const seq = ++this.loadSeq;
				if (showSpinner) this.subagentsLoading = true;
				try {
					const list = await managerSessionSubagents(session);
					if (seq !== this.loadSeq) return;
					this.subagents = list;
					this.nowMs = Date.now();
				} catch {
					if (seq !== this.loadSeq) return;
					this.subagents = [];
				} finally {
					if (seq === this.loadSeq) this.subagentsLoading = false;
				}
			},
			toggleExpand(node: SubagentNode) {
				if (!node.last_summary) return;
				this.expandedIds = {
					...this.expandedIds,
					[node.id]: !this.expandedIds[node.id],
				};
			},
			sessionName(info: RoomInfo): string {
				const named = sessionTitle(info.title, { agent: info.agent });
				if (!named.fallback && info.title.trim() !== info.room.session)
					return named.text;
				return info.agent ?? (info.title.trim() || info.room.session || '');
			},
			idSuffix(info: RoomInfo): string {
				const id = info.room.session ?? '';
				return id === this.sessionName(info) ? '' : id;
			},
			sessionLabel(info: RoomInfo): string {
				const id = this.idSuffix(info);
				const name = this.sessionName(info);
				return id ? `${name} (${id})` : name;
			},
			roleLine(node: HierarchyNode): string {
				const m = node.manager as RoomInfo;
				const parts = [
					...(node.roles
						? [
								this.$t(
									node.main
										? 'manager.hierarchy.mainRole'
										: 'manager.hierarchy.subRole',
								),
							]
						: []),
					node.label,
					...(m.agent ? [agentName(m.agent)] : []),
					...(m.model ? [modelFamily(m.agent, m.model)] : []),
					...(node.roles
						? [
								this.$t(
									node.main
										? 'manager.hierarchy.mainDuty'
										: 'manager.hierarchy.subDuty',
								),
							]
						: []),
				];
				return parts.join(' · ');
			},
		},
	});
</script>
