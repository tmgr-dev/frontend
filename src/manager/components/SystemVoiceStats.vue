<template>
	<section v-if="visible" class="svs" data-testid="system-voice-stats">
		<div class="svs-head">
			<h5>{{ $t('manager.systemVoiceStats.title') }}</h5>
			<div class="svs-pills" role="tablist">
				<button
					v-for="p in periods"
					:key="p"
					type="button"
					role="tab"
					class="svs-pill"
					:class="{ on: period === p }"
					:aria-selected="period === p"
					:data-testid="`svs-period-${p}`"
					@click="selectPeriod(p)"
				>
					{{ $t(`manager.systemVoiceStats.periods.${p}`) }}
				</button>
			</div>
		</div>

		<p v-if="error" class="mgr-error" role="alert">{{ error }}</p>

		<div v-if="stats" class="svs-body">
			<div class="svs-hero">
				<div class="svs-tile" data-testid="svs-metric-time-saved">
					<span class="svs-val">{{ timeSavedLabel }}</span>
					<span class="svs-lbl">{{
						$t('manager.systemVoiceStats.metrics.timeSaved')
					}}</span>
				</div>
				<div class="svs-tile" data-testid="svs-metric-words">
					<span class="svs-val">{{ stats.totalWords.toLocaleString() }}</span>
					<span class="svs-lbl">{{
						$t('manager.systemVoiceStats.metrics.words')
					}}</span>
				</div>
				<div class="svs-tile" data-testid="svs-metric-wpm">
					<span class="svs-val">{{ stats.avgWpm }}</span>
					<span class="svs-lbl">{{
						$t('manager.systemVoiceStats.metrics.avgWpm')
					}}</span>
				</div>
				<div class="svs-tile" data-testid="svs-metric-streak">
					<span class="svs-val">{{
						$t('manager.systemVoiceStats.streakDays', {
							days: stats.streakDays,
						})
					}}</span>
					<span class="svs-lbl">{{
						$t('manager.systemVoiceStats.metrics.streak')
					}}</span>
				</div>
			</div>

			<div v-if="stats.topApps.length" class="svs-section">
				<p class="svs-sub">{{ $t('manager.systemVoiceStats.topApps') }}</p>
				<div class="svs-bars">
					<div
						v-for="row in stats.topApps"
						:key="row.app"
						class="svs-bar-row"
						data-testid="svs-app-row"
					>
						<span class="svs-bar-name">{{ row.app }}</span>
						<div class="svs-bar-track">
							<div
								class="svs-bar-fill"
								:style="{ width: appBarWidth(row.words) }"
							></div>
						</div>
						<span class="svs-bar-meta">
							{{
								$t('manager.systemVoiceStats.wordsCount', {
									count: row.words,
								})
							}}
						</span>
					</div>
				</div>
			</div>

			<div v-if="stats.byModel.length" class="svs-section">
				<p class="svs-sub">{{ $t('manager.systemVoiceStats.models') }}</p>
				<div class="svs-models">
					<div
						v-for="m in stats.byModel"
						:key="m.model"
						class="svs-model-row"
						data-testid="svs-model-row"
					>
						<span class="svs-model-name">{{ m.model }}</span>
						<span class="svs-model-meta">
							{{
								$t('manager.systemVoiceStats.modelMeta', {
									words: m.words,
									latency: formatLatency(m.avgInferMs),
								})
							}}
						</span>
					</div>
				</div>
			</div>

			<div class="svs-section">
				<div class="svs-recent-head">
					<p class="svs-sub">{{ $t('manager.systemVoiceStats.recent') }}</p>
					<button
						v-if="stats.recent.length"
						type="button"
						class="btn sm svs-clear"
						data-testid="svs-clear-btn"
						:disabled="clearing"
						@click="clearHistory"
					>
						{{ $t('manager.systemVoiceStats.clearHistory') }}
					</button>
				</div>

				<p v-if="!stats.recent.length" class="hint" data-testid="svs-empty">
					{{ $t('manager.systemVoiceStats.empty') }}
				</p>

				<ul v-else class="svs-recent-list">
					<li
						v-for="item in stats.recent"
						:key="item.id"
						class="svs-recent-item"
						data-testid="svs-recent-item"
					>
						<div class="svs-recent-main">
							<div class="svs-recent-meta">
								<span v-if="item.targetApp" class="svs-app-tag">{{
									item.targetApp
								}}</span>
								<span>{{ formatTime(item.ts) }}</span>
								<span>{{
									$t('manager.systemVoiceStats.wordsCount', {
										count: item.wordCount,
									})
								}}</span>
							</div>
							<p class="svs-recent-text">{{ item.textPreview }}</p>
							<div
								v-if="dictItemId === item.id"
								class="svs-dict-popover"
								data-testid="svs-dict-popover"
							>
								<div class="svs-dict-modes">
									<label class="svs-dict-mode">
										<input
											v-model="dictMode"
											type="radio"
											value="term"
											data-testid="svs-dict-mode-term"
										/>
										<span>{{
											$t('manager.systemVoiceStats.dictModeTerm')
										}}</span>
									</label>
									<label class="svs-dict-mode">
										<input
											v-model="dictMode"
											type="radio"
											value="replacement"
											data-testid="svs-dict-mode-replacement"
										/>
										<span>{{
											$t('manager.systemVoiceStats.dictModeReplacement')
										}}</span>
									</label>
								</div>
								<div class="svs-dict-fields">
									<input
										v-model="dictText"
										type="text"
										class="svs-dict-input"
										data-testid="svs-dict-input"
										:placeholder="
											dictMode === 'term'
												? $t('manager.systemVoiceStats.dictTermPlaceholder')
												: $t('manager.systemVoiceStats.dictFromPlaceholder')
										"
										@keydown.enter.prevent="saveDictEntry"
									/>
									<input
										v-if="dictMode === 'replacement'"
										v-model="dictTo"
										type="text"
										class="svs-dict-to"
										data-testid="svs-dict-to"
										:placeholder="
											$t('manager.systemVoiceStats.dictToPlaceholder')
										"
										@keydown.enter.prevent="saveDictEntry"
									/>
								</div>
								<div class="svs-dict-actions">
									<button
										type="button"
										class="btn sm"
										data-testid="svs-dict-save"
										:disabled="!dictText.trim() || savingDict"
										@click="saveDictEntry"
									>
										{{ $t('manager.systemVoiceStats.dictSave') }}
									</button>
									<button
										type="button"
										class="btn sm"
										data-testid="svs-dict-cancel"
										@click="closeDictPopover"
									>
										{{ $t('manager.systemVoiceStats.dictCancel') }}
									</button>
								</div>
							</div>
						</div>
						<div class="svs-recent-actions">
							<button
								type="button"
								class="btn sm svs-dict-btn"
								:data-testid="`svs-dict-${item.id}`"
								@click="toggleDictPopover(item)"
							>
								{{
									addedDictId === item.id
										? $t('manager.systemVoiceStats.addedToDictionary')
										: $t('manager.systemVoiceStats.addToDictionary')
								}}
							</button>
							<button
								type="button"
								class="btn sm svs-copy"
								:data-testid="`svs-copy-${item.id}`"
								@click="copyItem(item)"
							>
								{{
									copiedId === item.id
										? $t('manager.systemVoiceStats.copied')
										: $t('manager.systemVoiceStats.copy')
								}}
							</button>
						</div>
					</li>
				</ul>
			</div>
		</div>

		<p class="hint svs-local-note">
			{{ $t('manager.systemVoiceStats.localOnlyNote') }}
		</p>
	</section>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { desktopPlatform, isDesktopApp } from '../../utils/desktop';
	import {
		pushSystemVoiceSettings,
		subscribeSystemVoiceState,
		systemVoice,
	} from '../stt/systemVoice';
	import {
		clearSystemVoiceHistory,
		fetchSystemVoiceStats,
		formatEventTime,
		formatLatencyMs,
		formatTimeSaved,
		STATS_PERIODS,
		type DictationStats,
		type RecentDictation,
		type StatsPeriod,
	} from '../stt/systemVoiceStats';

	const COPIED_FEEDBACK_MS = 1500;

	export default defineComponent({
		name: 'SystemVoiceStats',
		props: {
			initialStats: {
				type: Object as PropType<DictationStats | null>,
				default: null,
			},
		},
		data() {
			return {
				periods: STATS_PERIODS,
				period: '7d' as StatsPeriod,
				stats: this.initialStats as DictationStats | null,
				loading: false,
				clearing: false,
				error: null as string | null,
				copiedId: null as number | null,
				copiedTimer: null as ReturnType<typeof setTimeout> | null,
				dictItemId: null as number | null,
				dictMode: 'term' as 'term' | 'replacement',
				dictText: '',
				dictTo: '',
				savingDict: false,
				addedDictId: null as number | null,
				addedDictTimer: null as ReturnType<typeof setTimeout> | null,
				unlisten: null as (() => void) | null,
			};
		},
		computed: {
			visible(): boolean {
				return (
					this.initialStats !== null ||
					(isDesktopApp() && desktopPlatform() === 'macos')
				);
			},
			timeSavedLabel(): string {
				return formatTimeSaved(this.stats?.timeSavedMs ?? 0);
			},
			maxAppWords(): number {
				const list = this.stats?.topApps ?? [];
				return list.reduce((max, item) => Math.max(max, item.words), 0);
			},
		},
		async mounted() {
			if (!this.visible || this.initialStats !== null) return;
			await this.load();
			this.unlisten = await subscribeSystemVoiceState((next) => {
				if (next.state === 'idle' && next.lastCommand) {
					void this.load();
				}
			}).catch(() => null);
		},
		beforeUnmount() {
			this.unlisten?.();
			this.unlisten = null;
			if (this.copiedTimer) {
				clearTimeout(this.copiedTimer);
				this.copiedTimer = null;
			}
			if (this.addedDictTimer) {
				clearTimeout(this.addedDictTimer);
				this.addedDictTimer = null;
			}
		},
		methods: {
			async load(): Promise<void> {
				this.loading = true;
				this.error = null;
				try {
					this.stats = await fetchSystemVoiceStats(this.period);
				} catch (err) {
					this.error = err instanceof Error ? err.message : String(err);
				} finally {
					this.loading = false;
				}
			},
			async selectPeriod(next: StatsPeriod): Promise<void> {
				if (this.period === next && this.stats) return;
				this.period = next;
				await this.load();
			},
			async clearHistory(): Promise<void> {
				this.clearing = true;
				this.error = null;
				try {
					await clearSystemVoiceHistory();
					await this.load();
				} catch (err) {
					this.error = err instanceof Error ? err.message : String(err);
				} finally {
					this.clearing = false;
				}
			},
			async copyItem(item: RecentDictation): Promise<void> {
				try {
					if (navigator.clipboard?.writeText) {
						await navigator.clipboard.writeText(item.textPreview);
					}
					this.copiedId = item.id;
					if (this.copiedTimer) clearTimeout(this.copiedTimer);
					this.copiedTimer = setTimeout(() => {
						if (this.copiedId === item.id) this.copiedId = null;
					}, COPIED_FEEDBACK_MS);
				} catch (err) {
					this.error = err instanceof Error ? err.message : String(err);
				}
			},
			toggleDictPopover(item: RecentDictation): void {
				if (this.dictItemId === item.id) {
					this.closeDictPopover();
					return;
				}
				this.dictItemId = item.id;
				this.dictMode = 'term';
				this.dictText = item.textPreview.trim();
				this.dictTo = '';
			},
			closeDictPopover(): void {
				this.dictItemId = null;
				this.dictText = '';
				this.dictTo = '';
			},
			async saveDictEntry(): Promise<void> {
				const text = this.dictText.trim();
				if (!text) return;
				const itemId = this.dictItemId;
				this.savingDict = true;
				this.error = null;
				try {
					if (this.dictMode === 'replacement') {
						systemVoice.update({
							replacements: [
								...systemVoice.settings.replacements,
								{ from: text, to: this.dictTo },
							],
						});
					} else {
						systemVoice.update({
							dictionaryTerms: [...systemVoice.settings.dictionaryTerms, text],
						});
					}
					await pushSystemVoiceSettings();
					this.closeDictPopover();
					this.addedDictId = itemId;
					if (this.addedDictTimer) clearTimeout(this.addedDictTimer);
					this.addedDictTimer = setTimeout(() => {
						if (this.addedDictId === itemId) this.addedDictId = null;
					}, COPIED_FEEDBACK_MS);
				} catch (err) {
					this.error = err instanceof Error ? err.message : String(err);
				} finally {
					this.savingDict = false;
				}
			},
			appBarWidth(words: number): string {
				if (this.maxAppWords <= 0) return '0%';
				const pct = Math.max(4, Math.round((words / this.maxAppWords) * 100));
				return `${pct}%`;
			},
			formatLatency(ms: number): string {
				return formatLatencyMs(ms);
			},
			formatTime(ts: number): string {
				return formatEventTime(ts);
			},
		},
	});
