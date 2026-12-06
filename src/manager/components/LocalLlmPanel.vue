<template>
	<div class="vt-llm-panel vs-fld">
		<p v-if="!store.status.supported" class="vs-warn vt-llm-unsupported">
			{{ $t('manager.voice.llmUnsupported') }}
		</p>
		<template v-else>
			<div class="vs-fld vt-llm-modes">
				<span class="vs-lbl">{{ $t('manager.voice.sx.source') }}</span>
				<VoiceSegmented
					:model-value="mode"
					:options="modeOptions"
					:label="$t('manager.voice.llmModeLabel')"
					@update:model-value="setMode"
				/>
				<small>{{
					$t(
						mode === 'builtin'
							? 'manager.voice.sx.sourceBuiltinHint'
							: 'manager.voice.sx.sourceCustomHint',
					)
				}}</small>
			</div>
			<template v-if="mode === 'builtin'">
				<div
					:class="['vs-srv', `vs-srv-${store.status.state}`]"
					class="vt-llm-server"
				>
					<div class="vs-srv-tx vt-llm-status" aria-live="polite">
						<template v-if="serverDownloading">
							<b>{{ $t('manager.voice.sx.srvDownloading') }}</b>
							<small class="vt-llm-server-download">{{
								$t('manager.voice.llmServerDownloading', {
									percent: percent(store.progress[serverTarget]),
								})
							}}</small>
							<progress
								class="vs-prog"
								max="1"
								:value="store.progress[serverTarget] ?? 0"
							></progress>
						</template>
						<template v-else>
							<b>{{ $t(`manager.voice.sx.srv.${store.status.state}`) }}</b>
							<small>{{ statusDetail }}</small>
						</template>
					</div>
					<button
						v-if="running"
						type="button"
						class="btn sm vt-llm-stop"
						@click="store.stop()"
					>
						{{ $t('manager.voice.llmStop') }}
					</button>
					<button
						v-else-if="!serverDownloading"
						type="button"
						class="btn sm vt-llm-start"
						:disabled="!canStart"
						@click="onStart"
					>
						{{
							$t(
								store.status.state === 'error'
									? 'manager.voice.sx.retry'
									: 'manager.voice.llmStart',
							)
						}}
					</button>
				</div>
				<p v-if="store.error" class="vs-error vt-llm-error" role="alert">
					{{ store.error }}
				</p>
				<p v-if="saveError" class="vs-error vt-llm-save-error" role="alert">
					{{ saveError }}
				</p>
				<div class="vs-fld">
					<span class="vs-lbl">{{ $t('manager.voice.model') }}</span>
					<div
						:key="rev"
						class="vs-mlist"
						role="radiogroup"
						:aria-label="$t('manager.voice.sx.llmModels')"
					>
						<div
							v-for="m in store.items"
							:key="m.id"
							:class="[
								'vs-mrow',
								'vt-llm-item',
								{ sel: llm.builtinModel === m.id, dis: !m.installed },
							]"
							:data-model="m.id"
						>
							<input
								type="radio"
								name="vt-llm-model"
								class="vs-rd vt-llm-radio"
								:checked="llm.builtinModel === m.id"
								:disabled="!m.installed || store.downloading || store.busy"
								:aria-label="
									$t('manager.voice.llmUseModel', { model: m.label })
								"
								@change="select(m.id)"
							/>
							<div class="nm">
								<b class="vt-llm-name">{{ m.label }}</b>
								<span class="vs-chips">
									<span
										:class="[
											'vs-tag',
											'vt-llm-badge',
											`vt-llm-badge-${m.badge}`,
										]"
									>
										{{ $t(`manager.voice.llmBadge.${m.badge}`) }}
									</span>
									<span
										v-if="m.id === recommended"
										class="vs-tag vt-llm-badge vt-llm-rec"
									>
										{{ $t('manager.voice.llmRecommended') }}
									</span>
									<span class="vs-tag vt-llm-size">{{
										$t('manager.voice.llmSizeGb', { size: sizeGb(m.sizeBytes) })
									}}</span>
								</span>
								<small v-if="m.id === recommended" class="vt-llm-why">
									{{ $t('manager.voice.llmRecommendedWhy') }}
								</small>
								<small
									v-if="!m.installed && store.downloading && !isInstalling(m)"
									class="vt-llm-wait"
									>{{ $t('manager.voice.sx.waitDownload') }}</small
								>
							</div>
							<div class="ac vt-llm-actions">
								<template v-if="isInstalling(m)">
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
										{{
											$t('manager.voice.sx.downloadGb', {
												size: sizeGb(m.sizeBytes),
											})
										}}
									</button>
								</template>
							</div>
							<div v-if="isInstalling(m)" class="full">
								<progress
									class="vs-prog vt-llm-bar"
									max="1"
									:value="store.progress[m.id] ?? 0"
								></progress>
								<small class="vt-llm-percent">{{
									$t('manager.voice.llmDownloading', {
										percent: percent(store.progress[m.id]),
									})
								}}</small>
							</div>
						</div>
					</div>
					<small>{{ $t('manager.voice.llmBuiltinNote') }}</small>
				</div>
				<details class="vs-more vt-llm-own">
					<summary>{{ $t('manager.voice.sx.ownModel') }}</summary>
					<div class="vs-fld">
						<span class="vs-lbl">{{ $t('manager.voice.sx.ownFile') }}</span>
						<div class="vs-krow">
							<input
								v-model="filePath"
								class="vt-llm-file"
								type="text"
								spellcheck="false"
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
					</div>
					<div class="vs-fld">
						<span class="vs-lbl">{{ $t('manager.voice.sx.ownUrl') }}</span>
						<div class="vs-krow">
							<input
								v-model="hfUrl"
								class="vt-llm-hf"
								type="url"
								spellcheck="false"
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
						<small>{{ $t('manager.voice.sx.ownUrlHint') }}</small>
					</div>
				</details>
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
		type LlmCatalogItem,
	} from '../stt/localLlm';
	import { sttSettings } from '../stt/talkMode';
	import VoiceSegmented from './VoiceSegmented.vue';

	const FILE_PREFIX = 'file:';
	const DEFAULT_URL = 'http://127.0.0.1:11434/v1';

	export default defineComponent({
		name: 'ManagerLocalLlmPanel',
		components: { VoiceSegmented },
		props: {
			mode: { type: String as PropType<'builtin' | 'custom'>, required: true },
		},
		emits: ['update:mode'],
		data() {
			return {
				store: localLlm,
				filePath: '',
				hfUrl: '',
				recommended: DEFAULT_BUILTIN_MODEL,
				serverTarget: SERVER_TARGET,
				saveError: '',
				rev: 0,
			};
		},
		computed: {
			llm() {
				return sttSettings.settings.llm;
			},
			modeOptions(): Array<{ value: string; label: string }> {
				return [
					{
						value: 'builtin',
						label: this.$t('manager.voice.sx.modeBuiltin') as string,
					},
					{
						value: 'custom',
						label: this.$t('manager.voice.sx.modeCustom') as string,
					},
				];
			},
			running(): boolean {
				const s = this.store.status.state;
				return s === 'running' || s === 'starting';
			},
			statusDetail(): string {
				const st = this.store.status;
				if (st.state === 'running') {
					const name = st.activeModelLabel ?? st.activeModelId ?? '';
					return st.port ? `${name} · ${st.port}` : name;
				}
				if (st.state === 'error') return st.lastError ?? '';
				if (st.state === 'starting') return '';
				return this.llm.builtinModel
					? (this.$t('manager.voice.sx.srvReady') as string)
					: (this.$t('manager.voice.sx.srvPick') as string);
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
			async activate(id: string): Promise<boolean> {
				this.saveError = '';
				const ok = await sttSettings.patch({
					llm: {
						enabled: true,
						builtinModel: id,
						baseUrl: this.llm.baseUrl.trim() || DEFAULT_URL,
					},
				});
				if (!ok) {
					this.saveError = sttSettings.saveError ?? '';
					this.rev++;
					return false;
				}
				await this.store.start(this.startArgs(id));
				return true;
			},
			async select(id: string) {
				await this.activate(id);
			},
			setMode(next: string) {
				if (next === this.mode) return;
				this.$emit('update:mode', next);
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
