<template>
	<component :is="compact ? 'div' : SidebarMenuItem">
		<DropdownMenu :open="open" @update:open="open = $event">
			<DropdownMenuTrigger as-child>
				<button
					v-if="compact"
					type="button"
					data-testid="rail-user-menu"
					data-tour="nav.user-menu"
					:title="user?.name"
					:aria-label="$t('nav.sidebar.profile')"
					class="mx-auto flex size-9 shrink-0 items-center justify-center rounded-full transition-colors hover:bg-sidebar-accent focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden data-[state=open]:bg-sidebar-accent"
				>
					<UserAvatar
						v-if="!isLoadingProfile"
						:user-id="user?.id ?? 0"
						:name="user?.name ?? ''"
						:has-avatar="user?.has_avatar ?? false"
						:size="32"
					/>
					<Skeleton
						v-else
						class="size-8 rounded-full"
						:aria-label="$t('common.states.loadingAccount')"
					/>
				</button>
				<SidebarMenuButton
					v-else
					size="lg"
					data-tour="nav.user-menu"
					class="data-[state=open]:bg-sidebar-accent data-[state=open]:text-sidebar-accent-foreground"
				>
					<template v-if="isLoadingProfile">
						<Skeleton class="size-8 shrink-0 rounded-full" />
						<div class="grid flex-1 gap-1.5 text-left">
							<Skeleton class="h-3.5 w-24" />
							<Skeleton class="h-3 w-32" />
						</div>
						<span class="sr-only">{{
							$t('common.states.loadingAccount')
						}}</span>
					</template>
					<template v-else>
						<UserAvatar
							:user-id="user?.id ?? 0"
							:name="user?.name ?? ''"
							:has-avatar="user?.has_avatar ?? false"
							:size="32"
						/>
						<div class="grid flex-1 text-left text-sm leading-tight">
							<span class="flex items-center gap-1.5">
								<span class="truncate font-semibold">{{ user.name }}</span>
								<span
									v-if="isLocalOnly"
									data-testid="local-badge"
									class="shrink-0 rounded bg-muted px-1.5 py-0.5 text-2xs font-medium text-muted-foreground"
									>{{ $t('nav.sidebar.local') }}</span
								>
							</span>
							<span v-if="!isLocalOnly" class="truncate text-xs">{{
								user.email
							}}</span>
						</div>
						<ChevronsUpDown class="ml-auto size-4" />
					</template>
				</SidebarMenuButton>
			</DropdownMenuTrigger>

			<DropdownMenuContent
				:class="[
					'min-w-56 rounded-lg',
					compact ? 'w-60' : 'w-(--radix-dropdown-menu-trigger-width)',
				]"
				:side="compact ? 'right' : 'bottom'"
				align="end"
				:side-offset="4"
			>
				<DropdownMenuLabel class="p-0 font-normal">
					<div class="flex items-center gap-2 px-1 py-1.5 text-left text-sm">
						<UserAvatar
							:user-id="user?.id ?? 0"
							:name="user?.name ?? ''"
							:has-avatar="user?.has_avatar ?? false"
							:size="32"
						/>
						<div class="grid flex-1 text-left text-sm leading-tight">
							<span class="truncate font-semibold">
								{{ user.name }}
							</span>
							<span v-if="!isLocalOnly" class="truncate text-xs">{{
								user.email
							}}</span>
						</div>
					</div>
				</DropdownMenuLabel>

				<DropdownMenuSeparator />

				<template v-if="compact && isLocalOnly">
					<DropdownMenuItem
						class="cursor-pointer"
						data-testid="sidebar-create-account"
						data-tour="nav.create-account"
						@click="go({ name: 'Register' })"
					>
						<UserPlus /> {{ $t('nav.sidebar.createAccount') }}
					</DropdownMenuItem>
					<DropdownMenuSeparator />
				</template>

				<DropdownMenuGroup>
					<DropdownMenuItem
						@click="go('/settings?tab=profile')"
						class="cursor-pointer"
					>
						<BadgeCheck /> {{ $t('nav.sidebar.profile') }}
					</DropdownMenuItem>
					<DropdownMenuItem
						@click="go('/settings/sections')"
						class="cursor-pointer"
					>
						<Settings2 /> {{ $t('nav.sidebar.settings') }}
					</DropdownMenuItem>
					<DropdownMenuItem
						v-if="!isLocalOnly"
						@click="go('/recap/2026')"
						class="cursor-pointer"
					>
						<Sparkles class="text-[#f75e54]" />
						{{ $t('nav.sidebar.yearRecap') }}
					</DropdownMenuItem>
					<DropdownMenuItem
						v-if="activeWorkspace?.code && hubHidden"
						data-tour="nav.getting-started"
						@click="go(`/${activeWorkspace.code}/getting-started`)"
						class="cursor-pointer"
					>
						<LifeBuoy /> {{ $t('nav.sidebar.gettingStarted') }}
					</DropdownMenuItem>
					<DropdownMenuItem>
						<DarkMode />
					</DropdownMenuItem>
					<LanguageMenuItem />
				</DropdownMenuGroup>

				<template v-if="!isLocalOnly">
					<DropdownMenuSeparator />

					<DropdownMenuItem class="cursor-pointer" @click="logout">
						<LogOut /> {{ $t('nav.sidebar.logout') }}
					</DropdownMenuItem>
				</template>
			</DropdownMenuContent>
		</DropdownMenu>
	</component>
