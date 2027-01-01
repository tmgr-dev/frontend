<template>
	<component
		:is="standalone ? 'PageContainer' : 'div'"
		:width="standalone ? 'narrow' : undefined"
	>
		<PageHeader v-if="standalone" :title="$t('settingsPages.profile.title')" />
		<div
			v-if="loadUserError"
			role="alert"
			class="mb-6 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-destructive/30 bg-destructive/5 px-4 py-3 text-sm text-ink dark:border-destructive/40 dark:bg-destructive/10"
		>
			<span>{{ loadUserError }}</span>
			<Button
				variant="outline"
				size="sm"
				:disabled="loadingUser"
				@click="loadUserProfile"
			>
				{{ $t('common.actions.retry') }}
			</Button>
		</div>
		<div
			v-if="loadingUser && !user.id"
			role="status"
			aria-live="polite"
			class="flex flex-col gap-6"
		>
			<div class="rounded-lg border border-line bg-surface p-6">
				<div class="flex items-center gap-4">
					<Skeleton class="size-[72px] rounded-full" />
					<div class="flex flex-col gap-2">
						<Skeleton class="h-8 w-36" />
						<Skeleton class="h-3.5 w-48" />
					</div>
				</div>
			</div>
			<div class="space-y-4 rounded-lg border border-line bg-surface p-6">
				<Skeleton class="h-4 w-24" />
				<Skeleton class="h-9 w-full max-w-sm" />
				<Skeleton class="h-4 w-24" />
				<Skeleton class="h-9 w-full max-w-sm" />
			</div>
			<span class="sr-only">{{ $t('common.states.loadingAccount') }}</span>
		</div>
		<div v-else class="flex flex-col gap-6">
			<SettingsSection :title="$t('settingsPages.profile.pictureTitle')">
				<div class="flex items-center gap-4">
					<UserAvatar
						:key="avatarKey"
						:user-id="user.id ?? 0"
						:name="user.name ?? ''"
						:has-avatar="user.has_avatar ?? false"
						:size="72"
					/>
					<div class="flex flex-col gap-2">
						<input
							ref="avatarInput"
							type="file"
							accept="image/png,image/jpeg,image/webp,image/gif"
							class="hidden"
							@change="onAvatarPicked"
						/>
						<div class="flex flex-wrap gap-2">
							<Button
								variant="outline"
								size="sm"
								:disabled="avatarBusy"
								@click="$refs.avatarInput.click()"
							>
								{{
									avatarBusy
										? $t('settingsPages.profile.uploading')
										: $t('settingsPages.profile.changePicture')
								}}
							</Button>
							<Button
								v-if="user.has_avatar"
								variant="ghost"
								size="sm"
								:disabled="avatarBusy"
								@click="dropAvatar"
							>
								{{ $t('common.actions.remove') }}
							</Button>
						</div>
						<AvatarCropModal
							v-if="cropFile"
							:file="cropFile"
							@confirm="uploadAvatar"
							@cancel="cropFile = null"
							@error="onCropError"
						/>
						<p v-if="avatarError" class="text-xs text-destructive">
							{{ avatarError }}
						</p>
						<p class="text-xs text-ink-subtle">
							{{ $t('settingsPages.profile.acceptedFormats') }}
						</p>
					</div>
				</div>
			</SettingsSection>

			<SettingsSection :title="$t('settingsPages.profile.accountTitle')">
				<div class="flex max-w-sm flex-col gap-4">
					<div class="flex flex-col gap-1.5">
						<Label for="profile-name">{{
							$t('settingsPages.profile.name')
						}}</Label>
						<Input id="profile-name" v-model="user.name" autocomplete="name" />
						<p v-if="errors.name" class="text-xs text-destructive">
							{{ errors.name[0] }}
						</p>
					</div>
					<div
						v-if="isPlaceholderEmail"
						class="flex flex-col gap-3 rounded-lg border border-line bg-surface p-4"
						data-testid="bind-email-section"
					>
						<div class="flex flex-col gap-1">
							<Label for="profile-bind-email">{{
								$t('settingsPages.profile.bindEmailTitle')
							}}</Label>
							<p class="text-xs text-ink-subtle">
								{{ $t('settingsPages.profile.bindEmailDescription') }}
							</p>
						</div>
						<div class="flex flex-col gap-2 sm:flex-row sm:items-center">
							<Input
								id="profile-bind-email"
								v-model="bindEmailInput"
								type="email"
								autocomplete="email"
								:placeholder="$t('settingsPages.profile.bindEmailPlaceholder')"
								:disabled="bindEmailSending"
								data-testid="bind-email-input"
								@keyup.enter="sendBindEmail"
							/>
							<Button
								type="button"
								variant="outline"
								class="shrink-0"
								:disabled="bindEmailSending"
								data-testid="bind-email-submit"
								@click="sendBindEmail"
							>
								{{
									bindEmailSending
										? $t('settingsPages.profile.bindEmailSending')
										: $t('settingsPages.profile.bindEmailSubmit')
								}}
							</Button>
						</div>
						<p
							v-if="bindEmailSentTo"
							role="status"
							class="text-xs text-ink"
							data-testid="bind-email-sent"
						>
							{{
								$t('settingsPages.profile.bindEmailSent', {
									email: bindEmailSentTo,
								})
							}}
						</p>
						<p
							v-if="bindEmailError"
							role="alert"
							class="text-xs text-destructive"
							data-testid="bind-email-error"
						>
							{{ bindEmailError }}
						</p>
					</div>
					<div v-else-if="user.email" class="flex flex-col gap-1.5">
						<Label for="profile-email">{{
							$t('settingsPages.profile.email')
						}}</Label>
						<Input id="profile-email" :model-value="user.email" disabled />
						<p class="text-xs text-ink-subtle">
							{{ $t('settingsPages.profile.emailReadonly') }}
						</p>
					</div>
				</div>
				<div class="mt-6 border-t border-border pt-6">
					<h3 class="text-sm font-semibold text-ink">
						{{
							isSettingPassword
								? $t('settingsPages.profile.setPassHeading')
								: $t('settingsPages.profile.changePassword')
						}}
					</h3>
					<p class="mt-1 text-sm text-ink-subtle">
						{{
							isSettingPassword
								? $t('settingsPages.profile.setPasswordHint')
								: $t('settingsPages.profile.leaveBlank')
						}}
					</p>
					<p
						v-if="tokensRevoked"
						class="mt-2 text-sm text-ink-subtle"
						data-testid="tokens-revoked-notice"
					>
						{{ tokensRevokedNotice }}
					</p>
				</div>
				<div class="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-2">
					<div
						v-if="!isSettingPassword"
						class="flex flex-col gap-1.5 sm:col-span-2"
						data-testid="current-password-field"
					>
						<Label for="profile-current-password">{{
							$t('settingsPages.profile.currentPassword')
						}}</Label>
						<Input
							id="profile-current-password"
							v-model="user.current_password"
							type="password"
							autocomplete="current-password"
						/>
						<p
							v-if="errors?.current_password"
							class="text-xs text-destructive"
							data-testid="current-password-error"
						>
							{{ errors.current_password[0] }}
						</p>
					</div>
					<div class="flex flex-col gap-1.5">
						<Label for="profile-password">{{
							$t('settingsPages.profile.newPassword')
						}}</Label>
						<Input
							id="profile-password"
							v-model="user.password"
							type="password"
							autocomplete="new-password"
						/>
						<p v-if="errors?.password" class="text-xs text-destructive">
							{{ errors.password[0] }}
						</p>
					</div>
					<div class="flex flex-col gap-1.5">
						<Label for="profile-password-confirmation">
							{{ $t('settingsPages.profile.confirmPassword') }}
						</Label>
						<Input
							id="profile-password-confirmation"
							v-model="user.password_confirmation"
							type="password"
							autocomplete="new-password"
						/>
						<p
							v-if="errors.password_confirmation"
							class="text-xs text-destructive"
						>
							{{ errors.password_confirmation[0] }}
						</p>
					</div>
					<p
						v-if="!isSettingPassword"
						class="text-xs text-ink-subtle sm:col-span-2"
					>
						{{ $t('settingsPages.profile.socialHint') }}
					</p>
				</div>
				<label
					v-if="user.password"
					for="profile-logout-other-sessions"
					class="mt-4 flex items-start gap-2 text-sm text-ink"
				>
					<input
						id="profile-logout-other-sessions"
						v-model="logoutOtherSessions"
						type="checkbox"
						class="mt-0.5 accent-primary"
						data-testid="logout-other-sessions"
					/>
					<span>
						{{ $t('settingsPages.profile.signOutOthers') }}
						<span class="block text-xs text-ink-subtle">
							{{ $t('settingsPages.profile.signOutOthersHint') }}
						</span>
					</span>
				</label>
				<template #footer>
					<Button :disabled="saving" @click="saveUser">
						{{
							saving
								? $t('common.actions.saving')
								: isSettingPassword && user.password
									? $t('settingsPages.profile.setPassHeading')
									: $t('common.actions.save')
						}}
					</Button>
				</template>
			</SettingsSection>

			<SignedInDevices />

			<SettingsSection
				tone="danger"
				:title="$t('settingsPages.profile.agentTitle')"
				:description="$t('settingsPages.profile.agentDescription')"
			>
				<template #actions>
					<Button
						variant="destructive"
						size="sm"
						:disabled="revokingAllTokens"
						@click="revokeAllPersonaTokens"
					>
						{{
							revokingAllTokens
								? $t('settingsPages.profile.revoking')
								: $t('settingsPages.profile.revokeAll')
						}}
					</Button>
				</template>
			</SettingsSection>
		</div>
	</component>
