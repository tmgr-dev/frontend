<template>
	<div class="flex flex-col items-stretch gap-1" data-testid="rail-bottom">
		<Popover :open="open" @update:open="open = $event">
			<PopoverTrigger as-child>
				<button
					type="button"
					data-testid="desktop-rail-more"
					class="relative flex flex-col items-center gap-1 rounded-[10px] px-0.5 py-2 text-[10px] font-semibold text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden data-[state=open]:bg-sidebar-accent data-[state=open]:text-ink"
					:title="label"
					:aria-label="label"
				>
					<Ellipsis class="h-5 w-5 shrink-0" aria-hidden="true" />
					<span v-if="!collapsed" class="leading-none">{{ label }}</span>
					<span
						v-if="showChats && chatsUnread > 0"
						data-testid="rail-more-unread-dot"
						class="absolute top-1.5 right-2 size-2 rounded-full bg-sidebar-primary ring-2 ring-sidebar"
					/>
				</button>
			</PopoverTrigger>
			<PopoverContent
				side="right"
				align="end"
				:side-offset="8"
				class="max-h-[32rem] w-64 overflow-y-auto p-1"
				@click.capture="onContentClick"
			>
				<ToolsNavList :show-chats="showChats" :chats-unread="chatsUnread" />
			</PopoverContent>
		</Popover>
		<UserMenu compact />
	</div>
</template>

<script lang="ts">
	import {
		Popover,
		PopoverContent,
		PopoverTrigger,
	} from '@/components/ui/popover';
	import { t } from '@/i18n';
	import { Ellipsis } from 'lucide-vue-next';
	import { computed, defineComponent, nextTick, ref } from 'vue';
	import {
		isNavigationFailure,
		NavigationFailureType,
		useRouter,
	} from 'vue-router';
	import ToolsNavList from '../../general/nav/ToolsNavList.vue';
	import UserMenu from '../../general/nav/UserMenu.vue';
	import { activeScreen } from './activeScreen';
	import { holdDockedSuspend, useDockedSuspend } from './dockedSuspend';
	import { railCollapsed } from './railHost';
	import { showScreen } from './screenCommands';

	export default defineComponent({
		name: 'RailBottom',
		components: {
			Ellipsis,
			Popover,
			PopoverContent,
			PopoverTrigger,
			ToolsNavList,
			UserMenu,
		},
		props: {
			showChats: { type: Boolean, required: true },
			chatsUnread: { type: Number, required: true },
		},
		setup() {
			const router = useRouter();
			const open = ref(false);
			useDockedSuspend('rail-more', open);
			const label = computed(() => t('desktop.rail.more'));

			const onContentClick = (event: MouseEvent) => {
				const anchor = (event.target as HTMLElement | null)?.closest('a[href]');
				if (!anchor) return;
				open.value = false;
				if (!activeScreen.value || event.button !== 0) return;
				event.preventDefault();
				event.stopPropagation();
				const href = anchor.getAttribute('href') ?? '/';
				void holdDockedSuspend('rail-more-nav', async () => {
					const failure = await router.push(href).catch(() => undefined);
					if (
						isNavigationFailure(failure, NavigationFailureType.aborted) ||
						isNavigationFailure(failure, NavigationFailureType.cancelled)
					) {
						return;
					}
					await nextTick();
					await showScreen('tasks');
				});
			};

			return { collapsed: railCollapsed, open, label, onContentClick };
		},
	});
</script>
