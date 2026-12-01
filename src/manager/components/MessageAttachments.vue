<template>
	<div v-if="items?.length" class="atts">
		<div v-for="a in items" :key="a.sha256 || a.name" class="file">
			<span class="fi"><Icon name="file" /></span>
			<div>
				<b>{{ a.name }}</b>
				<small>{{ formatSize(a.size) }}</small>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { Attachment } from '../types';
	import Icon from './Icon.vue';
	import { formatSize } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerAttachments',
		components: { Icon },
		props: {
			items: { type: Array as PropType<Attachment[]>, default: undefined },
		},
		methods: {
			formatSize,
		},
	});
</script>
