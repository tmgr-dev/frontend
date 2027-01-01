<template>
	<nav
		ref="railEl"
		data-testid="desktop-rail"
		:aria-label="$t('desktop.rail.groupLabel')"
		class="sticky top-0 z-20 flex h-full shrink-0 flex-col gap-1 self-start border-r border-sidebar-border bg-sidebar px-1.5 pb-2 text-sidebar-foreground"
		:style="{ width: railWidthPx(collapsed) }"
	>
		<div
			v-if="needsTitlebarInset"
			data-tauri-drag-region
			class="h-[var(--titlebar-h,0px)] shrink-0"
		/>
		<template v-for="item in items" :key="item.key">
			<div v-if="item.key === 'manager'" class="my-1 h-px bg-line" />
			<button
				type="button"
				:data-testid="`desktop-rail-${item.key}`"
				class="relative flex flex-col items-center gap-1 rounded-[10px] px-0.5 py-2 text-[10px] font-semibold text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
				:class="[
					item.active ? 'bg-sidebar-accent text-ink' : '',
					item.popped ? 'opacity-45' : '',
				]"
				:data-popped="item.popped ? 'true' : undefined"
				:title="item.popped ? $t('desktop.rail.popped') : item.label"
				:aria-label="item.label"
				:aria-current="item.active ? 'page' : undefined"
				@click="activate(item.key)"
			>
				<component
					:is="item.icon"
					class="h-5 w-5 shrink-0"
					:class="hints ? 'invisible' : ''"
					aria-hidden="true"
				/>
				<span v-if="!collapsed" class="leading-none">{{ item.label }}</span>
				<kbd
					v-if="hints"
					class="pointer-events-none absolute top-2 left-1/2 flex h-5 w-5 -translate-x-1/2 items-center justify-center rounded bg-ink text-[11px] leading-none font-bold text-surface"
				>
					{{ RAIL_HOTKEY_LETTER[item.key] }}
				</kbd>
				<span
					v-if="item.badge > 0"
					:data-testid="`desktop-rail-${item.key}-badge`"
					class="absolute top-0.5 right-0.5 inline-flex h-4 min-w-4 items-center justify-center rounded-full bg-red-500 px-1 text-[10px] leading-none font-bold text-white tabular-nums"
				>
					{{ item.badge }}
				</span>
			</button>
		</template>
		<div ref="bottomEl" class="mt-auto flex flex-col gap-1" />
		<button
			type="button"
			data-testid="desktop-rail-collapse"
			class="flex justify-center rounded-lg p-1.5 text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
			:title="collapseLabel"
			:aria-label="collapseLabel"
			@click="toggleCollapsed"
		>
			<ChevronsRight v-if="collapsed" class="h-4 w-4" aria-hidden="true" />
			<ChevronsLeft v-else class="h-4 w-4" aria-hidden="true" />
		</button>
	</nav>
</template>

