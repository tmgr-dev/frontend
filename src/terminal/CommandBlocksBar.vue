<template>
	<section
		v-if="blocks.length > 0"
		class="tb-surface"
		aria-label="Command blocks"
		data-testid="warp-blocks-surface"
	>
		<div
			ref="listEl"
			class="tb-list"
			:class="{ 'has-selection': selectedIds.length > 0 }"
			role="list"
			@scroll="onListScroll"
			@click.self="$emit('focus-terminal')"
		>
			<div
				class="tb-spacer"
				aria-hidden="true"
				@click="$emit('focus-terminal')"
			></div>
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
					interactive: Boolean(block.interactive),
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
					<span
						class="tb-dot"
						:class="{
							running: block.status === 'running',
							ok: block.status === 'done' && block.exitCode === 0,
							fail:
								block.status === 'done' &&
								block.exitCode !== null &&
								block.exitCode !== 0,
						}"
						aria-hidden="true"
					></span>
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
					<span
						v-if="block.interactive"
						class="tb-chip tb-tui"
						title="Interactive full-screen TUI session"
					>
						TUI
					</span>
					<span v-if="block.status === 'running'" class="tb-chip tb-running">
						running
					</span>
					<button
						v-if="block.status === 'running'"
						type="button"
						class="tb-chip tb-pty-btn"
						title="Switch to interactive Classic PTY for stdin prompts or REPLs"
						data-testid="running-raw-pty"
						@click.stop="$emit('switch-raw-pty')"
					>
						Raw PTY
					</button>
					<span
						v-else-if="block.exitCode !== null && block.exitCode !== 0"
						class="tb-chip tb-fail"
						:title="`Exit code ${block.exitCode}`"
					>
						exit {{ block.exitCode }}
					</span>
					<span v-if="block.durationMs !== null" class="tb-dur">
						{{ formatDur(block.durationMs) }}
					</span>
				</div>

				<div
					v-if="block.status !== 'running'"
					class="tb-actions"
					data-testid="block-hover-actions"
					@click.stop
				>
					<button
						v-if="!block.interactive"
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
						v-if="!block.interactive && block.lineCount > 0"
						type="button"
						class="tb-act"
						@click="$emit('toggle-collapse', block.id)"
					>
						{{ block.collapsed ? `Expand (${block.lineCount}L)` : 'Collapse' }}
					</button>
				</div>

				<pre
					v-if="!block.interactive && block.output && !block.collapsed"
					class="tb-out"
					data-testid="block-output"
				><template v-if="block.outputLines && block.outputLines.length > 0"><template v-for="(line, li) in block.outputLines" :key="li"><span v-for="(span, si) in line.spans" :key="si" :class="spanClasses(span)" :style="spanStyle(span)">{{ span.text }}</span><template v-if="li < block.outputLines.length - 1">{{ '\n' }}</template></template></template><template v-else>{{ block.output }}</template></pre>
				<button
					v-else-if="!block.interactive && block.output && block.collapsed"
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
		onMounted,
		ref,
		watch,
		type PropType,
	} from 'vue';
	import {
		formatDuration,
		type CommandBlock,
		type SelectModifiers,
		type StyledSpan,
	} from './blocks';
	import { cwdTail } from './switcher';

	const BOTTOM_PIN_THRESHOLD_PX = 40;

	export default defineComponent({
		name: 'CommandBlocksBar',
		props: {
			blocks: {
				type: Array as PropType<CommandBlock[]>,
				required: true,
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
		},
		emits: {
			select: (_id: string, _mods: SelectModifiers) => true,
			'clear-selection': () => true,
			'copy-output': (_id: string) => true,
			'copy-command': (_id: string) => true,
			'copy-selected-outputs': () => true,
			'copy-selected-commands': () => true,
			rerun: (_id: string) => true,
			'ask-wrong': (_ids: string[]) => true,
			'send-chat': (_ids: string[]) => true,
			'toggle-collapse': (_id: string) => true,
			'focus-terminal': () => true,
			'switch-raw-pty': () => true,
		},
		setup(props, { emit }) {
			const listEl = ref<HTMLElement | null>(null);
			const selectedSet = computed(() => new Set(props.selectedIds));
			let pinnedToBottom = true;

			const scrollToBottom = () => {
				void nextTick(() => {
					const el = listEl.value;
					if (el) {
						el.scrollTop = el.scrollHeight;
					}
				});
			};

			const onListScroll = () => {
				const el = listEl.value;
				if (!el) return;
				const distanceFromBottom =
					el.scrollHeight - el.scrollTop - el.clientHeight;
				pinnedToBottom = distanceFromBottom <= BOTTOM_PIN_THRESHOLD_PX;
			};

			const onCardClick = (id: string, event: MouseEvent) => {
				const selectedText = window.getSelection?.()?.toString();
				if (selectedText && selectedText.length > 0) return;
				emit('select', id, {
					meta: event.metaKey,
					ctrl: event.ctrlKey,
					shift: event.shiftKey,
				});
			};

			const latestSignature = computed(() => {
				const last = props.blocks[props.blocks.length - 1];
				if (!last) return '';
				return `${last.id}:${last.status}:${last.output.length}:${last.collapsed}`;
			});

			onMounted(() => {
				scrollToBottom();
			});

			watch(
				() => props.activeBlockId,
				(id) => {
					if (!id) return;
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
				(nextLen, prevLen) => {
					if (props.activeBlockId) return;
					if (nextLen > prevLen || pinnedToBottom) {
						pinnedToBottom = true;
						scrollToBottom();
					}
				},
			);

			watch(latestSignature, () => {
				if (props.activeBlockId || !pinnedToBottom) return;
				scrollToBottom();
			});

			const spanClasses = (span: StyledSpan) => ({
				'tb-s-bold': Boolean(span.bold),
				'tb-s-dim': Boolean(span.dim),
				'tb-s-italic': Boolean(span.italic),
				'tb-s-under': Boolean(span.underline),
				'tb-s-strike': Boolean(span.strikethrough),
			});

			const spanStyle = (
				span: StyledSpan,
			): Record<string, string> | undefined => {
				if (!span.fg && !span.bg) return undefined;
				const style: Record<string, string> = {};
				if (span.fg) style.color = span.fg;
				if (span.bg) style.backgroundColor = span.bg;
				return style;
			};

			return {
				listEl,
				selectedSet,
				onListScroll,
				onCardClick,
				spanClasses,
				spanStyle,
				shortCwd: cwdTail,
				formatDur: formatDuration,
			};
		},
	});
</script>
