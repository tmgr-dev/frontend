<template>
	<div class="srch">
		<div class="sbox2">
			<Icon name="search" />
			<input
				type="text"
				:value="query"
				:placeholder="$t('manager.search.placeholder')"
				:aria-label="$t('manager.search.placeholder')"
				autocomplete="off"
				@input="
					$emit('update:query', ($event.target as HTMLInputElement).value)
				"
			/>
			<button
				v-if="query"
				type="button"
				:aria-label="$t('manager.search.clear')"
				@click="$emit('update:query', '')"
			>
				<Icon name="x" />
			</button>
			<button
				type="button"
				class="sclose"
				:aria-label="$t('manager.search.close')"
				:title="$t('manager.search.close')"
				@click="$emit('close')"
			>
				<kbd>Esc</kbd>
			</button>
		</div>
		<div class="sfil" role="group" :aria-label="$t('manager.search.filters')">
			<button
				type="button"
				:class="['sf2', { on: scope === 'all' }]"
				:aria-pressed="scope === 'all'"
				@click="$emit('update:scope', 'all')"
			>
				{{ $t('manager.search.scopeAll') }}
			</button>
			<button
				v-if="canManager"
				type="button"
				:class="['sf2', { on: scope === 'manager' }]"
				:aria-pressed="scope === 'manager'"
				@click="$emit('update:scope', 'manager')"
			>
				{{ $t('manager.search.scopeManager') }}
			</button>
			<button
				v-if="chatLabel"
				type="button"
				:class="['sf2', { on: scope === 'chat' }]"
				:aria-pressed="scope === 'chat'"
				@click="$emit('update:scope', 'chat')"
			>
				{{ $t('manager.search.scopeChat', { chat: chatLabel }) }}
			</button>
			<button
				v-for="f in pending"
				:key="f"
				type="button"
				class="sf2 off"
				aria-disabled="true"
				:title="$t('manager.search.comingSoon')"
				@click.prevent
				@keydown.enter.prevent
				@keydown.space.prevent
			>
				{{ $t(`manager.search.${f}`) }}
			</button>
		</div>
		<div class="sres">
			<div v-if="!query.trim()" class="empty">
				<Icon name="search" /><b>{{ $t('manager.search.emptyTitle') }}</b
				><span>{{ $t('manager.search.emptyHint') }}</span>
			</div>
			<div v-else-if="hits.length === 0" class="empty">
				<Icon name="search" /><b>{{ $t('manager.search.noMatches') }}</b
				><span>{{ $t('manager.search.noMatchesHint') }}</span>
			</div>
			<template v-else>
				<div class="sc">
					{{
						$t('manager.search.results', { count: hits.length }, hits.length)
					}}
					{{ $t('manager.search.inChats', { count: chats }, chats) }}
				</div>
				<section v-for="section in sections" :key="section.key" class="sday">
					<div class="sdl">{{ $t(`manager.search.${section.kind}`) }}</div>
					<div v-for="group in section.groups" :key="group.roomKey" class="sg">
						<div class="sgh">
							<Avatar
								size="xs"
								:agent="roomAgents[group.roomKey]"
								:manager="group.room.kind === 'manager'"
							/>
							<b>{{ titleOf(group.hits[0]) }}</b>
							<span class="sgc">{{
								$t(
									'manager.search.matches',
									{ count: group.hits.length },
									group.hits.length,
								)
							}}</span>
							<i>{{ when(group.newestTs) }}</i>
						</div>
						<button
							v-for="hit in visibleHits(group)"
							:key="hit.id"
							type="button"
							class="sr"
							@click="$emit('select', hit)"
						>
							<span class="srb">
								<span class="srh"
									><b>{{ who(hit) }}</b
									><i>{{ formatClock(hit.ts_ms) }}</i></span
								>
								<span class="srt">
									<span v-if="hit.attachments?.length" class="srat"
										><Icon name="file"
									/></span>
									<template v-for="(part, i) in parts(hit)" :key="i"
										><mark v-if="part.hit">{{ part.text }}</mark
										><template v-else>{{ part.text }}</template></template
									>
								</span>
							</span>
						</button>
						<button
							v-if="group.hits.length > 2"
							type="button"
							class="sshow"
							:aria-expanded="!!expanded[group.roomKey]"
							@click="toggle(group.roomKey)"
						>
							{{
								expanded[group.roomKey]
									? $t('manager.search.showLess')
									: $t('manager.search.showMore', {
											count: group.hits.length - 2,
										})
							}}
						</button>
					</div>
				</section>
			</template>
		</div>
		<div class="sprivacy">
			<Icon name="lock" /><span>{{ $t('manager.search.privacy') }}</span>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { distinctChats } from '../newSession';
	import { roomKey, type ChatMessage } from '../types';
	import { groupHits, type HitGroup } from '../searchGroups';
	import { sessionTitle } from '../sessionTitle';
	import Avatar from './Avatar.vue';
	import Icon from './Icon.vue';
	import {
		authorLabel,
		formatClock,
		formatDay,
		highlightParts,
		snippetAround,
	} from './viewHelpers';

	const PREVIEW_HITS = 2;

	export default defineComponent({
		name: 'ManagerSearchPanel',
		components: { Avatar, Icon },
		props: {
			query: { type: String, default: '' },
			scope: {
				type: String as PropType<'chat' | 'all' | 'manager'>,
				default: 'all',
			},
			chatLabel: { type: String, default: '' },
			canManager: { type: Boolean, default: false },
			hits: { type: Array as PropType<ChatMessage[]>, default: () => [] },
			roomTitles: {
				type: Object as PropType<Record<string, string>>,
				default: () => ({}),
			},
			roomAgents: {
				type: Object as PropType<Record<string, string | undefined>>,
				default: () => ({}),
			},
		},
		emits: ['update:query', 'update:scope', 'select', 'close'],
		data: () => ({
			pending: [
				'scopeMe',
				'scopeManagerAuthor',
				'scopeSessions',
				'scopeAttachment',
			],
			expanded: {} as Record<string, boolean>,
		}),
		computed: {
			chats(): number {
				return distinctChats(this.hits);
			},
			sections(): ReturnType<typeof groupHits> {
				return groupHits(this.hits, Date.now());
			},
		},
		methods: {
			formatClock,
			titleOf(hit: ChatMessage): string {
				const key = roomKey(hit.room);
				if (this.roomTitles[key]) return this.roomTitles[key];
				if (hit.room.kind === 'manager')
					return this.$t('manager.messages.manager');
				return sessionTitle(
					undefined,
					{ agent: this.roomAgents[key] },
					(k, params) => this.$t(k, params ?? {}),
				).text;
			},
			when(tsMs: number): string {
				return `${formatDay(tsMs, Date.now(), {
					today: this.$t('manager.search.today'),
					yesterday: this.$t('manager.search.yesterday'),
				})} ${formatClock(tsMs)}`;
			},
			visibleHits(group: HitGroup): ChatMessage[] {
				return this.expanded[group.roomKey]
					? group.hits
					: group.hits.slice(0, PREVIEW_HITS);
			},
			toggle(key: string): void {
				this.expanded = { ...this.expanded, [key]: !this.expanded[key] };
			},
			who(hit: ChatMessage): string {
				return authorLabel(
					hit.author,
					(k) => this.$t(k),
					hit.user_turn,
					hit.room.kind,
				);
			},
			parts(hit: ChatMessage) {
				return highlightParts(
					snippetAround(hit.body_md, this.query),
					this.query,
				);
			},
		},
	});
</script>
