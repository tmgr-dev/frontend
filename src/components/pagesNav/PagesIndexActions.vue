<template>
	<div class="flex flex-wrap items-center gap-2" data-tauri-drag-region>
		<router-link
			:to="`/${workspaceCode}/pages/_/archive`"
			:class="
				compact
					? 'inline-flex h-8 items-center gap-2 rounded-md px-2 text-xs text-ink-subtle hover:bg-surface-hover hover:text-ink'
					: 'inline-flex h-9 items-center gap-2 rounded-md px-3 text-sm text-ink-subtle hover:bg-surface-hover hover:text-ink'
			"
			:aria-label="compact ? $t('pages.index.archive') : undefined"
			:title="compact ? $t('pages.index.archive') : undefined"
		>
			<Archive class="h-4 w-4" />
			<span :class="compact && 'hidden min-[1100px]:inline'">
				{{ $t('pages.index.archive') }}
			</span>
		</router-link>
		<button
			type="button"
			:class="
				compact
					? 'inline-flex h-8 items-center gap-2 rounded-md px-2 text-xs text-ink-subtle hover:bg-surface-hover hover:text-ink'
					: 'inline-flex h-9 items-center gap-2 rounded-md px-3 text-sm text-ink-subtle hover:bg-surface-hover hover:text-ink'
			"
			:aria-label="compact ? $t('pages.index.import') : undefined"
			:title="compact ? $t('pages.index.import') : undefined"
			data-testid="pages-import"
			data-tour="pages.import"
			@click="$emit('import')"
		>
			<Upload class="h-4 w-4" />
			<span :class="compact && 'hidden min-[1100px]:inline'">
				{{ $t('pages.index.import') }}
			</span>
		</button>
		<button
			type="button"
			:class="
				compact
					? 'inline-flex h-8 items-center gap-2 rounded-md px-2 text-xs text-ink-subtle hover:bg-surface-hover hover:text-ink disabled:opacity-50'
					: 'inline-flex h-9 items-center gap-2 rounded-md px-3 text-sm text-ink-subtle hover:bg-surface-hover hover:text-ink disabled:opacity-50'
			"
			:aria-label="compact ? $t('pages.index.exportAll') : undefined"
			:title="compact ? $t('pages.index.exportAll') : undefined"
			:disabled="busy"
			data-testid="pages-export-all"
			data-tour="pages.export"
			@click="$emit('export')"
		>
			<Download class="h-4 w-4" />
			<span :class="compact && 'hidden min-[1100px]:inline'">
				{{ $t('pages.index.exportAll') }}
			</span>
		</button>
		<Button
			v-if="compact"
			size="icon"
			data-tour="pages.new"
			:aria-label="$t('pages.index.create')"
			:title="$t('pages.index.create')"
			@click="$emit('create')"
		>
			<Plus />
		</Button>
		<Button v-else data-tour="pages.new" @click="$emit('create')">
			<Plus />
			{{ $t('pages.index.create') }}
		</Button>
	</div>
</template>

<script lang="ts">
	import { Button } from '@/components/ui/button';
	import { Archive, Download, Plus, Upload } from 'lucide-vue-next';
	import { defineComponent } from 'vue';

	export default defineComponent({
		name: 'PagesIndexActions',
		components: { Archive, Button, Download, Plus, Upload },
		props: {
			workspaceCode: { type: String, required: true },
			busy: { type: Boolean, default: false },
			compact: { type: Boolean, default: false },
		},
		emits: ['import', 'export', 'create'],
	});
</script>
