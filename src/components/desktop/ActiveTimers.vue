<template>
	<div v-if="tasks.length" class="flex h-full min-w-0 items-center">
		<button
			v-if="tasks.length === 1"
			type="button"
			data-testid="active-timers-single"
			class="flex h-full min-w-0 items-center gap-2 rounded-md px-2 text-foreground hover:bg-muted"
			:title="tasks[0].title"
			@click="openTask(tasks[0])"
		>
			<span
				class="h-1.5 w-1.5 shrink-0 animate-pulse rounded-full bg-emerald-500"
			/>
			<span class="max-w-[260px] min-w-0 truncate">{{ tasks[0].title }}</span>
			<span class="shrink-0 font-mono font-semibold text-emerald-500">
				{{ formatElapsed(taskElapsed(tasks[0], now)) }}
			</span>
		</button>
		<DropdownMenu v-else v-model:open="menuOpen">
			<DropdownMenuTrigger as-child>
				<button
					type="button"
					data-testid="active-timers-multi"
					class="flex h-full min-w-0 items-center gap-2 rounded-md px-2 text-foreground hover:bg-muted"
				>
					<span
						class="h-1.5 w-1.5 shrink-0 animate-pulse rounded-full bg-emerald-500"
					/>
					<span class="min-w-0 truncate">{{
						$t('desktop.statusBar.activeCount', { count: tasks.length })
					}}</span>
					<span class="shrink-0 font-mono font-semibold text-emerald-500">
						{{ formatElapsed(totalElapsed(tasks, now)) }}
					</span>
				</button>
			</DropdownMenuTrigger>
			<DropdownMenuContent
				:side="side"
				:avoid-collisions="side !== 'top'"
				align="start"
				data-testid="active-timers-list"
				class="w-80"
			>
				<DropdownMenuItem
					v-for="task in tasks"
					:key="`${task.workspace_id}:${task.id}`"
					class="flex items-center gap-2"
					@select="openTask(task)"
				>
					<span class="min-w-0 flex-1 truncate">{{ task.title }}</span>
					<span class="font-mono text-emerald-500">
						{{ formatElapsed(taskElapsed(task, now)) }}
					</span>
					<button
						type="button"
						class="rounded p-1 hover:bg-muted"
						:title="$t('desktop.statusBar.stopTimer')"
						:aria-label="$t('desktop.statusBar.stopTimer')"
						@click.stop.prevent="stopTask(task)"
					>
						<Square class="h-3 w-3" />
					</button>
				</DropdownMenuItem>
			</DropdownMenuContent>
		</DropdownMenu>
	</div>
</template>

<script>
	import { stopTaskTimeCounter } from '@/actions/tmgr/tasks';
	import { activeScreen } from '@/components/desktop/rail/activeScreen';
	import { useDockedSuspend } from '@/components/desktop/rail/dockedSuspend';
	import {
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuTrigger,
	} from '@/components/ui/dropdown-menu';
	import router from '@/router';
	import store from '@/store';
	import {
		formatElapsed,
		taskElapsed,
		totalElapsed,
	} from '@/utils/activeTimers';
	import { openTimerTask } from '@/utils/openTaskInWorkspace';
	import { Square } from 'lucide-vue-next';
	import { defineComponent, onBeforeUnmount, onMounted, ref, watch } from 'vue';

	let nextActiveTimersMenuId = 0;

	export default defineComponent({
		name: 'ActiveTimers',
		components: {
			DropdownMenu,
			DropdownMenuContent,
			DropdownMenuItem,
			DropdownMenuTrigger,
			Square,
		},
		props: {
			tasks: { type: Array, default: () => [] },
			side: { type: String, default: 'top' },
		},
		setup(props) {
			const now = ref(Math.floor(Date.now() / 1000));
			const menuOpen = ref(false);
			useDockedSuspend(
				`active-timers-menu-${++nextActiveTimersMenuId}`,
				menuOpen,
			);
			watch(
				() => props.tasks.length,
				(len) => {
					if (len <= 1) menuOpen.value = false;
				},
			);
			let ticker = null;
			onMounted(() => {
				ticker = setInterval(() => {
					now.value = Math.floor(Date.now() / 1000);
				}, 1000);
			});
			onBeforeUnmount(() => clearInterval(ticker));
			const openTask = (task) => {
				menuOpen.value = false;
				return openTimerTask(
					task,
					store,
					router,
					router.currentRoute?.value,
					activeScreen.value,
				);
			};
			const stopTask = async (task) => {
				await stopTaskTimeCounter(task.id, task.workspace_id);
				store.commit('incrementReloadActiveTasksKey');
			};
			return {
				now,
				menuOpen,
				openTask,
				stopTask,
				formatElapsed,
				taskElapsed,
				totalElapsed,
			};
		},
	});
</script>
