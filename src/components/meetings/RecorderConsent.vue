<template>
	<div
		class="flex flex-col gap-2 rounded-card border border-line bg-surface-sunken p-3 text-sm text-ink"
	>
		v-if="!acknowledged" class="flex flex-col gap-2 rounded-card border
		border-line bg-surface-sunken p-3 text-sm text-ink" >
		<h3 class="font-semibold">
			{{ $t('meetings.recorder.consentTitle') }}
		</h3>
		<p class="rounded-md bg-surface-hover p-2 text-xs text-ink">
			{{ $t('meetings.recorder.consentNotice') }}
		</p>
		<div>
			<Button size="sm" variant="outline" @click="copyNotice">{{
				noticeCopied
					? $t('meetings.recorder.copied')
					: $t('meetings.recorder.copyNotice')
			}}</Button>
		</div>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { Button } from '@/components/ui/button';
	import { copyToClipboard } from '@/utils/meetings/recorderFormat';
	import { defineComponent, ref } from 'vue';

	export default defineComponent({
		name: 'RecorderConsent',
		components: { Button },
		setup() {
			const noticeCopied = ref(false);

			const copyNotice = async () => {
				noticeCopied.value = await copyToClipboard(
					t('meetings.recorder.consentNotice'),
				);
			};

			return { copyNotice, noticeCopied };
		},
	});
</script>
