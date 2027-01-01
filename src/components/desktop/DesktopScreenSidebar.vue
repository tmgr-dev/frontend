<script lang="ts">
	import AsyncContent from '@/components/async/AsyncContent.vue';
	import { screenForRoute } from '@/components/desktop/rail/railState';
	import { shellSidebarWidth } from '@/components/desktop/sidebarWidth';
	import TasksScreenList from '@/components/general/nav/TasksScreenList.vue';
	import SidebarPagesSection from '@/components/pagesNav/SidebarPagesSection.vue';
	import { Button } from '@/components/ui/button';
	import {
		SidebarContent,
		SidebarFooter,
		SidebarHeader,
	} from '@/components/ui/sidebar';
	import { useSidebar } from '@/components/ui/sidebar/utils';
	import { useFeatureToggles } from '@/composable/useFeatureToggles';
	import { injectWorkspaceSwitcher } from '@/composable/useWorkspaceSwitcher';
	import store from '@/store';
	import { pagesAvailable } from '@/utils/pagesTree';
	import { computed, defineComponent, onBeforeUnmount, watch } from 'vue';
	import { useRoute, useRouter } from 'vue-router';

	export default defineComponent({
		name: 'DesktopScreenSidebar',
		components: {
			AsyncContent,
			Button,
			SidebarContent,
			SidebarFooter,
			SidebarHeader,
			SidebarPagesSection,
			TasksScreenList,
		},
		props: {
			hidden: { type: Boolean, default: false },
		},
		setup(props) {
			const route = useRoute();
			const router = useRouter();
			const { open, isMobile } = useSidebar();
			const { isFeatureEnabled } = useFeatureToggles();
			const { activeWorkspace, sidebarPending, sidebarError, loadSidebar } =
				injectWorkspaceSwitcher();
			const screen = computed(() =>
				screenForRoute(route.name as string | null | undefined),
			);
			const isLocalOnly = computed(() => store.getters.isLocalOnly === true);
			const pagesEnabled = computed(() =>
				pagesAvailable(activeWorkspace.value, isFeatureEnabled('pages')),
			);
			const width = computed(() =>
				props.hidden || !open.value || isMobile.value
					? '0px'
					: `${shellSidebarWidth.value}px`,
			);
			watch(
				width,
				(value) =>
					document.documentElement.style.setProperty(
						'--screen-sidebar-w',
						value,
					),
				{ immediate: true },
			);
			onBeforeUnmount(() =>
				document.documentElement.style.removeProperty('--screen-sidebar-w'),
			);
			const createAccount = () => router.push({ name: 'Register' });
			return {
				activeWorkspace,
				sidebarPending,
				sidebarError,
				loadSidebar,
				screen,
				isLocalOnly,
				pagesEnabled,
				createAccount,
			};
		},
	});
</script>
<template>
	<div
		class="flex min-h-0 flex-1 flex-col"
		data-testid="desktop-screen-sidebar"
	>
		<SidebarHeader>
			<AsyncContent
				:pending="sidebarPending"
				:loaded="true"
				:error="sidebarError"
				:retry="loadSidebar"
			/>
		</SidebarHeader>
		<SidebarContent>
			<TasksScreenList v-if="screen === 'tasks'" />
			<SidebarPagesSection
				v-else-if="screen === 'pages' && pagesEnabled && activeWorkspace?.code"
				:workspace-id="Number(activeWorkspace.id)"
				:workspace-code="activeWorkspace.code"
			/>
		</SidebarContent>
		<SidebarFooter v-if="isLocalOnly">
			<Button
				class="w-full"
				size="sm"
				data-testid="sidebar-create-account"
				data-tour="nav.create-account"
				@click="createAccount"
			>
				{{ $t('nav.sidebar.createAccount') }}
			</Button>
		</SidebarFooter>
	</div>
</template>
