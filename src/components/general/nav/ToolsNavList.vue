<template>
	<SidebarGroup>
		<SidebarGroupLabel>{{ $t('nav.sidebar.tools') }}</SidebarGroupLabel>

		<SidebarMenu>
			<SidebarMenuItem>
				<SidebarMenuButton as-child>
					<router-link to="/stats" :class="NAV_ACTIVE">
						<BarChart3 />
						<span>{{ $t('nav.sidebar.statistics') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>
			<SidebarMenuItem>
				<SidebarMenuButton as-child>
					<router-link
						:to="isDesktop ? '/ai-usage' : '/ai-usage/machines'"
						:class="NAV_ACTIVE"
					>
						<Gauge />
						<span>{{ $t('nav.sidebar.aiUsage') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>
			<SidebarMenuItem v-if="isDesktop">
				<SidebarMenuButton as-child>
					<router-link to="/meetings" :class="NAV_ACTIVE">
						<FileText />
						<span>{{ $t('nav.sidebar.meetings') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>
			<SidebarMenuItem v-if="activeWorkspace?.code && showSurface('files.nav')">
				<SidebarMenuButton as-child>
					<router-link
						:to="`/${activeWorkspace.code}/files`"
						:class="NAV_ACTIVE"
					>
						<PaperclipIcon />
						<span>{{ $t('nav.sidebar.files') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>
			<SidebarMenuItem v-if="activeWorkspace?.code && showChats">
				<SidebarMenuButton as-child>
					<router-link
						:to="`/${activeWorkspace.code}/chats`"
						:class="NAV_ACTIVE"
					>
						<MessageSquare />
						<span>{{ $t('nav.sidebar.chats') }}</span>
					</router-link>
				</SidebarMenuButton>
				<SidebarMenuBadge
					v-if="chatsUnread > 0"
					class="rounded-full bg-sidebar-primary/15 px-1.5 text-2xs font-semibold text-sidebar-primary dark:bg-sidebar-primary/25"
					data-testid="chats-unread-badge"
					:aria-label="
						$t('nav.sidebar.chatsUnread', { count: chatsUnreadLabel })
					"
				>
					{{ chatsUnreadLabel }}
				</SidebarMenuBadge>
			</SidebarMenuItem>
			<SidebarMenuItem
				v-if="activeWorkspace?.code && pagesEnabled && !isLocalOnly"
			>
				<SidebarMenuButton as-child>
					<router-link
						:to="`/${activeWorkspace.code}/memory`"
						:class="NAV_ACTIVE"
					>
						<Brain />
						<span>{{ $t('nav.sidebar.memory') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>
			<SidebarMenuItem
				v-if="
					activeWorkspace?.code && isFeatureEnabled('personas') && !isLocalOnly
				"
			>
				<SidebarMenuButton as-child>
					<router-link
						:to="`/${activeWorkspace.code}/persona-memory`"
						:class="NAV_ACTIVE"
					>
						<Bot />
						<span>{{ $t('nav.sidebar.personaMemory') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>
			<SidebarMenuItem
				v-if="activeWorkspace?.code && isFeatureEnabled('graph')"
			>
				<SidebarMenuButton as-child>
					<router-link :to="`/${activeWorkspace.code}/map`" :class="NAV_ACTIVE">
						<Waypoints />
						<span>{{ $t('nav.sidebar.map') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>
			<template v-if="activeWorkspace?.code">
				<SidebarMenuItem v-for="page in pluginPages" :key="page.key">
					<SidebarMenuButton
						as-child
						:class="page.badge && 'pr-11 group-data-[collapsible=icon]:!pr-2'"
					>
						<router-link
							:to="`/${activeWorkspace.code}/plugins/${page.key}`"
							:class="NAV_ACTIVE"
							:aria-label="viewBadgeAriaLabel(page.title, page.badge)"
						>
							<span class="relative flex shrink-0">
								<Plug />
								<span
									v-if="page.badge"
									aria-hidden="true"
									data-testid="plugin-view-badge-dot"
									:class="[
										'absolute -top-0.5 -right-0.5 hidden size-2 rounded-full ring-2 ring-sidebar group-data-[collapsible=icon]:block',
										BADGE_DOT_CLASS[page.badge.tone],
									]"
								/>
							</span>
							<span>{{ page.title }}</span>
						</router-link>
					</SidebarMenuButton>
					<SidebarMenuBadge
						v-if="page.badge"
						aria-hidden="true"
						data-testid="plugin-view-badge"
						:class="[
							'rounded-full px-1.5 text-2xs font-semibold',
							BADGE_TONE_CLASS[page.badge.tone],
						]"
					>
						{{ viewBadgeLabel(page.badge) }}
					</SidebarMenuBadge>
				</SidebarMenuItem>
			</template>
			<SidebarMenuItem v-if="activeWorkspace?.code && !hubHidden">
				<SidebarMenuButton as-child>
					<router-link
						data-tour="nav.getting-started"
						:to="`/${activeWorkspace.code}/getting-started`"
						:class="NAV_ACTIVE"
					>
						<LifeBuoy />
						<span>{{ $t('nav.sidebar.gettingStarted') }}</span>
					</router-link>
				</SidebarMenuButton>
			</SidebarMenuItem>
		</SidebarMenu>
	</SidebarGroup>
</template>

<script lang="ts">
	import {
		SidebarGroup,
		SidebarGroupLabel,
		SidebarMenu,
		SidebarMenuBadge,
		SidebarMenuButton,
		SidebarMenuItem,
	} from '@/components/ui/sidebar';
	import { useFeatureToggles } from '@/composable/useFeatureToggles';
	import { injectWorkspaceSwitcher } from '@/composable/useWorkspaceSwitcher';
	import { pluginState } from '@/pluginSystem/state';
	import store from '@/store';
	import { useTours } from '@/tours/useTours';
	import { isDesktopApp } from '@/utils/desktop';
	import { pagesAvailable } from '@/utils/pagesTree';
	import {
		BarChart3,
		Bot,
		Brain,
		FileText,
		Gauge,
		LifeBuoy,
		MessageSquare,
		PaperclipIcon,
		Plug,
		Waypoints,
	} from 'lucide-vue-next';
	import { computed, defineComponent } from 'vue';
	import {
		BADGE_DOT_CLASS,
		BADGE_TONE_CLASS,
		viewBadgeAriaLabel,
		viewBadgeLabel,
	} from '../sidebarViewBadge';
	import { NAV_ACTIVE } from './navClasses';

	export default defineComponent({
		name: 'ToolsNavList',
		components: {
			BarChart3,
			Bot,
			Brain,
			FileText,
			Gauge,
			LifeBuoy,
			MessageSquare,
			PaperclipIcon,
			Plug,
			SidebarGroup,
			SidebarGroupLabel,
			SidebarMenu,
			SidebarMenuBadge,
			SidebarMenuButton,
			SidebarMenuItem,
			Waypoints,
		},
		props: {
			showChats: { type: Boolean, required: true },
			chatsUnread: { type: Number, required: true },
		},
		setup(props) {
			const { activeWorkspace } = injectWorkspaceSwitcher();
			const { isFeatureEnabled, showSurface } = useFeatureToggles();
			const { onboarding } = useTours();
			const hubHidden = computed(() => onboarding.value?.hub_hidden === true);
			const isDesktop = isDesktopApp();
			const isLocalOnly = computed(() => store.getters.isLocalOnly === true);
			const pagesEnabled = computed(() =>
				pagesAvailable(activeWorkspace.value, isFeatureEnabled('pages')),
			);
			const chatsUnreadLabel = computed(() =>
				props.chatsUnread > 99 ? '99+' : String(props.chatsUnread),
			);
			const pluginPages = computed(() =>
				Object.values(pluginState.plugins)
					.filter((plugin) => plugin.status === 'running')
					.flatMap((plugin) =>
						plugin.manifest.contributes.views.map((view) => ({
							key: `${plugin.manifest.id}/${view.id}`,
							title: view.title,
							badge: pluginState.viewBadges[`${plugin.manifest.id}:${view.id}`],
						})),
					),
			);
			return {
				activeWorkspace,
				isFeatureEnabled,
				showSurface,
				hubHidden,
				isDesktop,
				isLocalOnly,
				pagesEnabled,
				chatsUnreadLabel,
				pluginPages,
				NAV_ACTIVE,
				BADGE_DOT_CLASS,
				BADGE_TONE_CLASS,
				viewBadgeAriaLabel,
				viewBadgeLabel,
			};
		},
	});
</script>
