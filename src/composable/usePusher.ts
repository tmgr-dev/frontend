import type { AgentWorkRun } from '@/actions/tmgr/agentWork';
import type {
	MemorySummarizeDoneEvent,
	MemorySummarizeProgressEvent,
} from '@/actions/tmgr/memory';
import type {
	AgentCompactedEvent,
	AgentConfirmationEvent,
	AgentReplyEvent,
	AgentStepEvent,
} from '@/types/agent';
import type {
	ActionError,
	Activity,
	ChatEventPayload,
	ChatEventType,
	DashboardStatistics,
	EventHandlers,
	PageEventPayload,
	PageEventType,
	TaskAssignmentEvent,
	TeamMemberStatus,
	UsePusherReturn,
} from '@/types/dashboard';
import type { AgentSession } from '@/utils/agentStatus';
import type { CommentReactionsUpdatedEvent } from '@/utils/commentReactions';
import type { ChannelAuthorizationHandler } from '@/utils/pusherChannelAuthorizer';
import { createChannelAuthorizer } from '@/utils/pusherChannelAuthorizer';
import { tokenSubject } from '@/utils/tokenSync';
import Echo from 'laravel-echo';
import Pusher from 'pusher-js';
import type { Ref } from 'vue';
import { ref } from 'vue';

const PAGE_EVENT_TYPES: PageEventType[] = [
	'page.created',
	'page.updated',
	'page.deleted',
	'page.purged',
	'page.restored',
	'page.moved',
];

const CHAT_EVENT_TYPES: ChatEventType[] = [
	'chat.message.created',
	'chat.message.updated',
	'chat.message.deleted',
	'chat.reaction.changed',
	'chat.read',
	'chat.member.changed',
	'chat.changed',
];

// Connection state type
type ConnectionState =
	'connecting' | 'connected' | 'disconnected' | 'error' | 'reconnecting';

// Channel subscription interface
interface ChannelSubscription {
	channel: any;
	handlers: Map<string, EventHandlers>;
	isPrivate: boolean;
}

// Generate unique subscription ID
let subscriptionIdCounter = 0;
const generateSubscriptionId = (): string => {
	return `sub_${++subscriptionIdCounter}_${Date.now()}`;
};

// Pusher configuration interface (Soketi compatible)
interface PusherConfig {
	key: string;
	cluster: string;
	wsHost: string;
	wsPort: number;
	wssPort: number;
	authEndpoint: string;
	forceTLS: boolean;
	disableStats: boolean;
	enabledTransports: string[];
	auth: {
		headers: {
			Accept: string;
			Authorization: string;
		};
	};
	channelAuthorization: {
		endpoint: string;
		transport: 'ajax';
		customHandler: ChannelAuthorizationHandler;
	};
}

// Singleton state - shared across all usePusher instances
const isConnected = ref(false);
const connectionState = ref<ConnectionState>('disconnected');
const connectionError = ref<ActionError | null>(null);
let echoInstance: Echo | null = null;
const subscriptions = new Map<string, ChannelSubscription>();
let realtimeUserId: number | null = null;
let workspaceFeed: { userId: number; id: string } | null = null;
let dormant: {
	userId: number;
	channels: Map<string, Map<string, EventHandlers>>;
} | null = null;
let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
const cancelReconnect = (): void => {
	if (reconnectTimer !== null) clearTimeout(reconnectTimer);
	reconnectTimer = null;
};

const CLOUD_WORKSPACE_CHANNEL = /^App\.Workspace\.\d+$/;
const userChannelName = (userId: number): string => `App.User.${userId}`;

const hasCloudWorkspaceSubscribers = (): boolean => {
	for (const [name, sub] of subscriptions) {
		if (CLOUD_WORKSPACE_CHANNEL.test(name) && sub.handlers.size > 0) {
			return true;
		}
	}
	return false;
};

const workspaceIdOf = (data: unknown): number | null => {
	const raw = (data as { workspace_id?: unknown } | null | undefined)
		?.workspace_id;
	if (typeof raw !== 'number' && typeof raw !== 'string') return null;
	const id = Number(raw);
	return Number.isInteger(id) && id > 0 ? id : null;
};