</template>

<script lang="ts">
	import { logout as logoutAction } from '@/actions/tmgr/auth.ts';
	import { userLoading } from '@/actions/tmgr/user';
	import DarkMode from '@/components/general/DarkMode.vue';
	import LanguageMenuItem from '@/components/general/LanguageMenuItem.vue';
	import UserAvatar from '@/components/general/UserAvatar.vue';
	import {
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuGroup,
		DropdownMenuItem,
		DropdownMenuLabel,
		DropdownMenuSeparator,
		DropdownMenuTrigger,
	} from '@/components/ui/dropdown-menu';
	import { SidebarMenuButton, SidebarMenuItem } from '@/components/ui/sidebar';
	import { Skeleton } from '@/components/ui/skeleton';
	import { useDockedSuspend } from '@/components/desktop/rail/dockedSuspend';
	import { afterLeavingDocked } from '@/components/desktop/rail/screenCommands';
	import { injectWorkspaceSwitcher } from '@/composable/useWorkspaceSwitcher';
	import store from '@/store';
	import { useTours } from '@/tours/useTours';
	import {
		BadgeCheck,
		ChevronsUpDown,
		LifeBuoy,
		LogOut,
		Settings2,
		Sparkles,
		UserPlus,
	} from 'lucide-vue-next';
	import { computed, defineComponent, markRaw, ref } from 'vue';
	import { useRouter, type RouteLocationRaw } from 'vue-router';

	export default defineComponent({
		name: 'UserMenu',
		components: {
			BadgeCheck,
			ChevronsUpDown,
			DarkMode,
			DropdownMenu,
			DropdownMenuContent,
			DropdownMenuGroup,
			DropdownMenuItem,
			DropdownMenuLabel,
			DropdownMenuSeparator,
			DropdownMenuTrigger,
			LanguageMenuItem,
			LifeBuoy,
			LogOut,
			SidebarMenuButton,
			SidebarMenuItem,
			Settings2,
			Skeleton,
			Sparkles,
			UserAvatar,
			UserPlus,
		},
		props: {
			compact: { type: Boolean, default: false },
		},
		setup(props) {
			const open = ref(false);
			if (props.compact) useDockedSuspend('user-menu', open);
			const router = useRouter();
			const go = afterLeavingDocked((to: RouteLocationRaw) => router.push(to));
			const { user, activeWorkspace, sidebarPending } =
				injectWorkspaceSwitcher();
			const { onboarding } = useTours();
			const hubHidden = computed(() => onboarding.value?.hub_hidden === true);
			const isLocalOnly = computed(() => store.getters.isLocalOnly === true);
			const isLoadingProfile = computed(
				() =>
					store.getters.isLoggedIn &&
					!isLocalOnly.value &&
					!user.value?.id &&
					(userLoading.value || sidebarPending.value),
			);

			async function logout() {
				try {
					if (store.getters.getPusherBeamsUserId) {
						await store.getters.getPusherBeamsClient.stop();
						store.commit('setPusherBeamsUserId', null);
					}
					await logoutAction();
					await store.dispatch('logout');
					location.reload();
				} catch (e) {
					console.error(e);
				}
			}

			return {
				open,
				SidebarMenuItem: markRaw(SidebarMenuItem),
				user,
				activeWorkspace,
				hubHidden,
				isLocalOnly,
				isLoadingProfile,
				logout,
				go,
			};
		},
	});
</script>