</template>

<script>
	import {
		forgetAvatar,
		removeAvatar,
		storeAvatar,
	} from '@/actions/tmgr/avatars';
	import { presignUpload, putToStorage } from '@/actions/tmgr/files';
	import { revokeAllMyPersonaTokens } from '@/actions/tmgr/personas';
	import {
		bindUserEmail,
		getUser,
		hasPlaceholderEmail,
		updateUser,
	} from '@/actions/tmgr/user';
	import SignedInDevices from '@/components/devices/SignedInDevices.vue';
	import UserAvatar from '@/components/general/UserAvatar.vue';
	import PageContainer from '@/components/layouts/PageContainer.vue';
	import PageHeader from '@/components/layouts/PageHeader.vue';
	import SettingsSection from '@/components/layouts/SettingsSection.vue';
	import AvatarCropModal from '@/components/profile/AvatarCropModal.vue';
	import { Button } from '@/components/ui/button';
	import { Input } from '@/components/ui/input';
	import { Label } from '@/components/ui/label';
	import { Skeleton } from '@/components/ui/skeleton';
	import { toast } from '@/components/ui/toast';
	import { setDocumentTitle } from '@/composable/useDocumentTitle';
	import { t } from '@/i18n';
	import { formatApiError, isAbortError } from '@/utils/apiError';

	export default {
		name: 'Profile',
		components: {
			UserAvatar,
			AvatarCropModal,
			PageContainer,
			PageHeader,
			SettingsSection,
			SignedInDevices,
			Button,
			Input,
			Label,
			Skeleton,
		},
		props: {
			standalone: {
				type: Boolean,
				default: true,
			},
		},
		emits: ['password-changed'],
		data: () => ({
			user: {
				name: null,
				password: null,
				password_confirmation: null,
				current_password: null,
			},
			errors: {},
			avatarBusy: false,
			avatarError: null,
			cropFile: null,
			revokingAllTokens: false,
			saving: false,
			loadingUser: false,
			loadUserError: null,
			profileDisposed: false,
			logoutOtherSessions: true,
			tokensRevoked: false,
			bindEmailInput: '',
			bindEmailSending: false,
			bindEmailSentTo: null,
			bindEmailError: null,
			// Bumped after an upload so the avatar re-reads its link instead of the cached one.
			avatarKey: 0,
		}),
		async mounted() {
			setDocumentTitle(t('settingsPages.profile.title'));
			if (this.$store.state.user?.id) {
				this.user = { ...this.user, ...this.$store.state.user };
			}
			await this.loadUserProfile();
		},
		beforeUnmount() {
			this.profileDisposed = true;
		},
		computed: {
			isSettingPassword() {
				return this.user.has_password === false;
			},
			tokensRevokedNotice: () => t('settingsPages.profile.tokensRevokedNotice'),
			isPlaceholderEmail() {
				return hasPlaceholderEmail(this.user);
			},
		},
		methods: {
			async loadUserProfile() {
				this.loadingUser = true;
				this.loadUserError = null;
				try {
					const loaded = await getUser();
					if (!this.profileDisposed && loaded) {
						this.user = { ...this.user, ...loaded };
					}
				} catch (error) {
					if (this.profileDisposed || isAbortError(error)) return;
					this.loadUserError = formatApiError(
						error,
						t('common.errors.loadAccount'),
					);
				} finally {
					if (!this.profileDisposed) this.loadingUser = false;
				}
			},
			async onAvatarPicked(event) {
				const file = event.target.files?.[0];
				event.target.value = '';

				if (!file) {
					return;
				}

				this.avatarError = null;

				if (!file.type.startsWith('image/')) {
					this.avatarError = t('settingsPages.profile.pickImage');
					return;
				}

				this.cropFile = file;
			},
			onCropError() {
				this.cropFile = null;
				this.avatarError = t('settingsPages.profile.readFailed');
			},
			async uploadAvatar(file) {
				this.cropFile = null;
				this.avatarBusy = true;
				this.avatarError = null;

				try {
					// The same presign the attachments use; only the claim below is avatar-specific.
					const target = await presignUpload(file);
					await putToStorage(target, file);
					await storeAvatar(target.key);
					this.user = { ...this.user, has_avatar: true };
					forgetAvatar(this.user.id);
					this.avatarKey += 1;
				} catch (error) {
					this.avatarError =
						error.response?.data?.message ??
						t('settingsPages.profile.uploadFailed');
				} finally {
					this.avatarBusy = false;
				}
			},
			async dropAvatar() {
				this.avatarBusy = true;
				this.avatarError = null;

				try {
					await removeAvatar();
					this.user = { ...this.user, has_avatar: false };
					forgetAvatar(this.user.id);
					this.avatarKey += 1;
				} catch (error) {
					this.avatarError =
						error.response?.data?.message ??
						t('settingsPages.profile.removeFailed');
				} finally {
					this.avatarBusy = false;
				}
			},
			async saveUser() {
				this.saving = true;
				const passwordChanged = !!this.user.password;
				const wasSettingPassword = this.user.has_password === false;
				try {
					const updated = await updateUser(this.user, {
						logoutOtherSessions: this.logoutOtherSessions,
					});
					if (updated && typeof updated === 'object')
						this.user = { ...this.user, ...updated };
					if (passwordChanged && updated?.has_password === undefined)
						this.user.has_password = true;
					this.user.password = null;
					this.user.password_confirmation = null;
					this.user.current_password = null;
					this.errors = {};
					if (passwordChanged) {
						this.tokensRevoked = true;
						this.$emit('password-changed');
						toast({
							title: wasSettingPassword
								? t('settingsPages.profile.passwordSet')
								: t('settingsPages.profile.passwordChanged'),
							description: this.tokensRevokedNotice,
						});
					} else {
						toast({
							title: t('settingsPages.profile.savedTitle'),
							description: t('settingsPages.profile.savedDescription'),
						});
					}
				} catch (error) {
					const data = error.response?.data;
					this.errors = data?.errors ?? {};
					if (
						!this.errors.current_password &&
						/current password/i.test(data?.message ?? '')
					)
						this.errors = { ...this.errors, current_password: [data.message] };
					if (!Object.keys(this.errors).length)
						toast({
							title: t('settingsPages.profile.errorTitle'),
							description:
								data?.message || t('settingsPages.profile.saveFailed'),
							variant: 'destructive',
						});
				} finally {
					this.saving = false;
				}
			},
			async sendBindEmail() {
				const email = String(this.bindEmailInput ?? '').trim();
				if (!email) {
					this.bindEmailError = t(
						'settingsPages.profile.bindEmailErrors.invalid_email',
					);
					return;
				}
				this.bindEmailSending = true;
				this.bindEmailError = null;
				try {
					const result = await bindUserEmail(email);
					const sentEmail = result?.pending_email || email;
					this.bindEmailSentTo = sentEmail;
					toast({
						title: t('settingsPages.profile.bindEmailSentTitle'),
						description: t('settingsPages.profile.bindEmailSent', {
							email: sentEmail,
						}),
					});
				} catch (error) {
					const data = error.response?.data;
					const code = data?.error;
					if (code === 'email_taken') {
						this.bindEmailError = t(
							'settingsPages.profile.bindEmailErrors.email_taken',
						);
					} else if (code === 'invalid_email') {
						this.bindEmailError = t(
							'settingsPages.profile.bindEmailErrors.invalid_email',
						);
					} else if (code === 'reserved_email') {
						this.bindEmailError = t(
							'settingsPages.profile.bindEmailErrors.reserved_email',
						);
					} else if (code === 'email_already_bound') {
						this.bindEmailError = t(
							'settingsPages.profile.bindEmailErrors.email_already_bound',
						);
					} else {
						this.bindEmailError =
							data?.message ||
							t('settingsPages.profile.bindEmailErrors.generic');
					}
				} finally {
					this.bindEmailSending = false;
				}
			},
			async revokeAllPersonaTokens() {
				if (!window.confirm(t('settingsPages.profile.confirmRevokeAll')))
					return;
				this.revokingAllTokens = true;
				try {
					await revokeAllMyPersonaTokens();
					toast({
						title: t('settingsPages.profile.doneTitle'),
						description: t('settingsPages.profile.allRevoked'),
					});
				} catch {
					toast({
						title: t('settingsPages.profile.errorTitle'),
						description: t('settingsPages.profile.revokeFailed'),
						variant: 'destructive',
					});
				} finally {
					this.revokingAllTokens = false;
				}
			},
		},
	};
</script>
