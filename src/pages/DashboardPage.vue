<script setup lang="ts">
	import BaseLayout from '@/components/layouts/BaseLayout.vue';
	import store from '@/store';
	import { toggleDay } from '@/utils/dashboard/activityDayFilter';
	import { isTaskActivity, modifierLabel } from '@/utils/dashboardHelpers';
	import { dashboardStatisticTarget, taskTarget } from '@/utils/dashboardLinks';
	import { desktopPlatform } from '@/utils/desktop';
	import type { Component } from 'vue';
	import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
	import { useRoute, useRouter } from 'vue-router';

	// Dashboard components
	import ActivityChart from '@/components/dashboard/ActivityChart.vue';
	import ActivityFeed from '@/components/dashboard/ActivityFeed.vue';
	import HeatmapSkeleton from '@/components/dashboard/HeatmapSkeleton.vue';
	import KpiCard from '@/components/dashboard/KpiCard.vue';
	import StatisticsGrid from '@/components/dashboard/StatisticsGrid.vue';
	import TeamActivityWidget from '@/components/dashboard/TeamActivityWidget.vue';
	import TopCategoriesCard from '@/components/dashboard/TopCategoriesCard.vue';
	import HeatmapCalendar from '@/components/general/HeatmapCalendar.vue';

	// UI components
	import ErrorBoundary from '@/components/ErrorBoundary.vue';
	import Button from '@/components/ui/button/Button.vue';
	import {
		Select,
		SelectContent,
		SelectItem,
		SelectTrigger,
		SelectValue,
	} from '@/components/ui/select';

	// Composables
	import { useActivityFeed } from '@/composable/useActivityFeed';
	import { useDashboard } from '@/composable/useDashboard';
	import { useDashboardTrends } from '@/composable/useDashboardTrends';
	import { setDocumentTitle } from '@/composable/useDocumentTitle';
	import { useErrorHandler } from '@/composable/useErrorHandler';
	import { useFeatureToggles } from '@/composable/useFeatureToggles';
	import {
		LAST_12_MONTHS,
		useHeatmapRange,
	} from '@/composable/useHeatmapRange';
	import { useNetworkStatus } from '@/composable/useNetworkStatus';
	import { usePusher } from '@/composable/usePusher';
	import { t } from '@/i18n';

	// Types
	import type {
		Activity,
		ActivityFilters,
		DashboardPeriod,
		DashboardStatistics,
		DashboardTone,
		TeamMemberStatus,
	} from '@/types/dashboard';
	import {
		heatmapHeadline,
		heatmapStreakText,
		utcToday,
	} from '@/utils/dashboard/heatmapRange';
	import { secondsToHours } from '@/utils/dashboard/periodStats';
	import { formatTrackedSeconds } from '@/utils/dashboard/teamActivityFormat';

	// Icons
	import {
		DEFAULT_RECAP_YEAR,
		dismissRecapBanner,
		getYearRecap,
		isRecapBannerDismissed,
		isRecapSeen,
		markRecapSeen,
		type YearRecap,
	} from '@/actions/tmgr/recap';
	import YearRecapStories from '@/components/recap/YearRecapStories.vue';
	import {
		ArrowPathIcon,
		ExclamationTriangleIcon,
		SignalSlashIcon,
		WifiIcon,
	} from '@heroicons/vue/24/outline';
	import {
		Activity as ActivityIcon,
		CircleCheck,
		Clock,
		LayoutDashboard,
		Sparkles,
		Users,
		X,
	} from 'lucide-vue-next';

	// Feature Gate
	import FeatureGate from '@/components/general/FeatureGate.vue';
	import DashboardPreview from '@/components/previews/DashboardPreview.vue';

	const route = useRoute();
	const router = useRouter();

	// Get current workspace ID with better error handling
	const getCurrentWorkspaceId = (): number => {
		try {
			if (store.state.workspaces?.length) {
				const currentWorkspaceId = store.getters.currentWorkspaceId;

				if (currentWorkspaceId) {
					const currentWorkspace = store.state.workspaces.find(
						(workspace: { id: number; name: string; code: string }) =>
							Number(workspace.id) === Number(currentWorkspaceId),
					);

					if (currentWorkspace?.id) {
						return Number(currentWorkspace.id);
					}
				}

				const routeWorkspaceCode = route.params.workspace_code;
				if (routeWorkspaceCode) {
					const routeWorkspace = store.state.workspaces.find(
						(workspace: { id: number; name: string; code: string }) =>
							workspace.code === routeWorkspaceCode,
					);

					if (routeWorkspace?.id) {
						return Number(routeWorkspace.id);
					}
				}

				// Fallback to first workspace if current workspace setting is not found
				const firstWorkspace = store.state.workspaces[0];
				if (firstWorkspace?.id) {
					return Number(firstWorkspace.id);
				}
			}

			// Check route params as fallback
			const routeWorkspaceId =
				route.params.workspaceId || route.query.workspaceId;
			if (routeWorkspaceId && !isNaN(Number(routeWorkspaceId))) {
				return Number(routeWorkspaceId);
			}

			// Final fallback
			return 1;
		} catch (error) {
			console.warn('Error getting workspace ID:', error);
			return 1;
		}
	};

	const workspaceId = ref(getCurrentWorkspaceId());

	// Watch for store changes to update workspace ID
	watch(
		() => store.state.user?.settings,
		(newSettings) => {
			if (newSettings) {
				const newWorkspaceId = getCurrentWorkspaceId();
				if (newWorkspaceId !== workspaceId.value) {
					console.log(
						`Dashboard: Workspace changed from ${workspaceId.value} to ${newWorkspaceId}`,
					);
					workspaceId.value = newWorkspaceId;
				}
			}
		},
		{ deep: true },
	);

	// Dashboard composable
	const {
		statistics,
		heatmapData,
		teamActivity,
		teamActivityWindow,
		setTeamActivityWindow,
		loadingStates,
		error: dashboardError,
		loadDashboard: loadDashboardSections,
		refreshSection,
		refreshDashboard: refreshDashboardSections,
		clearError,
		hasError,
		isAnyLoading,
		isInitialLoad,
		updateStatistics,
		updateTeamMemberStatus,
	} = useDashboard(workspaceId, { includeActivities: false });

	// Activity feed composable
	const {
		activities: feedActivities,
		loadMore: loadMoreActivities,
		refresh: refreshActivities,
		applyFilters: applyActivityFilters,
		enableRealTime: enableActivityRealTime,
		disableRealTime: disableActivityRealTime,
		canLoadMore,
		loading: feedLoading,
		loadingMore: feedLoadingMore,
		filters: feedFilters,
		totalItems: feedTotalItems,
		error: feedError,
	} = useActivityFeed(workspaceId);

	const selectedDate = computed(() => feedFilters.value.date);
	const handleHeatmapSelect = (date: string) =>
		handleActivityFiltersChange({
			date: toggleDay(selectedDate.value, date) ?? undefined,
		});
	const clearSelectedDate = () =>
		handleActivityFiltersChange({ date: undefined });

	const heatmapRange = useHeatmapRange({
		heatmapData,
		workspaceId: () => workspaceId.value,
		userId: () => store.state.user?.id,
	});
	const heatmapCard = computed(() => {
		const data = heatmapRange.data.value;
		const isYear = heatmapRange.year.value !== null;
		const state = loadingStates.value.heatmap;
		return {
			data,
			loading: isYear ? heatmapRange.loading.value : state.isLoading,
			error: isYear ? heatmapRange.error.value : !!state.error,
			summary: data
				? `${heatmapHeadline(
						data.total_contributions,
						heatmapRange.year.value,
					)}. ${heatmapStreakText(
						data.streak,
						heatmapRange.year.value,
						utcToday(),
					)}.`
				: '',
		};
	});
	const retryHeatmap = () =>
		heatmapRange.year.value !== null
			? heatmapRange.reload()
			: refreshSection('heatmap');

	// Pusher composable for real-time updates
	const {
		isConnected: isPusherConnected,
		connectionError,
		subscribeToWorkspace,
		unsubscribeHandlerFromWorkspace,
		reconnect: reconnectPusher,
	} = usePusher();

	// Network status monitoring
	const { isOffline, checkConnection, onOnline, onOffline } =
		useNetworkStatus();

	// Error handling
	const {
		hasError: hasGlobalError,
		canRetry: canRetryGlobal,
		isRetrying: isRetryingGlobal,
		errorMessage: globalErrorMessage,
		setError: setGlobalError,
		clearError: clearGlobalError,
		retry: retryGlobal,
		handleError: handleGlobalError,
	} = useErrorHandler({
		maxRetries: 3,
		retryDelay: 1000,
		exponentialBackoff: true,
	});

	// Local state
	const showConnectionStatus = ref(false);
	const errorBoundaryRef = ref<InstanceType<typeof ErrorBoundary> | null>(null);

	// Computed properties
	const currentWorkspace = computed(() => {
		if (!store.state.workspaces?.length) return null;

		return store.state.workspaces.find(
			(workspace: { id: number; name: string; code: string }) =>
				Number(workspace.id) === Number(workspaceId.value),
		);
	});

	const pageTitle = computed(() => {
		return currentWorkspace.value?.name
			? t('board.dashboardPage.titleWithWorkspace', {
					name: currentWorkspace.value.name,
				})
			: t('board.dashboardPage.title');
	});

	const workspaceUsersList = computed(() => {
		return (
			teamActivity.value?.members?.map((member) => ({
				id: member.id,
				name: member.name,
				has_avatar: member.has_avatar,
			})) || []
		);
	});

	const hasAnyError = computed(() => {
		return (
			hasError.value ||
			hasGlobalError.value ||
			!!connectionError.value ||
			isOffline.value
		);
	});

	const canRetry = computed(() => {
		return canRetryGlobal.value || (hasError.value && !isRetryingGlobal.value);
	});

	const combinedErrorMessage = computed(() => {
		if (isOffline.value) {
			return t('board.dashboardPage.errors.offline');
		}
		if (connectionError.value) {
			return t('board.dashboardPage.errors.realtime');
		}
		if (hasGlobalError.value) {
			return globalErrorMessage.value;
		}
		if (dashboardError.value) {
			return dashboardError.value.message;
		}
		return t('board.dashboardPage.errors.unexpected');
	});

	const isRealTimeActive = computed(() => {
		return isPusherConnected.value && !isOffline.value;
	});

	const { isFeatureEnabled } = useFeatureToggles();
	const displayedActivities = computed(() =>
		isFeatureEnabled('agent_work')
			? feedActivities.value
			: feedActivities.value.filter(
					(activity) => !String(activity.type ?? '').startsWith('agent_work'),
				),
	);
	const activityLoading = feedLoading;
	const activityLoadingMore = feedLoadingMore;

	const periods: { key: DashboardPeriod; labelKey: string }[] = [
		{ key: '7d', labelKey: 'board.dashboardPage.periods.week' },
		{ key: '30d', labelKey: 'board.dashboardPage.periods.month' },
	];
	const period = ref<DashboardPeriod>('7d');
	const periodDays = computed(() => (period.value === '30d' ? 30 : 7));
	const trends = useDashboardTrends({
		workspaceId,
		period,
		heatmapData,
		teamActivity,
		teamActivityWindow,
		teamState: computed(() => loadingStates.value.teamActivity),
	});
	const setPeriod = (next: DashboardPeriod) => {
		if (next === period.value) return;
		period.value = next;
		setTeamActivityWindow(next);
	};
	const retryTeam = () =>
		teamActivityWindow.value === period.value
			? refreshSection('teamActivity')
			: setTeamActivityWindow(period.value);
	const retryTrends = () =>
		Promise.all([
			refreshSection('heatmap'),
			retryTeam(),
			trends.loadTime(true),
		]);

	interface KpiCardView {
		kpiKey: string;
		label: string;
		icon: Component;
		tone: DashboardTone;
		value: string | null;
		loading: boolean;
		error: boolean;
		series: number[] | null;
		delta: number | null;
		hint: string;
		retry: () => unknown;
	}
	const kpiCards = computed<KpiCardView[]>(() => {
		const activity = trends.activity.value;
		const members = trends.members.value;
		const tracked = trends.tracked.value;
		const completed = trends.completed.value;
		const heatmapState = loadingStates.value.heatmap;
		const cards: KpiCardView[] = [
			{
				kpiKey: 'activity',
				label: t('board.dashboardPage.kpi.activity'),
				icon: ActivityIcon,
				tone: 'brand',
				value: activity ? String(activity.total) : null,
				loading: !activity && heatmapState.status !== 'error',
				error: !activity && heatmapState.status === 'error',
				series: activity?.values ?? null,
				delta: activity?.delta ?? null,
				hint: t('board.dashboardPage.kpi.activityHint'),
				retry: () => refreshSection('heatmap'),
			},
			{
				kpiKey: 'members',
				label: t('board.dashboardPage.kpi.members'),
				icon: Users,
				tone: 'done',
				value: members ? String(members.count) : null,
				loading: trends.teamPending.value,
				error: trends.teamFailed.value,
				series: members?.values ?? null,
				delta: null,
				hint: members
					? t('board.dashboardPage.kpi.membersHint', { total: members.total })
					: '',
				retry: retryTeam,
			},
		];
		if (trends.showTracked.value)
			cards.push({
				kpiKey: 'tracked',
				label: t('board.dashboardPage.kpi.tracked'),
				icon: Clock,
				tone: 'testing',
				value:
					tracked.seconds === null
						? null
						: formatTrackedSeconds(tracked.seconds),
				loading: trends.trackedLoading.value,
				error: trends.trackedFailed.value,
				series: tracked.perDay?.map(secondsToHours) ?? null,
				delta: tracked.delta,
				hint: t('board.dashboardPage.kpi.trackedHint'),
				retry: () => Promise.all([retryTeam(), trends.loadTime(true)]),
			});
		cards.push({
			kpiKey: 'completed',
			label: t('board.dashboardPage.kpi.completed'),
			icon: CircleCheck,
			tone: 'progress',
			value: completed === null ? null : String(completed),
			loading: trends.teamPending.value,
			error: trends.teamFailed.value,
			series: null,
			delta: null,
			hint: t('board.dashboardPage.kpi.completedHint'),
			retry: retryTeam,
		});
		return cards;
	});

	const chartSeries = computed(() => {
		const activity = trends.activity.value;
		const members = trends.members.value;
		const tracked = trends.tracked.value;
		return [
			activity && {
				key: 'activity',
				label: t('board.dashboardPage.kpi.activity'),
				tone: 'brand' as DashboardTone,
				values: activity.values,
				format: (v: number) => String(v),
			},
			members && {
				key: 'members',
				label: t('board.dashboardPage.kpi.members'),
				tone: 'done' as DashboardTone,
				values: members.values,
				format: (v: number) => String(v),
				showTotal: false,
			},
			trends.showTracked.value &&
				tracked.perDay && {
					key: 'tracked',
					label: t('board.dashboardPage.kpi.tracked'),
					tone: 'testing' as DashboardTone,
					values: tracked.perDay.map((s) => s / 3600),
					format: (v: number) =>
						t('board.dashboardPage.hours', { n: Math.round(v * 10) / 10 }),
				},
		].filter((s): s is Exclude<typeof s, false | null | undefined> => !!s);
	});
	const chartLoading = computed(
		() =>
			(!trends.activity.value &&
				loadingStates.value.heatmap.status !== 'error') ||
			(!trends.members.value && trends.teamPending.value) ||
			(trends.timeState.value === 'loading' && !trends.tracked.value.perDay),
	);
	const chartError = computed(
		() => !chartLoading.value && chartSeries.value.length === 0,
	);
	const showCategories = computed(
		() =>
			trends.showTracked.value &&
			(trends.timeState.value === 'loading' || !!trends.categories.value),
	);

	const loadDashboard = () => {
		if (disposed) return Promise.resolve();
		teamActivityWindow.value = period.value;
		return Promise.all([
			loadDashboardSections(),
			refreshActivities(),
			trends.loadTime(),
		]);
	};
	const refreshDashboard = () => {
		if (disposed) return Promise.resolve();
		return Promise.all([
			refreshDashboardSections(),
			refreshActivities(),
			trends.loadTime(true),
		]);
	};

	// Enhanced error handling
	const handleError = (error: any, context: string) => {
		console.error(`Dashboard ${context} error:`, error);

		// Use the error handler composable
		const normalizedError = handleGlobalError(error, context);

		// Additional error-specific handling
		if (normalizedError.type === 'network' || !navigator.onLine) {
			// Network errors are handled by the network status composable
			return;
		}

		// Log to external service if configured
		if ((window as any).Sentry) {
			(window as any).Sentry.captureException(error, {
				tags: { context },
				extra: { workspaceId: workspaceId.value },
			});
		}
	};

	const handleRetry = async () => {
		if (!canRetry.value) return;

		try {
			// Use the error handler's retry mechanism
			const success = await retryGlobal(async () => {
				clearError();
				await loadDashboard();
			});

			if (success) {
				console.log('Dashboard retry successful');
			}
		} catch (error) {
			handleError(error, 'retry');
		}
	};

	// Error boundary handlers
	const handleErrorBoundaryError = (error: Error, errorInfo: any) => {
		console.error('Error boundary caught error:', error, errorInfo);

		// Set global error state
		setGlobalError({
			message: error.message,
			type: 'component',
			timestamp: new Date().toISOString(),
			recoverable: true,
			details: errorInfo,
		});
	};

	const handleErrorBoundaryRetry = async () => {
		try {
			clearGlobalError();
			await loadDashboard();
		} catch (error) {
			handleError(error, 'error boundary retry');
		}
	};

	const handleErrorReport = (error: Error, errorInfo: any) => {
		// Send error report to support system
		const errorReport = {
			error: {
				name: error.name,
				message: error.message,
				stack: error.stack,
			},
			errorInfo,
			context: {
				workspaceId: workspaceId.value,
				url: window.location.href,
				userAgent: navigator.userAgent,
				timestamp: new Date().toISOString(),
			},
		};

		// Send to error reporting service
		fetch('/api/error-reports', {
			method: 'POST',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(errorReport),
		}).catch((reportError) => {
			console.error('Failed to send error report:', reportError);
		});
	};

	const handleRefresh = async () => {
		try {
			await Promise.all([refreshDashboard(), heatmapRange.reload()]);
		} catch (error) {
			handleError(error, 'refresh');
		}
	};

	// Real-time event handlers with animations
	const handleNewActivity = (activity: Activity) => {
		// Add activity with smooth animation

		// Show subtle notification with animation
		showActivityNotification(activity);

		console.log('New activity received:', activity);
	};

	const handleDashboardUpdate = (updates: Partial<DashboardStatistics>) => {
		// Update statistics with smooth transition
		updateStatistics(updates);

		// Trigger subtle visual feedback
		showStatisticsUpdate();

		console.log('Dashboard statistics updated:', updates);
	};

	const handleMemberStatusChange = (member: TeamMemberStatus) => {
		// Update team activity with animation
		updateTeamMemberStatus(member.id, { members: [member] });

		// Show member status change notification
		showMemberStatusNotification(member);

		console.log('Member status changed:', member);
	};

	// Notification and animation helpers
	const showActivityNotification = (activity: Activity) => {
		// Create a subtle notification for new activities
		const notification = {
			id: Date.now(),
			type: 'activity',
			message: `New ${activity.type.replace('_', ' ')}: ${
				activity.description
			}`,
			duration: 3000,
		};

		// You could integrate with a toast notification system here
		console.log('Activity notification:', notification);
	};

	const showStatisticsUpdate = () => {
		// Trigger a subtle animation on statistics cards
		const statisticsElement = document.querySelector('.statistics-grid');
		if (statisticsElement) {
			statisticsElement.classList.add('animate-pulse');
			setTimeout(() => {
				statisticsElement.classList.remove('animate-pulse');
			}, 500);
		}
	};

	const showMemberStatusNotification = (member: TeamMemberStatus) => {
		const notification = {
			id: Date.now(),
			type: 'member',
			message: `${member.name} is now ${
				member.is_online ? 'online' : 'offline'
			}`,
			duration: 2000,
		};

		console.log('Member status notification:', notification);
	};

	// Navigation handlers
	const openTask = (taskId: number | null | undefined) => {
		const target = taskTarget(taskId);
		if (target) store.commit('setCurrentTaskIdForModal', target.taskId);
	};

	const handleStatisticCardClick = (filter: Record<string, any>) => {
		const target = dashboardStatisticTarget(filter);
		if (target) router.push(target);
	};

	const handleActivityClick = (activity: Activity) => {
		if (isTaskActivity(activity.subject_type)) openTask(activity.subject_id);
	};

	const handleTaskClick = (taskId: number) => {
		openTask(taskId);
	};

	const handleMemberClick = (member: TeamMemberStatus) => {
		router.push({
			name: 'WorkspaceMember',
			params: {
				workspace_code: route.params.workspace_code,
				user_id: member.id,
			},
		});
	};

	// Activity filters handler
	const handleActivityFiltersChange = async (filters: ActivityFilters) => {
		try {
			await applyActivityFilters(filters);
		} catch (error) {
			handleError(error, 'activity filters');
		}
	};

	// Connection status monitoring
	const updateConnectionStatus = () => {
		showConnectionStatus.value = true;
		setTimeout(() => {
			showConnectionStatus.value = false;
		}, 3000);
	};

	// Network status event handlers
	onOnline(() => {
		if (disposed) return;
		console.log('Network connection restored');
		clearGlobalError();

		// Reconnect and refresh data
		nextTick(async () => {
			if (disposed) return;
			try {
				reconnectPusher();
				await handleRefresh();
				if (!disposed) updateConnectionStatus();
			} catch (error) {
				if (!disposed) handleError(error, 'network reconnection');
			}
		});
	});

	onOffline(() => {
		console.log('Network connection lost');
		setGlobalError({
			message: t('board.dashboardPage.errors.connectionLostMessage'),
			type: 'network',
			timestamp: new Date().toISOString(),
			recoverable: true,
		});
		updateConnectionStatus();
	});

	let disposed = false;
	let subscribedWorkspaceId: number | null = null;
	let subscriptionId = '';

	// Setup real-time subscriptions
	const setupRealTimeUpdates = () => {
		if (
			disposed ||
			!workspaceId.value ||
			subscribedWorkspaceId === workspaceId.value
		)
			return;
		cleanupRealTimeUpdates();

		try {
			subscriptionId = subscribeToWorkspace(workspaceId.value, {
				onActivityCreated: handleNewActivity,
				onDashboardUpdated: handleDashboardUpdate,
				onMemberStatusChanged: handleMemberStatusChange,
				onError: (error) => handleError(error, 'real-time'),
				onReconnect: () => {
					console.log('Real-time connection restored');
					handleRefresh();
				},
			});

			subscribedWorkspaceId = workspaceId.value;

			// Enable activity feed real-time updates
			enableActivityRealTime(workspaceId.value);
		} catch (error) {
			handleError(error, 'real-time setup');
		}
	};

	// Cleanup real-time subscriptions
	const cleanupRealTimeUpdates = () => {
		if (subscribedWorkspaceId !== null && subscriptionId) {
			unsubscribeHandlerFromWorkspace(subscribedWorkspaceId, subscriptionId);
		}
		subscribedWorkspaceId = null;
		subscriptionId = '';
		disableActivityRealTime();
	};

	// Watch for workspace changes
	watch(
		() => workspaceId.value,
		(newWorkspaceId, oldWorkspaceId) => {
			if (disposed) return;
			if (oldWorkspaceId) {
				cleanupRealTimeUpdates();
			}

			if (newWorkspaceId) {
				setupRealTimeUpdates();
				loadDashboard();
			}
		},
	);

	// Keyboard navigation
	const handleKeyboardNavigation = (event: KeyboardEvent) => {
		// Handle keyboard shortcuts for dashboard navigation
		if (event.ctrlKey || event.metaKey) {
			switch (event.key) {
				case 'r':
					event.preventDefault();
					handleRefresh();
					break;
				case '1':
					event.preventDefault();
					event.stopPropagation();
					// Focus on statistics section
					document
						.querySelector<HTMLElement>(
							'[aria-labelledby="statistics-heading"]',
						)
						?.focus();
					break;
				case '2':
					event.preventDefault();
					event.stopPropagation();
					// Focus on heatmap section
					document
						.querySelector<HTMLElement>('[aria-labelledby="heatmap-heading"]')
						?.focus();
					break;
				case '3':
					event.preventDefault();
					event.stopPropagation();
					// Focus on activity feed
					document
						.querySelector<HTMLElement>('[aria-labelledby="activity-heading"]')
						?.focus();
					break;
				case '4':
					event.preventDefault();
					event.stopPropagation();
					// Focus on team activity
					document
						.querySelector<HTMLElement>(
							'[aria-labelledby="team-activity-heading"]',
						)
						?.focus();
					break;
			}
		}

		// Handle escape key to clear errors
		if (event.key === 'Escape' && hasAnyError.value) {
			clearGlobalError();
			clearError();
		}
	};

	// Announce updates to screen readers
	const announceUpdate = (message: string) => {
		const announcement = document.createElement('div');
		announcement.setAttribute('aria-live', 'polite');
		announcement.setAttribute('aria-atomic', 'true');
		announcement.className = 'sr-only';
		announcement.textContent = message;

		document.body.appendChild(announcement);

		// Remove after announcement
		setTimeout(() => {
			document.body.removeChild(announcement);
		}, 1000);
	};

	// Lifecycle hooks
	const showRecapBanner = ref(false);
	const showRecapModal = ref(false);
	const recapData = ref<YearRecap | null>(null);
	const recapYear = DEFAULT_RECAP_YEAR;

	const openRecap = () => {
		if (recapData.value) {
			markRecapSeen(recapYear);
			showRecapModal.value = true;
			return;
		}
		router.push(`/recap/${recapYear}`);
	};

	const dismissRecap = () => {
		dismissRecapBanner(recapYear);
		showRecapBanner.value = false;
	};

	const probeRecapAvailability = async () => {
		if (store.getters.isLocalOnly) return;
		const dismissed = isRecapBannerDismissed(recapYear);
		const seen = isRecapSeen(recapYear);
		if (dismissed && seen) return;
		const recap = await getYearRecap(recapYear);
		if (!disposed && recap?.available) {
			recapData.value = recap;
			if (!dismissed) {
				showRecapBanner.value = true;
			}
			if (!seen) {
				markRecapSeen(recapYear);
				showRecapModal.value = true;
			}
		}
	};

	onMounted(async () => {
		void probeRecapAvailability();
		try {
			// Set page title
			setDocumentTitle(pageTitle.value);
			store.commit('setMetaTitle', pageTitle.value);

			// Setup keyboard navigation
			document.addEventListener('keydown', handleKeyboardNavigation);

			// Ensure workspaces are loaded before loading dashboard
			if (!store.state.workspaces?.length) {
				console.log('Loading workspaces before dashboard initialization...');
				await store.dispatch('loadWorkspaces');
			}

			if (disposed) return;
			// Load dashboard data
			await loadDashboard();
			if (disposed) return;

			// Setup real-time updates with accessibility
			setupRealTimeUpdates();

			// Announce initial load completion
			announceUpdate(t('board.dashboardPage.a11y.loadedAnnouncement'));
		} catch (error) {
			if (disposed) return;
			handleError(error, 'initialization');
			announceUpdate(t('board.dashboardPage.a11y.failedAnnouncement'));
		}
	});

	onUnmounted(() => {
		disposed = true;
		// Cleanup keyboard navigation
		document.removeEventListener('keydown', handleKeyboardNavigation);

		// Cleanup real-time subscriptions
		cleanupRealTimeUpdates();
	});
