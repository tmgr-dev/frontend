<template>
	<div class="flex flex-col gap-6">
		<SettingsSection
			:title="$t('settings.device.title')"
			:description="$t('settings.device.description')"
		>
			<template #actions>
				<Button
					v-if="!showCreateForm"
					size="sm"
					:disabled="loading"
					data-testid="pat-create-open"
					@click="openCreateForm"
				>
					<Plus class="mr-1.5 h-4 w-4" />
					{{ $t('settings.device.createKey') }}
				</Button>
			</template>

			<div class="flex flex-col gap-4">
				<form
					v-if="showCreateForm"
					class="flex flex-col gap-3 rounded-md border border-border bg-muted/40 p-4 dark:bg-muted/20"
					data-testid="pat-create-form"
					@submit.prevent="submitCreate"
				>
					<div class="grid gap-3 sm:grid-cols-2">
						<div class="flex flex-col gap-1.5">
							<Label for="pat-label">{{
								$t('settings.device.keyLabel')
							}}</Label>
							<Input
								id="pat-label"
								v-model="newLabel"
								:placeholder="$t('settings.device.keyLabelPlaceholder')"
								maxlength="100"
								required
							/>
						</div>
						<div class="flex flex-col gap-1.5">
							<Label for="pat-expiry">{{
								$t('settings.device.expiryLabel')
							}}</Label>
							<select
								id="pat-expiry"
								v-model="newExpiryDays"
								class="h-9 rounded-md border border-input bg-background px-3 text-sm text-ink focus:ring-2 focus:ring-ring focus:outline-none dark:bg-surface"
							>
								<option value="">
									{{ $t('settings.device.expiryNever') }}
								</option>
								<option value="30">
									{{ $t('settings.device.expiryDays', { days: 30 }) }}
								</option>
								<option value="90">
									{{ $t('settings.device.expiryDays', { days: 90 }) }}
								</option>
								<option value="365">
									{{ $t('settings.device.expiryDays', { days: 365 }) }}
								</option>
							</select>
						</div>
					</div>
					<div class="flex flex-wrap items-center justify-end gap-2">
						<Button
							type="button"
							variant="outline"
							size="sm"
							:disabled="creating"
							@click="closeCreateForm"
						>
							{{ $t('common.actions.cancel') }}
						</Button>
						<Button
							type="submit"
							size="sm"
							:disabled="!newLabel.trim() || creating || loading"
							data-testid="pat-create-submit"
						>
							{{ $t('settings.device.createSubmit') }}
						</Button>
					</div>
				</form>

				<div
					v-if="freshPat"
					class="flex flex-col gap-3 rounded-md border border-brand/40 bg-muted/50 p-4 dark:bg-muted/25"
					data-testid="pat-fresh-banner"
				>
					<div class="flex items-start justify-between gap-2">
						<div>
							<p class="text-sm font-semibold text-ink">
								{{
									$t('settings.device.freshTitle', {
										label: freshPat.item.label,
									})
								}}
							</p>
							<p class="text-xs text-ink-subtle">
								{{ $t('settings.device.copyNow') }}
							</p>
						</div>
						<Button variant="ghost" size="sm" @click="freshPat = null">
							{{ $t('settings.device.done') }}
						</Button>
					</div>

					<div class="flex flex-wrap items-center gap-2">
						<Input
							:type="showFreshToken ? 'text' : 'password'"
							:model-value="freshPat.token"
							class="min-w-[220px] flex-1 font-mono text-xs"
							readonly
							data-testid="pat-fresh-token"
						/>
						<Button variant="outline" size="sm" @click="copyFreshToken">
							<Check v-if="tokenCopied" class="text-status-done" />
							<Copy v-else />
							{{
								tokenCopied
									? $t('common.actions.copied')
									: $t('common.actions.copy')
							}}
						</Button>
						<Button
							variant="outline"
							size="sm"
							@click="showFreshToken = !showFreshToken"
						>
							<EyeOff v-if="showFreshToken" />
							<Eye v-else />
							{{
								showFreshToken
									? $t('settings.device.hide')
									: $t('settings.device.show')
							}}
						</Button>
					</div>

					<div
						v-if="mcpEnabled && freshSnippets && showFreshToken"
						class="flex flex-col gap-2 border-t border-border pt-3 text-xs text-ink-subtle"
					>
						<p class="font-medium text-ink">
							{{ $t('settings.device.freshSnippetsTitle') }}
						</p>
						<CommandChip :command="freshSnippets.claudeCode" />
						<pre
							class="overflow-x-auto rounded-md border border-border bg-muted px-3 py-2 font-mono text-xs whitespace-pre text-ink"
							>{{ freshSnippets.mcpJson }}</pre>
					</div>
				</div>

				<div v-if="loading" class="text-sm text-ink-subtle">
					{{ $t('settings.device.loadingKeys') }}
				</div>

				<div
					v-else-if="loadError"
					class="flex items-center justify-between gap-2 rounded-md border border-destructive/40 bg-destructive/5 p-3 text-sm text-destructive"
				>
					<span>{{ $t('settings.device.loadFailed') }}</span>
					<Button
						variant="outline"
						size="sm"
						:disabled="creating"
						@click="fetchTokens"
					>
						{{ $t('common.actions.retry') }}
					</Button>
				</div>

				<div
					v-else-if="activeTokens.length === 0 && !hasLegacyToken"
					class="rounded-md border border-dashed border-border p-4 text-sm text-ink-subtle"
					data-testid="pat-empty"
				>
					{{ $t('settings.device.emptyKeys') }}
				</div>

				<ul
					v-if="activeTokens.length > 0"
					class="divide-y divide-border flex flex-col rounded-md border border-border"
					data-testid="pat-list"
				>
					<li
						v-for="item in activeTokens"
						:key="item.id"
						class="flex flex-col gap-2 p-3 sm:flex-row sm:items-center sm:justify-between"
					>
						<div class="min-w-0 flex-1">
							<div class="flex flex-wrap items-center gap-2">
								<span class="font-medium text-ink">{{ item.label }}</span>
								<code
									class="rounded bg-muted px-1.5 py-0.5 font-mono text-xs text-ink-subtle"
									>{{ item.token_prefix }}…</code
								>
							</div>
							<div
								class="mt-1 flex flex-wrap gap-x-4 gap-y-0.5 text-xs text-ink-subtle"
							>
								<span>
									{{
										$t('settings.device.created', {
											date: formatDate(item.created_at),
										})
									}}
								</span>
								<span>
									{{
										item.last_used_at
											? $t('settings.device.lastUsed', {
													date: formatDate(item.last_used_at),
												})
											: $t('settings.device.neverUsed')
									}}
								</span>
								<span>
									{{
										item.expires_at
											? $t('settings.device.expiresAt', {
													date: formatDate(item.expires_at),
												})
											: $t('settings.device.neverExpires')
									}}
								</span>
							</div>
						</div>
						<Button
							variant="destructive"
							size="sm"
							:data-testid="`pat-revoke-${item.id}`"
							@click="confirmRevokePat(item)"
						>
							{{ $t('settings.device.revoke') }}
						</Button>
					</li>
				</ul>

				<div
					v-if="hasLegacyToken"
					class="flex flex-col gap-2 rounded-md border border-border bg-muted/40 p-3 text-sm sm:flex-row sm:items-center sm:justify-between dark:bg-muted/20"
					data-testid="pat-legacy-row"
				>
					<div>
						<p class="font-medium text-ink-subtle">
							{{ $t('settings.device.legacyTitle') }}
						</p>
						<p
							v-if="user?.smart_device_token_created_at"
							class="text-xs text-ink-subtle"
						>
							{{
								$t('settings.device.created', {
									date: formatDate(user.smart_device_token_created_at),
								})
							}}
						</p>
					</div>
					<Button
						variant="outline"
						size="sm"
						data-testid="pat-revoke-legacy"
						@click="confirmRevokeLegacy"
					>
						{{ $t('settings.device.revoke') }}
					</Button>
				</div>
			</div>
		</SettingsSection>

		<SettingsSection v-if="mcpEnabled" :title="$t('settings.device.mcp.title')">
			<div class="flex flex-col gap-3 text-sm text-ink-subtle">
				<i18n-t keypath="settings.device.mcp.intro" tag="p">
					<template #command>
						<CommandChip :command="mcpAddCommand" />
					</template>
				</i18n-t>
				<div>
					<p class="mb-1 font-medium text-ink">
						{{ $t('settings.device.mcp.serverUrl') }}
					</p>
					<code
						class="block overflow-x-auto rounded-md border border-border bg-muted px-3 py-2 font-mono text-xs text-ink"
					>
						{{ mcpUrl }}
					</code>
				</div>
				<div>
					<p class="mb-1 font-medium text-ink">
						{{ $t('settings.device.mcp.clientConfig') }}
					</p>
					<pre
						class="overflow-x-auto rounded-md border border-border bg-muted px-3 py-2 font-mono text-xs whitespace-pre text-ink"
						>{{ mcpClientConfig }}</pre>
				</div>
				<p>{{ $t('settings.device.mcp.oauth') }}</p>
				<i18n-t keypath="settings.device.mcp.notify" tag="p">
					<template #link>
						<router-link
							to="/settings/agent-notifications"
							class="text-primary hover:underline"
							>{{ $t('settings.device.mcp.notifyLink') }}</router-link
						>
					</template>
				</i18n-t>
			</div>
		</SettingsSection>

		<details
			class="rounded-lg border border-border bg-card p-4 text-card-foreground sm:p-6"
			data-testid="pat-advanced-iot"
		>
			<summary class="cursor-pointer text-sm font-semibold text-ink">
				{{ $t('settings.device.advanced.title') }}
			</summary>
			<div class="mt-3 flex flex-col gap-3 text-sm text-ink-subtle">
				<p>{{ $t('settings.device.advanced.description') }}</p>
				<code
					class="block overflow-x-auto rounded-md border border-border bg-muted px-3 py-2 font-mono text-xs text-ink"
				>
					Authorization: Bearer tmgr_...
				</code>
				<ul class="flex flex-col gap-1">
					<li>
						<a
							:href="`${docsBaseUrl}/docs/smart-devices.html`"
							target="_blank"
							rel="noopener"
							class="text-primary hover:underline"
						>
							{{ $t('settings.device.docs.api') }}
						</a>
					</li>
					<li>
						<a
							:href="`${docsBaseUrl}/docs/mcp.html`"
							target="_blank"
							rel="noopener"
							class="text-primary hover:underline"
						>
							{{ $t('settings.device.docs.mcp') }}
						</a>
					</li>
				</ul>
			</div>
		</details>
	</div>
