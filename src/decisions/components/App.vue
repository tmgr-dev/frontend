<template>
	<div
		class="decisions-root"
		:class="{ 'decisions-embedded': embedded, 'doom-mode': doomMode }"
	>
		<Teleport
			v-if="embedded && !isDeactivated && topbarLeftReady && current"
			to="#shell-topbar-left"
		>
			<div
				role="tablist"
				data-testid="embedded-decisions-tabs"
				class="flex shrink-0 items-center gap-1"
			>
				<button
					v-for="item in topbarTabs"
					:key="item.key"
					type="button"
					role="tab"
					:data-testid="`embedded-decisions-tab-${item.key}`"
					:aria-selected="item.key === tab ? 'true' : 'false'"
					class="inline-flex items-center gap-1.5 rounded-lg border border-line px-2.5 py-1 text-[12px] transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
					:class="
						item.key === tab ? 'bg-sidebar-accent text-ink' : 'text-ink-muted'
					"
					@click="selectTab(item.key)"
				>
					{{ item.label }}
					<span
						v-if="item.count > 0"
						class="rounded-full bg-line px-1.5 text-[10px] leading-4 font-semibold text-ink-muted tabular-nums max-lg:hidden"
						>{{ item.count }}</span
					>
					<kbd
						v-if="item.hint"
						class="rounded border border-line px-1 font-mono text-[10px] leading-4 text-ink-muted max-xl:hidden"
						>{{ item.hint }}</kbd
					>
				</button>
			</div>
		</Teleport>

		<Teleport
			v-if="embedded && !isDeactivated && topbarRightReady"
			to="#shell-topbar-right"
		>
			<button
				type="button"
				data-testid="embedded-screen-pop-out"
				class="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-line-strong bg-transparent px-2.5 py-1 text-[12px] text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden disabled:opacity-50"
				:disabled="popping"
				:title="$t('desktop.rail.popOut')"
				:aria-label="$t('desktop.rail.popOut')"
				@click="popOut"
			>
				<ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
				<span class="max-lg:hidden">{{ $t('desktop.rail.popOut') }}</span>
			</button>
		</Teleport>

		<div
			v-if="!embedded"
			class="titlebar"
			:class="{ 'no-lights': !isMac }"
			data-tauri-drag-region
		>
			<div class="lights" data-tauri-drag-region></div>
			<div class="wtitle" data-tauri-drag-region>
				{{ windowTitle }} <span>— tmgr.dev</span>
			</div>
			<DecisionTabs
				v-if="!embedded && current"
				:tab="tab"
				:threads="threadCount"
				:checks="current.checks.length"
				@select="selectTab"
			/>
			<div class="balance" data-tauri-drag-region>
				<DockBackButton screen="decisions" />
			</div>
		</div>
		<div ref="shell" class="shell" :style="shellStyle">
			<QueueList
				:groups="groups"
				:selected-id="selectedId"
				:progress="progress"
				:query="query"
				:filter="filter"
				:sort="sort"
				@update:sort="setSort"
				:filter-options="filterChoices"
				@update:query="query = $event"
				@update:filter="filter = $event"
				@move="moveCard"
				@select="select"
				:clear-ids="clearIds"
				:withdrawn="withdrawn"
				:pending-map="pendingEntries"
				:stale-count="staleCards.length"
				:bulk-check="bulkCheck"
				@dismiss="closeCard"
				@clear-all="clearAll"
				@confirming="confirmingClear = $event"
				@undo="undoPending"
				@bulk-still-relevant="bulkCheckStillRelevant"
			/>
			<ResizeHandle
				:value="embedded ? sharedSidebarWidth : widths.queue"
				:min="embedded ? embeddedQueueMin : queueMin"
				:max="embedded ? embeddedQueueMax : widths.queueMax"
				:label="$t('decisions.layout.resizeQueue')"
				@resize="resizeQueue"
				@reset="resetColumn('queue')"
			/>
			<main ref="canvas" class="canvas">
				<template v-if="current">
					<ResizeHandle
						:value="widths.right"
						:min="rightMin"
						:max="widths.rightMax"
						:label="$t('decisions.layout.resizeRight')"
						invert
						@resize="resizeRight"
						@reset="resetColumn('right')"
					/>
					<CardPane
						ref="cardPane"
						:key="current.id"
						:card="current"
						:free-draft="freeDraft"
						:note-draft="noteDraft"
						:note-for-draft="noteForDraft"
						:unsent-text="unsentDraft"
						:position="position"
						:total="order.length"
						:submitting="submittingCardIds.includes(current.id)"
						:pending="currentPending"
						@answer="submit"
						@undo="undoPending(current.id)"
						@update:draft="setTextDraft($event.field, $event.value)"
						@open-link="openLink"
						@status-checked="refreshCard(current.id)"
						@split-requested="onSplitRequested"
					/>
					<section class="right">
						<div v-if="tab === 'diff' && currentHasChanges" class="diffbar">
							<span
								v-if="totals"
								class="totals"
								data-totals
								:title="
									totals.exact
										? $t('decisions.tabs.totalExact')
										: $t('decisions.tabs.totalPartial')
								"
								><span class="a">+{{ totals.added }}</span>
								<span class="d">−{{ totals.removed }}</span
								><span v-if="!totals.exact" class="partial">{{
									$t('decisions.tabs.partial')
								}}</span></span
							>
							<button
								type="button"
								class="refresh"
								@click="loadDiff(current.id, true)"
							>
								{{ $t('decisions.tabs.refresh') }}
							</button>
						</div>
						<DiffPane
							v-if="tab === 'diff'"
							:key="'d' + current.id"
							:diff="currentDiff"
							:has-diff="currentHasChanges"
							:messages="current.messages"
							:drafts="currentDrafts"
							:can-reply="current.can_reply"
							:final="isFinal(current)"
							:listening="current.listening"
							:queued="isTypedQueue(current.delivery)"
							:typed="isTypedDelivered(current.delivery)"
							:session-gone="current.session_gone"
							:now="now"
							@send="sendMessage"
							@add-draft="addDraft"
							@remove-draft="removeDraft"
							@open-link="openLink"
						/>
						<ChecksPane v-else-if="tab === 'checks'" :checks="current.checks" />
						<ChatPane
							v-else
							ref="chatPane"
							:key="'c' + current.id"
							:card-id="current.id"
							:draft="chatDraft"
							:messages="chatMessages"
							:can-reply="current.can_reply && !isFinal(current)"
							:final="isFinal(current)"
							:listening="current.listening"
							:queued="isTypedQueue(current.delivery)"
							:typed="isTypedDelivered(current.delivery)"
							:session-gone="current.session_gone"
							:now="now"
							@send="sendChat"
							@update:draft="setTextDraft('chat', $event)"
							@open-link="openLink"
						/>
					</section>
				</template>
				<div
					v-else-if="loaded && !loadFailed && progress.pending === 0"
					class="empty doom-done"
				>
					<div class="big">✓</div>
					{{ $t('decisions.empty.done') }}
					<small>{{ $t('decisions.empty.doneHint') }}</small>
					<span class="grass" aria-hidden="true">🌱</span>
				</div>
				<div v-else-if="loadFailed" class="empty">
					{{ $t('decisions.empty.loadFailed') }}
				</div>
				<div v-else-if="loaded" class="empty">
					{{ $t('decisions.empty.noMatches') }}
					<small>{{ $t('decisions.empty.noMatchesHint') }}</small>
				</div>
				<div v-else class="empty">{{ $t('decisions.empty.loading') }}</div>
			</main>
		</div>
		<footer v-if="!embedded" class="statusbar">
			<span>tmgr.dev</span><span>›</span>
			<span style="color: var(--fg)">Decisions</span>
			<span class="doom-sub">{{ $t(subtitle) }}</span>
			<span class="grow"></span>
			<div class="keys">
				<span><kbd>Enter</kbd> {{ $t('decisions.statusbar.accept') }}</span>
				<span
					><kbd>1</kbd>–<kbd>9</kbd> {{ $t('decisions.statusbar.pick') }}</span
				>
				<span><kbd>⇧</kbd> {{ $t('decisions.statusbar.note') }}</span>
				<span><kbd>T</kbd> {{ $t('decisions.statusbar.freeText') }}</span>
				<span><kbd>D</kbd> {{ $t('decisions.statusbar.defer') }}</span>
				<span><kbd>X</kbd> {{ $t('decisions.statusbar.dismiss') }}</span>
				<span
					><kbd>↑</kbd><kbd>↓</kbd> {{ $t('decisions.statusbar.cards') }}</span
				>
			</div>
			<span class="dot"></span>
			<span>{{ $t('decisions.statusbar.waiting', progress.pending) }}</span>
		</footer>
		<div class="toast" :class="{ on: toast.on, error: toast.error }">
			<span>{{ toast.text }}</span>
		</div>
		<div
			class="doom-toast"
			:class="{ on: doomToast.on }"
			role="status"
			aria-live="polite"
		>
			{{ doomToast.text }}
		</div>
	</div>