</script>

<template>
	<div>
		<FeatureGate
			feature-key="dashboard"
			:title="$t('board.dashboardPage.title')"
			:description="$t('board.dashboardPage.gateDescription')"
			:icon="LayoutDashboard"
		>
			<template #preview>
				<DashboardPreview />
			</template>

			<BaseLayout
				:title="pageTitle"
				:subtitle="$t('board.dashboardPage.subtitle')"
			>
				<template #header-actions>
					<div
						class="dashboard-header-actions flex flex-wrap items-center gap-2"
					>
						<div
							class="inline-flex overflow-hidden rounded-md border border-line bg-surface text-xs"
							role="group"
							:aria-label="$t('board.dashboardPage.periodLabel')"
							data-dashboard-period
						>
							<button
								v-for="option in periods"
								:key="option.key"
								type="button"
								:aria-pressed="option.key === period"
								:class="[
									'px-3 py-1.5 font-medium transition-colors',
									option.key === period
										? 'bg-surface-sunken text-ink'
										: 'text-ink-subtle hover:text-ink',
								]"
								@click="setPeriod(option.key)"
							>
								{{ $t(option.labelKey) }}
							</button>
						</div>
						<!-- Connection Status Indicator -->
						<div
							v-if="showConnectionStatus || !isRealTimeActive"
							class="inline-flex items-center gap-1.5 rounded-pill px-2 py-0.5 text-2xs font-semibold tracking-wide uppercase"
							:class="
								isRealTimeActive
									? 'bg-status-done-bg text-status-done-fg'
									: 'bg-status-fix-bg text-status-fix-fg'
							"
							role="status"
							:aria-label="
								isRealTimeActive
									? $t('board.dashboardPage.realtime.active')
									: $t('board.dashboardPage.realtime.inactive')
							"
						>
							<WifiIcon
								v-if="isRealTimeActive"
								class="h-3 w-3"
								aria-hidden="true"
							/>
							<SignalSlashIcon v-else class="h-3 w-3" aria-hidden="true" />
							<span>
								{{
									isRealTimeActive
										? $t('board.dashboardPage.realtime.live')
										: $t('board.dashboardPage.realtime.offline')
								}}
							</span>
						</div>

						<!-- Dashboard Actions -->
						<nav
							class="flex items-center gap-2"
							:aria-label="$t('board.dashboardPage.actionsLabel')"
						>
							<Button
								variant="outline"
								size="sm"
								@click="handleRefresh"
								:disabled="isAnyLoading"
								:aria-label="
									isAnyLoading
										? $t('board.dashboardPage.refresh.ariaBusy')
										: $t('board.dashboardPage.refresh.ariaIdle')
								"
								:aria-describedby="isAnyLoading ? 'refresh-status' : undefined"
							>
								<ArrowPathIcon
									:class="['mr-2 h-4 w-4', isAnyLoading && 'animate-spin']"
									aria-hidden="true"
								/>
								{{ $t('board.dashboardPage.refresh.label') }}
							</Button>

							<!-- Hidden status for screen readers -->
							<span
								v-if="isAnyLoading"
								id="refresh-status"
								class="sr-only"
								aria-live="polite"
							>
								{{ $t('board.dashboardPage.refresh.status') }}
							</span>
						</nav>
					</div>
				</template>
				<template #body>
					<ErrorBoundary
						ref="errorBoundaryRef"
						:fallback-title="$t('board.dashboardPage.boundaryTitle')"
						:fallback-message="$t('board.dashboardPage.errors.boundaryMessage')"
						:show-details="false"
						:show-report-button="true"
						@error="handleErrorBoundaryError"
						@retry="handleErrorBoundaryRetry"
						@report="handleErrorReport"
					>
						<div
							id="main-content"
							class="dashboard-container"
							role="main"
							:aria-label="$t('board.dashboardPage.mainLabel')"
						>
							<!-- Keyboard shortcuts help -->
							<div class="sr-only" aria-live="polite">
								{{
									$t('board.dashboardPage.a11y.shortcuts', {
										mod: modifierLabel(desktopPlatform() === 'macos'),
									})
								}}
							</div>

							<!-- Error State -->
							<div
								v-if="hasAnyError && (!isInitialLoad || !isAnyLoading)"
								class="mb-6 rounded-lg border p-4"
								:class="{
									'border-status-fix bg-status-fix-bg': !isOffline,
									'border-status-progress bg-status-progress-bg': isOffline,
								}"
								role="alert"
								aria-live="polite"
							>
								<div class="flex items-start">
									<ExclamationTriangleIcon
										:class="[
											'mt-0.5 mr-3 h-5 w-5 shrink-0',
											isOffline ? 'text-status-progress' : 'text-status-fix',
										]"
									/>
									<div class="flex-1">
										<h3
											:class="[
												'font-medium',
												isOffline
													? 'text-status-progress-fg'
													: 'text-status-fix-fg',
											]"
										>
											{{
												isOffline
													? $t('board.dashboardPage.errors.connectionLost')
													: $t('board.dashboardPage.errors.dashboardError')
											}}
										</h3>
										<p
											:class="[
												'mt-1 text-sm',
												isOffline
													? 'text-status-progress-fg'
													: 'text-status-fix-fg',
											]"
										>
											{{ combinedErrorMessage }}
										</p>
										<div v-if="canRetry" class="mt-3 flex gap-2">
											<Button
												variant="outline"
												size="sm"
												@click="handleRetry"
												:disabled="isRetryingGlobal"
												:class="[
													isOffline
														? 'border-status-progress text-status-progress-fg hover:bg-surface-hover hover:text-status-progress-fg'
														: 'border-status-fix text-status-fix-fg hover:bg-surface-hover hover:text-status-fix-fg',
												]"
											>
												<ArrowPathIcon
													:class="[
														'mr-2 h-4 w-4',
														isRetryingGlobal && 'animate-spin',
													]"
												/>
												{{
													isRetryingGlobal
														? $t('board.dashboardPage.errors.retrying')
														: $t('board.dashboardPage.errors.tryAgain')
												}}
											</Button>

											<Button
												v-if="isOffline"
												variant="outline"
												size="sm"
												@click="checkConnection"
												class="border-status-progress text-status-progress-fg hover:bg-surface-hover hover:text-status-progress-fg"
											>
												{{ $t('board.dashboardPage.errors.checkConnection') }}
											</Button>
										</div>
									</div>
								</div>
							</div>

							<div
								v-if="showRecapBanner"
								class="mb-5 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-[#f75e54]/35 bg-[#19191c] px-4 py-3 text-[#f4f4f5] shadow-[0_8px_28px_rgba(247,94,84,0.14)]"
								role="region"
								:aria-label="$t('recap.banner.title', { year: recapYear })"
							>
								<div class="flex min-w-0 items-center gap-3">
									<div
										class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-[#f75e54]/40 bg-[#f75e54]/15 text-[#ffa096]"
									>
										<Sparkles class="h-4 w-4 text-[#f75e54]" />
									</div>
									<div class="min-w-0">
										<div class="text-sm font-bold text-[#f4f4f5]">
											✨ {{ $t('recap.banner.title', { year: recapYear }) }}
										</div>
										<div class="truncate text-xs text-[#f4f4f5]/65">
											{{ $t('recap.banner.subtitle') }}
										</div>
									</div>
								</div>
								<div class="flex items-center gap-2">
									<button
										type="button"
										class="inline-flex items-center gap-1.5 rounded-xl bg-gradient-to-r from-[#df312f] to-[#f75e54] px-3.5 py-1.5 text-xs font-bold text-white transition hover:brightness-110"
										@click="openRecap"
									>
										{{ $t('recap.banner.open', { year: recapYear }) }}
									</button>
									<button
										type="button"
										class="flex h-7 w-7 items-center justify-center rounded-lg text-[#f4f4f5]/60 transition hover:bg-white/10 hover:text-[#f4f4f5]"
										:aria-label="$t('recap.banner.dismiss')"
										@click="dismissRecap"
									>
										<X class="h-4 w-4" />
									</button>
								</div>
							</div>

							<section
								class="dashboard-section"
								aria-labelledby="kpi-heading"
								tabindex="-1"
								role="region"
							>
								<h2 id="kpi-heading" class="sr-only">
									{{ $t('board.dashboardPage.a11y.keyNumbers', periodDays) }}
								</h2>
								<div
									class="grid grid-cols-1 gap-4 sm:grid-cols-2"
									:class="
										kpiCards.length === 4 ? 'xl:grid-cols-4' : 'xl:grid-cols-3'
									"
								>
									<KpiCard
										v-for="card in kpiCards"
										:key="card.kpiKey"
										:kpi-key="card.kpiKey"
										:label="card.label"
										:icon="card.icon"
										:tone="card.tone"
										:value="card.value"
										:loading="card.loading"
										:error="card.error"
										:series="card.series"
										:delta="card.delta"
										:delta-period="
											$t('board.dashboardPage.kpi.vsPrevious', periodDays)
										"
										:hint="card.hint"
										@retry="card.retry"
									/>
								</div>
							</section>

							<div
								class="dashboard-row dashboard-section min-[1400px]:grid-cols-5"
							>
								<section
									class="min-w-0 min-[1400px]:col-span-3"
									aria-labelledby="team-activity-heading"
									tabindex="-1"
									role="region"
								>
									<h3 id="team-activity-heading" class="sr-only">
										{{ $t('board.dashboardPage.teamActivity') }}
									</h3>
									<TeamActivityWidget
										:team-activity="teamActivity"
										:loading="loadingStates.teamActivity.isLoading"
										:error="loadingStates.teamActivity.error"
										:window="teamActivityWindow"
										@refresh="() => refreshSection('teamActivity')"
										@member-click="handleMemberClick"
										@task-click="handleTaskClick"
										@invite-members="
											router.push({
												path: '/settings/workspaces',
												query: { invite: '1' },
											})
										"
										@window-change="setTeamActivityWindow"
										:aria-describedby="
											loadingStates.teamActivity.isLoading
												? 'team-loading'
												: 'team-description'
										"
									/>

									<!-- Team activity description -->
									<div id="team-description" class="sr-only">
										{{ $t('board.dashboardPage.a11y.teamDescription') }}
									</div>

									<!-- Loading announcement -->
									<div
										v-if="loadingStates.teamActivity.isLoading"
										id="team-loading"
										class="sr-only"
										aria-live="polite"
									>
										{{ $t('board.dashboardPage.a11y.teamLoading') }}
									</div>
								</section>
								<ActivityChart
									class="min-w-0 min-[1400px]:col-span-2"
									:dates="trends.keys.value"
									:series="chartSeries"
									:subtitle="
										$t('board.dashboardPage.chartSubtitle', periodDays)
									"
									:loading="chartLoading"
									:error="chartError"
									@retry="retryTrends"
								/>
							</div>

							<!-- Activity Heatmap Section -->
							<section
								class="dashboard-section"
								aria-labelledby="heatmap-heading"
								tabindex="-1"
								role="region"
							>
								<div
									class="mb-4 flex flex-wrap items-start justify-between gap-3"
								>
									<div class="min-w-0">
										<h2
											id="heatmap-heading"
											class="text-lg font-semibold text-ink"
										>
											{{ $t('board.dashboardPage.heatmap.title') }}
										</h2>
										<p
											class="mt-1 text-sm text-ink-muted"
											id="heatmap-description"
										>
											{{ $t('board.dashboardPage.heatmap.description') }}
										</p>
									</div>
									<Select
										v-if="heatmapRange.years.value"
										:model-value="heatmapRange.selectValue.value"
										@update:model-value="heatmapRange.select"
									>
										<SelectTrigger
											class="w-40"
											data-testid="heatmap-range-select"
											:aria-label="$t('board.dashboardPage.heatmap.rangeLabel')"
										>
											<SelectValue />
										</SelectTrigger>
										<SelectContent>
											<SelectItem :value="LAST_12_MONTHS">
												{{ $t('board.dashboardPage.heatmap.last12Months') }}
											</SelectItem>
											<SelectItem
												v-for="year in heatmapRange.years.value"
												:key="year"
												:value="String(year)"
											>
												{{ year }}
											</SelectItem>
										</SelectContent>
									</Select>
								</div>

								<div
									class="heatmap-container"
									role="group"
									:aria-label="
										heatmapCard.data
											? $t('board.dashboardPage.heatmap.groupLabel', {
													n: heatmapCard.data.total_contributions,
												})
											: $t('board.dashboardPage.heatmap.groupLabelLoading')
									"
									:aria-describedby="
										heatmapCard.data ? 'heatmap-summary' : 'heatmap-loading'
									"
								>
									<HeatmapSkeleton
										v-if="heatmapCard.loading && !heatmapCard.data"
									/>

									<div
										v-else-if="heatmapCard.error && !heatmapCard.data"
										class="flex flex-col items-center justify-center py-20"
									>
										<ExclamationTriangleIcon
											class="mb-4 h-12 w-12 text-status-fix"
										/>
										<p class="mb-4 text-sm text-status-fix-fg">
											{{ $t('board.dashboardPage.heatmap.loadFailed') }}
										</p>
										<Button @click="retryHeatmap" variant="outline" size="sm">
											<ArrowPathIcon class="mr-2 h-4 w-4" />
											{{ $t('board.dashboardPage.heatmap.retry') }}
										</Button>
									</div>

									<HeatmapCalendar
										v-else-if="heatmapCard.data"
										:data="heatmapCard.data"
										:year="heatmapRange.year.value ?? undefined"
										:theme="store.getters.isDarkTheme ? 'dark' : 'light'"
										:selected-date="selectedDate"
										@select="handleHeatmapSelect"
									/>

									<div
										v-else
										class="flex flex-col items-center justify-center py-20"
									>
										<p class="text-sm text-ink-muted">
											{{ $t('board.dashboardPage.heatmap.noData') }}
										</p>
									</div>

									<!-- Heatmap summary for screen readers -->
									<div
										v-if="heatmapCard.data"
										id="heatmap-summary"
										class="sr-only"
									>
										{{ heatmapCard.summary }}
									</div>

									<!-- Loading announcement -->
									<div
										v-if="heatmapCard.loading"
										id="heatmap-loading"
										class="sr-only"
										aria-live="polite"
									>
										{{ $t('board.dashboardPage.a11y.heatmapLoading') }}
									</div>
								</div>
							</section>

							<!-- Statistics Grid -->
							<section
								class="dashboard-section"
								aria-labelledby="statistics-heading"
								tabindex="-1"
								role="region"
							>
								<h2
									id="statistics-heading"
									class="mb-4 text-lg font-semibold text-ink"
								>
									{{ $t('board.dashboardPage.statisticsTitle') }}
								</h2>
								<StatisticsGrid
									:statistics="statistics || {}"
									:loading="loadingStates.statistics.isLoading && !statistics"
									@navigate-to-filtered="handleStatisticCardClick"
									:aria-describedby="
										loadingStates.statistics.isLoading
											? 'statistics-loading'
											: 'statistics-description'
									"
								/>

								<!-- Loading announcement -->
								<div
									v-if="loadingStates.statistics.isLoading"
									id="statistics-loading"
									class="sr-only"
									aria-live="polite"
								>
									{{ $t('board.dashboardPage.a11y.statisticsLoading') }}
								</div>

								<!-- Description for screen readers -->
								<div id="statistics-description" class="sr-only">
									{{ $t('board.dashboardPage.a11y.statisticsDescription') }}
								</div>
							</section>

							<!-- Activity feed, last and unbounded: it is the tallest block and reads as the page bottom (TM-235) -->
							<div class="dashboard-row xl:grid-cols-3">
								<TopCategoriesCard
									v-if="showCategories"
									class="min-w-0 xl:self-start"
									:items="trends.categories.value ?? []"
									:loading="trends.timeState.value === 'loading'"
									:subtitle="
										$t('board.dashboardPage.categoriesSubtitle', periodDays)
									"
								/>
								<section
									class="dashboard-main-content"
									:class="showCategories ? 'xl:col-span-2' : 'xl:col-span-3'"
									aria-labelledby="activity-heading"
									tabindex="-1"
									role="region"
								>
									<h2 id="activity-heading" class="sr-only">
										{{ $t('board.dashboardPage.a11y.activityHeading') }}
									</h2>
									<ActivityFeed
										:activities="displayedActivities || []"
										:loading="activityLoading"
										:has-more="canLoadMore"
										:loading-more="activityLoadingMore"
										:workspace-id="workspaceId"
										:workspace-users="workspaceUsersList"
										:connected="isRealTimeActive"
										:selected-date="selectedDate"
										:total-items="feedTotalItems"
										:error="feedError"
										@clear-date="clearSelectedDate"
										@load-more="loadMoreActivities"
										@refresh="refreshActivities"
										@filter-change="handleActivityFiltersChange"
										@activity-click="handleActivityClick"
										:aria-describedby="
											activityLoading
												? 'activity-loading'
												: 'activity-description'
										"
									/>

									<!-- Activity feed description -->
									<div id="activity-description" class="sr-only">
										{{ $t('board.dashboardPage.a11y.activityDescription') }}
									</div>

									<!-- Loading announcement -->
									<div
										v-if="activityLoading"
										id="activity-loading"
										class="sr-only"
										aria-live="polite"
									>
										{{ $t('board.dashboardPage.a11y.activityLoading') }}
									</div>
								</section>
							</div>

							<!-- Empty State for Initial Load -->
							<div
								v-if="isInitialLoad && !statistics"
								class="flex items-center justify-center py-12"
								aria-live="polite"
								:aria-label="$t('board.dashboardPage.loadingState.label')"
							>
								<div class="text-center">
									<ArrowPathIcon
										class="mx-auto mb-4 h-8 w-8 animate-spin text-ink-subtle"
									/>
									<h3 class="mb-2 text-lg font-medium text-ink">
										{{ $t('board.dashboardPage.loadingState.title') }}
									</h3>
									<p class="text-ink-muted">
										{{ $t('board.dashboardPage.loadingState.body') }}
									</p>
								</div>
							</div>

							<!-- Connection Status Notifications -->
							<Transition
								enter-active-class="transition ease-out duration-300"
								enter-from-class="transform opacity-0 translate-y-2"
								enter-to-class="transform opacity-100 translate-y-0"
								leave-active-class="transition ease-in duration-200"
								leave-from-class="transform opacity-100 translate-y-0"
								leave-to-class="transform opacity-0 translate-y-2"
							>
								<div
									v-if="showConnectionStatus || isOffline"
									class="fixed right-4 bottom-4 z-50 rounded-lg p-4 shadow-lg"
									:class="{
										'border border-status-progress bg-status-progress-bg':
											isOffline,
										'border border-status-done bg-status-done-bg':
											!isOffline && isRealTimeActive,
									}"
									role="status"
									aria-live="polite"
								>
									<div class="flex items-center">
										<SignalSlashIcon
											v-if="isOffline"
											class="mr-2 h-5 w-5 text-status-progress"
										/>
										<WifiIcon
											v-else-if="isRealTimeActive"
											class="mr-2 h-5 w-5 text-status-done"
										/>
										<span
											class="text-sm font-medium"
											:class="{
												'text-status-progress-fg': isOffline,
												'text-status-done-fg': !isOffline && isRealTimeActive,
											}"
										>
											{{
												isOffline
													? $t('board.dashboardPage.realtime.youreOffline')
													: $t('board.dashboardPage.realtime.active')
											}}
										</span>
									</div>
								</div>
							</Transition>
						</div>
					</ErrorBoundary>
				</template>
			</BaseLayout>
		</FeatureGate>
		<YearRecapStories
			v-if="showRecapModal && recapData"
			:recap="recapData"
			@close="showRecapModal = false"
		/>
	</div>
