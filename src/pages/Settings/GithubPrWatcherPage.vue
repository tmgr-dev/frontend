<template>
	<PageContainer width="narrow">
		<PageHeader :title="$t('settings.githubPrWatcher.title')">
			<template #subtitle>{{
				$t('settings.githubPrWatcher.subtitle')
			}}</template>
		</PageHeader>

		<p
			v-if="notice"
			class="mb-4 text-sm"
			:class="notice.ok ? 'text-status-done' : 'text-destructive'"
			data-testid="pr-watcher-notice"
		>
			{{ notice.text }}
		</p>

		<p v-if="loading" class="text-sm text-ink-subtle">
			{{ $t('settings.githubPrWatcher.loading') }}
		</p>

		<div v-else-if="!loaded" class="flex flex-col items-start gap-3">
			<Button
				variant="outline"
				:disabled="loading"
				data-testid="pr-watcher-retry"
				@click="load"
			>
				{{ $t('settings.githubPrWatcher.actions.retry') }}
			</Button>
		</div>

		<div v-else class="flex flex-col gap-6">
			<SettingsSection :title="$t('settings.githubPrWatcher.general.title')">
				<div class="flex flex-col gap-4">
					<label class="flex items-center gap-2 text-sm text-ink">
						<input
							v-model="form.enabled"
							type="checkbox"
							:disabled="!canManage || busy"
							data-testid="pr-watcher-enabled"
						/>
						<span>{{ $t('settings.githubPrWatcher.general.enabled') }}</span>
					</label>

					<label class="flex flex-col gap-1 text-sm text-ink">
						<span>{{ $t('settings.githubPrWatcher.general.repoMode') }}</span>
						<select
							v-model="form.repo_filter_mode"
							:disabled="!canManage || busy"
							class="rounded-md border border-border bg-card px-3 py-2 text-sm text-ink"
							data-testid="pr-watcher-repo-mode"
						>
							<option value="connected">
								{{ $t('settings.githubPrWatcher.general.modeConnected') }}
							</option>
							<option value="allowlist">
								{{ $t('settings.githubPrWatcher.general.modeAllowlist') }}
							</option>
						</select>
					</label>

					<label
						v-if="form.repo_filter_mode === 'allowlist'"
						class="flex flex-col gap-1 text-sm text-ink"
					>
						<span>{{ $t('settings.githubPrWatcher.general.allowlist') }}</span>
						<textarea
							v-model="repoAllowlistText"
							rows="3"
							:disabled="!canManage || busy"
							placeholder="owner/repo"
							class="rounded-md border border-border bg-card px-3 py-2 text-sm text-ink"
							data-testid="pr-watcher-allowlist"
						/>
					</label>

					<label class="flex flex-col gap-1 text-sm text-ink">
						<span>{{
							$t('settings.githubPrWatcher.general.pollInterval')
						}}</span>
						<input
							v-model.number="form.poll_interval_minutes"
							type="number"
							min="5"
							max="60"
							:disabled="!canManage || busy"
							class="w-32 rounded-md border border-border bg-card px-3 py-2 text-sm text-ink"
							data-testid="pr-watcher-poll-interval"
						/>
					</label>
				</div>
			</SettingsSection>

			<SettingsSection :title="$t('settings.githubPrWatcher.filters.title')">
				<div class="flex flex-col gap-4">
					<label class="flex flex-col gap-1 text-sm text-ink">
						<span>{{
							$t('settings.githubPrWatcher.filters.ignoredAuthors')
						}}</span>
						<input
							v-model="ignoredAuthorsText"
							type="text"
							:disabled="!canManage || busy"
							placeholder="alice, bob"
							class="rounded-md border border-border bg-card px-3 py-2 text-sm text-ink"
							data-testid="pr-watcher-ignored-authors"
						/>
					</label>

					<label class="flex flex-col gap-1 text-sm text-ink">
						<span>{{ $t('settings.githubPrWatcher.filters.labels') }}</span>
						<input
							v-model="labelFilterText"
							type="text"
							:disabled="!canManage || busy"
							placeholder="needs-review, external"
							class="rounded-md border border-border bg-card px-3 py-2 text-sm text-ink"
							data-testid="pr-watcher-labels"
						/>
					</label>

					<label class="flex items-center gap-2 text-sm text-ink">
						<input
							v-model="form.skip_drafts"
							type="checkbox"
							:disabled="!canManage || busy"
							data-testid="pr-watcher-skip-drafts"
						/>
						<span>{{ $t('settings.githubPrWatcher.filters.skipDrafts') }}</span>
					</label>

					<label class="flex items-center gap-2 text-sm text-ink">
						<input
							v-model="form.include_bots"
							type="checkbox"
							:disabled="!canManage || busy"
							data-testid="pr-watcher-include-bots"
						/>
						<span>{{
							$t('settings.githubPrWatcher.filters.includeBots')
						}}</span>
					</label>

					<label class="flex items-center gap-2 text-sm text-ink">
						<input
							v-model="form.watch_check_suite_failures"
							type="checkbox"
							:disabled="!canManage || busy"
							data-testid="pr-watcher-watch-checks"
						/>
						<span>{{
							$t('settings.githubPrWatcher.filters.watchChecks')
						}}</span>
					</label>
				</div>
			</SettingsSection>

			<SettingsSection :title="$t('settings.githubPrWatcher.delivery.title')">
				<div class="flex flex-col gap-4">
					<label class="flex flex-col gap-1 text-sm text-ink">
						<span>{{
							$t('settings.githubPrWatcher.delivery.personaUuid')
						}}</span>
						<input
							v-model="targetPersonaText"
							type="text"
							:disabled="!canManage || busy"
							placeholder="00000000-0000-0000-0000-000000000000"
							class="rounded-md border border-border bg-card px-3 py-2 text-sm text-ink"
							data-testid="pr-watcher-persona"
						/>
					</label>

					<label class="flex flex-col gap-1 text-sm text-ink">
						<span>{{
							$t('settings.githubPrWatcher.delivery.categoryId')
						}}</span>
						<input
							v-model="targetCategoryText"
							type="number"
							min="1"
							:disabled="!canManage || busy"
							class="w-40 rounded-md border border-border bg-card px-3 py-2 text-sm text-ink"
							data-testid="pr-watcher-category"
						/>
					</label>

					<label class="flex flex-col gap-1 text-sm text-ink">
						<span>{{ $t('settings.githubPrWatcher.delivery.chatId') }}</span>
						<input
							v-model="targetChatText"
							type="number"
							min="1"
							:disabled="!canManage || busy"
							class="w-40 rounded-md border border-border bg-card px-3 py-2 text-sm text-ink"
							data-testid="pr-watcher-chat"
						/>
					</label>
				</div>

				<div v-if="canManage" class="mt-5 flex flex-wrap gap-2">
					<Button :disabled="busy" data-testid="pr-watcher-save" @click="save">
						{{ $t('settings.githubPrWatcher.actions.save') }}
					</Button>
					<Button
						variant="outline"
						:disabled="busy"
						data-testid="pr-watcher-poll"
						@click="pollNow"
					>
						{{ $t('settings.githubPrWatcher.actions.pollNow') }}
					</Button>
				</div>
				<p v-else class="mt-4 text-sm text-ink-subtle">
					{{ $t('settings.githubPrWatcher.ownerOnly') }}
				</p>
			</SettingsSection>

			<SettingsSection :title="$t('settings.githubPrWatcher.recent.title')">
				<p v-if="deliveries.length === 0" class="text-sm text-ink-subtle">
					{{ $t('settings.githubPrWatcher.recent.empty') }}
				</p>
				<ul v-else class="divide-y divide-border text-sm">
					<li
						v-for="item in deliveries"
						:key="item.id"
						class="flex items-center justify-between gap-3 py-2"
					>
						<div class="min-w-0 flex-1">
							<p class="truncate font-medium text-ink">
								{{ item.repo_full_name }}#{{ item.pr_number }} ·
								{{ item.head_sha.slice(0, 9) }}
							</p>
							<p class="truncate text-xs text-ink-subtle">
								{{ item.event_kind }} · {{ item.pr_author || 'unknown' }}
							</p>
						</div>
						<span v-if="item.task_id" class="text-xs text-ink-muted">
							#{{ item.task_id }}
						</span>
					</li>
				</ul>
			</SettingsSection>
		</div>
	</PageContainer>