<script lang="ts">
	import {
		DECISIONS_TABS_EVENT,
		parseDecisionsTabs,
		selectDecisionsTab,
	} from '@/decisions/titlebarTabs';
	import { t } from '@/i18n';
	import {
		OUTBOX_HEADER_EVENT,
		parseOutboxHeader,
		sendOutboxHeaderAction,
	} from '@/outbox/titlebarHeader';
	import store from '@/store';
	import {
		parseTerminalHeader,
		sendTerminalHeaderAction,
		TERMINAL_HEADER_EVENT,
	} from '@/terminal/titlebarHeader';
	import {
		desktopPlatform,
		hasNativeTitleBar,
		isDesktopApp,
		isMacLike,
	} from '@/utils/desktop';
	import {
		ChevronsLeft,
		ChevronsRight,
		ClipboardCheck,
		FileText,
		LayoutGrid,
		MessageSquare,
		Send,
		SquareTerminal,
	} from 'lucide-vue-next';
	import {
		computed,
		defineComponent,
		nextTick,
		onBeforeUnmount,
		onMounted,
		ref,
		watch,
	} from 'vue';
	import { useRoute, useRouter } from 'vue-router';
	import {
		activeScreen,
		decisionsTabs,
		outboxHeader,
		pendingDecisions,
		pendingOutbox,
		poppedScreens,
		terminalHeader,
		terminalTitle,
	} from './rail/activeScreen';
	import { railBottomEl, railCollapsed } from './rail/railHost';
	import {
		isCollapseHotkey,
		isRailChordHeld,
		isRailItemActive,
		isRailItemPopped,
		isRailKey,
		normalizeBadgeCount,
		parseActiveScreen,
		parsePoppedScreens,
		parseScreenTitle,
		RAIL_HOTKEY_LETTER,
		railKeyFromHotkey,
		railKeysFor,
		railRoute,
		railWidthPx,
		readLastScreen,
		readRailCollapsed,
		screenForRoute,
		screensLayoutArgs,
		shouldRestoreDockedScreen,
		writeLastScreen,
		writeRailCollapsed,
		type RailKey,
	} from './rail/railState';
	import { showScreen } from './rail/screenCommands';
	import {
		placeSectionOf,
		rememberPlace,
		restoredPath,
		savedPlace,
		type PlaceSection,
	} from './rail/sectionPlace';
	import { suspendDocked } from './rail/suspendDocked';

	const ICONS = {
		tasks: LayoutGrid,
		pages: FileText,
		manager: MessageSquare,
		decisions: ClipboardCheck,
		outbox: Send,
		terminal: SquareTerminal,
	};

	const sendLayout = async (collapsed: boolean) => {
		try {
			const { invoke } = await import('@tauri-apps/api/core');
			await invoke('screens_layout', screensLayoutArgs(collapsed));
		} catch {}
		await syncActiveScreen();
	};

	const syncActiveScreen = async () => {
		try {
			const { invoke } = await import('@tauri-apps/api/core');
			const screen = await invoke('screens_active');
			activeScreen.value = parseActiveScreen({ screen });
		} catch {}
	};

	const syncPoppedScreens = async () => {
		try {
			const { invoke } = await import('@tauri-apps/api/core');
			poppedScreens.value = parsePoppedScreens(await invoke('screens_popped'));
		} catch {}
	};

	const readCount = async (command: string): Promise<number> => {
		try {
			const { invoke } = await import('@tauri-apps/api/core');
			return normalizeBadgeCount(await invoke(command));
		} catch {
			return 0;
		}
	};

	const hasStartupDeepLink = async (): Promise<boolean> => {
		try {
			const { getCurrent } = await import('@tauri-apps/plugin-deep-link');
			const urls = await getCurrent();
			return Array.isArray(urls) && urls.length > 0;
		} catch {
			return false;
		}
	};

	let startupRestoreDone = false;

	export default defineComponent({
		name: 'DesktopRail',
		setup() {
			const route = useRoute();
			const router = useRouter();
			const needsTitlebarInset = !hasNativeTitleBar();
			const railKeys = railKeysFor(desktopPlatform());

			const collapsed = railCollapsed;
			collapsed.value = readRailCollapsed();
			const railEl = ref<HTMLElement | null>(null);
			const bottomEl = ref<HTMLElement | null>(null);
			const hints = ref(false);
			const workspaceCode = computed<string | null>(
				() => store.getters.currentWorkspace?.code ?? null,
			);

			const badgeOf = (key: RailKey) =>
				key === 'decisions'
					? pendingDecisions.value
					: key === 'outbox'
						? pendingOutbox.value
						: 0;

			const items = computed(() =>
				railKeys.map((key) => ({
					key,
					icon: ICONS[key],
					label: t(`desktop.rail.${key}`),
					badge: badgeOf(key),
					active: isRailItemActive(
						key,
						route.name as string | undefined,
						activeScreen.value,
						poppedScreens.value,
					),
					popped: isRailItemPopped(key, poppedScreens.value),
				})),
			);

			const collapseLabel = computed(() =>
				t(collapsed.value ? 'desktop.rail.expand' : 'desktop.rail.collapse'),
			);

			const sectionOfPath = (path: string): PlaceSection | null => {
				const resolved = router.resolve(path);
				return resolved.matched.length
					? placeSectionOf(resolved.name as string | undefined)
					: null;
			};
			const stopRemember = router.afterEach((to, _from, failure) => {
				if (failure) return;
				rememberPlace(
					to.name as string | undefined,
					to.fullPath,
					workspaceCode.value,
				);
			});

			rememberPlace(
				route.name as string | undefined,
				route.fullPath,
				workspaceCode.value,
			);

			const initialSavedScreen = readLastScreen();
			const deepLinkCheck = isDesktopApp()
				? hasStartupDeepLink()
				: Promise.resolve(false);
			let activeChanged = false;
			let activation = 0;

			let landingDone = false;
			watch(
				[() => route.name, workspaceCode],
				([name, code]) => {
					if (landingDone) return;
					if (name === 'WorkspaceDashboard' && code) {
						landingDone = true;
						if (initialSavedScreen === 'pages') {
							void deepLinkCheck.then((hasDeepLink) => {
								if (
									disposed ||
									hasDeepLink ||
									activation > 0 ||
									activeChanged ||
									activeScreen.value ||
									route.name !== 'WorkspaceDashboard'
								) {
									return;
								}
								const landing =
									savedPlace('pages', code, sectionOfPath) ??
									railRoute('pages', code);
								if (landing) void router.replace(landing).catch(() => {});
							});
							return;
						}
						const landing = savedPlace('tasks', code, sectionOfPath);
						if (landing) void router.replace(landing).catch(() => {});
					} else if (name && name !== 'Dashboard') {
						landingDone = true;
					}
				},
				{ immediate: true },
			);

			const activate = (key: RailKey) => {
				if (!railKeys.includes(key)) return;
				activation += 1;
				let path = railRoute(key, workspaceCode.value);
				if (path && (key === 'tasks' || key === 'pages')) {
					const onThisSection =
						!activeScreen.value && placeSectionOf(route.name as string) === key;
					const saved = onThisSection
						? null
						: savedPlace(key, workspaceCode.value, sectionOfPath);
					if (saved) {
						path = saved;
						restoredPath.value = saved;
					}
				}
				if (path) {
					const seq = activation;
					void router
						.push(path)
						.catch(() => {})
						.then(() => nextTick())
						.then(() => new Promise((r) => requestAnimationFrame(r)))
						.then(() => {
							if (seq === activation) {
								writeLastScreen(key);
								return showScreen(key);
							}
						});
					return;
				}
				if (key === 'tasks' || key === 'pages') return;
				writeLastScreen(key);
				void showScreen(key);
			};

			const setCollapsed = (value: boolean) => {
				collapsed.value = value;
				writeRailCollapsed(value);
			};
			let lastToggle = 0;
			const toggleCollapsed = () => {
				const now = Date.now();
				if (now - lastToggle < 200) return;
				lastToggle = now;
				setCollapsed(!collapsed.value);
			};

			watch(
				collapsed,
				(value) => {
					document.documentElement.style.setProperty(
						'--rail-w',
						railWidthPx(value),
					);
				},
				{ immediate: true },
			);

			let layoutTimer: ReturnType<typeof setTimeout> | undefined;
			const scheduleLayout = () => {
				clearTimeout(layoutTimer);
				layoutTimer = setTimeout(() => void sendLayout(collapsed.value), 50);
			};
			watch(collapsed, scheduleLayout);

			watch(activeScreen, (screen) => {
				if (screen !== 'decisions') decisionsTabs.value = null;
				else void selectDecisionsTab('sync').catch(() => undefined);
				if (screen !== 'outbox') outboxHeader.value = null;
				else void sendOutboxHeaderAction('sync').catch(() => undefined);
				if (screen !== 'terminal') terminalHeader.value = null;
				else
					void sendTerminalHeaderAction({ action: 'sync' }).catch(
						() => undefined,
					);
			});
			watch(poppedScreens, (popped) => {
				if (popped.includes('decisions')) decisionsTabs.value = null;
				if (popped.includes('outbox')) outboxHeader.value = null;
				if (popped.includes('terminal')) terminalHeader.value = null;
			});

			const onKeydown = (event: KeyboardEvent) => {
				if (isCollapseHotkey(event)) {
					event.preventDefault();
					toggleCollapsed();
					return;
				}
				hints.value = isRailChordHeld(event);
				const key = railKeyFromHotkey(event);
				if (!key) return;
				event.preventDefault();
				event.stopImmediatePropagation();
				activate(key);
			};
			const onKeyup = (event: KeyboardEvent) => {
				if (!isRailChordHeld(event)) hints.value = false;
			};
			const onBlur = () => {
				hints.value = false;
			};

			const stops: Array<() => void> = [];
			let disposed = false;
			const keep = (stop: () => void) => {
				if (disposed) stop();
				else stops.push(stop);
			};

			const syncCount = async (
				event: string,
				command: string,
				apply: (count: number) => void,
			) => {
				let received = false;
				try {
					const { listen } = await import('@tauri-apps/api/event');
					keep(
						await listen<{ count?: unknown }>(event, (e) => {
							received = true;
							if (typeof e.payload?.count === 'number') {
								apply(normalizeBadgeCount(e.payload.count));
							} else {
								void readCount(command).then(apply);
							}
						}),
					);
				} catch {}
				const count = await readCount(command);
				if (!disposed && !received) apply(count);
			};

			onMounted(() => {
				if (!isDesktopApp()) return;
				railBottomEl.value = bottomEl.value;
				window.addEventListener('keydown', onKeydown, true);
				window.addEventListener('keyup', onKeyup, true);
				window.addEventListener('blur', onBlur);
				window.addEventListener('resize', scheduleLayout);
				if (typeof ResizeObserver !== 'undefined' && railEl.value) {
					const observer = new ResizeObserver(scheduleLayout);
					observer.observe(railEl.value);
					keep(() => observer.disconnect());
				}
				const suspendReady = suspendDocked(false);
				const layoutReady = sendLayout(collapsed.value);
				const poppedReady = syncPoppedScreens();
				void syncCount(
					'decisions://changed',
					'decisions_open_count',
					(count) => (pendingDecisions.value = count),
				);
				void syncCount(
					'outbox://changed',
					'outbox_pending_count',
					(count) => (pendingOutbox.value = count),
				);
				const listenersReady = (async () => {
					try {
						const { listen } = await import('@tauri-apps/api/event');
						keep(await listen('rail://toggle', () => toggleCollapsed()));
						keep(
							await listen<unknown>('screens://active', (e) => {
								activeChanged = true;
								const next = parseActiveScreen(e.payload);
								const prev = activeScreen.value;
								activeScreen.value = next;
								if (next) {
									writeLastScreen(next);
								} else if (prev) {
									writeLastScreen(
										screenForRoute(route.name as string | undefined) === 'pages'
											? 'pages'
											: 'tasks',
									);
								}
							}),
						);
						keep(
							await listen<unknown>('screens://title', (e) => {
								const parsed = parseScreenTitle(e.payload);
								if (parsed?.screen === 'terminal')
									terminalTitle.value = parsed.title;
							}),
						);
						keep(
							await listen<unknown>('screens://popped', (e) => {
								poppedScreens.value = parsePoppedScreens(e.payload);
							}),
						);
						keep(
							await listen<unknown>('rail://go', (e) => {
								if (isRailKey(e.payload)) activate(e.payload);
							}),
						);
						keep(
							await listen<unknown>(DECISIONS_TABS_EVENT, (e) => {
								decisionsTabs.value = parseDecisionsTabs(e.payload);
							}),
						);
						keep(
							await listen<unknown>(OUTBOX_HEADER_EVENT, (e) => {
								outboxHeader.value = parseOutboxHeader(e.payload);
							}),
						);
						keep(
							await listen<unknown>(TERMINAL_HEADER_EVENT, (e) => {
								terminalHeader.value = parseTerminalHeader(e.payload);
							}),
						);
					} catch {}
					void selectDecisionsTab('sync').catch(() => undefined);
					void sendOutboxHeaderAction('sync').catch(() => undefined);
					void sendTerminalHeaderAction({ action: 'sync' }).catch(
						() => undefined,
					);
				})();
				if (!startupRestoreDone) {
					startupRestoreDone = true;
					void Promise.all([
						listenersReady,
						suspendReady,
						layoutReady,
						poppedReady,
						deepLinkCheck,
					]).then(([, , , , hasDeepLink]) => {
						if (disposed) return;
						const target = shouldRestoreDockedScreen({
							saved: initialSavedScreen,
							railKeys,
							active: activeScreen.value,
							popped: poppedScreens.value,
							isMacLike: isMacLike(desktopPlatform()),
							hasDeepLink,
							userInteracted: activation > 0 || activeChanged,
						});
						if (target) void showScreen(target);
					});
				}
			});

			onBeforeUnmount(() => {
				disposed = true;
				stopRemember();
				railBottomEl.value = null;
				window.removeEventListener('keydown', onKeydown, true);
				window.removeEventListener('keyup', onKeyup, true);
				window.removeEventListener('blur', onBlur);
				window.removeEventListener('resize', scheduleLayout);
				clearTimeout(layoutTimer);
				stops.splice(0).forEach((stop) => stop());
				document.documentElement.style.removeProperty('--rail-w');
			});

			return {
				RAIL_HOTKEY_LETTER,
				railEl,
				bottomEl,
				collapsed,
				collapseLabel,
				hints,
				items,
				needsTitlebarInset,
				railWidthPx,
				toggleCollapsed,
				activate,
			};
		},
		components: { ChevronsLeft, ChevronsRight },
	});
</script>
