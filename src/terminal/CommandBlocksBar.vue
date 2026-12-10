<template>
	<section
		v-if="blocks.length > 0"
		class="tb-tray"
		:class="{ open: expanded }"
		aria-label="Command blocks"
		data-testid="command-blocks-tray"
	>
		<div class="tb-bar">
			<button
				type="button"
				class="tb-toggle"
				:aria-expanded="expanded"
				data-testid="blocks-toggle"
				@click="$emit('toggle-open')"
			>
				<span class="chev">{{ expanded ? '▾' : '▸' }}</span>
				<span>Blocks</span>
				<span class="cnt">{{ blocks.length }}</span>
			</button>
			<span class="tb-hint">{{ navHint }} navigate</span>
			<button
				v-if="expanded && selectedIds.length < blocks.length"
				type="button"
				class="tb-mini"
				@click="$emit('select-all')"
			>
				Select all
			</button>
			<button
				v-if="selectedIds.length > 0"
				type="button"
				class="tb-mini"
				@click="$emit('clear-selection')"
			>
				Clear ({{ selectedIds.length }})
			</button>
		</div>

		<div v-if="expanded" ref="listEl" class="tb-list" role="list">
			<article
				v-for="block in blocks"
				:key="block.id"
				:data-block-id="block.id"
				role="listitem"
				class="tb-card"
				:class="{
					running: block.status === 'running',
					ok: block.status === 'done' && block.exitCode === 0,
					fail:
						block.status === 'done' &&
						block.exitCode !== null &&
						block.exitCode !== 0,
					active: block.id === activeBlockId,
					selected: selectedSet.has(block.id),
				}"
				@click="onCardClick(block.id, $event)"
			>
				<div class="tb-head">
					<input
						type="checkbox"
						class="tb-check"
						:checked="selectedSet.has(block.id)"
						:aria-label="`Select command ${block.command}`"
						@click.stop="
							$emit('select', block.id, {
								meta: false,
								ctrl: false,
								shift: $event.shiftKey,
								checkbox: true,
							})
						"
					/>
					<code class="tb-cmd" :title="block.command">
						$ {{ block.command || '(command)' }}
					</code>
					<span
						v-if="block.cwdChanged && block.cwd"
						class="tb-chip tb-cwd"
						:title="block.cwd"
					>
						{{ shortCwd(block.cwd) }}
					</span>
					<span v-if="block.status === 'running'" class="tb-chip tb-running">
						running
					</span>
					<span
						v-else-if="block.exitCode === 0"
						class="tb-chip tb-ok"
						title="Exit code 0"
					>
						0
					</span>
					<span
						v-else-if="block.exitCode !== null"
						class="tb-chip tb-fail"
						:title="`Exit code ${block.exitCode}`"
					>
						exit {{ block.exitCode }}
					</span>
					<span v-if="block.durationMs !== null" class="tb-dur">
						{{ formatDur(block.durationMs) }}
					</span>
				</div>

				<div class="tb-actions" @click.stop>
					<button
						type="button"
						class="tb-act"
						title="Copy clean output (without prompt or command)"
						@click="$emit('copy-output', block.id)"
					>
						Copy output
					</button>
					<button
						type="button"
						class="tb-act"
						title="Copy command"
						@click="$emit('copy-command', block.id)"
					>
						Copy cmd
					</button>
					<button
						type="button"
						class="tb-act"
						:disabled="!atPrompt || !block.command"
						:title="
							atPrompt
								? 'Re-run command in this terminal'
								: 'Wait for shell prompt to re-run'
						"
						@click="$emit('rerun', block.id)"
					>
						Re-run
					</button>
					<button
						type="button"
						class="tb-act"
						:class="{
							'tb-act-ask-fail':
								block.exitCode !== null && block.exitCode !== 0,
						}"
						title="Ask an agent what went wrong and how to fix it"
						@click="$emit('ask-wrong', [block.id])"
					>
						Ask "What's wrong?"
					</button>
					<button
						type="button"
						class="tb-act"
						title="Send this block to Manager Chat"
						@click="$emit('send-chat', [block.id])"
					>
						Send to Manager Chat
					</button>
					<button
						v-if="block.lineCount > 0"
						type="button"
						class="tb-act"
						@click="$emit('toggle-collapse', block.id)"
					>
						{{ block.collapsed ? `Expand (${block.lineCount}L)` : 'Collapse' }}
					</button>
				</div>

				<pre
					v-if="block.output && !block.collapsed"
					class="tb-out"
					data-testid="block-output"
					>{{ block.output }}</pre>
				<button
					v-else-if="block.output && block.collapsed"
					type="button"
					class="tb-collapsed-hint"
					@click.stop="$emit('toggle-collapse', block.id)"
				>
					{{ block.lineCount }} lines hidden — click to expand
				</button>
			</article>
		</div>

		<div
			v-if="selectedIds.length > 0"
			class="tb-float"
			role="region"
			aria-label="Selected command blocks actions"
			data-testid="blocks-selection-bar"
		>
			<span class="tb-float-count">
				{{ selectedIds.length }}
				{{ selectedIds.length === 1 ? 'block' : 'blocks' }} selected
			</span>
			<button
				type="button"
				class="tb-float-btn primary"
				data-testid="selection-send-chat"
				@click="$emit('send-chat', selectedIds)"
			>
				Send to Manager Chat
			</button>
			<button
				type="button"
				class="tb-float-btn tb-float-ask"
				data-testid="selection-ask-wrong"
				@click="$emit('ask-wrong', selectedIds)"
			>
				Ask "What's wrong?"
			</button>
			<button
				type="button"
				class="tb-float-btn"
				@click="$emit('copy-selected-outputs')"
			>
				Copy outputs
			</button>
			<button
				type="button"
				class="tb-float-btn"
				@click="$emit('copy-selected-commands')"
			>
				Copy commands
			</button>
			<button
				type="button"
				class="tb-float-btn"
				@click="$emit('clear-selection')"
			>
				Clear
			</button>
		</div>
	</section>
