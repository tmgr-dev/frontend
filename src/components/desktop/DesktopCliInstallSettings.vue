<template>
	<SettingsSection v-if="visible" :title="$t('desktop.cliInstall.title')">
		<div class="flex flex-col gap-4">
			<SettingsRow
				v-slot="{ labelId, descriptionId }"
				:label="$t('desktop.cliInstall.label')"
				:description="stateText"
			>
				<Button
					v-if="showButton"
					variant="outline"
					size="sm"
					:disabled="busy"
					:aria-labelledby="labelId"
					:aria-describedby="descriptionId"
					data-testid="cli-install-button"
					@click="install"
				>
					{{ buttonLabel }}
				</Button>
			</SettingsRow>
			<template v-if="status && status.supported">
				<div v-if="pathHint" class="text-sm text-ink-subtle">
					<p>{{ $t('desktop.cliInstall.pathHint') }}</p>
					<CommandText :text="pathHint" />
				</div>
				<p
					v-if="status.shadowedBy"
					class="rounded border border-amber-500 bg-amber-50 p-2 text-xs text-amber-900 dark:bg-amber-950 dark:text-amber-200"
					data-testid="cli-install-shadowed"
				>
					{{ $t('desktop.cliInstall.shadowedBy', { path: status.shadowedBy }) }}
				</p>
				<label
					v-if="status.service === 'none' && showButton"
					class="flex items-center gap-2 text-sm text-ink"
				>
					<input
						v-model="registerService"
						type="checkbox"
						data-testid="cli-register-service"
					/>
					{{ $t('desktop.cliInstall.registerService') }}
				</label>
			</template>
			<ul
				v-if="result && result.warnings.length"
				class="flex flex-col gap-1 text-sm text-amber-900 dark:text-amber-200"
				data-testid="cli-install-warnings"
			>
				<li v-for="warning in result.warnings" :key="warning">
					{{ warning }}
				</li>
			</ul>
			<p
				v-if="error || (result && result.outcome === 'failed')"
				class="text-sm text-destructive"
				role="alert"
				data-testid="cli-install-error"
			>
				{{ error || result.message }}
			</p>
			<p
				v-else-if="result"
				class="text-sm text-ink"
				data-testid="cli-install-result"
			>
				{{ result.message }}
			</p>
		</div>

		<Dialog
			:open="pending !== null"
			@update:open="(open) => !open && settle(false)"
		>
			<DialogContent data-testid="cli-install-confirm">
				<DialogHeader>
					<DialogTitle>{{
						$t('desktop.cliInstall.confirm.title')
					}}</DialogTitle>
					<DialogDescription>
						<ul class="flex flex-col gap-1">
							<li v-for="need in pending ? pending.needs : []" :key="need">
								{{ needText(need) }}
							</li>
						</ul>
					</DialogDescription>
				</DialogHeader>
				<DialogFooter>
					<Button variant="outline" @click="settle(false)">{{
						$t('common.actions.cancel')
					}}</Button>
					<Button
						data-testid="cli-install-confirm-submit"
						@click="settle(true)"
					>
						{{ $t('desktop.cliInstall.confirm.action') }}
					</Button>
				</DialogFooter>
			</DialogContent>
		</Dialog>
	</SettingsSection>
</template>

<script>
	import CommandText from '@/components/general/CommandText.vue';
	import SettingsRow from '@/components/layouts/SettingsRow.vue';
	import SettingsSection from '@/components/layouts/SettingsSection.vue';
	import { Button } from '@/components/ui/button';
	import {
		Dialog,
		DialogContent,
		DialogDescription,
		DialogFooter,
		DialogHeader,
		DialogTitle,
	} from '@/components/ui/dialog';
	import { isRunnerSupported } from '@/runner/api';
	import {
		cliInstallRowVisible,
		cliInstallStatus,
		cliPathHint,
		installCliTool,
	} from '@/utils/cliInstall';
	import { defineComponent } from 'vue';

	export default defineComponent({
		name: 'DesktopCliInstallSettings',
		components: {
			Button,
			CommandText,
			Dialog,
			DialogContent,
			DialogDescription,
			DialogFooter,
			DialogHeader,
			DialogTitle,
			SettingsRow,
			SettingsSection,
		},
		data() {
			return {
				status: null,
				result: null,
				error: '',
				busy: false,
				registerService: false,
				pending: null,
				resolvePending: null,
			};
		},
		computed: {
			visible() {
				return cliInstallRowVisible(this.status);
			},
			showButton() {
				return (
					Boolean(this.status?.supported) &&
					!['notBundled', 'newerInstalled'].includes(this.status.state)
				);
			},
			buttonLabel() {
				return this.status?.state === 'updateAvailable'
					? this.$t('desktop.cliInstall.update')
					: this.$t('desktop.cliInstall.install');
			},
			pathHint() {
				return this.status ? cliPathHint(this.status) : null;
			},
			stateText() {
				const status = this.status;
				if (!status) return '';
				if (!status.supported) return status.reason ?? '';
				const path = status.installedPath;
				const installed = status.installedVersion ?? '';
				const bundled = status.bundledVersion ?? '';
				switch (status.state) {
					case 'notBundled':
						return this.$t('desktop.cliInstall.states.notBundled');
					case 'missing':
						return this.$t('desktop.cliInstall.states.missing', { path });
					case 'upToDate':
						return this.$t('desktop.cliInstall.states.upToDate', {
							version: installed,
							path,
						});
					case 'updateAvailable':
						return this.$t('desktop.cliInstall.states.updateAvailable', {
							installed,
							bundled,
							path,
						});
					case 'newerInstalled':
						return this.$t('desktop.cliInstall.states.newerInstalled', {
							installed,
							path,
						});
					case 'foreign':
						return this.$t('desktop.cliInstall.states.foreign', { path });
					default:
						return '';
				}
			},
		},
		async mounted() {
			if (!isRunnerSupported()) return;
			await this.refresh();
		},
		methods: {
			async refresh() {
				try {
					this.status = await cliInstallStatus();
				} catch (failure) {
					this.error = String(failure?.message ?? failure);
				}
			},
			async install() {
				this.busy = true;
				this.error = '';
				this.result = null;
				try {
					this.result = await installCliTool(this.registerService, (pending) =>
						this.confirm(pending),
					);
					await this.refresh();
				} catch (failure) {
					this.error = String(failure?.message ?? failure);
				} finally {
					this.busy = false;
				}
			},
			confirm(pending) {
				this.pending = pending;
				return new Promise((resolve) => {
					this.resolvePending = resolve;
				});
			},
			settle(accepted) {
				const resolve = this.resolvePending;
				this.pending = null;
				this.resolvePending = null;
				resolve?.(accepted);
			},
			needText(need) {
				if (need === 'replaceBinary') {
					return this.$t('desktop.cliInstall.confirm.replaceBinary', {
						path: this.status.installedPath,
					});
				}
				return this.$t('desktop.cliInstall.confirm.repointService', {
					path: this.status.servicePath ?? '',
				});
			},
		},
	});
</script>