</template>

<script lang="ts">
	import DockBackButton from '@/components/desktop/DockBackButton.vue';
	import { pendingDecisionFocusId } from '@/components/desktop/rail/activeScreen';
	import { dockedScreenTitle } from '@/components/desktop/rail/railState';
	import {
		MAX_SHELL_SIDEBAR_WIDTH,
		MIN_SHELL_SIDEBAR_WIDTH,
		resetShellSidebarWidth,
		setShellSidebarWidth,
		shellSidebarWidth,
	} from '@/components/desktop/sidebarWidth';
	import { onLocaleChange, t, te } from '@/i18n';
	import { isEmbedded } from '@/utils/embedded';
	import { readPlace, writePlace } from '@/utils/placeMemory';
	import { invoke } from '@tauri-apps/api/core';
	import { ExternalLink } from 'lucide-vue-next';
	import { defineComponent } from 'vue';
	import {
		STILL_RELEVANT_PROMPT,
		answerToast,
		buildAnswer,
		canCheckCardStatus,
		cardMode,
		isFinal,
		isTypedDelivered,
		isTypedQueue,
		type AnswerDraft,
	} from '../answer';
	import {
		decisionsAnswer,
		decisionsDiff,
		decisionsDismissAll,
		decisionsGet,
		decisionsList,
		decisionsMessage,
		decisionsMoveCard,
		decisionsOpenLink,
		onDecisionsChanged,
		onDecisionsFocus,
	} from '../api';
	import {
		beginRequest,
		diffTotals,
		hasChanges,
		isLatestRequest,
		splitMessages,
		threadKey,
		type DiffTotals,
		type RequestSeqs,
	} from '../diff';
	import {
		clearCardDrafts,
		loadStoredDrafts,
		pruneDrafts,
		saveDrafts,
		setDraft,
		unsentText,
		type DraftField,
		type TextDrafts,
	} from '../drafts';
	import {
		advanceKonami,
		advanceStreak,
		doomAwaits,
		inboxZeroToday,
		isNightOwl,
		isSpeedrun,
		lifetimeMilestone,
		loadEggState,
		pickSubtitle,
		saveEggState,
		speedrunReady,
		streakMessage,
		streakMilestone,
	} from '../eggs';
	import {
		focusIdFromPayload,
		focusIdFromSearch,
		resolveFocus,
	} from '../focus';
	import { isHttpUrl, kindLabel, recommendedOption } from '../format';
	import { burst, flyOut } from '../fx';
	import { resolveKey } from '../keys';
	import { DECISIONS_PLACE_KEY, parseLastPlace } from '../lastPlace';
	import {
		QUEUE_DEFAULT,
		QUEUE_MIN,
		RIGHT_MIN,
		clampWidth,
		loadStoredLayout,
		queueMax,
		rightMax,
		saveStoredLayout,
		type ColumnId,
		type Layout,
	} from '../layout';
	import {
		decisionsPendingSend,
		type PendingDecisionPayload,
		type PendingEntry,
	} from '../pendingSend';
	import {
		applyFilter,
		buildQueue,
		emptyFilter,
		filterActive,
		filterCards,
		filterOptions,
		flattenQueue,
		isPending,
		keepsDraft,
		nextCardId,
		queueProgress,
		selectionAfterFilter,
		stepCardId,
		visibleCards,
		withdrawnCards,
	} from '../queue';
	import { pruneStoredScroll } from '../scroll';
	import { DEFAULT_SORT, SORT_STORE, parseSort, type QueueSort } from '../sort';
	import {
		BULK_CHECK_CONCURRENCY,
		IDLE_BULK_CHECK,
		runBulkStillRelevant,
		selectStaleCards,
		type BulkCheckState,
	} from '../staleCheck';
	import type { DecisionsTab } from '../titlebarTabs';
	import type {
		CardKind,
		CardView,
		DiffGroup,
		LineComment,
		OutgoingMessage,
	} from '../types';
	import CardPane from './CardPane.vue';
	import ChatPane from './ChatPane.vue';
	import ChecksPane from './ChecksPane.vue';
	import DecisionTabs from './DecisionTabs.vue';
	import DiffPane from './DiffPane.vue';
	import QueueList from './QueueList.vue';
	import ResizeHandle from './ResizeHandle.vue';

	interface DiffSlot {
		status: 'loading' | 'ready' | 'error';
		groups?: DiffGroup[];
		error?: string;
		stamp?: number;
	}

	type Tab = DecisionsTab;

	const readLastPlace = () => readPlace(DECISIONS_PLACE_KEY, parseLastPlace);
	const writeLastPlace = (place: { id: string; tab: Tab } | null) =>
		writePlace(DECISIONS_PLACE_KEY, place);

	export default defineComponent({
		name: 'DecisionsApp',
		components: {
			CardPane,
			ChatPane,
			ChecksPane,
			DecisionTabs,
			DiffPane,
			DockBackButton,
			ExternalLink,
			QueueList,
			ResizeHandle,
		},
		props: {
			embedded: { type: Boolean, default: () => isEmbedded() },
		},
		data() {
			return {
				topbarLeftReady: false,
				topbarRightReady: false,
				popping: false,
				layout: loadStoredLayout() as Layout,
				queueMin: QUEUE_MIN,
				rightMin: RIGHT_MIN,
				widths: {
					queue: QUEUE_DEFAULT,
					right: 0,
					queueMax: 480,
					rightMax: 800,
				},
				cards: [] as CardView[],
				resolvedHere: [] as string[],
				confirmingClear: false,
				selectedId: null as string | null,
				focusId: null as string | null,
				unlistenFocus: null as null | (() => void),
				query: '',
				filter: emptyFilter(),
				sort: readPlace(SORT_STORE, parseSort) ?? DEFAULT_SORT,
				tab: 'diff' as Tab,
				restorePlace: readLastPlace(),
				loaded: false,
				diffs: {} as Record<string, DiffSlot>,
				diffSeqs: {} as RequestSeqs,
				now: Date.now(),
				clock: 0 as number,
				drafts: {} as Record<string, LineComment[]>,
				textDrafts: loadStoredDrafts() as TextDrafts,
				sendingChat: [] as string[],
				submittingCardIds: [] as string[],
				bulkCheck: { ...IDLE_BULK_CHECK } as BulkCheckState,
				bulkCheckTimer: 0 as number,
				toast: { on: false, error: false, text: '' },
				toastTimer: 0 as number,
				unlisten: null as null | (() => void),
				isUnmounted: false,
				isDeactivated: false,
				stopLocale: null as null | (() => void),
				refreshing: false,
				refreshAgain: false,
				isMac: /Mac/i.test(navigator.userAgent),
				subtitle: pickSubtitle(),
				eggs: loadEggState(),
				doomToast: { on: false, text: '' },
				doomQueue: [] as string[],
				doomTimer: 0 as number,
				doomMode: false,
				doomModeTimer: 0 as number,
				konami: 0,
				openedAt: 0,
				lastSpeedrunAt: 0,
				awaitsShown: false,
				zeroCheck: false,
				loadFailed: false,
			};
		},
		computed: {
			sharedSidebarWidth(): number {
				return shellSidebarWidth.value;
			},
			embeddedQueueMin(): number {
				return MIN_SHELL_SIDEBAR_WIDTH;
			},
			embeddedQueueMax(): number {
				return Math.max(
					MIN_SHELL_SIDEBAR_WIDTH,
					Math.min(MAX_SHELL_SIDEBAR_WIDTH, this.widths.queueMax),
				);
			},
			shellStyle(): Record<string, string> {
				const style: Record<string, string> = {};
				if (this.embedded) {
					style['--queue-w'] = `${shellSidebarWidth.value}px`;
				} else if (this.layout.queue) {
					style['--queue-w'] = `${this.layout.queue}px`;
				}
				if (this.layout.right) {
					style['--right-w'] = `${this.layout.right}px`;
				}
				return style;
			},
			windowTitle(): string {
				return dockedScreenTitle('decisions', t('decisions.window.titlebar'), {
					decisions: this.progress.pending,
					outbox: 0,
				});
			},
			topbarTabs(): Array<{
				key: DecisionsTab;
				label: string;
				count: number;
				hint: string;
			}> {
				return [
					{
						key: 'diff',
						label: t('decisions.tabs.changes'),
						count: this.threadCount,
						hint: '',
					},
					{
						key: 'checks',
						label: t('decisions.tabs.checks'),
						count: this.current?.checks.length ?? 0,
						hint: '',
					},
					{
						key: 'chat',
						label: t('decisions.tabs.chat'),
						count: 0,
						hint: 'C',
					},
				];
			},
			pendingFocusFromRail(): string | null {
				return pendingDecisionFocusId.value;
			},
			visible(): CardView[] {
				return visibleCards(this.cards, new Set(this.resolvedHere));
			},
			groups() {
				return buildQueue(
					applyFilter(filterCards(this.visible, this.query), this.filter),
					this.sort,
				);
			},
			withdrawn(): CardView[] {
				return applyFilter(
					withdrawnCards(this.cards, this.now, this.query),
					this.filter,
				);
			},
			filterChoices() {
				return filterOptions(this.visible, this.filter, {
					kind: (kind) => kindLabel(kind as CardKind),
					priority: (priority) =>
						te(`decisions.priority.${priority}`)
							? t(`decisions.priority.${priority}`)
							: priority,
				});
			},
			order(): CardView[] {
				return flattenQueue(this.groups);
			},
			progress() {
				return queueProgress(this.visible);
			},
			clearIds(): string[] {
				return this.order.filter(isPending).map((card) => card.id);
			},
			staleCards(): CardView[] {
				const pendingIds = new Set<string>([
					...Object.keys(this.pendingEntries),
					...this.submittingCardIds,
				]);
				return selectStaleCards(this.order, this.now, { pendingIds });
			},
			current(): CardView | null {
				return (
					this.order.find((card) => card.id === this.selectedId) ??
					this.withdrawn.find((card) => card.id === this.selectedId) ??
					null
				);
			},
			pendingEntries(): Record<string, PendingEntry<PendingDecisionPayload>> {
				return decisionsPendingSend.entries;
			},
			currentPending(): PendingEntry<PendingDecisionPayload> | null {
				return this.current ? decisionsPendingSend.get(this.current.id) : null;
			},
			position(): number {
				return this.order.findIndex((card) => card.id === this.selectedId) + 1;
			},
			currentHasChanges(): boolean {
				return this.current ? hasChanges(this.current) : false;
			},
			totals(): DiffTotals | null {
				const groups = this.currentDiff?.groups;
				if (!groups?.some((g) => g.view.files.length > 0)) return null;
				return diffTotals(groups);
			},
			currentDiff(): DiffSlot | null {
				return this.current ? (this.diffs[this.current.id] ?? null) : null;
			},
			currentDrafts(): LineComment[] {
				return this.current ? (this.drafts[this.current.id] ?? []) : [];
			},
			chatDraft(): string {
				return this.current
					? (this.textDrafts[this.current.id]?.chat ?? '')
					: '';
			},
			freeDraft(): string {
				return this.current
					? (this.textDrafts[this.current.id]?.free ?? '')
					: '';
			},
			noteForDraft(): string {
				return this.current
					? (this.textDrafts[this.current.id]?.noteFor ?? '')
					: '';
			},
			unsentDraft(): string {
				return this.current ? unsentText(this.textDrafts[this.current.id]) : '';
			},
			noteDraft(): string {
				return this.current
					? (this.textDrafts[this.current.id]?.note ?? '')
					: '';
			},
			chatMessages() {
				return this.current ? splitMessages(this.current.messages).chat : [];
			},
			threadCount(): number {
				if (!this.current) return 0;
				const keys = new Set(
					splitMessages(this.current.messages).threads.keys(),
				);
				for (const draft of this.currentDrafts) {
					keys.add(threadKey(draft.file, draft.line, draft.side));
				}
				return keys.size;
			},
		},
		watch: {
			pendingFocusFromRail(id: string | null) {
				if (!this.embedded || !id) return;
				this.focusId = id;
				pendingDecisionFocusId.value = null;
				void this.refresh();
			},
			textDrafts(value: TextDrafts) {
				saveDrafts(window.localStorage, value);
			},
			order() {
				this.ensureSelection();
			},
			tab() {
				this.persistPlace();
			},
			'progress.pending'(pending: number) {
				if (pending === 0 && this.zeroCheck) {
					this.zeroCheck = false;
					this.checkInboxZero();
				}
			},
			selectedId() {
				this.persistPlace();
				this.openedAt = Date.now();
				this.ensureDiff();
			},
			currentHasChanges() {
				this.ensureDiff();
			},
			'current.id'() {
				this.$nextTick(this.measure);
			},
			'current.updated_ms'() {
				this.ensureDiff();
			},
		},
		async mounted() {
			window.addEventListener('keydown', this.onKeydown);
			window.addEventListener('resize', this.measure);
			this.measure();
			if (!this.embedded) {
				document.title = t('decisions.window.title');
				this.stopLocale = onLocaleChange(() => {
					document.title = t('decisions.window.title');
				});
			}
			this.openedAt = Date.now();
			let ticks = 0;
			this.clock = window.setInterval(() => {
				this.now = Date.now();
				ticks += 1;
				if (ticks % 4 === 0) void this.refresh();
			}, 15000);
			try {
				const unlisten = await onDecisionsChanged(() => void this.refresh());
				if (this.isUnmounted) {
					unlisten();
					return;
				}
				this.unlisten = unlisten;
			} catch {
				this.unlisten = null;
			}
			if (this.isUnmounted) return;
			this.focusId = this.embedded
				? pendingDecisionFocusId.value
				: focusIdFromSearch(window.location.search);
			if (this.embedded && pendingDecisionFocusId.value) {
				pendingDecisionFocusId.value = null;
			}
			if (this.embedded) {
				this.topbarLeftReady =
					typeof document !== 'undefined' &&
					Boolean(document.getElementById('shell-topbar-left'));
				this.topbarRightReady =
					typeof document !== 'undefined' &&
					Boolean(document.getElementById('shell-topbar-right'));
			} else {
				try {
					const unlistenFocus = await onDecisionsFocus((payload) => {
						this.focusId = focusIdFromPayload(payload);
						void this.refresh();
					});
					if (this.isUnmounted) {
						unlistenFocus();
						return;
					}
					this.unlistenFocus = unlistenFocus;
				} catch {
					this.unlistenFocus = null;
				}
			}
			if (this.isUnmounted) return;
			await this.refresh();
		},
		activated() {
			this.isDeactivated = false;
		},
		deactivated() {
			this.isDeactivated = true;
		},
		beforeUnmount() {
			this.isUnmounted = true;
			window.removeEventListener('keydown', this.onKeydown);
			window.removeEventListener('resize', this.measure);
			window.clearTimeout(this.toastTimer);
			window.clearTimeout(this.bulkCheckTimer);
			window.clearTimeout(this.doomTimer);
			window.clearTimeout(this.doomModeTimer);
			window.clearInterval(this.clock);
			this.unlisten?.();
			this.unlistenFocus?.();
			this.stopLocale?.();
		},
		methods: {
			setSort(sort: QueueSort) {
				this.sort = sort;
				writePlace(SORT_STORE, sort);
			},
			measure() {
				const shell = this.$refs.shell as HTMLElement | undefined;
				const canvas = this.$refs.canvas as HTMLElement | undefined;
				if (!shell || !canvas) return;
				const side = shell.querySelector<HTMLElement>('.sidebar');
				const right = canvas.querySelector<HTMLElement>('.right');
				const queue = side?.offsetWidth ?? QUEUE_DEFAULT;
				const rightWidth = right?.offsetWidth ?? RIGHT_MIN;
				this.widths = {
					queue,
					right: rightWidth,
					queueMax: Math.max(
						QUEUE_MIN,
						Math.min(
							queueMax(shell.clientWidth, rightWidth),
							Math.floor(shell.clientWidth / 2),
						),
					),
					rightMax: Math.max(RIGHT_MIN, rightMax(canvas.clientWidth)),
				};
			},
			setColumn(id: ColumnId, value: number | null) {
				const next = { ...this.layout };
				if (value === null) delete next[id];
				else next[id] = value;
				this.layout = next;
				saveStoredLayout(next);
				this.$nextTick(this.measure);
			},
			resizeQueue(value: number) {
				this.measure();
				if (this.embedded) {
					setShellSidebarWidth(
						clampWidth(value, this.embeddedQueueMin, this.embeddedQueueMax),
					);
					this.$nextTick(this.measure);
					return;
				}
				this.setColumn(
					'queue',
					clampWidth(value, QUEUE_MIN, this.widths.queueMax),
				);
			},
			resizeRight(value: number) {
				this.measure();
				this.setColumn(
					'right',
					clampWidth(value, RIGHT_MIN, this.widths.rightMax),
				);
			},
			resetColumn(id: ColumnId) {
				if (this.embedded && id === 'queue') {
					resetShellSidebarWidth();
					this.$nextTick(this.measure);
					return;
				}
				this.setColumn(id, null);
			},
			isFinal,
			isTypedDelivered,
			isTypedQueue,
			async refresh() {
				if (this.refreshing) {
					this.refreshAgain = true;
					return;
				}
				this.refreshing = true;
				try {
					this.cards = await decisionsList();
					this.loadFailed = false;
					decisionsPendingSend.pruneClosed((id) => {
						const card = this.cards.find((c) => c.id === id);
						return Boolean(card && !isFinal(card));
					});
					const nowMs = Date.now();
					const openIds = new Set(
						this.cards.filter((c) => keepsDraft(c, nowMs)).map((c) => c.id),
					);
					this.textDrafts = pruneDrafts(this.textDrafts, openIds);
					pruneStoredScroll(openIds);
				} catch (error) {
					this.loadFailed = true;
					this.showToast(
						t('decisions.toast.loadFailed', { error: String(error) }),
						true,
					);
				} finally {
					this.loaded = true;
					this.refreshing = false;
				}
				const focused = this.focusId !== null;
				this.applyFocus();
				if (focused) this.restorePlace = null;
				else this.restoreLastPlace();
				if (!this.awaitsShown && doomAwaits(this.progress.pending)) {
					this.awaitsShown = true;
					this.doomNotify(t('decisions.doom.awaits'));
				}
				if (this.refreshAgain) {
					this.refreshAgain = false;
					await this.refresh();
				}
			},
			async refreshCard(id: string) {
				try {
					const card = await decisionsGet(id);
					const index = this.cards.findIndex((c) => c.id === id);
					if (index >= 0) this.cards.splice(index, 1, card);
				} catch {
					await this.refresh();
				}
			},
			onSplitRequested(id: string) {
				this.showToast(t('decisions.card.splitSent'));
				void this.refreshCard(id);
			},
			persistPlace() {
				if (!this.loaded || this.restorePlace) return;
				writeLastPlace(
					this.selectedId ? { id: this.selectedId, tab: this.tab } : null,
				);
			},
			restoreLastPlace() {
				const place = this.restorePlace;
				if (!place) return;
				this.restorePlace = null;
				if (!this.cards.some((card) => card.id === place.id)) return;
				this.selectedId = place.id;
				this.ensureSelection();
				if (this.selectedId !== place.id) return;
				const hasChecks = (this.current?.checks.length ?? 0) > 0;
				this.tab = place.tab === 'checks' && !hasChecks ? 'diff' : place.tab;
			},
			applyFocus() {
				const id = resolveFocus(this.cards, this.focusId);
				if (!id) return;
				this.focusId = null;
				this.query = '';
				this.selectedId = id;
			},
			ensureSelection() {
				if (
					this.order.some((card) => card.id === this.selectedId) ||
					this.withdrawn.some((card) => card.id === this.selectedId)
				) {
					return;
				}
				this.selectedId = selectionAfterFilter(
					this.order,
					this.query,
					filterActive(this.filter),
				);
			},
			ensureDiff() {
				const card = this.current;
				if (!card || !hasChanges(card)) return;
				const slot = this.diffs[card.id];
				void this.loadDiff(card.id, !!slot && slot.stamp !== card.updated_ms);
			},
			async loadDiff(id: string, force: boolean) {
				if (!force && this.diffs[id]) return;
				const stamp = this.cards.find((c) => c.id === id)?.updated_ms;
				if (!this.diffs[id]) this.diffs[id] = { status: 'loading' };
				const ticket = beginRequest(this.diffSeqs, id);
				try {
					const { groups } = await decisionsDiff(id);
					if (!isLatestRequest(this.diffSeqs, id, ticket)) return;
					this.diffs[id] = { status: 'ready', groups, stamp };
				} catch (error) {
					if (!isLatestRequest(this.diffSeqs, id, ticket)) return;
					this.diffs[id] = { status: 'error', error: String(error), stamp };
				}
			},
			select(id: string) {
				this.selectedId = id;
			},
			showToast(text: string, error = false) {
				window.clearTimeout(this.toastTimer);
				this.toast = { on: true, error, text };
				this.toastTimer = window.setTimeout(() => {
					this.toast.on = false;
				}, 1800);
			},
			doomNotify(text: string) {
				this.doomQueue.push(text);
				if (!this.doomToast.on) this.doomNext();
			},
			doomNext() {
				const text = this.doomQueue.shift();
				if (text === undefined) {
					this.doomToast.on = false;
					return;
				}
				this.doomToast = { on: true, text };
				this.doomTimer = window.setTimeout(() => this.doomNext(), 2600);
			},
			onSolved() {
				const now = Date.now();
				const notes: string[] = [];
				this.eggs = advanceStreak(this.eggs, now);
				const streak = streakMilestone(this.eggs.streak);
				if (streak) {
					notes.push(streakMessage(streak));
					burst();
				}
				const lifetime = lifetimeMilestone(this.eggs.total);
				if (lifetime) notes.push(t('decisions.doom.lifetime', { n: lifetime }));
				if (
					isSpeedrun(this.openedAt, now) &&
					speedrunReady(this.lastSpeedrunAt, now)
				) {
					this.lastSpeedrunAt = now;
					notes.push(t('decisions.doom.speedrun'));
				}
				const when = new Date(now);
				if (isNightOwl(when)) {
					const night = inboxZeroToday(this.eggs.nightOwlDay, when);
					if (night.fire) {
						this.eggs = { ...this.eggs, nightOwlDay: night.day };
						notes.push(t('decisions.doom.nightOwl'));
					}
				}
				this.zeroCheck = true;
				saveEggState(this.eggs);
				if (notes.length) this.doomNotify(notes.join(' · '));
			},
			checkInboxZero() {
				if (this.progress.pending > 0) return;
				const result = inboxZeroToday(this.eggs.inboxZeroDay, new Date());
				if (!result.fire) return;
				this.eggs = { ...this.eggs, inboxZeroDay: result.day };
				saveEggState(this.eggs);
				burst();
				this.doomNotify(t('decisions.doom.inboxZero'));
			},
			feedKonami(event: KeyboardEvent) {
				if (event.repeat || event.isComposing) return;
				if (event.metaKey || event.ctrlKey || event.altKey) return;
				const target = event.target as HTMLElement | null;
				if (
					target &&
					(target.tagName === 'INPUT' ||
						target.tagName === 'TEXTAREA' ||
						target.isContentEditable)
				) {
					this.konami = 0;
					return;
				}
				const step = advanceKonami(this.konami, event.key);
				this.konami = step.position;
				if (!step.done) return;
				this.doomMode = true;
				window.clearTimeout(this.doomModeTimer);
				this.doomModeTimer = window.setTimeout(() => {
					this.doomMode = false;
				}, 5000);
				this.doomNotify(t('decisions.doom.mode'));
			},
			openLink(url: string) {
				if (isHttpUrl(url)) void decisionsOpenLink(url).catch(() => undefined);
			},
			selectTab(tab: Tab) {
				if (tab === 'chat') this.openChat();
				else this.tab = tab;
			},
			async popOut() {
				if (this.popping) return;
				this.popping = true;
				try {
					await invoke('screen_pop_out', { screen: 'decisions' });
				} catch (error) {
					console.error('Could not pop out decisions', error);
				} finally {
					this.popping = false;
				}
			},
			openChat() {
				this.tab = 'chat';
				void this.$nextTick(() => {
					(
						this.$refs.chatPane as { focus?: () => void } | undefined
					)?.focus?.();
				});
			},
			submit(draft: AnswerDraft) {
				const card = this.current;
				if (
					!card ||
					this.submittingCardIds.includes(card.id) ||
					decisionsPendingSend.has(card.id)
				) {
					return;
				}
				const answer = buildAnswer({
					...draft,
					lineComments: this.drafts[card.id] ?? [],
				});
				answer.seen_ms = card.updated_ms ?? card.created_ms;
				decisionsPendingSend.schedule(
					card.id,
					{ card, draft, answer },
					(payload) => void this.commitAnswer(payload),
				);
			},
			undoPending(id: string) {
				decisionsPendingSend.cancel(id);
			},
			async commitAnswer({ card, draft, answer }: PendingDecisionPayload) {
				if (this.submittingCardIds.includes(card.id)) return;
				this.submittingCardIds.push(card.id);
				const wasSelected = this.selectedId === card.id;
				const pane = wasSelected
					? ((this.$refs.cardPane as { $el?: Element } | undefined)?.$el ??
						null)
					: null;
				const solved =
					!draft.deferred &&
					!draft.dismissed &&
					!this.resolvedHere.includes(card.id);
				try {
					try {
						await decisionsAnswer(card.id, answer);
					} catch (error) {
						this.showToast(
							t('decisions.toast.answerFailed', { error: String(error) }),
							true,
						);
						await this.refresh();
						return;
					}
					if (solved) {
						if (pane?.isConnected) flyOut(pane);
						this.onSolved();
					}
					const following = nextCardId(this.order, card.id);
					if (!this.resolvedHere.includes(card.id))
						this.resolvedHere.push(card.id);
					delete this.drafts[card.id];
					if (!draft.deferred) {
						this.textDrafts = clearCardDrafts(this.textDrafts, card.id);
					}
					this.showToast(answerToast(card, answer));
					if (this.selectedId === card.id) {
						this.selectedId = following;
					}
					await this.refresh();
					this.ensureSelection();
				} finally {
					this.submittingCardIds = this.submittingCardIds.filter(
						(id) => id !== card.id,
					);
				}
			},
			async moveCard(id: string, position: 'top' | 'bottom' | 'auto') {
				try {
					await decisionsMoveCard(id, position);
				} catch (error) {
					this.showToast(
						t('decisions.toast.moveFailed', { error: String(error) }),
						true,
					);
					return;
				}
				await this.refresh();
				void this.$nextTick(() => {
					document
						.querySelector(`[data-card-id="${id}"]`)
						?.scrollIntoView({ block: 'nearest' });
				});
			},
			closeCard(id: string) {
				const card = this.cards.find((c) => c.id === id);
				if (
					!card ||
					this.submittingCardIds.includes(id) ||
					decisionsPendingSend.has(id)
				) {
					return;
				}
				const draft: AnswerDraft = { dismissed: true };
				const answer = buildAnswer(draft);
				answer.seen_ms = card.updated_ms ?? card.created_ms;
				decisionsPendingSend.schedule(
					id,
					{ card, draft, answer },
					(payload) => void this.commitAnswer(payload),
				);
			},
			async clearAll(ids: string[]) {
				if (ids.length === 0) return;
				for (const id of ids) decisionsPendingSend.cancel(id);
				let cleared = 0;
				try {
					cleared = await decisionsDismissAll(ids);
				} catch (error) {
					this.showToast(
						t('decisions.toast.answerFailed', { error: String(error) }),
						true,
					);
					return;
				}
				this.resolvedHere = this.resolvedHere.filter((id) => !ids.includes(id));
				for (const id of ids) {
					delete this.drafts[id];
					this.textDrafts = clearCardDrafts(this.textDrafts, id);
				}
				this.showToast(t('decisions.toast.cleared', { n: cleared }, cleared));
				this.selectedId = null;
				await this.refresh();
				this.ensureSelection();
			},
			async bulkCheckStillRelevant() {
				if (this.bulkCheck.status === 'running') return;
				const ids = this.staleCards.map((card) => card.id);
				if (ids.length === 0) return;
				window.clearTimeout(this.bulkCheckTimer);
				this.bulkCheck = {
					status: 'running',
					completed: 0,
					total: ids.length,
					succeeded: 0,
					failed: 0,
				};
				const result = await runBulkStillRelevant(
					ids,
					(id) =>
						decisionsMessage(id, {
							text: STILL_RELEVANT_PROMPT,
							action: 'reply',
						}),
					{
						concurrency: BULK_CHECK_CONCURRENCY,
						onProgress: (progress) => {
							this.bulkCheck = { status: 'running', ...progress };
						},
					},
				);
				this.bulkCheck = {
					status: 'done',
					completed: result.total,
					total: result.total,
					succeeded: result.succeeded,
					failed: result.failed,
				};
				await this.refresh();
				this.bulkCheckTimer = window.setTimeout(() => {
					if (this.bulkCheck.status === 'done') {
						this.bulkCheck = { ...IDLE_BULK_CHECK };
					}
				}, 4000);
			},
			async sendMessage(message: OutgoingMessage): Promise<boolean> {
				const card = this.current;
				if (!card) return false;
				try {
					await decisionsMessage(card.id, message);
				} catch (error) {
					this.showToast(
						t('decisions.toast.messageFailed', { error: String(error) }),
						true,
					);
					return false;
				}
				try {
					await this.refreshCard(card.id);
					if (message.action === 'fix') await this.loadDiff(card.id, true);
				} catch (error) {
					this.showToast(
						t('decisions.toast.messageFailed', { error: String(error) }),
						true,
					);
				}
				return true;
			},
			async sendChat(text: string, replyTo?: number) {
				const card = this.current;
				if (!card || this.sendingChat.includes(card.id)) return;
				this.sendingChat.push(card.id);
				try {
					const message: OutgoingMessage = { text, action: 'reply' };
					if (replyTo !== undefined) message.reply_to = replyTo;
					if (await this.sendMessage(message)) {
						this.clearChatDraft(card.id, text);
					}
				} finally {
					this.sendingChat = this.sendingChat.filter((id) => id !== card.id);
				}
			},
			clearChatDraft(id: string, sent: string) {
				if ((this.textDrafts[id]?.chat ?? '').trim() === sent) {
					this.setTextDraftFor(id, 'chat', '');
				}
			},
			setTextDraft(field: DraftField, value: string) {
				if (this.current) this.setTextDraftFor(this.current.id, field, value);
			},
			setTextDraftFor(id: string, field: DraftField, value: string) {
				this.textDrafts = setDraft(this.textDrafts, id, field, value);
			},
			addDraft(comment: LineComment) {
				const card = this.current;
				if (!card) return;
				const list = this.drafts[card.id] ?? [];
				this.drafts[card.id] = [...list, comment];
			},
			removeDraft(index: number) {
				const card = this.current;
				if (!card) return;
				this.drafts[card.id] = (this.drafts[card.id] ?? []).filter(
					(_, i) => i !== index,
				);
			},
			onKeydown(event: KeyboardEvent) {
				if (this.isDeactivated || event.defaultPrevented) return;
				if (this.confirmingClear) {
					if (event.key === 'Escape') this.confirmingClear = false;
					return;
				}
				this.feedKonami(event);
				const target = document.activeElement as HTMLElement | null;
				const card = this.current;
				const mode = card ? cardMode(card) : 'final';
				const pane = this.$refs.cardPane as
					| {
							acceptRecommended: (withNote: boolean) => void;
							pick: (index: number, withNote: boolean) => void;
							focusFree: () => void;
							canSubmitMulti?: boolean;
							submitMulti?: () => void;
							checkStatus?: () => void;
					  }
					| undefined;
				const action = resolveKey(event, {
					optionCount: card?.options.length ?? 0,
					hasRecommended: card ? recommendedOption(card) !== null : false,
					canAnswer: mode === 'answer' && !card?.action && !this.currentPending,
					canDismiss: mode !== 'final' && !this.currentPending,
					canMove: !!card && this.order.includes(card) && isPending(card),
					canSubmitMulti: Boolean(pane?.canSubmitMulti),
					canCheckStatus: card ? canCheckCardStatus(card) : false,
				});
				if (!action) return;
				event.preventDefault();
				switch (action.type) {
					case 'blur':
						target?.blur();
						break;
					case 'accept':
						pane?.acceptRecommended(action.withNote);
						break;
					case 'pick':
						pane?.pick(action.index, action.withNote);
						break;
					case 'submitMulti':
						pane?.submitMulti?.();
						break;
					case 'checkStatus':
						pane?.checkStatus?.();
						break;
					case 'free':
						pane?.focusFree();
						break;
					case 'defer':
						void this.submit({ deferred: true });
						break;
					case 'dismiss':
						void this.submit({ dismissed: true });
						break;
					case 'chat':
						this.openChat();
						break;
					case 'moveTop':
					case 'moveBottom':
						if (card) {
							void this.moveCard(
								card.id,
								action.type === 'moveTop' ? 'top' : 'bottom',
							);
						}
						break;
					case 'next':
					case 'prev': {
						const id = stepCardId(
							this.order,
							this.selectedId,
							action.type === 'next' ? 1 : -1,
						);
						if (id) this.selectedId = id;
						break;
					}
				}
			},
		},
	});
</script>

<style src="../decisions.css"></style>
