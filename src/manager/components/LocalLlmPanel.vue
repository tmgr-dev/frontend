<template>
	<div class="vt-llm-panel">
		<p v-if="!store.status.supported" class="hint vt-llm-unsupported">
			{{ $t('manager.voice.llmUnsupported') }}
		</p>
		<template v-else>
			<div
				class="vt-llm-modes"
				role="radiogroup"
				:aria-label="$t('manager.voice.llmModeLabel')"
			>
				<label class="vt-llm-mode">
					<input
						type="radio"
						name="vt-llm-mode"
						class="vt-llm-mode-builtin"
						value="builtin"
						:checked="mode === 'builtin'"
						@change="setMode('builtin')"
					/>
					<span>{{ $t('manager.voice.llmModeBuiltin') }}</span>
				</label>
				<label class="vt-llm-mode">
					<input
						type="radio"
						name="vt-llm-mode"
						class="vt-llm-mode-custom"
						value="custom"
						:checked="mode === 'custom'"
						@change="setMode('custom')"
					/>
					<span>{{ $t('manager.voice.llmModeCustom') }}</span>
				</label>
			</div>
			<template v-if="mode === 'builtin'">
				<p class="hint vt-llm-note">{{ $t('manager.voice.llmBuiltinNote') }}</p>
				<div
					v-for="m in store.items"
					:key="m.id"
					class="vt-llm-item"
					:data-model="m.id"
				>
					<label class="vt-llm-pick">
						<input
							type="radio"
							name="vt-llm-model"
							class="vt-llm-radio"
							:checked="llm.builtinModel === m.id"
							:disabled="!m.installed || store.downloading || store.busy"
							:aria-label="$t('manager.voice.llmUseModel', { model: m.label })"
							@change="select(m.id)"
						/>
						<span class="vt-llm-name">{{ m.label }}</span>
					</label>
					<span :class="['vt-llm-badge', `vt-llm-badge-${m.badge}`]">
						{{ $t(`manager.voice.llmBadge.${m.badge}`) }}
					</span>
					<span v-if="m.id === recommended" class="vt-llm-badge vt-llm-rec">
						{{ $t('manager.voice.llmRecommended') }}
					</span>
					<span class="vt-llm-size">{{
						$t('manager.voice.llmSizeGb', { size: sizeGb(m.sizeBytes) })
					}}</span>
					<span class="vt-llm-actions">
						<template v-if="isInstalling(m)">
							<progress
								class="vt-llm-bar"
								max="1"
								:value="store.progress[m.id] ?? 0"
							></progress>
							<span class="vt-llm-percent">{{
								$t('manager.voice.llmDownloading', {
									percent: percent(store.progress[m.id]),
								})
							}}</span>
							<button
								type="button"
								class="btn sm vt-llm-cancel"
								@click="store.cancel()"
							>
								{{ $t('manager.voice.llmCancel') }}
							</button>
						</template>
						<template v-else-if="m.installed">
							<button
								type="button"
								class="btn sm vt-llm-delete"
								:disabled="store.downloading || store.busy"
								@click="store.remove(m.id)"
							>
								{{ $t('manager.voice.llmDelete') }}
							</button>
						</template>
						<template v-else>
							<button
								type="button"
								class="btn sm vt-llm-download"
								:disabled="store.downloading"
								@click="onDownload(m.id)"
							>
								{{ $t('manager.voice.llmDownload') }}
							</button>
						</template>
					</span>
					<p v-if="m.id === recommended" class="hint vt-llm-why">
						{{ $t('manager.voice.llmRecommendedWhy') }}
					</p>
				</div>
				<div class="vt-llm-own">
					<h6>{{ $t('manager.voice.llmOwnTitle') }}</h6>
					<div class="vt-row">
						<input
							v-model="filePath"
							class="vt-llm-file"
							type="text"
							:placeholder="$t('manager.voice.llmFilePlaceholder')"
						/>
						<button
							type="button"
							class="btn sm vt-llm-use-file"
							:disabled="!filePath.trim() || store.downloading || store.busy"
							@click="onUseFile"
						>
							{{ $t('manager.voice.llmUseFile') }}
						</button>
					</div>
					<div class="vt-row">
						<input
							v-model="hfUrl"
							class="vt-llm-hf"
							type="url"
							:placeholder="$t('manager.voice.llmHfPlaceholder')"
						/>
						<button
							type="button"
							class="btn sm vt-llm-download-url"
							:disabled="!hfUrl.trim() || store.downloading"
							@click="onDownloadUrl"
						>
							{{ $t('manager.voice.llmDownloadUrl') }}
						</button>
					</div>
				</div>
				<div class="vt-row vt-llm-server">
					<span class="vt-llm-status" aria-live="polite">
						<b>{{ $t('manager.voice.llmServer') }}:</b> {{ statusText }}
					</span>
					<button
						v-if="running"
						type="button"
						class="btn sm vt-llm-stop"
						@click="store.stop()"
					>
						{{ $t('manager.voice.llmStop') }}
					</button>
					<button
						v-else
						type="button"
						class="btn sm vt-llm-start"
						:disabled="!canStart"
						@click="onStart"
					>
						{{ $t('manager.voice.llmStart') }}
					</button>
				</div>
				<p v-if="serverDownloading" class="hint vt-llm-server-download">
					{{
						$t('manager.voice.llmServerDownloading', {
							percent: percent(store.progress[serverTarget]),
						})
					}}
				</p>
				<p v-if="store.error" class="mgr-error vt-llm-error" role="alert">
					{{ store.error }}
				</p>
			</template>
		</template>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import {
		DEFAULT_BUILTIN_MODEL,
		SERVER_TARGET,
		localLlm,
		statusLabel,
		type LlmCatalogItem,
	} from '../stt/localLlm';
	import type { VoiceLlmSettings } from '../stt/voiceLlm';

	const FILE_PREFIX = 'file:';

	export default defineComponent({
		name: 'ManagerLocalLlmPanel',
		props: {
			llm: { type: Object as PropType<VoiceLlmSettings>, required: true },
			mode: { type: String as PropType<'builtin' | 'custom'>, required: true },
			saveSettings: {
				type: Function as PropType<() => Promise<unknown>>,
				default: null,
			},
		},
		emits: ['update:mode', 'save'],
		data() {
			return {
				store: localLlm,
				filePath: '',
				hfUrl: '',
				recommended: DEFAULT_BUILTIN_MODEL,
				serverTarget: SERVER_TARGET,
			};
		},
		computed: {
			running(): boolean {
				const s = this.store.status.state;
				return s === 'running' || s === 'starting';
			},
			statusText(): string {
				return statusLabel(
					this.store.status,
					(key, params) =>
						this.$t(`manager.voice.llmStatus.${key}`, params ?? {}) as string,
				);
			},
			serverDownloading(): boolean {
				return this.store.busy && SERVER_TARGET in this.store.progress;
			},
			canStart(): boolean {
				const id = this.llm.builtinModel;
				if (!id || this.store.downloading || this.store.busy) return false;
				return id.startsWith(FILE_PREFIX) || this.store.isInstalled(id);
			},
		},
		mounted() {
			if (!this.store.loaded) void this.store.refresh();
		},
		methods: {
			sizeGb(bytes: number): string {
				return (bytes / 1e9).toFixed(1);
			},
			percent(ratio: number | undefined): number {
				return Math.round((ratio ?? 0) * 100);
			},
			isInstalling(m: LlmCatalogItem): boolean {
				return (
					m.installing ||
					(this.store.downloading && m.id in this.store.progress)
				);
			},
			startArgs(id: string): { modelId?: string; customPath?: string } {
				return id.startsWith(FILE_PREFIX)
					? { customPath: id.slice(FILE_PREFIX.length) }
					: { modelId: id };
			},
			async activate(id: string) {
				this.llm.builtinModel = id;
				if (!this.llm.baseUrl.trim()) {
					this.llm.baseUrl = 'http://127.0.0.1:11434/v1';
				}
				if (!(await this.persist())) return;
				await this.store.start(this.startArgs(id));
			},
			async persist(): Promise<boolean> {
				if (!this.saveSettings) {
					this.$emit('save');
					return true;
				}
				return (await this.saveSettings()) !== false;
			},
			async select(id: string) {
				await this.activate(id);
			},
			setMode(next: 'builtin' | 'custom') {
				if (next === this.mode) return;
				this.$emit('update:mode', next);
				if (next === 'custom') {
					this.llm.builtinModel = '';
					if (this.running) void this.store.stop();
					void this.persist();
					return;
				}
				if (this.llm.builtinModel) return;
				const installed = this.store.items.filter((m) => m.installed);
				const pick =
					installed.find((m) => m.id === DEFAULT_BUILTIN_MODEL) ?? installed[0];
				if (pick) this.llm.builtinModel = pick.id;
			},
			async onDownload(id: string) {
				const ok = await this.store.download({ modelId: id });
				if (ok && !this.llm.builtinModel) await this.activate(id);
			},
			async onDownloadUrl() {
				const before = new Set(
					this.store.items.filter((m) => m.installed).map((m) => m.id),
				);
				const ok = await this.store.download({ customUrl: this.hfUrl.trim() });
				if (!ok) return;
				this.hfUrl = '';
				const added = this.store.items.find(
					(m) => m.installed && !before.has(m.id),
				);
				if (added) await this.activate(added.id);
			},
			async onUseFile() {
				await this.activate(`${FILE_PREFIX}${this.filePath.trim()}`);
			},
			async onStart() {
				await this.store.start(this.startArgs(this.llm.builtinModel ?? ''));
			},
		},
	});
</script>