const isWorkspaceFeedChannel = (channelName: string): boolean =>
	workspaceFeed !== null &&
	channelName === userChannelName(workspaceFeed.userId);

const routed = (
	channelName: string,
	data: unknown,
): { handlers: EventHandlers[] } | undefined => {
	const sub = subscriptions.get(channelName);
	if (!sub) return undefined;
	const handlers = [...sub.handlers.values()];
	const workspaceId = isWorkspaceFeedChannel(channelName)
		? workspaceIdOf(data)
		: null;
	if (workspaceId !== null) {
		subscriptions
			.get(`App.Workspace.${workspaceId}`)
			?.handlers.forEach((h) => handlers.push(h));
	}
	return { handlers };
};

const routedToAll = (
	channelName: string,
): { handlers: EventHandlers[] } | undefined => {
	const sub = subscriptions.get(channelName);
	if (!sub) return undefined;
	const handlers = [...sub.handlers.values()];
	if (isWorkspaceFeedChannel(channelName)) {
		for (const [name, workspaceSub] of subscriptions) {
			if (CLOUD_WORKSPACE_CHANNEL.test(name)) {
				workspaceSub.handlers.forEach((h) => handlers.push(h));
			}
		}
	}
	return { handlers };
};

// Legacy Vuex consumers resolve this lazily, so store creation opens no socket.
export function getSharedEcho(): Echo | null {
	usePusher();
	return echoInstance;
}

/** Local workspaces have no socket: their own writes are handed to the same handlers the channel would call. */
export function deliverToWorkspace(
	workspaceId: number,
	call: (handlers: EventHandlers) => void,
): void {
	subscriptions
		.get(`App.Workspace.${workspaceId}`)
		?.handlers.forEach((handlers) => call(handlers));
}

export function deliverToUser(
	userId: number,
	call: (handlers: EventHandlers) => void,
): void {
	subscriptions
		.get(`App.User.${userId}`)
		?.handlers.forEach((handlers) => call(handlers));
}

export function setRealtimeUser(userId: number | null | undefined): void {
	realtimeUserId = Number(userId) > 0 ? Number(userId) : null;
	if (dormant && realtimeUserId !== null && realtimeUserId !== dormant.userId) {
		dormant = null;
	}
	if (workspaceFeed || dormant || hasCloudWorkspaceSubscribers()) usePusher();
}

export function disconnectRealtime(): void {
	if (echoInstance) usePusher().disconnect();
	else {
		cancelReconnect();
		realtimeUserId = null;
		workspaceFeed = null;
	}
}
const reconnectConfig = {
	maxAttempts: 5,
	delay: 1000,
	exponentialBackoff: true,
	currentAttempt: 0,
};

/**
 * Pusher composable for managing real-time connections and events
 * Provides connection management, channel subscriptions, and event handling
 * Uses singleton pattern - all instances share the same Echo connection
 */
