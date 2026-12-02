<template>
	<SettingsRow
		v-if="isDesktop"
		id="desktop-auto-update"
		v-slot="{ labelId, descriptionId }"
		:label="$t('desktop.autoUpdate.label')"
		:description="$t('desktop.autoUpdate.description')"
	>
		<Switch
			data-testid="desktop-auto-update-switch"
			:checked="enabled"
			:aria-labelledby="labelId"
			:aria-describedby="descriptionId"
			@update:checked="onToggle"
		/>
	</SettingsRow>
</template>

<script>
	import SettingsRow from '@/components/layouts/SettingsRow.vue';
	import { Switch } from '@/components/ui/switch';
	import { isDesktopApp } from '@/utils/desktop';
	import {
		autoUpdateEnabled,
		setAutoUpdateEnabled,
	} from '@/utils/desktopUpdater';
	import { defineComponent } from 'vue';

	export default defineComponent({
		name: 'DesktopAutoUpdateSettings',
		components: {
			SettingsRow,
			Switch,
		},
		data() {
			return {
				isDesktop: isDesktopApp(),
			};
		},
		computed: {
			enabled() {
				return autoUpdateEnabled.value;
			},
		},
		methods: {
			onToggle(value) {
				setAutoUpdateEnabled(Boolean(value));
			},
		},
	});
</script>
