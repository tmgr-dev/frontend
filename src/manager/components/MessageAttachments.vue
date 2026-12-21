<template>
	<div v-if="numbered.length" class="atts">
		<div
			v-for="item in numbered"
			:key="`${item.attachment.sha256 || item.attachment.name}-${item.index}`"
			:class="['file', item.kind === 'image' ? 'file-img' : 'file-doc']"
		>
			<button
				v-if="urls[item.attachment.sha256]"
				type="button"
				class="file-thumb"
				:title="
					$t('manager.composer.previewAttachment', {
						name: item.attachment.name,
					})
				"
				:aria-label="
					$t('manager.composer.previewAttachment', {
						name: item.attachment.name,
					})
				"
				data-act="preview-attachment"
				@click="openPreview(item)"
			>
				<img :src="urls[item.attachment.sha256]" :alt="item.attachment.name" />
			</button>
			<span v-else class="fi"><Icon name="file" /></span>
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
	import { openImageLightbox } from '@/components/pages/editor/imageLightbox';
	import { defineComponent, type PropType } from 'vue';
	import {
		numberAttachments,
		type NumberedAttachment,
	} from '../attachmentChips';
	import { sharedBlobPreviews, type BlobPreviews } from '../blobPreviews';
	import type { Attachment, RoomRef } from '../types';
	import Icon from './Icon.vue';
	import { formatSize } from './viewHelpers';

	export default defineComponent({
		name: 'ManagerAttachments',
		components: { Icon },
		props: {
			items: { type: Array as PropType<Attachment[]>, default: undefined },
			room: { type: Object as PropType<RoomRef>, default: undefined },
			previews: {
				type: Object as PropType<BlobPreviews>,
				default: undefined,
			},
		},
		data() {
			return { urls: {} as Record<string, string> };
		},
		computed: {
			numbered(): NumberedAttachment[] {
				return this.items?.length ? numberAttachments(this.items) : [];
			},
			images(): NumberedAttachment[] {
				return this.numbered.filter(
					(item) => item.kind === 'image' && item.attachment.sha256,
				);
			},
		},
		watch: {
			images: {
				handler() {
					this.loadPreviews();
				},
				immediate: true,
			},
		},
		methods: {
			formatSize,
			loadPreviews(): void {
				const room = this.room;
				if (!room) return;
				const previews = this.previews ?? sharedBlobPreviews();
				for (const item of this.images) {
					const sha = item.attachment.sha256;
					if (this.urls[sha]) continue;
					void previews.load(room, item.attachment).then((url) => {
						if (url) this.urls = { ...this.urls, [sha]: url };
					});
				}
			},
			openPreview(item: NumberedAttachment): void {
				const shown = this.images.filter(
					(entry) => this.urls[entry.attachment.sha256],
				);
				const images = shown.map((entry) => ({
					src: this.urls[entry.attachment.sha256],
					alt: entry.attachment.name,
					download: () => {
						const link = document.createElement('a');
						link.href = this.urls[entry.attachment.sha256];
						link.download = entry.attachment.name;
						link.click();
					},
				}));
				const start = shown.findIndex((entry) => entry.index === item.index);
				if (start >= 0) openImageLightbox(images, start);
			},
		},
	});
</script>
