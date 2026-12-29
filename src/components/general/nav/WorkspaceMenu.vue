<template>
	<component
		:is="compact ? 'div' : SidebarMenuItem"
		:class="compact && 'min-w-0'"
	>
		<DropdownMenu :open="open" @update:open="open = $event">
			<DropdownMenuTrigger as-child>
				<button
					v-if="compact"
					type="button"
					data-testid="titlebar-workspace-switcher"
					data-tour="nav.workspace-switcher"
					:title="$t('nav.sidebar.switchWorkspace')"
					:aria-label="$t('nav.sidebar.switchWorkspace')"
					class="flex h-8 max-w-[11rem] min-w-0 items-center gap-1.5 rounded-md px-1.5 text-sm font-semibold text-ink transition-colors hover:bg-surface-hover focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden data-[state=open]:bg-surface-hover"
				>
					<span
						class="flex size-5 shrink-0 items-center justify-center rounded-md bg-sidebar-primary text-sidebar-primary-foreground"
						:style="workspaceIconStyle(activeWorkspace?.color)"
					>
						<PackageOpen class="size-3" />
					</span>
					<Skeleton v-if="isLoadingWorkspace" class="h-4 w-24" />
					<span v-else class="truncate">{{ activeWorkspace?.name }}</span>
					<span
						v-if="activeWorkspace?.is_local"
						class="shrink-0 rounded bg-amber-500/15 px-1 py-0.5 text-2xs font-semibold text-amber-600 uppercase dark:text-amber-400"
						data-testid="local-workspace-badge"
						data-tour="local.badge"
						>{{ $t('nav.sidebar.local') }}</span
					>
					<ChevronsUpDown class="size-3.5 shrink-0 text-ink-subtle" />
				</button>
				<SidebarMenuButton
					v-else
					size="lg"
					data-tour="nav.workspace-switcher"
					class="data-[state=open]:bg-sidebar-accent data-[state=open]:text-sidebar-accent-foreground"
				>
					<div
						class="flex min-w-0 flex-1 items-center gap-2"
						@click="openWorkspaceHome"
					>
						<div
							class="flex aspect-square size-8 shrink-0 items-center justify-center rounded-lg bg-sidebar-primary text-sidebar-primary-foreground"
							:style="workspaceIconStyle(activeWorkspace?.color)"
						>
							<PackageOpen class="size-4" />
						</div>

						<div class="grid flex-1 text-left text-sm leading-tight">
							<template v-if="isLoadingWorkspace">
								<Skeleton class="h-3.5 w-24" />
								<Skeleton class="mt-1 h-3 w-20" />
							</template>
							<template v-else>
								<span class="flex min-w-0 items-center gap-1.5">
									<span class="truncate font-semibold">
										{{ activeWorkspace?.name }}
									</span>
									<span
										v-if="activeWorkspace?.is_local"
										class="shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 text-2xs font-semibold text-amber-600 uppercase dark:text-amber-400"
										data-testid="local-workspace-badge"
										data-tour="local.badge"
										>{{ $t('nav.sidebar.local') }}</span
									>
									<span
										v-if="isDemo"
										class="shrink-0 rounded bg-violet-500/15 px-1.5 py-0.5 text-2xs font-semibold text-violet-600 uppercase dark:text-violet-400"
										data-testid="demo-badge"
										data-tour="ghost.badge"
										>{{ $t('nav.sidebar.demo') }}</span
									>
								</span>
								<span class="truncate text-xs">{{
									activeWorkspace?.is_local
										? $t('nav.sidebar.storedOnComputer')
										: $t('nav.sidebar.currentWorkspace')
								}}</span>
							</template>
						</div>
					</div>
					<span
						class="ml-auto flex size-7 shrink-0 items-center justify-center rounded-md hover:bg-sidebar-border"
						:title="$t('nav.sidebar.switchWorkspace')"
					>
						<ChevronsUpDown class="size-4" />
					</span>
				</SidebarMenuButton>
			</DropdownMenuTrigger>

			<DropdownMenuContent
				:class="[
					'max-h-[30rem] min-w-56 overflow-y-auto rounded-lg',
					compact ? 'w-64' : 'w-(--radix-dropdown-menu-trigger-width)',
				]"
				align="start"
				side="bottom"
				:side-offset="4"
			>
				<DropdownMenuLabel class="text-xs text-muted-foreground">
					{{ $t('nav.sidebar.workspaces') }}
				</DropdownMenuLabel>

				<DropdownMenuItem
					v-for="workspace in workspaces"
					:key="workspace.name"
					class="cursor-pointer gap-2 p-2"
					@click="switchWorkspace(workspace)"
				>
					<div
						class="flex size-6 items-center justify-center rounded-sm border"
						:style="workspaceIconStyle(workspace.color)"
					>
						<component
							:is="workspace.id === activeWorkspace.id ? PackageOpen : Package"
							class="size-4 shrink-0"
						/>
					</div>

					<span class="flex-1">{{ workspace.name }}</span>
					<span
						v-if="workspace.is_local"
						class="rounded bg-muted px-1.5 py-0.5 text-2xs font-semibold text-muted-foreground dark:bg-muted"
						:title="workspace.path"
						>{{ $t('nav.sidebar.local') }}</span
					>

					<button
						v-if="canLeaveWorkspace(workspace)"
						@click.stop="exitWorkspace(workspace, $event)"
						class="ml-auto flex size-6 items-center justify-center rounded transition-colors hover:bg-destructive/10 hover:text-destructive"
						:title="$t('nav.sidebar.leaveWorkspace')"
					>
						<LogOut class="size-4" />
					</button>
				</DropdownMenuItem>

				<DropdownMenuSeparator />

				<DropdownMenuItem
					class="cursor-pointer gap-2 p-2"
					@click="go('/settings/workspaces?create')"
				>
					<div
						class="flex size-6 items-center justify-center rounded-md border bg-background"
					>
						<Plus class="size-4" />
					</div>
					<div class="font-medium text-muted-foreground">
						{{ $t('nav.sidebar.addWorkspace') }}
					</div>
				</DropdownMenuItem>

				<template v-if="isDesktop && activeWorkspace?.is_local">
					<DropdownMenuItem
						class="cursor-pointer gap-2 p-2"
						@click="runLocalAction('reveal')"
					>
						<div
							class="flex size-6 items-center justify-center rounded-md border bg-background"
						>
							<FolderOpen class="size-4" />
						</div>
						<div class="font-medium text-muted-foreground">
							{{ revealLabel }}
						</div>
					</DropdownMenuItem>
					<DropdownMenuItem
						class="cursor-pointer gap-2 p-2"
						@click="runLocalAction('export')"
					>
						<div
							class="flex size-6 items-center justify-center rounded-md border bg-background"
						>
							<FileDown class="size-4" />
						</div>
						<div class="font-medium text-muted-foreground">
							{{ $t('nav.sidebar.exportMarkdown') }}
						</div>
					</DropdownMenuItem>
					<DropdownMenuItem
						v-if="!isLocalOnly && !isDemo"
						class="cursor-pointer gap-2 p-2"
						data-testid="move-to-cloud-menu-item"
						@click="moveToCloudAfterLeave"
					>
						<div
							class="flex size-6 items-center justify-center rounded-md border bg-background"
						>
							<CloudUpload class="size-4" />
						</div>
						<div class="font-medium text-muted-foreground">
							{{ $t('nav.sidebar.moveToCloud') }}
						</div>
					</DropdownMenuItem>
				</template>

				<DropdownMenuItem
					v-if="isDesktop"
					class="cursor-pointer gap-2 p-2"
					@click="openLocalDialogAfterLeave"
				>
					<div
						class="flex size-6 items-center justify-center rounded-md border bg-background"
					>
						<HardDrive class="size-4" />
					</div>
					<div class="font-medium text-muted-foreground">
						{{ $t('nav.sidebar.newLocalWorkspace') }}
					</div>
				</DropdownMenuItem>

				<DropdownMenuItem
					class="cursor-pointer gap-2 p-2"
					@click="go('/settings/workspaces?invite')"
				>
					<div
						class="flex size-6 items-center justify-center rounded-md border bg-background"
					>
						<UserPlus class="size-4" />
					</div>
					<div class="font-medium text-muted-foreground">
						{{ $t('nav.sidebar.inviteMembers') }}
					</div>
				</DropdownMenuItem>
			</DropdownMenuContent>
		</DropdownMenu>
	</component>
