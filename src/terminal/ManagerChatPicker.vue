<template>
	<div
		class="modal"
		data-testid="manager-chat-picker"
		@mousedown.self="$emit('close')"
		@keydown.esc.stop.prevent="$emit('close')"
	>
		<div
			class="dlg mcp-dlg"
			role="dialog"
			aria-modal="true"
			aria-labelledby="mcp-title"
		>
			<div class="mcp-head">
				<h3 id="mcp-title">
					{{ askWhatsWrong ? 'Ask "What\'s wrong?"' : 'Send to Manager Chat' }}
				</h3>
				<button
					type="button"
					class="ts-x"
					aria-label="Close"
					@click="$emit('close')"
				>
					×
				</button>
			</div>

			<div class="mcp-meta">
				<span>
					{{ blocks.length }}
					{{ blocks.length === 1 ? 'block' : 'blocks' }}
				</span>
				<span
					v-if="formatted.redactedCount > 0"
					class="mcp-badge mcp-badge-safe"
				>
					{{ formatted.redactedCount }}
					{{ formatted.redactedCount === 1 ? 'secret' : 'secrets' }} redacted
				</span>
				<span v-if="formatted.truncated" class="mcp-badge">
					Output truncated
				</span>
			</div>

			<div class="mcp-tabs" role="tablist">
				<button
					type="button"
					role="tab"
					:aria-selected="mode === 'existing'"
					class="mcp-tab"
					:class="{ on: mode === 'existing' }"
					data-testid="mcp-tab-existing"
					@click="mode = 'existing'"
				>
					Existing session
				</button>
				<button
					type="button"
					role="tab"
					:aria-selected="mode === 'new'"
					class="mcp-tab"
					:class="{ on: mode === 'new' }"
					data-testid="mcp-tab-new"
					@click="mode = 'new'"
				>
					New agent session
				</button>
			</div>

			<template v-if="mode === 'existing'">
				<input
					ref="searchInput"
					v-model="query"
					type="text"
					placeholder="Filter Manager Chat rooms…"
					class="mcp-search"
					data-testid="mcp-room-search"
				/>
				<div v-if="loading" class="hint">Loading Manager Chat rooms…</div>
				<div v-else-if="filteredRooms.length === 0" class="hint">
					No live Manager Chat rooms found. Switch to "New agent session" to
					start one.
				</div>
				<div v-else class="mcp-rooms" role="listbox" aria-label="Manager rooms">
					<button
						v-for="r in filteredRooms"
						:key="keyOf(r)"
						type="button"
						role="option"
						class="mcp-room"
						:class="{ on: selectedKey === keyOf(r) }"
						:aria-selected="selectedKey === keyOf(r)"
						@click="selectedKey = keyOf(r)"
					>
						<div class="mcp-room-top">
							<span class="mcp-room-title">{{
								r.title || r.room.machine
							}}</span>
							<span v-if="r.agent" class="mcp-pill">{{ r.agent }}</span>
							<span class="mcp-pill mcp-pill-machine">
								{{ r.local ? 'This Mac' : r.room.machine }}
							</span>
						</div>
						<div v-if="r.project || r.branch" class="mcp-room-sub">
							<span v-if="r.project">{{ r.project }}</span>
							<span v-if="r.branch">· {{ r.branch }}</span>
						</div>
					</button>
				</div>

				<div v-if="askWhatsWrong" class="mcp-prompt-wrap">
					<label for="mcp-prompt">Debugging prompt</label>
					<input
						id="mcp-prompt"
						v-model="promptText"
						type="text"
						placeholder="Explain what went wrong and how to fix it."
					/>
				</div>

				<div v-if="error" class="err" role="alert">{{ error }}</div>

				<div class="row">
					<button type="button" class="ghost" @click="$emit('close')">
						Cancel
					</button>
					<button
						type="button"
						:disabled="!pickedRoom || busy"
						data-testid="mcp-insert-composer"
						@click="insertIntoComposer"
					>
						Insert into composer
					</button>
					<button
						type="button"
						class="primary"
						:disabled="!pickedRoom || busy"
						data-testid="mcp-send-now"
						@click="sendImmediately"
					>
						{{ busy ? 'Sending…' : 'Send now' }}
					</button>
				</div>
			</template>

			<template v-else>
				<label for="mcp-agent">Agent</label>
				<select id="mcp-agent" v-model="spawnAgent">
					<option v-for="p in profiles" :key="p.id" :value="p.id">
						{{ p.label }}
					</option>
				</select>

				<label for="mcp-folder">Working folder</label>
				<input
					id="mcp-folder"
					v-model="spawnFolder"
					type="text"
					placeholder="/path/to/project"
				/>

				<label for="mcp-new-prompt">Prompt</label>
				<input
					id="mcp-new-prompt"
					v-model="promptText"
					type="text"
					placeholder="Explain what went wrong and how to fix it."
				/>

				<div v-if="error" class="err" role="alert">{{ error }}</div>

				<div class="row">
					<button type="button" class="ghost" @click="$emit('close')">
						Cancel
					</button>
					<button
						type="button"
						class="primary"
						:disabled="busy || !spawnMachine || !spawnFolder.trim()"
						data-testid="mcp-spawn-submit"
						@click="spawnSession"
					>
						{{ busy ? 'Starting…' : 'Start session' }}
					</button>
				</div>
			</template>
		</div>
	</div>
