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

						<div class="hb hsub-wrap">
							<div class="hl hsub-head">
								<span>{{ $t('manager.hierarchy.subagents') }}</span>
								<span v-if="subagents.length" class="hsub-count">{{
									subagents.length
								}}</span>
							</div>
							<p v-if="subagentsLoading && !subagents.length" class="hint">
								{{ $t('manager.hierarchy.loading') }}
							</p>
							<div v-else-if="flatSubagents.length" class="hsub-list">
								<div
									v-for="item in flatSubagents"
									:key="item.node.id"
									class="hsub-item"
									:style="
										item.depth > 0
											? { marginLeft: `${item.depth * 14}px` }
											: undefined
									"
								>
									<button
										type="button"
										:class="[
											'hsub-row',
											`sub-${item.node.status}`,
											{
												expandable: !!item.node.last_summary,
												expanded: !!expandedIds[item.node.id],
											},
										]"
										@click="toggleExpand(item.node)"
									>
										<span
											:class="['hsub-dot', `sub-${item.node.status}`]"
											:title="statusLabel(item.node.status)"
										></span>
										<span class="hsub-role">{{ item.node.role }}</span>
										<span v-if="item.node.model" class="hsub-model">{{
											shortModel(item.node)
										}}</span>
										<span v-if="relativeTime(item.node)" class="hsub-time">{{
											relativeTime(item.node)
										}}</span>
									</button>
									<div
										v-if="item.node.last_summary && expandedIds[item.node.id]"
										class="hsub-summary"
									>
										{{ item.node.last_summary }}
									</div>
								</div>
							</div>
							<p v-else class="hint">
								{{ $t('manager.hierarchy.noSubagents') }}
							</p>
						</div>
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

					<div class="hb hsub-wrap">
						<div class="hl hsub-head">
							<span>{{ $t('manager.hierarchy.subagents') }}</span>
							<span v-if="subagents.length" class="hsub-count">{{
								subagents.length
							}}</span>
						</div>
						<p v-if="subagentsLoading && !subagents.length" class="hint">
							{{ $t('manager.hierarchy.loading') }}
						</p>
						<div v-else-if="flatSubagents.length" class="hsub-list">
							<div
								v-for="item in flatSubagents"
								:key="item.node.id"
								class="hsub-item"
								:style="
									item.depth > 0
										? { marginLeft: `${item.depth * 14}px` }
										: undefined
								"
							>
								<button
									type="button"
									:class="[
										'hsub-row',
										`sub-${item.node.status}`,
										{
											expandable: !!item.node.last_summary,
											expanded: !!expandedIds[item.node.id],
										},
									]"
									@click="toggleExpand(item.node)"
								>
									<span
										:class="['hsub-dot', `sub-${item.node.status}`]"
										:title="statusLabel(item.node.status)"
									></span>
									<span class="hsub-role">{{ item.node.role }}</span>
									<span v-if="item.node.model" class="hsub-model">{{
										shortModel(item.node)
									}}</span>
									<span v-if="relativeTime(item.node)" class="hsub-time">{{
										relativeTime(item.node)
									}}</span>
								</button>
								<div
									v-if="item.node.last_summary && expandedIds[item.node.id]"
									class="hsub-summary"
								>
									{{ item.node.last_summary }}
								</div>
							</div>
						</div>
						<p v-else class="hint">
							{{ $t('manager.hierarchy.noSubagents') }}
						</p>
					</div>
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
		buildSubagentTree,
		flattenSubagentTree,
		type HierarchyNode,
		type SessionChain,
		type SubagentTreeNode,
	} from '../hierarchy';
	import { sessionTitle } from '../sessionTitle';
	import {
		roomKey,
		type ManagerMachine,
		type RoomInfo,
		type SubagentNode,
		type SubagentStatus,
	} from '../types';
	import Avatar from './Avatar.vue';
	import Icon from './Icon.vue';
	import { agentName, modelFamily } from './viewHelpers';

	const AUTO_REFRESH_MS = 10_000;

	export default defineComponent({
		name: 'ManagerHierarchyTab',
		components: { Avatar, Icon },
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
			flatSubagents(): SubagentTreeNode[] {
				return flattenSubagentTree(buildSubagentTree(this.subagents));
			},
		},
		watch: {
			activeSessionId: {
				immediate: true,
				handler(id: string | null) {
					this.expandedIds = {};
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
			shortModel(node: SubagentNode): string {
				return modelFamily(node.agent, node.model);
			},
			statusLabel(status: SubagentStatus): string {
				const map: Record<SubagentStatus, string> = {
					running: 'manager.hierarchy.statusRunning',
					idle: 'manager.hierarchy.statusIdle',
					done: 'manager.hierarchy.statusDone',
					error: 'manager.hierarchy.statusError',
				};
				return this.$t(map[status] ?? 'manager.hierarchy.statusIdle');
			},
			relativeTime(node: SubagentNode): string {
				const ts = node.last_step_ms ?? node.started_at_ms;
				if (!ts) return '';
				const diffSec = Math.max(0, Math.floor((this.nowMs - ts) / 1000));
				if (diffSec < 60) return `${diffSec}s`;
				const diffMin = Math.floor(diffSec / 60);
				if (diffMin < 60) return `${diffMin}m`;
				const diffHr = Math.floor(diffMin / 60);
				if (diffHr < 24) return `${diffHr}h`;
				return `${Math.floor(diffHr / 24)}d`;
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