</template>

<script lang="ts">
	import {
		computed,
		defineComponent,
		nextTick,
		ref,
		watch,
		type PropType,
	} from 'vue';
	import {
		formatDuration,
		type CommandBlock,
		type SelectModifiers,
	} from './blocks';
	import { cwdTail } from './switcher';

	export default defineComponent({
		name: 'CommandBlocksBar',
		props: {
			blocks: {
				type: Array as PropType<CommandBlock[]>,
				required: true,
			},
			expanded: {
				type: Boolean,
				default: true,
			},
			atPrompt: {
				type: Boolean,
				default: false,
			},
			activeBlockId: {
				type: String as PropType<string | null>,
				default: null,
			},
			selectedIds: {
				type: Array as PropType<string[]>,
				default: () => [],
			},
			navHint: {
				type: String,
				default: '⌘↑/↓',
			},
		},
		emits: {
			'toggle-open': () => true,
			select: (_id: string, _mods: SelectModifiers) => true,
			'select-all': () => true,
			'clear-selection': () => true,
			'copy-output': (_id: string) => true,
			'copy-command': (_id: string) => true,
			'copy-selected-outputs': () => true,
			'copy-selected-commands': () => true,
			rerun: (_id: string) => true,
			'ask-wrong': (_ids: string[]) => true,
			'send-chat': (_ids: string[]) => true,
			'toggle-collapse': (_id: string) => true,
		},
		setup(props, { emit }) {
			const listEl = ref<HTMLElement | null>(null);
			const selectedSet = computed(() => new Set(props.selectedIds));

			const onCardClick = (id: string, event: MouseEvent) => {
				emit('select', id, {
					meta: event.metaKey,
					ctrl: event.ctrlKey,
					shift: event.shiftKey,
				});
			};

			watch(
				() => props.activeBlockId,
				(id) => {
					if (!id || !props.expanded) return;
					void nextTick(() => {
						const el = listEl.value?.querySelector<HTMLElement>(
							`[data-block-id="${id}"]`,
						);
						el?.scrollIntoView({ block: 'nearest' });
					});
				},
			);

			watch(
				() => props.blocks.length,
				() => {
					if (!props.expanded || props.activeBlockId) return;
					void nextTick(() => {
						if (listEl.value) {
							listEl.value.scrollTop = listEl.value.scrollHeight;
						}
					});
				},
			);

			return {
				listEl,
				selectedSet,
				onCardClick,
				shortCwd: cwdTail,
				formatDur: formatDuration,
			};
		},
	});
</script>
