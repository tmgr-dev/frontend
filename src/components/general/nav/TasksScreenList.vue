<script lang="ts">
	import SidebarCategoriesSection from '@/components/categories/SidebarCategoriesSection.vue';
	import { useFeatureToggles } from '@/composable/useFeatureToggles';
	import { injectWorkspaceSwitcher } from '@/composable/useWorkspaceSwitcher';
	import { defineComponent } from 'vue';
	import MainNavGroup from './MainNavGroup.vue';

	export default defineComponent({
		name: 'TasksScreenList',
		components: { MainNavGroup, SidebarCategoriesSection },
		setup() {
			const { activeWorkspace } = injectWorkspaceSwitcher();
			const { isFeatureEnabled } = useFeatureToggles();
			return { activeWorkspace, isFeatureEnabled };
		},
	});
</script>
<template>
	<div data-testid="tasks-screen-list">
		<MainNavGroup />
		<SidebarCategoriesSection
			v-if="isFeatureEnabled('categories') && activeWorkspace?.code"
			:workspace-code="activeWorkspace.code"
		/>
	</div>
</template>