</template>

<style scoped>
	@reference '@/assets/styles/tailwind.css';

	/* CHANGES: Consolidated and simplified CSS - removed duplicates, kept essential styles only */
	/* Bundle size reduction: ~40% less CSS */

	/* Dashboard Layout */
	.dashboard-container {
		@apply min-h-screen;
		scrollbar-width: thin;
		scrollbar-color: var(--line-strong-color) transparent;
	}

	.dashboard-section {
		@apply mb-8 transition-all duration-200 ease-in-out;
	}

	.heatmap-container {
		@apply min-h-48 rounded-card border border-line bg-surface p-6 shadow-tmgr-xs;
	}

	.dashboard-row {
		@apply grid gap-6;
	}

	.dashboard-main-content {
		@apply min-h-96 w-full min-w-0;
	}

	/* Responsive Design */
	@media (max-width: 768px) {
		.dashboard-section {
			@apply mb-6;
		}
	}

	@media (max-width: 640px) {
		.dashboard-container {
			@apply overflow-x-hidden overflow-y-auto;
		}

		.dashboard-section {
			@apply mb-4;
		}

		.heatmap-container {
			@apply overflow-x-hidden p-3;
		}
	}

	/* Custom Scrollbar */
	.dashboard-container::-webkit-scrollbar {
		width: 0.5rem;
	}

	.dashboard-container::-webkit-scrollbar-track {
		@apply bg-transparent;
	}

	.dashboard-container::-webkit-scrollbar-thumb {
		@apply rounded-full bg-line;
	}

	.dashboard-container::-webkit-scrollbar-thumb:hover {
		@apply bg-ink-faint;
	}

	/* Animations */
	@keyframes pulse-subtle {
		0%,
		100% {
			opacity: 1;
		}
		50% {
			opacity: 0.8;
		}
	}

	.animate-pulse-subtle {
		animation: pulse-subtle 1s ease-in-out;
	}

	.statistics-grid.animate-pulse {
		animation: pulse-subtle 0.5s ease-in-out;
	}

	.activity-item.new-activity {
		@apply border-line-strong bg-brand-bg;
		animation: pulse-subtle 2s ease-in-out;
	}

	.team-member.status-changed {
		animation: pulse-subtle 1s ease-in-out;
	}

	/* Loading Skeleton with Shimmer */
	.loading-skeleton {
		@apply animate-pulse rounded bg-linear-to-r/srgb from-surface-sunken via-surface-active to-surface-sunken;
		background-size: 200% 100%;
		animation: loading-shimmer 1.5s infinite;
	}

	@keyframes loading-shimmer {
		0% {
			background-position: -200% 0;
		}
		100% {
			background-position: 200% 0;
		}
	}

	/* Accessibility: Reduced Motion */
	@media (prefers-reduced-motion: reduce) {
		.animate-spin,
		.animate-pulse,
		.animate-pulse-subtle,
		.loading-skeleton {
			animation: none;
		}

		.dashboard-section {
			transition: none;
		}
	}

	/* High Contrast Mode */
	@media (prefers-contrast: high) {
		.dashboard-container {
			@apply border-2 border-ink;
		}

		.dashboard-section {
			@apply rounded-lg border-2 border-ink bg-surface p-4 text-ink;
		}
	}

	/* Print Styles */
	@media print {
		:deep([data-page-width]) {
			@apply max-w-none px-0;
		}

		.dashboard-header-actions button,
		.fixed {
			display: none;
		}
	}
</style>