</script>

<style scoped>
	.svs {
		margin-top: 16px;
		padding-top: 12px;
		border-top: 1px solid var(--line);
	}
	.svs-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		flex-wrap: wrap;
		margin-bottom: 10px;
	}
	.svs-head h5 {
		margin: 0;
	}
	.svs-pills {
		display: inline-flex;
		gap: 4px;
		background: var(--sunken);
		padding: 2px;
		border-radius: 6px;
		border: 1px solid var(--line);
	}
	.svs-pill {
		background: transparent;
		border: none;
		color: var(--muted);
		font-size: 12px;
		padding: 3px 8px;
		border-radius: 4px;
		cursor: pointer;
	}
	.svs-pill.on {
		background: var(--raised);
		color: var(--ink);
		font-weight: 600;
	}
	.svs-hero {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: 8px;
		margin-bottom: 12px;
	}
	.svs-tile {
		background: var(--sunken);
		border: 1px solid var(--line);
		border-radius: 6px;
		padding: 8px 10px;
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.svs-val {
		font-size: 16px;
		font-weight: 600;
		color: var(--ink);
	}
	.svs-lbl {
		font-size: 11px;
		color: var(--muted);
	}
	.svs-section {
		margin-top: 12px;
	}
	.svs-sub {
		font-size: 12px;
		font-weight: 600;
		color: var(--ink);
		margin: 0 0 6px;
	}
	.svs-bars {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.svs-bar-row {
		display: grid;
		grid-template-columns: 110px 1fr auto;
		align-items: center;
		gap: 8px;
		font-size: 12px;
	}
	.svs-bar-name {
		color: var(--ink);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.svs-bar-track {
		height: 6px;
		background: var(--sunken);
		border-radius: 3px;
		overflow: hidden;
	}
	.svs-bar-fill {
		height: 100%;
		background: var(--accent, var(--ink));
		border-radius: 3px;
	}
	.svs-bar-meta,
	.svs-model-meta {
		color: var(--muted);
		font-size: 11px;
		white-space: nowrap;
	}
	.svs-models {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}
	.svs-model-row {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: 8px;
		font-size: 12px;
		padding: 4px 8px;
		background: var(--sunken);
		border-radius: 4px;
	}
	.svs-model-name {
		font-family: var(--mono, ui-monospace, monospace);
		color: var(--ink);
	}
	.svs-recent-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		margin-bottom: 6px;
	}
	.svs-recent-head .svs-sub {
		margin: 0;
	}
	.svs-recent-list {
		list-style: none;
		padding: 0;
		margin: 0;
		display: flex;
		flex-direction: column;
		gap: 6px;
		max-height: 280px;
		overflow-y: auto;
	}
	.svs-recent-item {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 8px;
		padding: 8px;
		background: var(--sunken);
		border: 1px solid var(--line);
		border-radius: 6px;
	}
	.svs-recent-main {
		min-width: 0;
		flex: 1;
	}
	.svs-recent-meta {
		display: flex;
		align-items: center;
		gap: 6px;
		font-size: 11px;
		color: var(--muted);
		margin-bottom: 3px;
	}
	.svs-app-tag {
		color: var(--ink);
		font-weight: 500;
	}
	.svs-recent-text {
		margin: 0;
		font-size: 12px;
		color: var(--ink);
		word-break: break-word;
		display: -webkit-box;
		-webkit-line-clamp: 3;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	.svs-recent-actions {
		display: flex;
		align-items: center;
		gap: 4px;
		flex-shrink: 0;
	}
	.svs-copy,
	.svs-dict-btn {
		flex-shrink: 0;
	}
	.svs-dict-popover {
		margin-top: 6px;
		padding: 8px;
		border-radius: 6px;
		background: var(--raised);
		border: 1px solid var(--line);
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.svs-dict-modes {
		display: flex;
		gap: 10px;
		font-size: 11px;
	}
	.svs-dict-mode {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		cursor: pointer;
	}
	.svs-dict-fields {
		display: flex;
		gap: 6px;
	}
	.svs-dict-input,
	.svs-dict-to {
		flex: 1;
		min-width: 0;
		font-size: 12px;
	}
	.svs-dict-actions {
		display: flex;
		gap: 6px;
		justify-content: flex-end;
	}
	.svs-local-note {
		margin-top: 10px;
	}
</style>