</template>

<script setup lang="ts">
	import {
		getGithubPrWatcherConfig,
		pollGithubPrWatcherNow,
		updateGithubPrWatcherConfig,
		type GithubPrWatcherConfig,
		type GithubPrWatcherDelivery,
	} from '@/actions/tmgr/githubPrWatcher';
	import PageContainer from '@/components/layouts/PageContainer.vue';
	import PageHeader from '@/components/layouts/PageHeader.vue';
	import SettingsSection from '@/components/settings/SettingsSection.vue';
	import { Button } from '@/components/ui/button';
	import { t } from '@/i18n';
	import { computed, onMounted, reactive, ref } from 'vue';
	import { useStore } from 'vuex';

	const store = useStore();
	const loading = ref(true);
	const loaded = ref(false);
	const busy = ref(false);
	const notice = ref<{ ok: boolean; text: string } | null>(null);
	const deliveries = ref<GithubPrWatcherDelivery[]>([]);

	const form = reactive({
		enabled: false,
		repo_filter_mode: 'connected' as 'connected' | 'allowlist',
		include_bots: false,
		skip_drafts: false,
		watch_check_suite_failures: true,
		poll_interval_minutes: 10,
	});

	const repoAllowlistText = ref('');
	const ignoredAuthorsText = ref('');
	const labelFilterText = ref('');
	const targetPersonaText = ref('');
	const targetCategoryText = ref('');
	const targetChatText = ref('');

	const canManage = computed(() => {
		const userId = store.state.user?.id;
		const workspaceId = store.state.user?.settings?.find(
			(s: { key: string }) => s.key === 'current_workspace',
		)?.value;
		const ws = (store.state.workspaces || []).find(
			(w: { id: number }) => Number(w.id) === Number(workspaceId),
		);
		return Boolean(ws && userId && Number(ws.user_id) === Number(userId));
	});

	function parseList(raw: string): string[] {
		return raw
			.split(/[\n,]/)
			.map((s) => s.trim())
			.filter(Boolean);
	}

	function parseOptionalInt(raw: string): number | null {
		const trimmed = String(raw ?? '').trim();
		if (!trimmed) return null;
		const n = Number(trimmed);
		return Number.isInteger(n) && n > 0 ? n : null;
	}

	function applyConfig(cfg: GithubPrWatcherConfig) {
		form.enabled = Boolean(cfg.enabled);
		form.repo_filter_mode = cfg.repo_filter_mode || 'connected';
		form.include_bots = Boolean(cfg.include_bots);
		form.skip_drafts = Boolean(cfg.skip_drafts);
		form.watch_check_suite_failures = cfg.watch_check_suite_failures !== false;
		form.poll_interval_minutes = cfg.poll_interval_minutes || 10;
		repoAllowlistText.value = (cfg.repo_allowlist || []).join('\n');
		ignoredAuthorsText.value = (cfg.ignored_authors || []).join(', ');
		labelFilterText.value = (cfg.label_filter || []).join(', ');
		targetPersonaText.value = cfg.target_persona_uuid || '';
		targetCategoryText.value =
			cfg.target_category_id != null ? String(cfg.target_category_id) : '';
		targetChatText.value =
			cfg.target_chat_id != null ? String(cfg.target_chat_id) : '';
		deliveries.value = cfg.recent_deliveries || [];
	}

	async function load() {
		loading.value = true;
		loaded.value = false;
		notice.value = null;
		try {
			applyConfig(await getGithubPrWatcherConfig());
			loaded.value = true;
		} catch {
			notice.value = {
				ok: false,
				text: t('settings.githubPrWatcher.errors.loadFailed'),
			};
		} finally {
			loading.value = false;
		}
	}

	async function save() {
		if (!loaded.value || !canManage.value) return;
		busy.value = true;
		notice.value = null;
		try {
			const updated = await updateGithubPrWatcherConfig({
				enabled: form.enabled,
				repo_filter_mode: form.repo_filter_mode,
				repo_allowlist: parseList(repoAllowlistText.value),
				ignored_authors: parseList(ignoredAuthorsText.value),
				include_bots: form.include_bots,
				skip_drafts: form.skip_drafts,
				label_filter: parseList(labelFilterText.value),
				watch_check_suite_failures: form.watch_check_suite_failures,
				target_category_id: parseOptionalInt(targetCategoryText.value),
				target_persona_uuid: targetPersonaText.value.trim() || null,
				target_chat_id: parseOptionalInt(targetChatText.value),
				poll_interval_minutes: form.poll_interval_minutes,
			});
			applyConfig(updated);
			notice.value = {
				ok: true,
				text: t('settings.githubPrWatcher.notices.saved'),
			};
		} catch {
			notice.value = {
				ok: false,
				text: t('settings.githubPrWatcher.errors.saveFailed'),
			};
		} finally {
			busy.value = false;
		}
	}

	async function pollNow() {
		busy.value = true;
		notice.value = null;
		try {
			const result = await pollGithubPrWatcherNow();
			notice.value = {
				ok: true,
				text: t('settings.githubPrWatcher.notices.polled', {
					repos: result.repos_checked,
					delivered: result.prs_delivered,
				}),
			};
			applyConfig(await getGithubPrWatcherConfig());
		} catch {
			notice.value = {
				ok: false,
				text: t('settings.githubPrWatcher.errors.pollFailed'),
			};
		} finally {
			busy.value = false;
		}
	}

	onMounted(load);
</script>
