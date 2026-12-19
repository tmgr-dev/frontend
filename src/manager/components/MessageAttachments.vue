<template>
	<div v-if="numbered.length" class="atts">
		<div
			v-for="item in numbered"
			:key="`${item.attachment.sha256 || item.attachment.name}-${item.index}`"
			:class="['file', item.kind === 'image' ? 'file-img' : 'file-doc']"
		>
			<span class="fi"><Icon name="file" /></span>
			<div class="file-meta">
				<span class="file-head">
					<span class="file-badge">{{
						item.kind === 'image'
							? $t('manager.composer.imageBadge', { n: item.number })
							: $t('manager.composer.fileBadge', { n: item.number })
					}}</span>
					<b>{{ item.attachment.name }}</b>
				</span>
				<small>{{ formatSize(item.attachment.size) }}</small>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import {
		numberAttachments,
		type NumberedAttachment,
	} from '../attachmentChips';
	import type { Attachment } from '../types';
	import Icon from './Icon.vue';
	import { formatSize } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerAttachments',
		components: { Icon },
		props: {
			items: { type: Array as PropType<Attachment[]>, default: undefined },
		},
		computed: {
			numbered(): NumberedAttachment[] {
				return this.items?.length ? numberAttachments(this.items) : [];
			},
		},
		methods: {
			formatSize,
		},
	});
</script>
