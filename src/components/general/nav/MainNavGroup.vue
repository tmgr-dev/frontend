<script lang="ts">
	import {
		SidebarGroup,
		SidebarGroupLabel,
		SidebarMenu,
		SidebarMenuButton,
		SidebarMenuItem,
	} from '@/components/ui/sidebar';
	import { useFeatureToggles } from '@/composable/useFeatureToggles';
	import { injectWorkspaceSwitcher } from '@/composable/useWorkspaceSwitcher';
	import {
		ArchiveIcon,
		ClipboardListIcon,
		Inbox,
		LayoutDashboard,
		SquareKanban,
	} from 'lucide-vue-next';
	import { defineComponent } from 'vue';
	import { NAV_ACTIVE } from './navClasses';

	export default defineComponent({
		name: 'MainNavGroup',
		components: {
			ArchiveIcon,
			ClipboardListIcon,
			Inbox,
			LayoutDashboard,
			SidebarGroup,
			SidebarGroupLabel,
			SidebarMenu,
			SidebarMenuButton,
			SidebarMenuItem,
			SquareKanban,
		},
		setup() {
			const { activeWorkspace } = injectWorkspaceSwitcher();
			const { isFeatureEnabled, showSurface } = useFeatureToggles();
			return { activeWorkspace, isFeatureEnabled, showSurface, NAV_ACTIVE };
		},
	});
</script>
<template>
	<SidebarGroup>
		<SidebarGroupLabel>{{ $t('nav.sidebar.main') }}</SidebarGroupLabel>

		<SidebarMenu>
			<SidebarMenuItem v-if="isFeatureEnabled('dashboard')">
				<SidebarMenuButton as-child>
					<router-link
						:class="NAV_ACTIVE"
						:to="
							activeWorkspace?.code
								? `/${activeWorkspace.code}/dashboard`
								: '/app'
						"
					>
						<LayoutDashboard />
						<span>{{ $t('nav.sidebar.dashboard') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>

			<SidebarMenuItem>
				<SidebarMenuButton as-child>
					<router-link
						:class="NAV_ACTIVE"
						:to="
							activeWorkspace?.code ? `/${activeWorkspace.code}/list` : '/list'
						"
					>
						<ClipboardListIcon />
						<span>{{ $t('nav.sidebar.list') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>

			<SidebarMenuItem v-if="showSurface('board.nav')">
				<SidebarMenuButton as-child>
					<router-link
						:class="NAV_ACTIVE"
						:to="
							activeWorkspace?.code
								? `/${activeWorkspace.code}/board`
								: '/board'
						"
					>
						<SquareKanban />
						<span>{{ $t('nav.sidebar.board') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>

			<SidebarMenuItem v-if="isFeatureEnabled('daily_routines')">
				<SidebarMenuButton
					as-child
					:tooltip="
						activeWorkspace?.is_local
							? $t('nav.sidebar.localRoutinesTooltip')
							: undefined
					"
				>
					<router-link
						to="/routines"
						:class="NAV_ACTIVE"
						:title="
							activeWorkspace?.is_local
								? $t('nav.sidebar.localRoutinesTooltip')
								: undefined
						"
					>
						<Inbox />
						<span class="flex min-w-0 items-center gap-1.5">
							<span class="truncate">{{
								activeWorkspace?.is_local
									? $t('nav.sidebar.localRoutines')
									: $t('nav.sidebar.dailyRoutines')
							}}</span>
							<span
								v-if="activeWorkspace?.is_local"
								class="shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 text-2xs font-semibold text-amber-600 uppercase dark:text-amber-400"
								data-testid="local-routines-menu-badge"
								>{{ $t('nav.sidebar.local') }}</span
							>
						</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>

			<SidebarMenuItem>
				<SidebarMenuButton as-child>
					<router-link
						data-tour="nav.archive"
						:class="NAV_ACTIVE"
						:to="
							activeWorkspace?.code
								? `/${activeWorkspace.code}/archive`
								: '/archive'
						"
					>
						<ArchiveIcon />
						<span>{{ $t('nav.sidebar.archive') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>
		</SidebarMenu>
	</SidebarGroup>
</template>
