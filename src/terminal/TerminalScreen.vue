<template>
	<div class="ts">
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
			<div class="ts-tabs" role="tablist">
				<div
					v-for="tab in tabs"
					:key="tab.id"
					class="ts-tab"
					:class="{ on: tab.id === activeId }"
					role="tab"
					@click="activeId = tab.id"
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
							v-if="g.hint"
							class="ts-none ts-hint"
							data-testid="machine-hint"
						>
							{{ g.hint }}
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
				<div class="ts-term" :class="{ multi: isMulti }">
					<LayoutView
						v-if="activeTab"
						:key="activeTab.id"
						:node="activeTab.layout.root"
						:focus-id="activeTab.layout.focus"
						:multi="isMulti"
						@focus="onFocus"
						@close="closePane"
						@ended="refresh()"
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
	import { isPttRelease, matchesPttHotkey } from '@/manager/stt/pttHotkey';
	import { desktopPlatform, isMacLike } from '@/utils/desktop';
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
		createDictation,
		loadPolishFlag,
		savePolishFlag,
		type DictationState,
	} from './dictation';
	import {
		shellCaps,
		shellCreate,
		shellKill,
		shellList,
		shellMachines,
	} from './api';
	import {
		clearSession,
		closeLeaf,
		focusLeaf,
		focusedLeaf,
		leaves,
		setSession,
		splitFocused,
		type Layout,
		type SplitDir,
	} from './layout';
	import LayoutView from './LayoutView.vue';
	import {
		groupMachines,
		createListGuard,
		loadMachines,
		LOCAL_ID,
		LOCAL_MACHINE,
		heldMachines,
		machineListFresh,
		restoreDue,
		MAX_RESTORE_ATTEMPTS,
		remoteMachine,
		settledMachines,
		submitNewTerminal,
	} from './machines';
	import { pasteIntoPane } from './paneRegistry';
	import { sessionDot, tabDot } from './status';
	import {
		buildItems,
		cwdTail,
		filterItems,
		type SwitcherItem,
	} from './switcher';
	import {
		applyRestore,
		droppedUnsettledRemotes,
		storedRemoteSessions,
		emptyTabs,
		loadTabs,
		newTab,
		saveTabs,
		type Tab,
		type TabsState,
	} from './tabsStore';
	import type {
		ProgramRecord,
		ShellCaps,
		ShellMachine,
		ShellSession,
	} from './types';

	const POLL_MS = 3000;
	const FLASH_MS = 6000;
	const DEFAULT_SIZE = { cols: 80, rows: 24 };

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
		components: { LayoutView },
		setup() {
			const mac = isMacLike(desktopPlatform());
			const caps = ref<ShellCaps | null>(null);
			const capsError = ref<string | null>(null);
			const sessions = ref<ShellSession[]>([]);
			const tabState = ref<TabsState>(emptyTabs());
			const machines = ref<ShellMachine[]>([LOCAL_MACHINE]);
			const collapsed = ref<Record<string, boolean>>({});
			const listGuard = createListGuard();
			let machinesFlight: Promise<boolean> | null = null;
			let restoring = false;
			let restoreAt = 0;
			let restoreAttempts = 0;
			let appliedTabs = '';
			const flash = ref<string | null>(null);
			const dialog = ref<DialogState | null>(null);
			const confirmKill = ref<ShellSession | null>(null);
			const switcher = ref<{ query: string; index: number } | null>(null);
			const cwdInput = ref<HTMLInputElement | null>(null);
			const switcherInput = ref<HTMLInputElement | null>(null);
			const voice = ref<DictationState>('idle');
			const polish = ref(loadPolishFlag());
			const llmReady = ref(false);
			let restored = false;
			let flashTimer: ReturnType<typeof setTimeout> | null = null;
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
				const token = listGuard.begin(m.id, !m.local, force);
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
						...list.map((s) => ({ ...s, machine: m.id })),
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

			const refresh = async (remotes = true, force = false) => {
				const targets = machines.value.filter(
					(m) => m.local || (remotes && m.enabled),
				);
				const done = await Promise.all(
					targets.map((m) => listMachine(m, force)),
				);
				return new Set(targets.filter((_, i) => done[i]).map((m) => m.id));
			};

			const refreshMachines = () => {
				machinesFlight ??= (async () => {
					let ok = true;
					const list = await loadMachines(() =>
						shellMachines().catch((error) => {
							ok = false;
							throw error;
						}),
					);
					if (disposed) return ok;
					ok = ok && machineListFresh(list);
					machines.value = list;
					sessions.value = sessions.value.filter((s) =>
						list.some((m) => m.id === (s.machine ?? 'local')),
					);
					return ok;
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
					return;
				}
				const shown = leaves(tab.layout.root).find((l) => l.session === id);
				updateLayout(tab.id, (layout) =>
					shown
						? focusLeaf(layout, shown.id)
						: setSession(layout, layout.focus, id, machine),
				);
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

			const killConfirmed = async () => {
				const target = confirmKill.value;
				confirmKill.value = null;
				if (!target) return;
				try {
					await shellKill(remoteMachine(target.machine), target.id);
					sessions.value = sessions.value.filter((s) => s.id !== target.id);
				} catch (error) {
					say(String(error));
				}
				for (const tab of [...tabState.value.tabs]) {
					updateLayout(tab.id, (l) => clearSession(l, target.id));
				}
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

			const togglePolish = () => {
				polish.value = !polish.value;
				savePolishFlag(polish.value);
			};

			const onVoiceKey = (event: KeyboardEvent) => {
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
				if (dictation.isHeld() && isPttRelease(dictation.heldHotkey(), event)) {
					dictation.end();
				}
			};

			const endVoice = () => dictation.end();
			const refreshVoice = () => void dictation.load();
			const onFocusWindow = () => {
				void refreshMachines().then(() => refresh());
				if (pollTimer && restoreIsDue()) void restoreWithRemotes();
			};

			const onVoiceHidden = () => {
				if (document.hidden) dictation.end();
			};

			const onKey = (event: KeyboardEvent) => {
				if (event.key === 'Escape' && (dialog.value || confirmKill.value)) {
					dialog.value = null;
					confirmKill.value = null;
					event.stopPropagation();
					return;
				}
				const overlay = dialog.value || confirmKill.value || switcher.value;
				if (!isMod(event) || !caps.value?.shell || overlay) return;
				const key = event.key.toLowerCase();
				let handled = true;
				if (key === 't' && !event.shiftKey) openDialog();
				else if (key === 'k' && !event.shiftKey) openSwitcher();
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
				if (document.visibilityState !== 'visible') return;
				void refresh();
				if (restoreIsDue()) void restoreWithRemotes();
			};

			const restoreIsDue = () =>
				restoreDue({
					restored,
					restoring,
					now: Date.now(),
					restoreAt,
					attempts: restoreAttempts,
				});

			const restoreWithRemotes = async () => {
				if (restoring) return;
				restoring = true;
				restoreAt = Date.now();
				restoreAttempts += 1;
				const before = JSON.stringify(tabState.value);
				let settled: (id: string) => boolean = (id) => id === LOCAL_ID;
				let held: string[] = [];
				try {
					const machinesOk = await refreshMachines();
					const listed = await refresh(true, true);
					settled = settledMachines(machines.value, listed, machinesOk);
					const giveUp = restoreAttempts >= MAX_RESTORE_ATTEMPTS;
					if (giveUp) settled = () => true;
					held = storedRemoteSessions(
						heldMachines(machines.value, machinesOk, giveUp),
					);
					if (!disposed && JSON.stringify(tabState.value) === before) {
						tabState.value = applyRestore(
							tabState.value,
							loadTabs([...sessions.value.map((s) => s.id), ...held]),
							before === appliedTabs,
						);
						appliedTabs = JSON.stringify(tabState.value);
					}
				} catch (error) {
					say(String(error));
				} finally {
					restoring = false;
				}
				if (disposed) return;
				const ids = [...sessions.value.map((s) => s.id), ...held];
				if (
					restoreAttempts < MAX_RESTORE_ATTEMPTS &&
					droppedUnsettledRemotes(ids, settled)
				) {
					return;
				}
				restored = true;
				saveTabs(tabState.value);
			};

			onMounted(async () => {
				document.addEventListener('visibilitychange', poll);
				document.addEventListener('keydown', onKey, true);
				document.addEventListener('keydown', onVoiceKey, true);
				document.addEventListener('keyup', onVoiceKeyUp, true);
				document.addEventListener('visibilitychange', onVoiceHidden);
				window.addEventListener('blur', endVoice);
				window.addEventListener('focus', refreshVoice);
				window.addEventListener('focus', onFocusWindow);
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
					appliedTabs = JSON.stringify(tabState.value);
				} catch (error) {
					say(String(error));
				}
				if (disposed) return;
				pollTimer = setInterval(poll, POLL_MS);
				void restoreWithRemotes();
			});

			watch(
				tabState,
				(state) => {
					if (restored) saveTabs(state);
				},
				{ deep: true },
			);

			onBeforeUnmount(() => {
				disposed = true;
				document.removeEventListener('visibilitychange', poll);
				document.removeEventListener('keydown', onKey, true);
				document.removeEventListener('keydown', onVoiceKey, true);
				document.removeEventListener('keyup', onVoiceKeyUp, true);
				document.removeEventListener('visibilitychange', onVoiceHidden);
				window.removeEventListener('blur', endVoice);
				window.removeEventListener('focus', refreshVoice);
				window.removeEventListener('focus', onFocusWindow);
				dictation.dispose();
				if (pollTimer) clearInterval(pollTimer);
				if (flashTimer) clearTimeout(flashTimer);
			});

			return {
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
				voice,
				polish,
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
				onFocus,
				onProgram,
				refresh,
				killConfirmed,
				pick,
				onSwitcherKey,
			};
		},
	});
</script>