export function usePusher(): UsePusherReturn {
	// Get authentication token
	const getAuthToken = (): string | null => {
		try {
			const token = localStorage.getItem('token');
			if (token) {
				const parsedToken = JSON.parse(token);
				return parsedToken.token || null;
			}
		} catch (error) {
			console.error('Failed to parse auth token:', error);
		}
		return null;
	};

	// Create Pusher configuration (Soketi compatible)
	const createPusherConfig = (): PusherConfig => {
		const token = getAuthToken();
		const scheme = (import.meta as any).env.VITE_PUSHER_SCHEME || 'http';
		const port = parseInt(
			(import.meta as any).env.VITE_PUSHER_PORT || '6001',
			10,
		);
		const authEndpoint =
			(import.meta as any).env.VITE_API_BASE_URL + 'broadcasting/auth';

		return {
			key: (import.meta as any).env.VITE_PUSHER_KEY,
			cluster: 'mt1',
			wsHost: (import.meta as any).env.VITE_PUSHER_HOST || 'localhost',
			wsPort: port,
			wssPort: port,
			authEndpoint,
			forceTLS: scheme === 'https',
			disableStats: true,
			enabledTransports: ['ws', 'wss'],
			auth: {
				headers: {
					Accept: 'application/json',
					Authorization: `Bearer ${token || ''}`,
				},
			},
			// pusher-js re-authorizes every channel after a reconnect; the static
			// `auth.headers` above would still carry the token from page load, which
			// is expired after the access token rotated. Read the current one instead.
			channelAuthorization: {
				endpoint: authEndpoint,
				transport: 'ajax',
				customHandler: createChannelAuthorizer({
					authEndpoint,
					getToken: getAuthToken,
				}),
			},
		};
	};

	// Initialize Echo connection
	// Synchronous on purpose: components subscribe in onMounted, right after the
	// first usePusher() call; an async init (dynamic import) left echoInstance
	// null at that moment and subscribe() silently dropped the subscription.
	const initializeEcho = (): void => {
		if (echoInstance) {
			return; // Already initialized
		}
		if (!getAuthToken()) {
			return; // No cloud session: nothing to connect to
		}

		try {
			connectionState.value = 'connecting';
			connectionError.value = null;

			const config = createPusherConfig();

			// Set up Pusher globally (required by Laravel Echo)
			if (typeof window !== 'undefined') {
				(window as any).Pusher = Pusher;
			}

			echoInstance = new Echo({
				broadcaster: 'pusher',
				...config,
			});

			// Set up connection event listeners
			setupConnectionListeners();
		} catch (error) {
			console.error('Failed to initialize Echo:', error);
			connectionState.value = 'error';
			connectionError.value = {
				message:
					error instanceof Error
						? error.message
						: 'Failed to initialize Pusher connection',
				type: 'network',
				timestamp: new Date().toISOString(),
				recoverable: true,
			};
		}
	};

	// Set up connection event listeners
	const setupConnectionListeners = (): void => {
		if (!echoInstance) return;

		// Access the underlying Pusher connection
		const owner = echoInstance;
		const pusher = (echoInstance as any).connector.pusher;

		if (pusher) {
			pusher.connection.bind('connected', () => {
				if (echoInstance !== owner) return;
				cancelReconnect();
				isConnected.value = true;
				connectionState.value = 'connected';
				connectionError.value = null;
				reconnectConfig.currentAttempt = 0;
			});

			pusher.connection.bind('disconnected', () => {
				if (echoInstance !== owner) return;
				isConnected.value = false;
				connectionState.value = 'disconnected';
			});

			pusher.connection.bind('error', (error: any) => {
				if (echoInstance !== owner) return;
				isConnected.value = false;
				connectionState.value = 'error';
				connectionError.value = {
					message: error.error?.message || 'Connection error occurred',
					type: 'network',
					timestamp: new Date().toISOString(),
					recoverable: true,
					details: error,
				};
				console.error('Pusher connection error:', error);

				// Attempt reconnection
				scheduleReconnect();
			});

			pusher.connection.bind('unavailable', () => {
				if (echoInstance !== owner) return;
				isConnected.value = false;
				connectionState.value = 'error';
				console.warn('Pusher connection unavailable');
				scheduleReconnect();
			});
		}
	};

	// Schedule reconnection attempt
	const scheduleReconnect = (): void => {
		if (reconnectTimer !== null || !echoInstance) return;
		if (reconnectConfig.currentAttempt >= reconnectConfig.maxAttempts) {
			console.error('Max reconnection attempts reached');
			return;
		}

		reconnectConfig.currentAttempt++;
		connectionState.value = 'reconnecting';

		const delay = reconnectConfig.exponentialBackoff
			? reconnectConfig.delay * Math.pow(2, reconnectConfig.currentAttempt - 1)
			: reconnectConfig.delay;

		reconnectTimer = setTimeout(() => {
			reconnectTimer = null;

			restartConnection();
		}, delay);
	};

	// The feed is a handler of its own on the user channel, so the channel stays joined
	// while either user handlers or workspace subscribers remain.
	const syncWorkspaceFeed = (): void => {
		const wanted =
			realtimeUserId !== null &&
			getAuthToken() &&
			hasCloudWorkspaceSubscribers()
				? realtimeUserId
				: null;
		if (workspaceFeed && workspaceFeed.userId !== wanted) {
			const previous = workspaceFeed;
			workspaceFeed = null;
			unsubscribeHandler(userChannelName(previous.userId), previous.id);
		}
		if (wanted !== null && !workspaceFeed) {
			const id = subscribe(userChannelName(wanted), {});
			if (id) workspaceFeed = { userId: wanted, id };
		}
	};

	// Subscribe to a channel with event handlers - returns subscription ID for unsubscribing
	const subscribe = (
		channelName: string,
		events: EventHandlers,
		reuseId?: string,
	): string => {
		// Workspace channels are logical: their events arrive on the member's own user channel. Neither
		// has a session without a cloud token.
		if (channelName.startsWith('App.Workspace.') || !getAuthToken()) {
			const subscriptionId = reuseId ?? generateSubscriptionId();
			const existing = subscriptions.get(channelName);
			if (existing) {
				existing.handlers.set(subscriptionId, events);
			} else {
				subscriptions.set(channelName, {
					channel: null,
					handlers: new Map([[subscriptionId, events]]),
					isPrivate: true,
				});
			}
			syncWorkspaceFeed();
			return subscriptionId;
		}
		if (!echoInstance) {
			initializeEcho();
		}

		if (!echoInstance) {
			console.error('Failed to initialize Echo for subscription');
			return '';
		}

		const subscriptionId = reuseId ?? generateSubscriptionId();

		try {
			// Check if we already have a subscription to this channel
			const existingSubscription = subscriptions.get(channelName);

			if (existingSubscription?.channel) {
				// Add new handler to existing channel subscription
				existingSubscription.handlers.set(subscriptionId, events);

				return subscriptionId;
			}

			// Determine if it's a private channel
			const isPrivate =
				channelName.startsWith('private-') ||
				channelName.includes('App.Workspace.') ||
				channelName.includes('App.User.');

			// Create channel subscription
			const channel = isPrivate
				? echoInstance.private(channelName)
				: echoInstance.channel(channelName);

			// Create handlers map and add the first handler
			const handlers =
				existingSubscription?.handlers ?? new Map<string, EventHandlers>();
			handlers.set(subscriptionId, events);

			// Set up event listeners that dispatch to ALL handlers
			channel.listen('.activity.created', (data: { activity: Activity }) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onActivityCreated?.(data.activity));
				}
			});

			channel.listen(
				'.dashboard.updated',
				(data: { statistics: Partial<DashboardStatistics> }) => {
					const sub = routed(channelName, data);
					if (sub) {
						sub.handlers.forEach((h) =>
							h.onDashboardUpdated?.(data.statistics),
						);
					}
				},
			);

			channel.listen(
				'.task.updated',
				(data: {
					task: any;
					action: 'created' | 'updated' | 'deleted';
					updated_by_user_id: number;
					source_instance_id?: string;
					updated_by_plugin?: string | null;
				}) => {
					const sub = routed(channelName, data);

					if (sub) {
						sub.handlers.forEach((h) => {
							h.onTaskUpdated?.(
								data.task,
								data.action,
								data.updated_by_user_id,
								data.source_instance_id,
								data.updated_by_plugin,
							);
						});
					}
				},
			);

			channel.listen(
				'.tasks.reordered',
				(data: { status_id: number; source_instance_id?: string }) => {
					const sub = routed(channelName, data);
					if (sub) {
						sub.handlers.forEach((h) =>
							h.onTasksReordered?.(data.status_id, data.source_instance_id),
						);
					}
				},
			);

			(['assigned', 'unassigned'] as const).forEach((type) => {
				channel.listen(
					`.task.${type}`,
					(data: Omit<TaskAssignmentEvent, 'type'>) => {
						const sub = routed(channelName, data);
						if (sub) {
							sub.handlers.forEach((h) =>
								h.onTaskAssignmentChanged?.({ ...data, type }),
							);
						}
					},
				);
			});

			// TM-224: the API broadcasts these on the user's own channel when a timer starts or stops,
			// so the same user's other tabs can follow a timer they did not start themselves.
			channel.listen('.task-countdown-started', (data: { task: any }) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onTaskCountdownStarted?.(data.task));
				}
			});

			channel.listen('.task-countdown-stopped', (data: { task: any }) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onTaskCountdownStopped?.(data.task));
				}
			});

			channel.listen('.agent-work.changed', (data: { run: AgentWorkRun }) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onAgentWorkChanged?.(data.run));
				}
			});

			channel.listen('.agent-status.changed', (data: AgentSession) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onAgentStatusChanged?.(data));
				}
			});

			channel.listen('.comment-added', (data: { comment: any }) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onCommentAdded?.(data.comment));
				}
			});

			channel.listen('.comment-updated', (data: { comment: any }) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onCommentUpdated?.(data.comment));
				}
			});

			channel.listen('.comment-deleted', (data: { comment: any }) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onCommentDeleted?.(data.comment));
				}
			});

			channel.listen(
				'.comment-reactions-updated',
				(data: CommentReactionsUpdatedEvent) => {
					const sub = routed(channelName, data);
					if (sub) {
						sub.handlers.forEach((h) => h.onCommentReactionsUpdated?.(data));
					}
				},
			);

			channel.listen(
				'.member.status.changed',
				(data: { member: TeamMemberStatus }) => {
					const sub = routed(channelName, data);
					if (sub) {
						sub.handlers.forEach((h) => h.onMemberStatusChanged?.(data.member));
					}
				},
			);

			channel.listen('.notification.created', (data: any) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onNotificationCreated?.(data));
				}
			});

			PAGE_EVENT_TYPES.forEach((type) => {
				channel.listen(`.${type}`, (data: PageEventPayload) => {
					const sub = routed(channelName, data);
					if (sub) {
						sub.handlers.forEach((h) => h.onPageEvent?.(type, data));
					}
				});
			});

			CHAT_EVENT_TYPES.forEach((type) => {
				channel.listen(`.${type}`, (data: ChatEventPayload) => {
					const sub = routed(channelName, data);
					if (sub) {
						sub.handlers.forEach((h) => h.onChatEvent?.(type, data));
					}
				});
			});

			channel.listen('.routine-labels.changed', () => {
				const sub = subscriptions.get(channelName);
				if (sub) {
					sub.handlers.forEach((h) => h.onRoutineLabelsChanged?.());
				}
			});

			channel.listen('.agent.step', (data: AgentStepEvent) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onAgentStep?.(data));
				}
			});

			channel.listen(
				'.memory_summarize_progress',
				(data: MemorySummarizeProgressEvent) => {
					const sub = routed(channelName, data);
					if (sub) {
						sub.handlers.forEach((h) => h.onMemorySummarizeProgress?.(data));
					}
				},
			);

			channel.listen(
				'.memory_summarize_done',
				(data: MemorySummarizeDoneEvent) => {
					const sub = routed(channelName, data);
					if (sub) {
						sub.handlers.forEach((h) => h.onMemorySummarizeDone?.(data));
					}
				},
			);

			channel.listen('.agent.reply', (data: AgentReplyEvent) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onAgentReply?.(data));
				}
			});

			channel.listen('.agent.confirmation', (data: AgentConfirmationEvent) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onAgentConfirmation?.(data));
				}
			});

			channel.listen('.agent.compacted', (data: AgentCompactedEvent) => {
				const sub = routed(channelName, data);
				if (sub) {
					sub.handlers.forEach((h) => h.onAgentCompacted?.(data));
				}
			});

			channel.listen(
				'.desktop.release.published',
				(data: { version?: string }) => {
					const sub = routed(channelName, data);
					if (sub) {
						sub.handlers.forEach((h) => h.onDesktopReleasePublished?.(data));
					}
				},
			);

			// Handle connection errors
			channel.error((error: any) => {
				const actionError: ActionError = {
					message: error.message || 'Channel subscription error',
					type: 'network',
					timestamp: new Date().toISOString(),
					recoverable: true,
					details: error,
				};
				const sub = routedToAll(channelName);
				if (sub) {
					sub.handlers.forEach((h) => h.onError?.(actionError));
				}
			});

			// Handle reconnection
			channel.subscribed(() => {
				const sub = routedToAll(channelName);
				if (sub) {
					sub.handlers.forEach((h) => h.onReconnect?.());
				}
			});

			// Store subscription with handlers map
			subscriptions.set(channelName, {
				channel,
				handlers,
				isPrivate,
			});

			return subscriptionId;
		} catch (error) {
			console.error(`Failed to subscribe to channel ${channelName}:`, error);

			if (events.onError) {
				const actionError: ActionError = {
					message:
						error instanceof Error ? error.message : 'Subscription failed',
					type: 'server',
					timestamp: new Date().toISOString(),
					recoverable: true,
				};
				events.onError(actionError);
			}
			return '';
		}
	};

	// Unsubscribe a specific handler from a channel
	const unsubscribeHandler = (
		channelName: string,
		subscriptionId: string,
	): void => {
		dormant?.channels.get(channelName)?.delete(subscriptionId);
		const subscription = subscriptions.get(channelName);

		if (subscription) {
			subscription.handlers.delete(subscriptionId);

			if (subscription.handlers.size === 0 && !subscription.channel) {
				subscriptions.delete(channelName);
				syncWorkspaceFeed();
				return;
			}

			// If no more handlers, leave the channel entirely
			if (subscription.handlers.size === 0 && echoInstance) {
				try {
					echoInstance.leave(channelName);
					subscriptions.delete(channelName);
				} catch (error) {
					console.error(`Failed to leave channel ${channelName}:`, error);
				}
			}
		}
	};

	// Unsubscribe from a channel entirely (removes all handlers)
	const unsubscribe = (channelName: string): void => {
		dormant?.channels.delete(channelName);
		const subscription = subscriptions.get(channelName);

		if (subscription && !subscription.channel) {
			subscriptions.delete(channelName);
			syncWorkspaceFeed();
			return;
		}

		if (subscription && workspaceFeed && isWorkspaceFeedChannel(channelName)) {
			for (const id of [...subscription.handlers.keys()]) {
				if (id !== workspaceFeed.id) subscription.handlers.delete(id);
			}
			return;
		}

		if (subscription && echoInstance) {
			try {
				// Leave the channel
				echoInstance.leave(channelName);

				// Remove from subscriptions map
				subscriptions.delete(channelName);
			} catch (error) {
				console.error(
					`Failed to unsubscribe from channel ${channelName}:`,
					error,
				);
			}
		}
	};

	// Unsubscribe from all channels
	const unsubscribeAll = (): void => {
		for (const channelName of subscriptions.keys()) {
			unsubscribe(channelName);
		}
	};

	// Keep Echo channels and ownership IDs intact. Pusher reauthorizes existing
	// channels on connect, using the current token through customHandler.
	const restartConnection = (): void => {
		cancelReconnect();
		if (!echoInstance) return;
		isConnected.value = false;
		connectionState.value = 'reconnecting';
		echoInstance.disconnect();
		(echoInstance as any).connector.pusher.connect();
	};

	const reconnect = (): void => {
		reconnectConfig.currentAttempt = 0;
		restartConnection();
	};

	// Views that outlive a disconnect get their handlers back for the same user only.
	const rememberHandlers = (): typeof dormant => {
		if (realtimeUserId === null) return null;
		const own = userChannelName(realtimeUserId);
		const channels = new Map<string, Map<string, EventHandlers>>();
		for (const [name, sub] of subscriptions) {
			if (name !== own && !CLOUD_WORKSPACE_CHANNEL.test(name)) continue;
			const kept = new Map(sub.handlers);
			if (name === own && workspaceFeed) kept.delete(workspaceFeed.id);
			if (kept.size > 0) channels.set(name, kept);
		}
		return { userId: realtimeUserId, channels };
	};

	const restoreHandlers = (): void => {
		if (!dormant || dormant.userId !== realtimeUserId) return;
		const token = getAuthToken();
		if (!token) return;
		const owner = tokenSubject({ token });
		if (owner !== null && owner !== dormant.userId) {
			dormant = null;
			return;
		}
		const { channels } = dormant;
		dormant = null;
		for (const [name, handlers] of channels) {
			for (const [id, events] of handlers) subscribe(name, events, id);
		}
	};

	// Disconnect from Pusher
	const disconnect = (): void => {
		cancelReconnect();
		reconnectConfig.currentAttempt = 0;
		const remembered = echoInstance ? rememberHandlers() : null;
		const kept = dormant;
		dormant = null;
		realtimeUserId = null;
		workspaceFeed = null;
		if (echoInstance) {
			try {
				// Unsubscribe from all channels
				unsubscribeAll();
				dormant = remembered ?? kept;

				// Disconnect Echo
				const previousEcho = echoInstance;
				echoInstance = null;
				previousEcho.disconnect();

				isConnected.value = false;
				connectionState.value = 'disconnected';
			} catch (error) {
				console.error('Error during disconnect:', error);
			}
		}
	};

	// Emit custom event (for testing or custom events)
	const emit = (event: string, data: any): void => {
		if (!echoInstance || !isConnected.value) {
			console.warn('Cannot emit event: Pusher not connected');
			return;
		}

		try {
			// This would typically be used for client events
			// Implementation depends on your specific use case
			console.log(`Emitting event: ${event}`, data);
		} catch (error) {
			console.error(`Failed to emit event ${event}:`, error);
		}
	};

	// Get connection status information
	const getConnectionInfo = () => ({
		isConnected: isConnected.value,
		state: connectionState.value,
		error: connectionError.value,
		subscriptions: Array.from(subscriptions.keys()),
		reconnectAttempts: reconnectConfig.currentAttempt,
	});

	// Subscribe to workspace-specific events - returns subscription ID
	const subscribeToWorkspace = (
		workspaceId: number,
		events: EventHandlers,
	): string => {
		const channelName = `App.Workspace.${workspaceId}`;
		return subscribe(channelName, events);
	};

	// Subscribe to user-specific events - returns subscription ID
	const subscribeToUser = (userId: number, events: EventHandlers): string => {
		const channelName = `App.User.${userId}`;
		return subscribe(channelName, events);
	};

	// Unsubscribe a specific handler from workspace events
	const unsubscribeHandlerFromWorkspace = (
		workspaceId: number,
		subscriptionId: string,
	): void => {
		const channelName = `App.Workspace.${workspaceId}`;
		unsubscribeHandler(channelName, subscriptionId);
	};

	// Unsubscribe from workspace events entirely (all handlers)
	const unsubscribeFromWorkspace = (workspaceId: number): void => {
		const channelName = `App.Workspace.${workspaceId}`;
		unsubscribe(channelName);
	};

	// Unsubscribe from user events
	const unsubscribeFromUser = (userId: number): void => {
		const channelName = `App.User.${userId}`;
		unsubscribe(channelName);
	};

	// Initialize connection if not already connected (singleton pattern)
	if (!echoInstance) {
		initializeEcho();
	}
	restoreHandlers();
	syncWorkspaceFeed();

	return {
		// Connection state
		isConnected: isConnected as Ref<boolean>,
		connectionState: connectionState as Ref<ConnectionState>,
		connectionError: connectionError as Ref<ActionError | null>,

		// Actions
		subscribe,
		unsubscribe,
		unsubscribeHandler,
		unsubscribeAll,
		reconnect,
		disconnect,
		emit,

		// Convenience methods
		subscribeToWorkspace,
		subscribeToUser,
		unsubscribeFromWorkspace,
		unsubscribeHandlerFromWorkspace,
		unsubscribeFromUser,

		// Utility
		getConnectionInfo,
	};
}