</template>

<script lang="ts">
	import {
		createPersonalAccessToken,
		listPersonalAccessTokens,
		revokePersonalAccessToken,
		type CreatePersonalAccessTokenResponse,
		type PersonalAccessTokenItem,
	} from '@/actions/tmgr/personal-access-tokens';
	import { revokeSmartDeviceToken } from '@/actions/tmgr/smart-devices';
	import type { User } from '@/actions/tmgr/user';
	import CommandChip from '@/components/general/CommandChip.vue';
	import SettingsSection from '@/components/layouts/SettingsSection.vue';
	import { Button } from '@/components/ui/button';
	import { Input } from '@/components/ui/input';
	import { Label } from '@/components/ui/label';
	import { currentLocale, t } from '@/i18n';
	import { buildMcpSnippets } from '@/utils/mcpConnectSnippets';
	import { serverMessageFrom } from '@/utils/serverError';
	import { hasSmartDeviceToken } from '@/utils/smartDeviceToken';
	import { Check, Copy, Eye, EyeOff, Plus } from 'lucide-vue-next';
	import { defineComponent, type PropType } from 'vue';

	export default defineComponent({
		name: 'PersonalAccessTokensSection',
		components: {
			Button,
			Check,
			CommandChip,
			Copy,
			Eye,
			EyeOff,
			Input,
			Label,
			Plus,
			SettingsSection,
		},
		props: {
			user: {
				type: Object as PropType<User | null>,
				default: null,
			},
			mcpUrl: {
				type: String,
				required: true,
			},
			mcpEnabled: {
				type: Boolean,
				default: false,
			},
			docsBaseUrl: {
				type: String,
				default: '',
			},
			showConfirm: {
				type: Function as PropType<
					(title: string, body: string, action: () => Promise<void>) => void
				>,
				required: true,
			},
			showAlert: {
				type: Function as PropType<(message: string, type?: string) => void>,
				required: true,
			},
			refreshUser: {
				type: Function as PropType<() => Promise<void>>,
				required: true,
			},
		},
		emits: ['legacy-revoked'],
		data: () => ({
			tokens: [] as PersonalAccessTokenItem[],
			listGeneration: 0,
			listLoaded: false,
			loading: true,
			loadError: false,
			showCreateForm: false,
			newLabel: '',
			newExpiryDays: '',
			creating: false,
			freshPat: null as CreatePersonalAccessTokenResponse | null,
			showFreshToken: false,
			tokenCopied: false,
		}),
		computed: {
			activeTokens(): PersonalAccessTokenItem[] {
				return this.tokens.filter((item) => !item.revoked_at);
			},
			hasLegacyToken(): boolean {
				return hasSmartDeviceToken(this.user);
			},
			freshSnippets() {
				if (!this.freshPat?.token) return null;
				return buildMcpSnippets({
					token: this.freshPat.token,
					mcpUrl: this.mcpUrl,
				});
			},
			mcpAddCommand(): string {
				return `claude mcp add --transport http tmgr ${this.mcpUrl} --header "Authorization: Bearer <token>"`;
			},
			mcpClientConfig(): string {
				return JSON.stringify(
					{
						mcpServers: {
							tmgr: {
								type: 'http',
								url: this.mcpUrl,
								headers: {
									Authorization: 'Bearer <paste token>',
								},
							},
						},
					},
					null,
					2,
				);
			},
		},
		created() {
			void this.fetchTokens();
		},
		methods: {
			async fetchTokens() {
				if (this.creating) return;
				const gen = ++this.listGeneration;
				this.loading = true;
				this.loadError = false;
				try {
					const items = await listPersonalAccessTokens();
					if (gen !== this.listGeneration) return;
					this.tokens = items;
					this.listLoaded = true;
				} catch {
					if (gen === this.listGeneration) {
						this.loadError = true;
					}
				} finally {
					if (gen === this.listGeneration) {
						this.loading = false;
					}
				}
			},
			openCreateForm() {
				this.showCreateForm = true;
				this.newLabel = '';
				this.newExpiryDays = '';
			},
			closeCreateForm() {
				this.showCreateForm = false;
				this.newLabel = '';
				this.newExpiryDays = '';
			},
			async submitCreate() {
				const label = this.newLabel.trim();
				if (!label || this.creating || this.loading) return;
				this.creating = true;
				try {
					const expiresInDays = this.newExpiryDays
						? Number(this.newExpiryDays)
						: undefined;
					const created = await createPersonalAccessToken({
						label,
						...(expiresInDays ? { expires_in_days: expiresInDays } : {}),
					});
					this.freshPat = created;
					this.showFreshToken = false;
					this.tokenCopied = false;
					++this.listGeneration;
					if (created?.item && this.listLoaded) {
						this.tokens = [
							created.item,
							...this.tokens.filter((row) => row.id !== created.item.id),
						];
						this.loading = false;
						this.loadError = false;
					} else {
						this.creating = false;
						await this.fetchTokens();
						if (created?.item) {
							this.tokens = [
								created.item,
								...this.tokens.filter((row) => row.id !== created.item.id),
							];
						}
					}
					this.closeCreateForm();
					this.showAlert(t('settings.device.generated'));
				} catch (error) {
					this.showAlert(
						serverMessageFrom(error, t('settings.device.generateFailed')),
						'error',
					);
				} finally {
					this.creating = false;
				}
			},
			async copyFreshToken() {
				if (!this.freshPat?.token) return;
				try {
					await navigator.clipboard.writeText(this.freshPat.token);
					this.tokenCopied = true;
					setTimeout(() => {
						this.tokenCopied = false;
					}, 2000);
				} catch {
					this.showAlert(t('settings.device.copyFailed'), 'error');
				}
			},
			confirmRevokePat(item: PersonalAccessTokenItem) {
				this.showConfirm(
					t('settings.device.revokeTitle'),
					t('settings.device.revokeKeyBody', { label: item.label }),
					async () => {
						try {
							await revokePersonalAccessToken(item.id);
							++this.listGeneration;
							this.tokens = this.tokens.filter((row) => row.id !== item.id);
							if (this.freshPat?.item?.id === item.id) {
								this.freshPat = null;
							}
							this.showAlert(t('settings.device.revoked'));
						} catch (error) {
							this.showAlert(
								serverMessageFrom(error, t('settings.device.revokeFailed')),
								'error',
							);
						}
					},
				);
			},
			confirmRevokeLegacy() {
				this.showConfirm(
					t('settings.device.revokeTitle'),
					t('settings.device.revokeBody'),
					async () => {
						try {
							await revokeSmartDeviceToken();
							this.$emit('legacy-revoked');
							this.showAlert(t('settings.device.revoked'));
							await this.refreshUser();
						} catch (error) {
							this.showAlert(
								serverMessageFrom(error, t('settings.device.revokeFailed')),
								'error',
							);
						}
					},
				);
			},
			formatDate(dateString?: string | null): string {
				if (!dateString) return '';
				return new Date(dateString).toLocaleDateString(currentLocale(), {
					year: 'numeric',
					month: 'short',
					day: 'numeric',
				});
			},
		},
	});
</script>