</template>

<script lang="ts">
	import {
		managerFocusRoom,
		managerRooms,
		managerSend,
		managerSpawnProfiles,
		managerSpawnSession,
		managerStageDraft,
	} from '@/manager/api';
	import { DEFAULT_SPAWN_PROFILES } from '@/manager/newSession';
	import { roomKey, type RoomInfo, type SpawnProfile } from '@/manager/types';
	import {
		computed,
		defineComponent,
		nextTick,
		onMounted,
		ref,
		type PropType,
	} from 'vue';
	import {
		DEFAULT_ASK_PROMPT,
		formatBlocksForChat,
		type CommandBlock,
	} from './blocks';
	import { LOCAL_ID } from './machines';
	import { redactSecrets } from './redact';

	export default defineComponent({
		name: 'ManagerChatPicker',
		props: {
			blocks: {
				type: Array as PropType<CommandBlock[]>,
				required: true,
			},
			machine: {
				type: String as PropType<string | undefined>,
				default: undefined,
			},
			askWhatsWrong: {
				type: Boolean,
				default: false,
			},
			getOutput: {
				type: Function as PropType<(block: CommandBlock) => string>,
				required: true,
			},
		},
		emits: {
			close: () => true,
			sent: (_message: string) => true,
		},
		setup(props, { emit }) {
			const mode = ref<'existing' | 'new'>('existing');
			const loading = ref(true);
			const busy = ref(false);
			const error = ref<string | null>(null);
			const query = ref('');
			const rooms = ref<RoomInfo[]>([]);
			const profiles = ref<SpawnProfile[]>(DEFAULT_SPAWN_PROFILES);
			const selectedKey = ref<string | null>(null);
			const searchInput = ref<HTMLInputElement | null>(null);
			const promptText = ref(props.askWhatsWrong ? DEFAULT_ASK_PROMPT : '');

			const lastCwd = computed(() => {
				for (let i = props.blocks.length - 1; i >= 0; i -= 1) {
					if (props.blocks[i].cwd) return props.blocks[i].cwd;
				}
				return '~';
			});
			const spawnAgent = ref(DEFAULT_SPAWN_PROFILES[0]?.id ?? 'claude-code');
			const spawnFolder = ref(lastCwd.value);

			const keyOf = (r: RoomInfo) => roomKey(r.room);

			const sortedRooms = computed(() => {
				return [...rooms.value].sort((a, b) => {
					const aSession = a.room.kind === 'session' ? 0 : 1;
					const bSession = b.room.kind === 'session' ? 0 : 1;
					if (aSession !== bSession) return aSession - bSession;
					const aLocal = a.local ? 0 : 1;
					const bLocal = b.local ? 0 : 1;
					if (aLocal !== bLocal) return aLocal - bLocal;
					return (b.last?.ts_ms ?? 0) - (a.last?.ts_ms ?? 0);
				});
			});

			const filteredRooms = computed(() => {
				const q = query.value.trim().toLowerCase();
				if (!q) return sortedRooms.value;
				return sortedRooms.value.filter((r) => {
					const hay = [
						r.title,
						r.agent,
						r.project,
						r.branch,
						r.room.machine,
						r.local ? 'this mac local' : '',
					]
						.filter(Boolean)
						.join(' ')
						.toLowerCase();
					return hay.includes(q);
				});
			});

			const pickedRoom = computed(
				() =>
					filteredRooms.value.find((r) => keyOf(r) === selectedKey.value) ??
					null,
			);

			const spawnMachine = computed(() => {
				if (props.machine && props.machine !== LOCAL_ID) {
					return props.machine;
				}
				const local = rooms.value.find((r) => r.local);
				return local?.room.machine ?? LOCAL_ID;
			});

			const buildPayload = () =>
				formatBlocksForChat(props.blocks, {
					askWhatsWrong: props.askWhatsWrong,
					prompt: promptText.value,
					getOutput: props.getOutput,
				});

			const formatted = computed(() => buildPayload());

			const insertIntoComposer = async () => {
				const target = pickedRoom.value;
				if (!target || busy.value) return;
				busy.value = true;
				error.value = null;
				try {
					const payload = buildPayload();
					await managerStageDraft(target.room, payload.markdown);
					emit(
						'sent',
						`Inserted into ${target.title || 'Manager Chat'} composer`,
					);
				} catch (err) {
					error.value = String(err);
				} finally {
					busy.value = false;
				}
			};

			const sendImmediately = async () => {
				const target = pickedRoom.value;
				if (!target || busy.value) return;
				busy.value = true;
				error.value = null;
				try {
					const payload = buildPayload();
					await managerSend({
						room: target.room,
						body_md: payload.markdown,
					});
					emit('sent', `Sent to ${target.title || 'Manager Chat'}`);
				} catch (err) {
					error.value = String(err);
				} finally {
					busy.value = false;
				}
			};

			const spawnSession = async () => {
				if (!spawnMachine.value || !spawnFolder.value.trim() || busy.value)
					return;
				busy.value = true;
				error.value = null;
				try {
					const payload = buildPayload();
					const safeCmd = redactSecrets(
						props.blocks[0]?.command ?? 'terminal',
					).text;
					const name = `Debug: ${safeCmd.slice(0, 32)}`;
					const res = await managerSpawnSession({
						agent: spawnAgent.value,
						machine: spawnMachine.value,
						folder: spawnFolder.value.trim(),
						name,
						task: '',
						prompt: payload.markdown,
					});
					if (res.session_id) {
						void managerFocusRoom(res.session_id).catch(() => undefined);
					}
					emit(
						'sent',
						res.state === 'started'
							? 'Started new agent session'
							: 'Proposed new remote agent session',
					);
				} catch (err) {
					error.value = String(err);
				} finally {
					busy.value = false;
				}
			};

			onMounted(async () => {
				try {
					const [roomList, profList] = await Promise.all([
						managerRooms().catch(() => [] as RoomInfo[]),
						managerSpawnProfiles().catch(() => DEFAULT_SPAWN_PROFILES),
					]);
					rooms.value = roomList;
					if (profList.length > 0) {
						profiles.value = profList;
						spawnAgent.value = profList[0].id;
					}
					if (sortedRooms.value.length > 0) {
						selectedKey.value = keyOf(sortedRooms.value[0]);
					} else if (props.askWhatsWrong) {
						mode.value = 'new';
					}
				} finally {
					loading.value = false;
					void nextTick(() => searchInput.value?.focus());
				}
			});

			return {
				mode,
				loading,
				busy,
				error,
				query,
				profiles,
				selectedKey,
				searchInput,
				promptText,
				spawnAgent,
				spawnFolder,
				spawnMachine,
				filteredRooms,
				pickedRoom,
				formatted,
				keyOf,
				insertIntoComposer,
				sendImmediately,
				spawnSession,
			};
		},
	});
</script>
