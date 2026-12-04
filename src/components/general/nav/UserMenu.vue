<template>
	<SidebarMenuItem>
		<DropdownMenu>
			<DropdownMenuTrigger as-child>
				<SidebarMenuButton
					size="lg"
					data-tour="nav.user-menu"
					class="data-[state=open]:bg-sidebar-accent data-[state=open]:text-sidebar-accent-foreground"
				>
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
				</SidebarMenuButton>
			</DropdownMenuTrigger>

			<DropdownMenuContent
				class="w-(--radix-dropdown-menu-trigger-width) min-w-56 rounded-lg"
				side="bottom"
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

				<DropdownMenuGroup>
					<DropdownMenuItem
						@click="$router.push('/settings?tab=profile')"
						class="cursor-pointer"
					>
						<BadgeCheck /> {{ $t('nav.sidebar.profile') }}
					</DropdownMenuItem>
					<DropdownMenuItem
						@click="$router.push('/settings/sections')"
						class="cursor-pointer"
					>
						<Settings2 /> {{ $t('nav.sidebar.settings') }}
					</DropdownMenuItem>
					<DropdownMenuItem
						v-if="activeWorkspace?.code && hubHidden"
						data-tour="nav.getting-started"
						@click="$router.push(`/${activeWorkspace.code}/getting-started`)"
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
	</SidebarMenuItem>
</template>

<script lang="ts">
	import { logout as logoutAction } from '@/actions/tmgr/auth.ts';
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
	import { injectWorkspaceSwitcher } from '@/composable/useWorkspaceSwitcher';
	import store from '@/store';
	import { useTours } from '@/tours/useTours';
	import {
		BadgeCheck,
		ChevronsUpDown,
		LifeBuoy,
		LogOut,
		Settings2,
	} from 'lucide-vue-next';
	import { computed, defineComponent } from 'vue';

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
			UserAvatar,
		},
		setup() {
			const { user, activeWorkspace } = injectWorkspaceSwitcher();
			const { onboarding } = useTours();
			const hubHidden = computed(() => onboarding.value?.hub_hidden === true);
			const isLocalOnly = computed(() => store.getters.isLocalOnly === true);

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

			return { user, activeWorkspace, hubHidden, isLocalOnly, logout };
		},
	});
</script>