</template>

<script lang="ts">
	import { userLoading } from '@/actions/tmgr/user';
	import {
		DropdownMenu,
		DropdownMenuContent,
		DropdownMenuItem,
		DropdownMenuLabel,
		DropdownMenuSeparator,
		DropdownMenuTrigger,
	} from '@/components/ui/dropdown-menu';
	import { SidebarMenuButton, SidebarMenuItem } from '@/components/ui/sidebar';
	import { Skeleton } from '@/components/ui/skeleton';
	import { useDemoWorkspace } from '@/composable/useDemoWorkspace';
	import { injectWorkspaceSwitcher } from '@/composable/useWorkspaceSwitcher';
	import { t } from '@/i18n';
	import store from '@/store';
	import { desktopPlatform, isDesktopApp } from '@/utils/desktop';
	import { workspaceIconStyle } from '@/utils/workspaceColor';
	import {
		ChevronsUpDown,
		FileDown,
		FolderOpen,
		CloudUpload,
		HardDrive,
		LogOut,
		Package,
		PackageOpen,
		Plus,
		UserPlus,
	} from 'lucide-vue-next';
	import { useDockedSuspend } from '@/components/desktop/rail/dockedSuspend';
	import { afterLeavingDocked } from '@/components/desktop/rail/screenCommands';
	import { computed, defineComponent, markRaw, ref } from 'vue';
	import { useRouter } from 'vue-router';

	export default defineComponent({
		name: 'WorkspaceMenu',
		components: {
			DropdownMenu,
			DropdownMenuContent,
			DropdownMenuItem,
			DropdownMenuLabel,
			DropdownMenuSeparator,
			DropdownMenuTrigger,
			SidebarMenuButton,
			SidebarMenuItem,
			Skeleton,
			ChevronsUpDown,
			CloudUpload,
			FileDown,
			FolderOpen,
			HardDrive,
			LogOut,
			PackageOpen,
			Plus,
			UserPlus,
		},
		props: {
			compact: { type: Boolean, default: false },
		},
		setup(props) {
			const open = ref(false);
			if (props.compact) useDockedSuspend('workspace-menu', open);
			const router = useRouter();
			const switcher = injectWorkspaceSwitcher();
			const { isDemo } = useDemoWorkspace();
			const isDesktop = isDesktopApp();
			const isLocalOnly = computed(() => store.getters.isLocalOnly === true);
			const isLoadingWorkspace = computed(
				() =>
					store.getters.canUseApp &&
					!switcher.activeWorkspace.value?.id &&
					(switcher.sidebarPending.value || userLoading.value),
			);
			const revealLabel = computed(() => {
				const platform = desktopPlatform();
				if (platform === 'windows') return t('nav.sidebar.revealWindows');
				if (platform === 'linux') return t('nav.sidebar.revealLinux');
				return t('nav.sidebar.revealMac');
			});
			const go = afterLeavingDocked((to: string) => router.push(to));
			const switchWorkspace = afterLeavingDocked(switcher.setActiveWorkspace);
			const exitWorkspace = afterLeavingDocked(switcher.handleExitWorkspace);
			const moveToCloudAfterLeave = afterLeavingDocked(switcher.moveToCloud);
			const openLocalDialogAfterLeave = afterLeavingDocked(
				switcher.openLocalWorkspaceDialog,
			);
			const openWorkspaceHome = (event: MouseEvent) => {
				const target = event.currentTarget as HTMLElement | null;
				if (
					event.button !== 0 ||
					target?.closest('[data-collapsible="icon"]')
				) {
					return;
				}
				event.stopPropagation();
				event.preventDefault();
				void go('/app');
			};
			return {
				...switcher,
				open,
				SidebarMenuItem: markRaw(SidebarMenuItem),
				isDemo,
				isDesktop,
				isLocalOnly,
				isLoadingWorkspace,
				revealLabel,
				openWorkspaceHome,
				go,
				switchWorkspace,
				exitWorkspace,
				moveToCloudAfterLeave,
				openLocalDialogAfterLeave,
				workspaceIconStyle,
				Package,
				PackageOpen,
			};
		},
	});
</script>
