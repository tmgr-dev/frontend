<template>
	<div class="welcome" role="region" :aria-label="$t('manager.welcome.title')">
		<span class="welcome-ic"><Icon name="term" /></span>
		<h2>{{ $t('manager.welcome.title') }}</h2>
		<p>
			{{ hasRooms ? $t('manager.welcome.pick') : $t('manager.welcome.hint') }}
		</p>
		<button type="button" class="btn pri" @click="$emit('new-session')">
			{{ $t('manager.list.newSession') }}
		</button>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import Icon from './Icon.vue';

	export default defineComponent({
		name: 'ManagerWelcomeState',
		components: { Icon },
		props: { hasRooms: { type: Boolean, default: false } },
		emits: ['new-session'],
	});
</script>
