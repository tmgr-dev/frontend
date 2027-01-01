<template>
	<div class="ts" :class="{ 'ts-embedded': embedded }">
		<Teleport
			v-if="embedded && isActive && topbarLeftReady && caps?.shell"
			to="#shell-topbar-left"
		>
			<div
				data-tauri-drag-region
				data-testid="embedded-terminal-tabs"
				class="flex min-w-0 flex-1 items-center gap-1"
			>
				<div
					data-tauri-drag-region
					role="tablist"
					class="flex min-w-0 flex-1 [scrollbar-width:none] items-center gap-1 overflow-x-auto [&::-webkit-scrollbar]:hidden"
				>
					<div
						v-for="tab in tabs"
						:key="tab.id"
						:data-testid="`embedded-terminal-tab-${tab.id}`"
						class="inline-flex shrink-0 items-center rounded-lg border border-line text-[12px] transition-colors hover:bg-sidebar-accent"
						:class="
							tab.id === activeId
								? 'bg-sidebar-accent text-ink'
								: 'text-ink-muted'
						"
					>
						<button
							type="button"
							role="tab"
							:data-testid="`embedded-terminal-select-${tab.id}`"
							:aria-selected="tab.id === activeId ? 'true' : 'false'"
							class="inline-flex min-w-[72px] items-center gap-1.5 rounded-l-lg py-1 pr-1 pl-2.5 focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
							@click="selectTab(tab.id)"
						>
							<span
								class="h-2 w-2 shrink-0 rounded-full"
								:class="TOPBAR_DOT_CLASS[topbarDot(tab)]"
								:data-dot="topbarDot(tab)"
							/>
							<span class="max-w-[160px] truncate">{{ tabTitle(tab) }}</span>
						</button>
						<button
							type="button"
							:data-testid="`embedded-terminal-close-${tab.id}`"
							title="Close tab (shells keep running)"
							aria-label="Close tab (shells keep running)"
							class="rounded-r-lg px-1.5 py-1 text-ink-muted hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
							@click="closeTab(tab.id)"
						>
							×
						</button>
					</div>
				</div>
				<button
					type="button"
					data-testid="embedded-terminal-new"
					title="New terminal"
					aria-label="New terminal"
					class="shrink-0 rounded-lg border border-line px-2 py-1 text-[12px] text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
					@click="openDialog()"
				>
					+
				</button>
			</div>
		</Teleport>

		<Teleport
			v-if="embedded && isActive && topbarRightReady"
			to="#shell-topbar-right"
		>
			<div class="flex shrink-0 items-center gap-1">
				<span
					v-if="voice !== 'idle'"
					data-testid="voice-state"
					class="shrink-0 text-[12px] text-ink-muted"
					>{{ voice === 'recording' ? 'Listening…' : 'Transcribing…' }}</span
				>
				<template v-if="caps?.shell">
					<button
						type="button"
						data-testid="warp-input-toggle"
						:aria-pressed="warpInput ? 'true' : 'false'"
						:title="`Pinned Command Blocks editor at prompt (${modKey}⇧I to toggle Classic PTY)`"
						class="shrink-0 rounded-lg border border-line px-2 py-1 text-[12px] transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden max-lg:hidden"
						:class="warpInput ? 'bg-sidebar-accent text-ink' : 'text-ink-muted'"
						@click="toggleWarpInput"
					>
						Blocks
					</button>
					<button
						type="button"
						data-testid="autocomplete-toggle"
						:aria-pressed="autocomplete ? 'true' : 'false'"
						title="Show command predictions while typing; press Tab or Right Arrow to accept"
						aria-label="Show command predictions while typing; press Tab or Right Arrow to accept"
						class="shrink-0 rounded-lg border border-line p-1.5 transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
						:class="
							autocomplete ? 'bg-sidebar-accent text-ink' : 'text-ink-muted'
						"
						@click="toggleAutocomplete"
					>
						<TextCursorInput class="h-3.5 w-3.5" aria-hidden="true" />
					</button>
					<button
						type="button"
						data-testid="predictions-settings-toggle"
						:aria-expanded="predSettingsOpen ? 'true' : 'false'"
						title="Configure terminal predictions, LLM provider, and # / Cmd+K AI"
						class="shrink-0 rounded-lg border border-line px-2 py-1 text-[12px] transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
						:class="
							predSettingsOpen ? 'bg-sidebar-accent text-ink' : 'text-ink-muted'
						"
						@click="togglePredSettings"
					>
						AI
					</button>
					<button
						type="button"
						data-testid="polish-toggle"
						:aria-pressed="polish ? 'true' : 'false'"
						:disabled="!llmReady"
						:title="
							llmReady
								? 'Polish dictated text with the voice LLM'
								: 'Set up an LLM in Manager settings to polish dictation'
						"
						:aria-label="
							llmReady
								? 'Polish dictated text with the voice LLM'
								: 'Set up an LLM in Manager settings to polish dictation'
						"
						class="shrink-0 rounded-lg border border-line p-1.5 transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden disabled:opacity-50"
						:class="polish ? 'bg-sidebar-accent text-ink' : 'text-ink-muted'"
						@click="togglePolish"
					>
						<Sparkles class="h-3.5 w-3.5" aria-hidden="true" />
					</button>
				</template>
				<button
					type="button"
					data-testid="embedded-screen-pop-out"
					class="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-line-strong bg-transparent px-2.5 py-1 text-[12px] text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden disabled:opacity-50"
					:disabled="popping"
					:title="$t('desktop.rail.popOut')"
					:aria-label="$t('desktop.rail.popOut')"
					@click="popOut"
				>
					<ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
					<span class="max-lg:hidden">{{ $t('desktop.rail.popOut') }}</span>
				</button>
			</div>
		</Teleport>

		<div v-if="caps && !caps.shell" class="ts-empty" data-testid="terminal-off">
			<b>Terminal is not available</b>
			<span>{{
				caps.reason || 'The tmgr runner does not support terminals'
			}}</span>
		</div>
		<div v-else-if="!caps" class="ts-empty">
			<span>{{ capsError || 'Connecting to the runner…' }}</span>
		</div>
		<template v-else>
			<div v-if="!embedded" class="ts-tabs" role="tablist">
				<div
					v-for="tab in tabs"
					:key="tab.id"
					class="ts-tab"
					:class="{ on: tab.id === activeId }"
					role="tab"
					@click="selectTab(tab.id)"
				>
					<span class="dot" :class="`dot-${tabStatus(tab)}`"></span>
					<span class="ts-tab-name">{{ tabTitle(tab) }}</span>
					<button
						type="button"
						class="ts-x"
						title="Close tab (shells keep running)"
						@click.stop="closeTab(tab.id)"
					>
						×
					</button>
				</div>
				<button
					type="button"
					class="ts-ib"
					title="New terminal"
					@click="openDialog()"
				>
					+
				</button>
				<span v-if="voice !== 'idle'" class="ts-mic" data-testid="voice-state">
					{{ voice === 'recording' ? 'Listening…' : 'Transcribing…' }}
				</span>
				<button
					type="button"
					class="ts-ib ts-polish ts-ac"
					:class="{ on: warpInput }"
					:aria-pressed="warpInput"
					:title="`Pinned Command Blocks editor at prompt (${modKey}⇧I to toggle Classic PTY)`"
					data-testid="warp-input-toggle"
					@click="toggleWarpInput"
				>
					Blocks Mode
				</button>
				<button
					type="button"
					class="ts-ib ts-polish ts-ac"
					:class="{ on: autocomplete }"
					:aria-pressed="autocomplete"
					title="Show command predictions while typing; press Tab or Right Arrow to accept"
					data-testid="autocomplete-toggle"
					@click="toggleAutocomplete"
				>
					Autocomplete
				</button>
				<button
					type="button"
					class="ts-ib ts-polish ts-ai-cfg"
					:class="{ on: predSettingsOpen }"
					:aria-expanded="predSettingsOpen"
					title="Configure terminal predictions, LLM provider, and # / Cmd+K AI"
					data-testid="predictions-settings-toggle"
					@click="togglePredSettings"
				>
					AI
				</button>
				<button
					type="button"
					class="ts-ib ts-polish"
					:class="{ on: polish }"
					:aria-pressed="polish"
					:disabled="!llmReady"
					:title="
						llmReady
							? 'Polish dictated text with the voice LLM'
							: 'Set up an LLM in Manager settings to polish dictation'
					"
					@click="togglePolish"
				>
					Polish
				</button>
				<DockBackButton screen="terminal" class="ts-dock" />
			</div>
			<div class="ts-body">
				<nav class="ts-list" aria-label="Terminal sessions">
					<div
						v-for="g in groups"
						:key="g.machine.id"
						class="mach"
						:class="{ cl: collapsed[g.machine.id] }"
						:data-testid="`machine-${g.machine.id}`"
					>
						<div
							class="mh"
							@click="collapsed[g.machine.id] = !collapsed[g.machine.id]"
						>
							<span class="chev">▾</span>
							<span class="mname">{{ g.machine.name }}</span>
							<span class="cnt">{{ g.sessions.length }}</span>
							<button
								type="button"
								class="gplus"
								:disabled="!g.machine.enabled"
								:title="g.plusTitle"
								@click.stop="openDialog({ machine: g.machine.id })"
							>
								+
							</button>
						</div>
						<div
							v-if="g.hint || g.command"
							class="ts-none ts-hint"
							data-testid="machine-hint"
						>
							<span v-if="g.hint" class="ts-hint-text">{{ g.hint }}</span>
							<div v-if="g.command" class="ts-hint-cmd">
								<code class="ts-hint-code">{{ g.command }}</code>
								<button
									type="button"
									class="ts-hint-copy"
									data-testid="copy-machine-command"
									:title="`Copy: ${g.command}`"
									@click.stop="copyMachineCommand(g.machine.id, g.command)"
								>
									{{ copiedMachineId === g.machine.id ? 'Copied' : 'Copy' }}
								</button>
							</div>
						</div>
						<template v-if="!collapsed[g.machine.id]">
							<div
								v-if="g.sessions.length === 0 && g.machine.enabled"
								class="ts-none"
							>
								No terminals yet
							</div>
							<div
								v-for="s in g.sessions"
								:key="s.id"
								class="sess"
								:class="{
									on: s.id === focusedSession,
									vis: visibleSessions.includes(s.id),
								}"
								@click="openSession(s.id)"
							>
								<span class="dot" :class="`dot-${sessionDot(s)}`"></span>
								<span class="sess-name">{{ s.name }}</span>
								<span class="sess-cwd">{{ cwdTail(s.cwd) }}</span>
								<button
									type="button"
									class="ts-x"
									title="Kill terminal"
									@click.stop="confirmKill = s"
								>
									×
								</button>
							</div>
						</template>
					</div>
				</nav>
				<div
					v-if="embedded"
					class="ts-resize"
					role="separator"
					aria-orientation="vertical"
					aria-label="Resize sidebar"
					data-testid="terminal-sidebar-resize"
					@pointerdown="startShellSidebarResize"
					@dblclick="resetShellSidebarWidth"
				/>
				<div class="ts-term" :class="{ multi: isMulti }">
					<LayoutView
						v-if="activeTab"
						:key="activeTab.id"
						:node="activeTab.layout.root"
						:focus-id="activeTab.layout.focus"
						:multi="isMulti"
						@focus="onFocus"
						@close="closePane"
						@ended="onSessionEnded"
						@program="onProgram"
					/>
					<div v-else class="ts-empty">
						<span>No terminal open.</span>
						<button type="button" class="primary" @click="openDialog()">
							New terminal
						</button>
					</div>
				</div>
			</div>
		</template>

		<div v-if="flash" class="ts-flash" role="alert">{{ flash }}</div>

		<div v-if="dialog" class="modal" @mousedown.self="dialog = null">
			<div class="dlg" role="dialog" aria-modal="true" aria-labelledby="ts-new">
				<h3 id="ts-new">New terminal</h3>
				<label for="ts-machine">Machine</label>
				<select id="ts-machine" v-model="dialog.machine">
					<option
						v-for="m in machines"
						:key="m.id"
						:value="m.id"
						:disabled="!m.enabled"
						:title="m.reason"
					>
						{{ m.enabled ? m.name : `${m.name} (${m.reason})` }}
					</option>
				</select>
				<label for="ts-cwd">Folder</label>
				<input
					id="ts-cwd"
					ref="cwdInput"
					v-model="dialog.cwd"
					:placeholder="
						dialogRemote ? `Absolute path on ${dialogRemote.name}` : ''
					"
					@keydown.enter="submitDialog"
				/>
				<template v-if="dialogRemote">
					<label for="ts-pin">PIN of {{ dialogRemote.name }}</label>
					<input
						id="ts-pin"
						v-model="dialog.pin"
						type="password"
						autocomplete="off"
						required
						@keydown.enter="submitDialog"
					/>
				</template>
				<label for="ts-cmd">Run on start (optional)</label>
				<input
					id="ts-cmd"
					v-model="dialog.command"
					placeholder="e.g. tmgr attach"
					@keydown.enter="submitDialog"
				/>
				<div v-if="dialogRemote" class="hint">
					The shell runs on {{ dialogRemote.name }} and keeps running when you
					close this window.
				</div>
				<div v-else class="hint">
					The shell runs inside the runner, so it keeps running when you close
					this window.
				</div>
				<div v-if="dialog.error" class="err" role="alert">
					{{ dialog.error }}
				</div>
				<div class="row">
					<button type="button" class="ghost" @click="dialog = null">
						Cancel
					</button>
					<button
						type="button"
						class="primary"
						:disabled="dialog.busy"
						@click="submitDialog"
					>
						Open
					</button>
				</div>
			</div>
		</div>

		<div v-if="confirmKill" class="modal" @mousedown.self="confirmKill = null">
			<div class="dlg" role="alertdialog" aria-modal="true">
				<h3>Kill terminal?</h3>
				<p class="hint">
					"{{ confirmKill.name }}" and everything running in it will be stopped.
				</p>
				<div class="row">
					<button type="button" class="ghost" @click="confirmKill = null">
						Cancel
					</button>
					<button type="button" class="danger" @click="killConfirmed">
						Kill
					</button>
				</div>
			</div>
		</div>

		<div
			v-if="predSettingsOpen"
			class="modal"
			data-testid="predictions-settings-modal"
			@mousedown.self="predSettingsOpen = false"
		>
			<div class="dlg ts-pred-dlg" role="dialog" aria-modal="true">
				<h3>Terminal Predictions &amp; AI</h3>
				<div class="ts-pred-row">
					<label class="ts-pred-check">
						<input
							type="checkbox"
							:checked="warpInput"
							@change="toggleWarpInput"
						/>
						<span
							>Pinned Command Blocks editor (with automatic raw-PTY
							fallback)</span
						>
					</label>
					<div class="hint">
						Modern multi-line editing at shell prompts. Automatically switches
						to raw PTY for TUIs, password prompts, SSH, and interactive
						programs. Press {{ modKey }}⇧I anytime to toggle.
					</div>
				</div>
				<div class="ts-pred-row">
					<label class="ts-pred-check">
						<input
							type="checkbox"
							:checked="autocomplete"
							@change="toggleAutocomplete"
						/>
						<span>Offline CLI specs &amp; autocomplete popup (0–5 ms)</span>
					</label>
					<div class="hint">
						Instant completions for git, docker, kubectl, gh, npm, pnpm, yarn,
						cargo, tmgr, ssh, systemctl, brew, and shell history.
					</div>
				</div>
				<div class="ts-pred-row">
					<div class="ts-pred-label">Pause LLM Predictions (300 ms)</div>
					<div class="ts-pred-status">
						<span
							class="ts-pred-dot"
							:class="{ ok: llmSummary?.configured }"
						></span>
						<span>{{ llmSummary?.label || 'Checking…' }}</span>
					</div>
					<div class="hint">
						{{
							llmSummary?.detail ||
							'Configure built-in llama-server, Ollama, LM Studio, or an OpenAI-compatible API in Manager → Voice & LLM settings.'
						}}
					</div>
				</div>
				<div class="ts-pred-row">
					<label for="ts-ai-backend" class="ts-pred-label">
						Explicit # / {{ modKey }}K Command Generation
					</label>
					<select
						id="ts-ai-backend"
						v-model="aiBackend"
						@change="onAiBackendChange"
					>
						<option value="auto">Auto (LLM → Claude haiku → Codex)</option>
						<option value="llm">Local / OpenAI-compatible LLM only</option>
						<option value="claude">Claude CLI (claude -p --model haiku)</option>
						<option value="codex">Codex CLI (codex exec)</option>
					</select>
					<div class="hint">
						CLI fallback runs only on explicit # ... + Enter or {{ modKey }}K,
						never on keystrokes. Generated commands are inserted for review.
					</div>
				</div>
				<div class="ts-pred-keys">
					<span><kbd>Tab</kbd> accept popup</span>
					<span><kbd>Ctrl+R</kbd> fuzzy history</span>
					<span
						><kbd>{{ modKey }}K</kbd> AI command</span
					>
					<span
						><kbd>{{ modKey }}⇧I</kbd> Blocks / Classic PTY</span
					>
					<span
						><kbd>{{ modKey }}⇧K</kbd> switch terminal</span
					>
				</div>
				<div class="row">
					<button
						type="button"
						class="primary"
						@click="predSettingsOpen = false"
					>
						Done
					</button>
				</div>
			</div>
		</div>

		<div v-if="switcher" class="modal top" @mousedown.self="switcher = null">
			<div class="dlg qs" role="dialog" aria-modal="true">
				<input
					ref="switcherInput"
					v-model="switcher.query"
					placeholder="Switch to a terminal or open a new one"
					@keydown="onSwitcherKey"
				/>
				<div class="qs-list">
					<div
						v-for="(item, i) in switcherItems"
						:key="`${item.kind}:${item.id}`"
						class="qs-item"
						:class="{ on: i === switcher.index }"
						@mousemove="switcher.index = i"
						@click="pick(item)"
					>
						<span class="qs-label">{{ item.label }}</span>
						<span v-if="item.detail" class="qs-detail">{{ item.detail }}</span>
					</div>
					<div v-if="switcherItems.length === 0" class="ts-none">
						No matches
					</div>
				</div>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import DockBackButton from '@/components/desktop/DockBackButton.vue';
	import { terminalTitle } from '@/components/desktop/rail/activeScreen';
	import { parseActiveScreen } from '@/components/desktop/rail/railState';
	import {
		resetShellSidebarWidth,
		startShellSidebarResize,
	} from '@/components/desktop/sidebarWidth';
	import { isPttRelease, matchesPttHotkey } from '@/manager/stt/pttHotkey';
	import { desktopPlatform, isDesktopApp, isMacLike } from '@/utils/desktop';
	import { isEmbedded } from '@/utils/embedded';
	import { listen } from '@tauri-apps/api/event';
	import { ExternalLink, Sparkles, TextCursorInput } from 'lucide-vue-next';
	import {
		computed,
		defineComponent,
		nextTick,
		onBeforeUnmount,
		onMounted,
		ref,
		watch,
	} from 'vue';
	import {
		loadAiBackend,
		loadLlmProviderSummary,
		saveAiBackend,
		type AiBackend,
		type LlmProviderSummary,
	} from './aiSettings';
	import {
		shellCaps,
		shellCreate,
		shellKill,
		shellList,
		shellMachines,
	} from './api';
	import { loadAutocompleteFlag, saveAutocompleteFlag } from './autocomplete';
	import {
		createDictation,
		loadPolishFlag,
		savePolishFlag,
		type DictationState,
	} from './dictation';
	import {
		closeLeaf,
		focusedLeaf,
		focusLeaf,
		leaves,
		removeSession,
		setSession,
		splitFocused,
		type Layout,
		type SplitDir,
	} from './layout';
	import LayoutView from './LayoutView.vue';
	import {
		createListGuard,
		groupMachines,
		isAlreadyGoneError,
		isLiveShell,
		loadMachines,
		LOCAL_MACHINE,
		remoteMachine,
		submitNewTerminal,
	} from './machines';
	import {
		clearTerminalInPane,
		focusPane,
		openAiCommandInPane,
		pasteIntoPane,
	} from './paneRegistry';
	import { sessionDot, tabDot } from './status';
	import {
		buildItems,
		cwdTail,
		filterItems,
		type SwitcherItem,
	} from './switcher';
	import {
		emptyTabs,
		loadTabs,
		newTab,
		saveTabs,
		type Tab,
		type TabsState,
	} from './tabsStore';
	import { createTitleSync, sendTerminalTitle } from './titleSync';
	import type {
		ProgramRecord,
		ShellCaps,
		ShellMachine,
		ShellSession,
	} from './types';
	import {
		isWarpClearKey,
		loadWarpInputFlag,
		saveWarpInputFlag,
		subscribeWarpInputFlag,
	} from './warpInput';

	const POLL_MS = 3000;
	const FLASH_MS = 6000;
	const DEFAULT_SIZE = { cols: 80, rows: 24 };
	const TOPBAR_DOT_CLASS: Record<
		'running' | 'waiting' | 'done' | 'error' | 'exited',
		string
	> = {
		running: 'bg-blue-500 motion-safe:animate-pulse',
		waiting: 'bg-amber-500',
		done: 'bg-emerald-500',
		error: 'bg-red-500',
		exited: 'bg-slate-400',
	};

	interface DialogState {
		machine: string;
		cwd: string;
		command: string;
		pin: string;
		error: string | null;
		busy: boolean;
	}

	export default defineComponent({
		name: 'TerminalScreen',
		components: {
			DockBackButton,
			ExternalLink,
			LayoutView,
			Sparkles,
			TextCursorInput,
		},
		props: {
			embedded: { type: Boolean, default: false },
			active: { type: Boolean, default: true },
		},
		setup(props) {
			const mac = isMacLike(desktopPlatform());
			const caps = ref<ShellCaps | null>(null);
			const capsError = ref<string | null>(null);
			const sessions = ref<ShellSession[]>([]);
			const tabState = ref<TabsState>(emptyTabs());
			const machines = ref<ShellMachine[]>([LOCAL_MACHINE]);
			const collapsed = ref<Record<string, boolean>>({});
			const listGuard = createListGuard();
			let machinesFlight: Promise<void> | null = null;
			const flash = ref<string | null>(null);
			const copiedMachineId = ref<string | null>(null);
			const dialog = ref<DialogState | null>(null);
			const confirmKill = ref<ShellSession | null>(null);
			const switcher = ref<{ query: string; index: number } | null>(null);
			const cwdInput = ref<HTMLInputElement | null>(null);
			const switcherInput = ref<HTMLInputElement | null>(null);
			const voice = ref<DictationState>('idle');
			const polish = ref(loadPolishFlag());
			const autocomplete = ref(loadAutocompleteFlag());
			const warpInput = ref(loadWarpInputFlag());
			const llmReady = ref(false);
			let restored = false;
			let flashTimer: ReturnType<typeof setTimeout> | null = null;
			let copiedTimer: ReturnType<typeof setTimeout> | null = null;
			let pollTimer: ReturnType<typeof setInterval> | null = null;
			let disposed = false;

			const tabs = computed(() => tabState.value.tabs);
			const activeId = computed({
				get: () => tabState.value.active,
				set: (id: string | null) => {
					tabState.value = { ...tabState.value, active: id };
				},
			});
			const activeTab = computed(
				() => tabs.value.find((t) => t.id === activeId.value) ?? null,
			);
			const byId = computed(
				() => new Map(sessions.value.map((s) => [s.id, s])),
			);
			const isMulti = computed(
				() =>
					!!activeTab.value && leaves(activeTab.value.layout.root).length > 1,
			);
			const visibleSessions = computed(() =>
				activeTab.value
					? leaves(activeTab.value.layout.root).flatMap((l) =>
							l.session ? [l.session] : [],
						)
					: [],
			);
			const focusedSession = computed(() =>
				activeTab.value ? focusedLeaf(activeTab.value.layout).session : null,
			);
			const groups = computed(() =>
				groupMachines(machines.value, sessions.value),
			);
			const dialogRemote = computed(() => {
				const m = machines.value.find((x) => x.id === dialog.value?.machine);
				return m && !m.local ? m : null;
			});
			const switcherItems = computed<SwitcherItem[]>(() =>
				switcher.value
					? filterItems(
							buildItems(sessions.value, machines.value),
							switcher.value.query,
						)
					: [],
			);

			const say = (text: string) => {
				flash.value = text;
				if (flashTimer) clearTimeout(flashTimer);
				flashTimer = setTimeout(() => (flash.value = null), FLASH_MS);
			};

			const tabSessions = (tab: Tab): ShellSession[] =>
				leaves(tab.layout.root).flatMap((l) => {
					const s = l.session ? byId.value.get(l.session) : undefined;
					return s ? [s] : [];
				});
			const tabStatus = (tab: Tab) => tabDot(tabSessions(tab));
			const tabTitle = (tab: Tab): string => {
				const id = focusedLeaf(tab.layout).session;
				return (id && byId.value.get(id)?.name) || 'Terminal';
			};

			const embedded = computed(() => props.embedded || isEmbedded());
			const isActive = computed(() => !props.embedded || props.active);
			const topbarLeftReady = ref(false);
			const topbarRightReady = ref(false);
			const popping = ref(false);

			const popOut = async () => {
				if (popping.value) return;
				popping.value = true;
				try {
					const { invoke } = await import('@tauri-apps/api/core');
					await invoke('screen_pop_out', { screen: 'terminal' });
				} catch (error) {
					console.error('Could not pop out terminal', error);
				} finally {
					popping.value = false;
				}
			};

			const topbarDot = (
				tab: Tab,
			): 'running' | 'waiting' | 'done' | 'error' | 'exited' => {
				const dot = tabStatus(tab);
				return dot === 'none' ? 'exited' : dot;
			};

			const titleSync = createTitleSync(sendTerminalTitle);
			if (isDesktopApp()) {
				watch(
					() => {
						const tab = activeTab.value;
						const id = tab ? focusedLeaf(tab.layout).session : null;
						return (id && byId.value.get(id)?.name) || '';
					},
					(name) => {
						if (props.embedded) {
							terminalTitle.value = name;
						} else {
							titleSync.push(name);
						}
					},
					{ immediate: true },
				);
			}

			const updateLayout = (
				tabId: string,
				fn: (l: Layout) => Layout | null,
			) => {
				const next: Tab[] = [];
				for (const tab of tabState.value.tabs) {
					if (tab.id !== tabId) {
						next.push(tab);
						continue;
					}
					const layout = fn(tab.layout);
					if (layout) next.push({ ...tab, layout });
				}
				const active = next.some((t) => t.id === tabState.value.active)
					? tabState.value.active
					: (next[Math.max(0, Math.min(next.length - 1, indexOfActive()))]
							?.id ?? null);
				tabState.value = { ...tabState.value, tabs: next, active };
			};
			const indexOfActive = () =>
				tabState.value.tabs.findIndex((t) => t.id === tabState.value.active);

			const listMachine = async (m: ShellMachine, force = false) => {
				const token = listGuard.begin(m.id, !m.local && !force);
				if (token === null) return false;
				try {
					const list = await shellList(m.local ? undefined : m.id);
					if (
						disposed ||
						!listGuard.isLatest(m.id, token) ||
						!machines.value.some((x) => x.id === m.id)
					) {
						return false;
					}
					sessions.value = [
						...sessions.value.filter((s) => (s.machine ?? 'local') !== m.id),
						...list.filter(isLiveShell).map((s) => ({ ...s, machine: m.id })),
					];
					return true;
				} catch (error) {
					if (m.local && !disposed && listGuard.isLatest(m.id, token)) {
						say(String(error));
					}
					return false;
				} finally {
					listGuard.end(m.id);
				}
			};

			const refresh = async (remotes = true) => {
				const targets = machines.value.filter(
					(m) => m.local || (remotes && m.enabled),
				);
				await Promise.all(targets.map((m) => listMachine(m)));
			};

			const refreshMachines = () => {
				machinesFlight ??= (async () => {
					const list = await loadMachines(shellMachines);
					if (disposed) return;
					machines.value = list;
					sessions.value = sessions.value.filter((s) =>
						list.some((m) => m.id === (s.machine ?? 'local')),
					);
				})().finally(() => {
					machinesFlight = null;
				});
				return machinesFlight;
			};

			const openDialog = (init: Partial<DialogState> = {}) => {
				void refreshMachines();
				const machine = init.machine ?? 'local';
				dialog.value = {
					machine,
					cwd: machine === 'local' ? '~' : '',
					command: '',
					pin: '',
					error: null,
					busy: false,
					...init,
				};
				void nextTick(() => cwdInput.value?.focus());
			};

			const openSession = (id: string) => {
				const tab = activeTab.value;
				const machine = remoteMachine(byId.value.get(id)?.machine);
				if (!tab) {
					tabState.value = newTab(tabState.value, id, machine);
					void nextTick(focusActivePane);
					return;
				}
				const shown = leaves(tab.layout.root).find((l) => l.session === id);
				updateLayout(tab.id, (layout) =>
					shown
						? focusLeaf(layout, shown.id)
						: setSession(layout, layout.focus, id, machine),
				);
				void nextTick(focusActivePane);
			};

			const submitDialog = async () => {
				const d = dialog.value;
				if (!d) return;
				const created = await submitNewTerminal(
					d,
					machines.value,
					DEFAULT_SIZE,
					shellCreate,
				);
				if (!created) return;
				sessions.value = [
					...sessions.value.filter((s) => s.id !== created.id),
					created,
				];
				dialog.value = null;
				tabState.value = newTab(
					tabState.value,
					created.id,
					remoteMachine(created.machine),
				);
				void nextTick(focusActivePane);
				void refresh();
			};

			const split = async (dir: SplitDir) => {
				const tab = activeTab.value;
				if (!tab) return;
				const from = byId.value.get(focusedLeaf(tab.layout).session ?? '');
				if (remoteMachine(from?.machine)) {
					say(
						'Use + to open another terminal on a remote machine (a PIN is needed).',
					);
					return;
				}
				const layout = splitFocused(tab.layout, dir);
				if (layout === tab.layout) return;
				const leafId = layout.focus;
				updateLayout(tab.id, () => layout);
				try {
					const created = await shellCreate({
						cwd: from?.cwd ?? '~',
						...DEFAULT_SIZE,
					});
					sessions.value = [
						...sessions.value,
						{ ...created, machine: 'local' },
					];
					updateLayout(tab.id, (l) => setSession(l, leafId, created.id));
					void nextTick(focusActivePane);
					void refresh();
				} catch (error) {
					updateLayout(tab.id, (l) => closeLeaf(l, leafId));
					say(String(error));
				}
			};

			const closePane = (leafId: string) => {
				const tab = activeTab.value;
				if (tab) updateLayout(tab.id, (l) => closeLeaf(l, leafId));
			};
			const closeTab = (id: string) => updateLayout(id, () => null);
			const selectTab = (id: string) => {
				activeId.value = id;
				void nextTick(focusActivePane);
			};
			const onFocus = (leafId: string) => {
				const tab = activeTab.value;
				if (tab && tab.layout.focus !== leafId) {
					updateLayout(tab.id, (l) => focusLeaf(l, leafId));
				}
			};
			const onProgram = (id: string, records: ProgramRecord[]) => {
				sessions.value = sessions.value.map((s) =>
					s.id === id ? { ...s, program: records } : s,
				);
			};

			const onSessionEnded = async (sessionId: string) => {
				const machineId = byId.value.get(sessionId)?.machine ?? 'local';
				const machine = machines.value.find((m) => m.id === machineId);
				if (machine && (machine.local || machine.enabled)) {
					await listMachine(machine, true);
				} else {
					await refresh();
				}
				if (disposed || byId.value.has(sessionId)) return;
				for (const tab of [...tabState.value.tabs]) {
					updateLayout(tab.id, (l) => removeSession(l, sessionId));
				}
				void nextTick(focusActivePane);
			};

			const killConfirmed = async () => {
				const target = confirmKill.value;
				confirmKill.value = null;
				if (!target) return;
				try {
					await shellKill(remoteMachine(target.machine), target.id);
					sessions.value = sessions.value.filter((s) => s.id !== target.id);
				} catch (error) {
					if (isAlreadyGoneError(error)) {
						sessions.value = sessions.value.filter((s) => s.id !== target.id);
					} else {
						say(String(error));
					}
				}
				for (const tab of [...tabState.value.tabs]) {
					updateLayout(tab.id, (l) => removeSession(l, target.id));
				}
				void nextTick(focusActivePane);
				await refresh();
			};

			const pick = (item: SwitcherItem) => {
				switcher.value = null;
				if (item.kind === 'session') openSession(item.id);
				else openDialog({ machine: item.id });
			};
			const openSwitcher = () => {
				switcher.value = { query: '', index: 0 };
				void nextTick(() => switcherInput.value?.focus());
			};
			const onSwitcherKey = (event: KeyboardEvent) => {
				const s = switcher.value;
				if (!s) return;
				const count = switcherItems.value.length;
				if (event.key === 'Escape') {
					switcher.value = null;
				} else if (event.key === 'ArrowDown' && count) {
					s.index = (s.index + 1) % count;
				} else if (event.key === 'ArrowUp' && count) {
					s.index = (s.index - 1 + count) % count;
				} else if (event.key === 'Enter') {
					const item = switcherItems.value[s.index];
					if (item) pick(item);
				} else {
					if (event.key.length === 1 || event.key === 'Backspace') s.index = 0;
					return;
				}
				event.preventDefault();
				event.stopPropagation();
			};

			const isMod = (event: KeyboardEvent) =>
				mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && event.altKey;

			const dictation = createDictation({
				paste: pasteIntoPane,
				polishEnabled: () => polish.value,
				onSettings: () => (llmReady.value = dictation.llmReady()),
				onState: (state) => (voice.value = state),
				onError: (message) => say(message),
			});

			const toggleAutocomplete = () => {
				autocomplete.value = !autocomplete.value;
				saveAutocompleteFlag(autocomplete.value);
			};

			const toggleWarpInput = () => {
				warpInput.value = !warpInput.value;
				saveWarpInputFlag(warpInput.value);
			};

			const predSettingsOpen = ref(false);
			const aiBackend = ref<AiBackend>(loadAiBackend());
			const llmSummary = ref<LlmProviderSummary | null>(null);

			const togglePredSettings = () => {
				predSettingsOpen.value = !predSettingsOpen.value;
				if (predSettingsOpen.value) {
					aiBackend.value = loadAiBackend();
					void loadLlmProviderSummary().then((summary) => {
						llmSummary.value = summary;
					});
				}
			};

			const onAiBackendChange = () => {
				saveAiBackend(aiBackend.value);
			};

			const togglePolish = () => {
				polish.value = !polish.value;
				savePolishFlag(polish.value);
			};

			const onVoiceKey = (event: KeyboardEvent) => {
				if (!isActive.value) return;
				const overlay = dialog.value || confirmKill.value || switcher.value;
				if (
					event.isComposing ||
					!caps.value?.shell ||
					overlay ||
					!matchesPttHotkey(dictation.hotkey(), event)
				) {
					return;
				}
				event.preventDefault();
				event.stopPropagation();
				const tab = activeTab.value;
				const leaf = tab ? focusedLeaf(tab.layout) : null;
				if (event.repeat || !leaf?.session) return;
				void dictation.start(leaf.id);
			};

			const onVoiceKeyUp = (event: KeyboardEvent) => {
				if (!isActive.value) return;
				if (dictation.isHeld() && isPttRelease(dictation.heldHotkey(), event)) {
					dictation.end();
				}
			};

			const endVoice = () => dictation.end();
			const refreshVoice = () => {
				if (isActive.value) void dictation.load();
			};
			const focusActivePane = () => {
				if (!isActive.value) return;
				const tab = activeTab.value;
				if (dialog.value || confirmKill.value || switcher.value) return;
				if (tab) focusPane(focusedLeaf(tab.layout).id);
			};
			const onFocusWindow = () => {
				if (!isActive.value) return;
				void refreshMachines().then(() => refresh());
				focusActivePane();
			};
			const onVisible = () => {
				if (isActive.value && document.visibilityState === 'visible')
					focusActivePane();
			};
			let unlistenActive: (() => void) | null = null;
			let unsubscribeWarpFlag: (() => void) | null = null;

			const onVoiceHidden = () => {
				if (document.hidden) dictation.end();
			};

			const onKey = (event: KeyboardEvent) => {
				if (!isActive.value) return;
				if (
					event.key === 'Escape' &&
					(dialog.value || confirmKill.value || predSettingsOpen.value)
				) {
					dialog.value = null;
					confirmKill.value = null;
					predSettingsOpen.value = false;
					event.stopPropagation();
					return;
				}
				const overlay =
					dialog.value ||
					confirmKill.value ||
					switcher.value ||
					predSettingsOpen.value;
				if (!caps.value?.shell || overlay) return;
				if (isWarpClearKey(event, mac)) {
					const tab = activeTab.value;
					if (tab && clearTerminalInPane(tab.layout.focus)) {
						event.preventDefault();
						event.stopPropagation();
						return;
					}
				}
				if (!isMod(event)) return;
				const key = event.key.toLowerCase();
				let handled = true;
				if (key === 't' && !event.shiftKey) openDialog();
				else if (!props.embedded && key === 'k' && !event.shiftKey) {
					const tab = activeTab.value;
					const opened = tab ? openAiCommandInPane(tab.layout.focus) : false;
					if (!opened) openSwitcher();
				} else if (key === 'k' && event.shiftKey) openSwitcher();
				else if (key === 'd') void split(event.shiftKey ? 'col' : 'row');
				else if (key === 'w' && !event.shiftKey) {
					const tab = activeTab.value;
					if (tab) closePane(tab.layout.focus);
				} else handled = false;
				if (handled) {
					event.preventDefault();
					event.stopPropagation();
				}
			};

			const poll = () => {
				if (isActive.value && document.visibilityState === 'visible')
					void refresh();
			};

			watch(isActive, (now) => {
				if (now) {
					void refreshMachines().then(() => refresh());
					void nextTick(focusActivePane);
				} else {
					dictation.end();
				}
			});

			onMounted(async () => {
				topbarLeftReady.value = Boolean(
					document.getElementById('shell-topbar-left'),
				);
				topbarRightReady.value = Boolean(
					document.getElementById('shell-topbar-right'),
				);
				unsubscribeWarpFlag = subscribeWarpInputFlag((on) => {
					warpInput.value = on;
				});
				document.addEventListener('visibilitychange', poll);
				document.addEventListener('keydown', onKey, true);
				document.addEventListener('keydown', onVoiceKey, true);
				document.addEventListener('keyup', onVoiceKeyUp, true);
				document.addEventListener('visibilitychange', onVoiceHidden);
				window.addEventListener('blur', endVoice);
				window.addEventListener('focus', refreshVoice);
				window.addEventListener('focus', onFocusWindow);
				document.addEventListener('visibilitychange', onVisible);
				void listen<unknown>('screens://active', (e) => {
					if (parseActiveScreen(e.payload) === 'terminal') {
						void nextTick(focusActivePane);
					}
				})
					.then((off) => {
						if (disposed) off();
						else unlistenActive = off;
					})
					.catch(() => undefined);
				void dictation.load();
				try {
					caps.value = await shellCaps();
				} catch (error) {
					capsError.value = String(error);
					return;
				}
				if (disposed || !caps.value.shell) return;
				try {
					await refresh(false);
					tabState.value = loadTabs(sessions.value.map((s) => s.id));
				} catch (error) {
					say(String(error));
				}
				if (disposed) return;
				restored = true;
				pollTimer = setInterval(poll, POLL_MS);
			});

			watch(
				tabState,
				(state) => {
					if (restored) saveTabs(state);
				},
				{ deep: true },
			);

			const copyMachineCommand = async (machineId: string, command: string) => {
				try {
					await navigator.clipboard.writeText(command);
					copiedMachineId.value = machineId;
					if (copiedTimer) clearTimeout(copiedTimer);
					copiedTimer = setTimeout(() => {
						if (copiedMachineId.value === machineId) {
							copiedMachineId.value = null;
						}
						copiedTimer = null;
					}, 1500);
				} catch {
					say('Could not copy command to clipboard');
				}
			};

			onBeforeUnmount(() => {
				disposed = true;
				unsubscribeWarpFlag?.();
				unsubscribeWarpFlag = null;
				document.removeEventListener('visibilitychange', poll);
				document.removeEventListener('keydown', onKey, true);
				document.removeEventListener('keydown', onVoiceKey, true);
				document.removeEventListener('keyup', onVoiceKeyUp, true);
				document.removeEventListener('visibilitychange', onVoiceHidden);
				window.removeEventListener('blur', endVoice);
				window.removeEventListener('focus', refreshVoice);
				window.removeEventListener('focus', onFocusWindow);
				document.removeEventListener('visibilitychange', onVisible);
				unlistenActive?.();
				titleSync.dispose();
				dictation.dispose();
				if (pollTimer) clearInterval(pollTimer);
				if (flashTimer) clearTimeout(flashTimer);
				if (copiedTimer) clearTimeout(copiedTimer);
			});

			return {
				embedded,
				isActive,
				topbarLeftReady,
				topbarRightReady,
				popping,
				popOut,
				topbarDot,
				TOPBAR_DOT_CLASS,
				caps,
				capsError,
				sessions,
				tabs,
				activeId,
				activeTab,
				isMulti,
				visibleSessions,
				focusedSession,
				machines,
				groups,
				dialogRemote,
				collapsed,
				flash,
				copiedMachineId,
				copyMachineCommand,
				voice,
				polish,
				autocomplete,
				toggleAutocomplete,
				warpInput,
				toggleWarpInput,
				predSettingsOpen,
				aiBackend,
				llmSummary,
				togglePredSettings,
				onAiBackendChange,
				modKey: mac ? '⌘' : 'Ctrl+Alt+',
				llmReady,
				togglePolish,
				dialog,
				confirmKill,
				switcher,
				switcherItems,
				cwdInput,
				switcherInput,
				tabStatus,
				tabTitle,
				sessionDot,
				cwdTail,
				openDialog,
				openSession,
				submitDialog,
				closePane,
				closeTab,
				selectTab,
				onFocus,
				onProgram,
				onSessionEnded,
				refresh,
				killConfirmed,
				pick,
				onSwitcherKey,
				startShellSidebarResize,
				resetShellSidebarWidth,
			};
		},
	});
</script>

<style src="./terminal.css"></style>
