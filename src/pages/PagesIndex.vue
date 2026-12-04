<template>
	<PageContainer
		:class="zone.dragging.value ? 'rounded-card ring-2 ring-brand' : ''"
		data-testid="pages-index"
		v-on="zone.handlers"
	>
		<PageHeader v-if="!isDesktop" :title="$t('pages.index.title')">
			<template #actions>
				<PagesIndexActions
					:workspace-code="workspaceCode"
					:busy="io.busy.value"
					@import="io.openImport(null)"
					@export="io.exportWorkspace()"
					@create="create()"
				/>
			</template>
		</PageHeader>
		<Teleport
			v-else
			defer
			to="#page-header-actions"
			:disabled="!headerSlotReady"
		>
			<PagesIndexActions
				compact
				:workspace-code="workspaceCode"
				:busy="io.busy.value"
				@import="io.openImport(null)"
				@export="io.exportWorkspace()"
				@create="create()"
			/>
		</Teleport>

		<p v-if="!loaded" class="text-sm text-ink-subtle">
			{{ $t('common.states.loading') }}
		</p>
		<div v-else-if="failed" class="flex items-center gap-3">
			<p class="text-sm text-destructive">{{ $t('pages.index.failed') }}</p>
			<Button variant="outline" size="sm" @click="refresh()">{{
				$t('common.actions.retry')
			}}</Button>
		</div>
		<div
			v-else-if="!pages.length"
			class="flex flex-col items-center justify-center gap-3 py-16 text-center"
		>
			<FileText class="h-12 w-12 text-ink-subtle" />
			<p class="text-xl font-bold text-ink">
				{{ $t('pages.index.emptyTitle') }}
			</p>
			<p class="text-sm text-ink-subtle">
				{{ $t('pages.index.emptyHint') }}
			</p>
			<Button size="lg" class="mt-2 px-6" @click="create()">
				{{ $t('pages.index.create') }}
			</Button>
		</div>
		<div v-else class="space-y-8">
			<section v-if="pinned.length">
				<h2 class="mb-2 text-sm font-semibold text-ink-subtle">
					{{ $t('pages.index.pinned') }}
				</h2>
				<ul
					class="divide-y divide-line overflow-hidden rounded-card border border-line bg-surface"
				>
					<li v-for="page in pinned" :key="page.id">
						<PageRow :page="page" :workspace-code="workspaceCode" />
					</li>
				</ul>
			</section>
			<section data-testid="pages-index-tree" data-pages-tree="page">
				<h2 class="mb-2 text-sm font-semibold text-ink-subtle">
					{{ $t('pages.index.allPages') }}
				</h2>
				<div class="rounded-card border border-line bg-surface p-2">
					<Draggable
						:model-value="tree"
						group="pages"
						item-key="id"
						class="min-h-[8px]"
						:force-fallback="true"
						:fallback-on-body="true"
						:fallback-tolerance="3"
						:delay="150"
						:delay-on-touch-only="true"
						@start="onDragStart"
						@end="dragging = null"
						@change="(event) => onChange(null, event)"
					>
						<template #item="{ element }">
							<PagesTreeNode :node="element" />
						</template>
					</Draggable>
				</div>
			</section>
		</div>
		<PagesTreeDialogs />
	</PageContainer>
</template>

<script lang="ts">
	import PageContainer from '@/components/layouts/PageContainer.vue';
	import PageHeader from '@/components/layouts/PageHeader.vue';
	import PageRow from '@/components/pagesNav/PageRow.vue';
	import PagesIndexActions from '@/components/pagesNav/PagesIndexActions.vue';
	import PagesTreeDialogs from '@/components/pagesNav/PagesTreeDialogs.vue';
	import PagesTreeNode from '@/components/pagesNav/PagesTreeNode.vue';
	import { Button } from '@/components/ui/button';
	import { useFileDrop } from '@/composable/usePagesMarkdownIo';
	import { usePagesTreeHost } from '@/composable/usePagesTreeHost';
	import { isDesktopApp } from '@/utils/desktop';
	import { pagesWorkspaceId } from '@/utils/pagesTree';
	import { FileText } from 'lucide-vue-next';
	import { computed, defineComponent } from 'vue';
	import { useRoute } from 'vue-router';
	import Draggable from 'vuedraggable';
	import { useStore } from 'vuex';

	export default defineComponent({
		name: 'PagesIndex',
		components: {
			Button,
			Draggable,
			FileText,
			PageContainer,
			PageHeader,
			PageRow,
			PagesIndexActions,
			PagesTreeDialogs,
			PagesTreeNode,
		},
		data() {
			return { headerSlotReady: false };
		},
		mounted() {
			this.$nextTick(() => {
				this.headerSlotReady = !!document.getElementById('page-header-actions');
			});
		},
		setup() {
			const route = useRoute();
			const store = useStore();
			const isDesktop = isDesktopApp();
			const workspaceCode = computed(() => String(route.params.workspace_code));
			const workspaceId = computed(() => {
				return pagesWorkspaceId(store.getters.currentWorkspaceId);
			});
			const { tree, actions, io, dragging, onDragStart, onChange } =
				usePagesTreeHost(workspaceId, workspaceCode, 'page');
			const zone = useFileDrop((files) => io.openImport(null, files));

			const pinned = computed(() =>
				tree.pages.value.filter((page) => page.pinned),
			);

			return {
				isDesktop,
				workspaceCode,
				io,
				zone,
				pages: tree.pages,
				tree: tree.tree,
				loaded: tree.loaded,
				failed: tree.failed,
				refresh: tree.refresh,
				pinned,
				dragging,
				onDragStart,
				onChange,
				create: () => actions.create('plain', null),
			};
		},
	});
</script>
