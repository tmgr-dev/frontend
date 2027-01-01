<template>
	<div class="ob-shell" :class="{ 'ob-embedded': embedded }">
		<Teleport
			v-if="embedded && !isDeactivated && topbarLeftReady"
			to="#shell-topbar-left"
		>
			<div
				data-testid="embedded-outbox-progress"
				data-tauri-drag-region
				class="flex items-center gap-2 rounded-full border border-line bg-sidebar-accent px-2.5 py-1 text-[12px]"
			>
				<div
					data-tauri-drag-region
					class="h-1.5 w-[84px] overflow-hidden rounded-full bg-line-strong max-lg:hidden"
				>
					<div
						class="h-full rounded-full bg-emerald-500 transition-[width]"
						:style="{ width: `${progressPct}%` }"
					/>
				</div>
				<span
					data-testid="outbox-progress-text"
					data-tauri-drag-region
					class="font-semibold whitespace-nowrap text-ink-muted"
					:class="
						pendingCount === 0 && items.length > 0 ? 'text-emerald-600' : ''
					"
				>
					{{
						pendingCount === 0 && items.length > 0
							? $t('outbox.window.allClear')
							: $t('outbox.window.progress', {
									done: doneCount,
									total: items.length,
								})
					}}
				</span>
			</div>
		</Teleport>

		<Teleport
			v-if="embedded && !isDeactivated && topbarRightReady"
			to="#shell-topbar-right"
		>
			<button
				type="button"
				data-testid="outbox-focus-toggle"
				:aria-pressed="focusMode ? 'true' : 'false'"
				class="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-line-strong px-2.5 py-1 text-[12px] transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden"
				:class="
					focusMode
						? 'bg-sidebar-accent text-ink'
						: 'bg-transparent text-ink-muted'
				"
				@click="focusMode = !focusMode"
			>
				{{ $t('outbox.window.focus') }}
				<kbd
					class="rounded border border-line px-1 font-mono text-[10px] leading-4 text-ink-muted max-lg:hidden"
					>F</kbd
				>
			</button>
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

		<header
			v-if="!embedded"
			class="ob-titlebar"
			:class="{ 'no-lights': !isMac }"
			data-tauri-drag-region
		>
			<div class="ob-tray" role="tablist">
				<button
					type="button"
					data-screen="manager"
					@click="openWindowTarget('manager')"
				>
					🤖 {{ $t('desktop.workspacePill.managerLabel') }}
				</button>
				<button
					type="button"
					data-screen="decisions"
					@click="openWindowTarget('decisions')"
				>
					⚡ {{ $t('desktop.workspacePill.decisionsLabel') }}
					<span v-if="decisionsCount > 0" class="cnt">{{
						decisionsCount
					}}</span>
				</button>
				<button type="button" class="on" data-screen="outbox">
					📤 {{ $t('desktop.workspacePill.outboxLabel') }}
					<span class="cnt" data-testid="outbox-pending-badge">{{
						pendingCount
					}}</span>
				</button>
			</div>

			<div class="ob-prog" :title="$t('outbox.window.titlebar')">
				<div class="ob-prog-bar">
					<div class="ob-prog-fill" :style="{ width: progressPct + '%' }"></div>
				</div>
				<span
					class="ob-prog-txt"
					:class="{ all: pendingCount === 0 && items.length > 0 }"
				>
					{{
						pendingCount === 0 && items.length > 0
							? $t('outbox.window.allClear')
							: $t('outbox.window.progress', {
									done: doneCount,
									total: items.length,
								})
					}}
				</span>
			</div>

			<span class="ob-sp"></span>

			<DockBackButton screen="outbox" />

			<button
				type="button"
				class="ob-hbtn"
				:class="{ on: focusMode }"
				data-testid="outbox-focus-toggle"
				@click="focusMode = !focusMode"
			>
				🎯 {{ $t('outbox.window.focus') }}
				<kbd class="ob-kbd">F</kbd>
			</button>
		</header>

		<div class="ob-body" :class="{ focus: focusMode }">
			<aside class="ob-list">
				<div class="ob-tabs" role="tablist">
					<button
						type="button"
						:class="{ on: tab === 'pending' }"
						data-testid="outbox-tab-pending"
						@click="switchTab('pending')"
					>
						<span>{{ $t('outbox.tabs.pending') }}</span>
						<span>{{ counts.pending }}</span>
					</button>
					<button
						type="button"
						:class="{ on: tab === 'snoozed' }"
						data-testid="outbox-tab-snoozed"
						@click="switchTab('snoozed')"
					>
						<span>{{ $t('outbox.tabs.snoozed') }}</span>
						<span>{{ counts.snoozed }}</span>
					</button>
					<button
						type="button"
						:class="{ on: tab === 'done' }"
						data-testid="outbox-tab-done"
						@click="switchTab('done')"
					>
						<span>{{ $t('outbox.tabs.done') }}</span>
						<span>{{ counts.done }}</span>
					</button>
				</div>

				<div class="ob-items">
					<button
						v-for="item in tabItems"
						:key="item.id"
						type="button"
						class="ob-item"
						:class="{ on: item.id === selectedId }"
						:data-testid="`outbox-item-${item.id}`"
						@click="selectItem(item.id)"
					>
						<span class="ob-pi" :class="item.channel">{{
							channelBadge(item.channel)
						}}</span>
						<span class="ob-item-b">
							<span class="ob-item-t">
								<b>{{ item.who }}</b>
							</span>
							<span class="ob-item-w">
								{{ channelName(item.channel)
								}}{{ item.where ? ` · ${item.where}` : '' }}
							</span>
							<span class="ob-item-s">{{ item.draftText }}</span>
							<span class="ob-badges">
								<span
									v-if="item.state === 'snoozed' && item.snoozedUntil"
									class="ob-badge promise"
								>
									⏰ {{ formatClock(item.snoozedUntil) }}
								</span>
								<span
									v-else-if="item.promiseLabel || item.urgency !== 'normal'"
									class="ob-badge"
									:class="item.urgency"
								>
									{{
										item.promiseLabel || $t(`outbox.urgency.${item.urgency}`)
									}}
								</span>
							</span>
						</span>
					</button>

					<div v-if="!tabItems.length" class="ob-empty">
						{{ $t(`outbox.empty.${tab}`) }}
					</div>
				</div>
				<div
					v-if="embedded"
					class="ob-resize"
					role="separator"
					aria-orientation="vertical"
					aria-label="Resize sidebar"
					data-testid="outbox-sidebar-resize"
					@pointerdown="startShellSidebarResize"
					@dblclick="resetShellSidebarWidth"
				/>
			</aside>

			<main class="ob-main">
				<div v-if="!current" class="ob-empty">
					<h3>{{ $t('outbox.empty.allClearTitle') }}</h3>
					<p>{{ $t('outbox.empty.allClearSubtitle') }}</p>
				</div>

				<template v-else>
					<div class="ob-mh">
						<span class="ob-pi" :class="current.channel">{{
							channelBadge(current.channel)
						}}</span>
						<div>
							<div>
								<b>{{ current.who }}</b>
								<span
									v-if="current.promiseLabel || current.urgency !== 'normal'"
									class="ob-badge"
									:class="current.urgency"
									style="margin-left: 8px"
								>
									{{
										current.promiseLabel ||
										$t(`outbox.urgency.${current.urgency}`)
									}}
								</span>
							</div>
							<div class="ob-item-w">
								{{ channelName(current.channel)
								}}{{ current.where ? ` · ${current.where}` : '' }}
							</div>
						</div>
						<span class="ob-sp"></span>
						<button
							v-if="focusMode && tabItems.length > 1"
							type="button"
							class="ob-hbtn"
							@click="step(-1)"
						>
							‹ K
						</button>
						<span v-if="focusMode && tabItems.length > 0" class="ob-item-w">
							{{ currentIndex + 1 }} / {{ tabItems.length }}
						</span>
						<button
							v-if="focusMode && tabItems.length > 1"
							type="button"
							class="ob-hbtn"
							@click="step(1)"
						>
							J ›
						</button>
					</div>

					<div class="ob-stage">
						<div
							v-if="current.lastTopic || current.contextMessages.length"
							class="ob-tldr"
							data-testid="outbox-last-topic"
						>
							<div class="ob-tldr-hd">
								<span class="ob-tldr-title">{{ $t('outbox.tldr.title') }}</span>
								<button
									v-if="current.contextMessages.length"
									type="button"
									class="ob-ctx-toggle"
									data-testid="outbox-context-toggle"
									@click="toggleContext(current.id)"
								>
									{{
										isContextOpen
											? `▴ ${$t('outbox.context.hide', {
													count: current.contextMessages.length,
												})}`
											: `▾ ${$t('outbox.context.show', {
													count: current.contextMessages.length,
												})}`
									}}
								</button>
							</div>
							<div v-if="current.lastTopic" class="ob-tldr-rows">
								<div class="ob-tldr-row">
									<span class="ob-tldr-k">{{ $t('outbox.tldr.topic') }}</span>
									<span>{{ current.lastTopic.topic }}</span>
								</div>
								<div class="ob-tldr-row">
									<span class="ob-tldr-k">{{ $t('outbox.tldr.status') }}</span>
									<span>{{ current.lastTopic.status }}</span>
								</div>
								<div class="ob-tldr-row wait">
									<span class="ob-tldr-k">{{
										$t('outbox.tldr.waitingFor')
									}}</span>
									<span>{{ current.lastTopic.waitingFor }}</span>
								</div>
							</div>
						</div>

						<div
							v-if="isContextOpen && current.contextMessages.length"
							class="ob-ctx-drawer"
							data-testid="outbox-context-drawer"
						>
							<div
								v-for="(msg, idx) in compressedContext.head"
								:key="`h-${idx}`"
								class="ob-ctx-item"
								:class="{ target: msg.isTarget }"
							>
								<div class="hd">
									<b>{{ msg.author }}</b>
									<span>{{ msg.time }}</span>
									<span v-if="msg.isTarget" class="ob-badge">
										↩ {{ $t('outbox.context.replyHere') }}
									</span>
								</div>
								<div>{{ msg.text }}</div>
							</div>

							<div
								v-if="
									compressedContext.mode === 'compressed' ||
									(current.contextMessages.length > 10 && isContextExpandedAll)
								"
								class="ob-ctx-summary"
								data-testid="outbox-context-summary"
							>
								<span>
									✨
									{{
										current.contextSummary ||
										$t('outbox.context.defaultSummary', {
											count:
												compressedContext.middle.length ||
												Math.max(0, current.contextMessages.length - 10),
										})
									}}
								</span>
								<button
									type="button"
									class="ob-ctx-summary-btn"
									data-testid="outbox-context-show-all"
									@click="toggleExpandAll(current.id)"
								>
									{{
										isContextExpandedAll
											? $t('outbox.context.collapseMiddle', {
													count: Math.max(
														0,
														current.contextMessages.length - 10,
													),
												})
											: $t('outbox.context.showAll', {
													count: compressedContext.middle.length,
												})
									}}
								</button>
							</div>

							<div
								v-for="(msg, idx) in compressedContext.tail"
								:key="`t-${idx}`"
								class="ob-ctx-item"
								:class="{ target: msg.isTarget }"
							>
								<div class="hd">
									<b>{{ msg.author }}</b>
									<span>{{ msg.time }}</span>
									<span v-if="msg.isTarget" class="ob-badge">
										↩ {{ $t('outbox.context.replyHere') }}
									</span>
								</div>
								<div>{{ msg.text }}</div>
							</div>
						</div>

						<div
							v-if="current.replyTarget"
							class="ob-reply-anchor"
							data-testid="outbox-reply-target"
						>
							<span>↩</span>
							<div>
								<div class="ob-item-w">
									{{ $t('outbox.context.replyAnchorPrefix') }} ·
									<b>{{ current.replyTarget.author }}</b> ·
									{{ current.replyTarget.time }}
								</div>
								<div>“{{ current.replyTarget.text }}”</div>
							</div>
						</div>

						<div
							v-if="current.variants.length"
							class="ob-variants"
							data-testid="outbox-variants"
						>
							<button
								v-for="(variant, idx) in current.variants"
								:key="idx"
								type="button"
								class="ob-vpill"
								:class="{ on: idx === current.activeVariantIndex }"
								:disabled="
									current.state !== 'pending' || actionBusy || isClosing
								"
								:data-testid="`outbox-variant-${idx}`"
								@click="selectVariant(idx)"
							>
								{{ variant.label }}
							</button>
						</div>

						<textarea
							v-model="draftBuffer"
							class="ob-draft-box"
							data-testid="outbox-draft-input"
							:readonly="current.state !== 'pending' || actionBusy || isClosing"
							:placeholder="$t('outbox.draft.placeholder')"
							@input="onDraftInput"
							@blur="persistDraft()"
						></textarea>

						<div v-if="current.state === 'pending'" class="ob-actions">
							<button
								type="button"
								class="ob-btn pri"
								data-testid="outbox-copy-open-btn"
								@click="handleCopyAndOpen"
							>
								📋
								{{
									hasSafeDeepLink
										? $t('outbox.actions.copyAndOpen', {
												app: channelName(current.channel),
											})
										: $t('outbox.actions.copyOnly')
								}}
								<kbd class="ob-kbd">⌘↵</kbd>
							</button>

							<button
								type="button"
								class="ob-btn"
								data-testid="outbox-done-btn"
								@click="handleMarkDone"
							>
								✓ {{ $t('outbox.actions.done') }}
							</button>

							<div class="ob-snooze-wrap">
								<button
									type="button"
									class="ob-btn"
									data-testid="outbox-snooze-btn"
									@click.stop="snoozeMenuOpen = !snoozeMenuOpen"
								>
									{{ $t('outbox.actions.snooze') }} ▾
									<kbd class="ob-kbd">S</kbd>
								</button>
								<div
									v-if="snoozeMenuOpen"
									class="ob-snooze-menu"
									data-testid="outbox-snooze-menu"
								>
									<button
										type="button"
										data-testid="outbox-snooze-2h"
										@click="handleSnooze('2h')"
									>
										<span>{{ $t('outbox.actions.snooze2h') }}</span>
										<small>{{ snooze2hLabel }}</small>
									</button>
									<button
										type="button"
										data-testid="outbox-snooze-tomorrow"
										@click="handleSnooze('tomorrow10')"
									>
										<span>{{ $t('outbox.actions.snoozeTomorrow') }}</span>
										<small>10:00</small>
									</button>
								</div>
							</div>

							<span class="ob-hints">{{ $t('outbox.actions.hints') }}</span>
						</div>

						<div v-else class="ob-actions">
							<button
								type="button"
								class="ob-btn"
								data-testid="outbox-restore-btn"
								@click="handleRestore"
							>
								{{ $t('outbox.actions.restore') }}
							</button>
							<button
								type="button"
								class="ob-btn"
								data-testid="outbox-delete-btn"
								@click="handleDelete"
							>
								{{ $t('outbox.actions.delete') }}
							</button>
						</div>
					</div>
				</template>
			</main>
		</div>

		<div v-if="toastMsg" class="ob-toast" role="status">{{ toastMsg }}</div>
	</div>
</template>

<script lang="ts">
	import DockBackButton from '@/components/desktop/DockBackButton.vue';
	import {
		resetShellSidebarWidth,
		startShellSidebarResize,
	} from '@/components/desktop/sidebarWidth';
	import { i18n, t } from '@/i18n';
	import { desktopPlatform } from '@/utils/desktop';
	import { isEmbedded } from '@/utils/embedded';
	import { readPlace, writePlace } from '@/utils/placeMemory';
	import { invoke } from '@tauri-apps/api/core';
	import { listen, type UnlistenFn } from '@tauri-apps/api/event';
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import { ExternalLink } from 'lucide-vue-next';
	import { defineComponent } from 'vue';
	import {
		copyAndOpenOutboxDraft,
		onOutboxChanged,
		outboxDelete,
		outboxList,
		outboxMarkDone,
		outboxRestore,
		outboxSnooze,
		outboxUpdateDraft,
	} from '../api';
	import { fallbackTab, OUTBOX_PLACE_KEY, parseLastPlace } from '../lastPlace';
	import {
		channelBadgeCode,
		channelDisplayName,
		compressContextMessages,
		computeSnoozeUntil,
		formatSnoozeClock,
		isEditableElement,
		isSafeDeepLink,
		nextSelectedId,
		stepSelectedId,
	} from '../logic';
	import type { OutboxChannel, OutboxItem, OutboxState } from '../types';

	const lastPlace = readPlace(OUTBOX_PLACE_KEY, parseLastPlace);

	export default defineComponent({
		name: 'OutboxApp',
		components: { DockBackButton, ExternalLink },
		props: {
			embedded: { type: Boolean, default: () => isEmbedded() },
		},
		data() {
			return {
				topbarLeftReady: false,
				topbarRightReady: false,
				popping: false,
				items: [] as OutboxItem[],
				tab: (lastPlace?.tab ?? 'pending') as OutboxState,
				selectedId: (lastPlace?.id ?? null) as string | null,
				draftBuffer: '',
				dirtyById: {} as Record<string, string>,
				draftRevById: {} as Record<string, number>,
				mutationQueue: Promise.resolve() as Promise<void>,
				refreshSeq: 0,
				actionBusy: false,
				isClosing: false,
				focusMode: false,
				snoozeMenuOpen: false,
				expandedContexts: new Set<string>(),
				expandedAllContexts: new Set<string>(),
				decisionsCount: 0,
				toastMsg: '',
				toastTimer: null as ReturnType<typeof setTimeout> | null,
				draftSaveTimer: null as ReturnType<typeof setTimeout> | null,
				unlistenOutbox: null as UnlistenFn | null,
				unlistenDecisions: null as UnlistenFn | null,
				unlistenClose: null as UnlistenFn | null,
				isUnmounted: false,
				isDeactivated: false,
			};
		},
		computed: {
			isMac(): boolean {
				return desktopPlatform() === 'macos';
			},
			counts(): Record<OutboxState, number> {
				const c: Record<OutboxState, number> = {
					pending: 0,
					snoozed: 0,
					done: 0,
				};
				for (const item of this.items) {
					c[item.state] = (c[item.state] ?? 0) + 1;
				}
				return c;
			},
			pendingCount(): number {
				return this.counts.pending;
			},
			doneCount(): number {
				return this.counts.done;
			},
			progressPct(): number {
				if (!this.items.length) return 0;
				return Math.round((this.doneCount / this.items.length) * 100);
			},
			tabItems(): OutboxItem[] {
				return this.items.filter((item) => item.state === this.tab);
			},
			current(): OutboxItem | null {
				return (
					this.tabItems.find((item) => item.id === this.selectedId) ?? null
				);
			},
			currentIndex(): number {
				if (!this.current) return 0;
				return Math.max(
					0,
					this.tabItems.findIndex((i) => i.id === this.current?.id),
				);
			},
			isContextOpen(): boolean {
				return this.current
					? this.expandedContexts.has(this.current.id)
					: false;
			},
			isContextExpandedAll(): boolean {
				return this.current
					? this.expandedAllContexts.has(this.current.id)
					: false;
			},
			compressedContext() {
				if (!this.current) {
					return { mode: 'all' as const, head: [], middle: [], tail: [] };
				}
				return compressContextMessages(
					this.current.contextMessages,
					this.isContextExpandedAll,
				);
			},
			hasSafeDeepLink(): boolean {
				return isSafeDeepLink(this.current?.deepLink);
			},
			snooze2hLabel(): string {
				return formatSnoozeClock(
					computeSnoozeUntil('2h'),
					String(i18n.global.locale.value ?? 'en'),
				);
			},
		},
		watch: {
			tab() {
				this.persistPlace();
			},
			selectedId: {
				immediate: true,
				handler(nextId: string | null) {
					this.snoozeMenuOpen = false;
					this.persistPlace();
					if (!nextId) {
						this.draftBuffer = '';
						return;
					}
					const dirty = this.dirtyById[nextId];
					if (dirty !== undefined) {
						this.draftBuffer = dirty;
						return;
					}
					const found = this.items.find((i) => i.id === nextId);
					this.draftBuffer = found?.draftText ?? '';
				},
			},
			current(next: OutboxItem | null) {
				if (!next) {
					this.draftBuffer = '';
					return;
				}
				if (this.dirtyById[next.id] === undefined) {
					this.draftBuffer = next.draftText;
				}
			},
		},
		async mounted() {
			window.addEventListener('keydown', this.onKeydown);
			window.addEventListener('click', this.onWindowClick);
			try {
				const unlistenOutbox = await onOutboxChanged(() => {
					void this.refresh();
				});
				if (this.isUnmounted) {
					unlistenOutbox();
					return;
				}
				this.unlistenOutbox = unlistenOutbox;
			} catch {
				// Ignore in non-Tauri test environments
			}
			if (this.isUnmounted) return;
			try {
				const unlistenDecisions = await listen<{ count?: number }>(
					'decisions://changed',
					(event) => {
						if (typeof event.payload?.count === 'number') {
							this.decisionsCount = event.payload.count;
						}
					},
				);
				if (this.isUnmounted) {
					unlistenDecisions();
					return;
				}
				this.unlistenDecisions = unlistenDecisions;
			} catch {
				// Ignore in non-Tauri test environments
			}
			if (this.isUnmounted) return;
			if (this.embedded) {
				this.topbarLeftReady =
					typeof document !== 'undefined' &&
					Boolean(document.getElementById('shell-topbar-left'));
				this.topbarRightReady =
					typeof document !== 'undefined' &&
					Boolean(document.getElementById('shell-topbar-right'));
				window.addEventListener('pagehide', this.flushOnHide);
				document.addEventListener('visibilitychange', this.flushOnHide);
			} else
				try {
					let allowClose = false;
					const unlistenClose = await getCurrentWindow().onCloseRequested(
						async (event) => {
							if (allowClose) return;
							event.preventDefault();
							if (this.isClosing) return;
							this.isClosing = true;
							this.cancelDraftSaveTimer();
							try {
								await this.flushAllDirtyDrafts();
								await this.mutationQueue;
								if (Object.keys(this.dirtyById).length > 0) {
									throw new Error('Pending draft edits remain unsaved');
								}
								allowClose = true;
								await getCurrentWindow().close();
							} catch (err) {
								allowClose = false;
								this.isClosing = false;
								this.showToast(
									t('outbox.toast.error', {
										message: err instanceof Error ? err.message : String(err),
									}),
								);
							}
						},
					);
					if (this.isUnmounted) {
						unlistenClose();
						return;
					}
					this.unlistenClose = unlistenClose;
				} catch {
					// Ignore in non-Tauri test environments
				}
			if (this.isUnmounted) return;
			await this.refresh();
			const tab = fallbackTab(lastPlace, (tab) =>
				this.items.some((item) => item.state === tab),
			);
			if (this.items.length && tab !== this.tab) {
				this.tab = tab;
				this.selectedId = nextSelectedId(this.items, tab, null);
			}
			await this.refreshDecisionsCount();
		},
		activated() {
			this.isDeactivated = false;
		},
		deactivated() {
			this.isDeactivated = true;
		},
		unmounted() {
			this.isUnmounted = true;
			window.removeEventListener('keydown', this.onKeydown);
			window.removeEventListener('click', this.onWindowClick);
			window.removeEventListener('pagehide', this.flushOnHide);
			document.removeEventListener('visibilitychange', this.flushOnHide);
			if (this.embedded) {
				this.cancelDraftSaveTimer();
				void this.flushAllDirtyDrafts();
			}
			this.unlistenOutbox?.();
			this.unlistenDecisions?.();
			this.unlistenClose?.();
			if (this.toastTimer) clearTimeout(this.toastTimer);
			if (this.draftSaveTimer) clearTimeout(this.draftSaveTimer);
		},
		methods: {
			startShellSidebarResize,
			resetShellSidebarWidth,
			flushOnHide(event: Event) {
				if (event.type !== 'pagehide' && document.visibilityState !== 'hidden')
					return;
				this.cancelDraftSaveTimer();
				void this.flushAllDirtyDrafts();
			},
			channelName(channel: OutboxChannel): string {
				return channelDisplayName(channel);
			},
			channelBadge(channel: OutboxChannel): string {
				return channelBadgeCode(channel);
			},
			formatClock(epochMs: number): string {
				return formatSnoozeClock(
					epochMs,
					String(i18n.global.locale.value ?? 'en'),
				);
			},
			showToast(message: string) {
				this.toastMsg = message;
				if (this.toastTimer) clearTimeout(this.toastTimer);
				this.toastTimer = setTimeout(() => {
					this.toastMsg = '';
				}, 2600);
			},
			async refresh() {
				const seq = ++this.refreshSeq;
				try {
					const nextItems = await outboxList();
					if (seq !== this.refreshSeq) return;
					this.items = nextItems;
					this.selectedId = nextSelectedId(
						this.items,
						this.tab,
						this.selectedId,
					);
				} catch (err) {
					if (seq !== this.refreshSeq) return;
					this.showToast(
						t('outbox.toast.error', {
							message: err instanceof Error ? err.message : String(err),
						}),
					);
				}
			},
			async refreshDecisionsCount() {
				try {
					this.decisionsCount = await invoke<number>('decisions_open_count');
				} catch {
					this.decisionsCount = 0;
				}
			},
			async openWindowTarget(target: 'manager' | 'decisions') {
				try {
					await invoke('hotkey_open', { target });
				} catch {
					// Ignore if target window unavailable
				}
			},
			persistPlace() {
				writePlace(OUTBOX_PLACE_KEY, { tab: this.tab, id: this.selectedId });
			},
			switchTab(nextTab: OutboxState) {
				if (this.isClosing) return;
				this.tab = nextTab;
				this.selectedId = nextSelectedId(this.items, nextTab, null);
			},
			selectItem(id: string) {
				if (this.isClosing) return;
				this.selectedId = id;
			},
			step(direction: 1 | -1) {
				if (this.isClosing) return;
				this.selectedId = stepSelectedId(
					this.items,
					this.tab,
					this.selectedId,
					direction,
				);
			},
			toggleContext(id: string) {
				const next = new Set(this.expandedContexts);
				if (next.has(id)) next.delete(id);
				else next.add(id);
				this.expandedContexts = next;
			},
			toggleExpandAll(id: string) {
				const next = new Set(this.expandedAllContexts);
				if (next.has(id)) next.delete(id);
				else next.add(id);
				this.expandedAllContexts = next;
			},
			enqueueMutation<T>(fn: () => Promise<T>): Promise<T> {
				const run = this.mutationQueue.then(fn, fn);
				this.mutationQueue = run.then(
					() => undefined,
					() => undefined,
				);
				return run;
			},
			cancelDraftSaveTimer() {
				if (this.draftSaveTimer) {
					clearTimeout(this.draftSaveTimer);
					this.draftSaveTimer = null;
				}
			},
			onDraftInput() {
				if (!this.current || this.current.state !== 'pending') return;
				const item = this.current;
				const text = this.draftBuffer;
				const rev = (this.draftRevById[item.id] ?? 0) + 1;
				this.draftRevById = {
					...this.draftRevById,
					[item.id]: rev,
				};
				this.dirtyById = {
					...this.dirtyById,
					[item.id]: text,
				};
				this.cancelDraftSaveTimer();
				this.draftSaveTimer = setTimeout(() => {
					this.draftSaveTimer = null;
					if ((this.draftRevById[item.id] ?? 0) !== rev) return;
					void this.persistDraft(item, text);
				}, 400);
			},
			clearDirty(id: string, expectedRev?: number) {
				if (
					expectedRev !== undefined &&
					(this.draftRevById[id] ?? 0) !== expectedRev
				) {
					return;
				}
				if (this.dirtyById[id] === undefined) return;
				const next = { ...this.dirtyById };
				delete next[id];
				this.dirtyById = next;
			},
			async selectVariant(index: number) {
				const item = this.current;
				if (
					!item ||
					item.state !== 'pending' ||
					this.actionBusy ||
					this.isClosing
				) {
					return;
				}
				const variant = item.variants[index];
				if (!variant) return;
				this.cancelDraftSaveTimer();
				const prevDraft = this.draftBuffer;
				const prevDirty = this.dirtyById[item.id];
				const rev = (this.draftRevById[item.id] ?? 0) + 1;
				this.draftRevById = { ...this.draftRevById, [item.id]: rev };
				this.draftBuffer = variant.text;
				this.dirtyById = { ...this.dirtyById, [item.id]: variant.text };
				this.actionBusy = true;
				try {
					const updated = await this.enqueueMutation(() =>
						outboxUpdateDraft(item.id, variant.text, index),
					);
					this.clearDirty(item.id, rev);
					this.replaceItem(updated);
				} catch (err) {
					if ((this.draftRevById[item.id] ?? 0) === rev) {
						if (prevDirty !== undefined) {
							this.dirtyById = { ...this.dirtyById, [item.id]: prevDirty };
						} else {
							this.clearDirty(item.id, rev);
						}
						if (this.selectedId === item.id) {
							this.draftBuffer = prevDraft;
						}
					}
					void this.refresh();
					this.showToast(
						t('outbox.toast.error', {
							message: err instanceof Error ? err.message : String(err),
						}),
					);
				} finally {
					this.actionBusy = false;
				}
			},
			async persistDraft(targetItem?: OutboxItem, targetText?: string) {
				this.cancelDraftSaveTimer();
				const item = targetItem ?? this.current;
				if (!item || item.state !== 'pending') return;
				const text = targetText ?? this.draftBuffer;
				const rev = this.draftRevById[item.id] ?? 0;
				if (text === item.draftText) {
					this.clearDirty(item.id, rev);
					return;
				}
				const updated = await this.enqueueMutation(() =>
					outboxUpdateDraft(item.id, text, item.activeVariantIndex),
				);
				this.clearDirty(item.id, rev);
				this.replaceItem(updated);
			},
			async flushAllDirtyDrafts() {
				await this.persistDraft();
				for (const [id, text] of Object.entries(this.dirtyById)) {
					const item = this.items.find((i) => i.id === id);
					if (!item || item.state !== 'pending') {
						throw new Error(`Unsaved draft conflict on ${id}`);
					}
					await this.persistDraft(item, text);
				}
			},
			replaceItem(updated: OutboxItem) {
				this.items = this.items.map((i) => (i.id === updated.id ? updated : i));
			},
			async handleCopyAndOpen() {
				const item = this.current;
				if (!item || this.actionBusy || this.isClosing) return;
				const rawText = this.draftBuffer;
				const text = rawText.trim();
				if (!text) return;
				const appName = this.channelName(item.channel);
				this.actionBusy = true;
				try {
					await this.persistDraft(item, rawText);
					const res = await copyAndOpenOutboxDraft(text, item.deepLink);
					if (!res.copied) {
						this.showToast(t('outbox.toast.clipboardFailed'));
						return;
					}
					if (res.unsafeLink) {
						this.showToast(t('outbox.toast.unsafeLink'));
						return;
					}
					this.showToast(
						res.opened
							? t('outbox.toast.copiedAndOpened', { app: appName })
							: t('outbox.toast.copiedOnly'),
					);
				} catch (err) {
					this.showToast(
						t('outbox.toast.error', {
							message: err instanceof Error ? err.message : String(err),
						}),
					);
				} finally {
					this.actionBusy = false;
				}
			},
			async handleMarkDone() {
				const item = this.current;
				if (!item || this.actionBusy || this.isClosing) return;
				const rawText = this.draftBuffer;
				const rev = this.draftRevById[item.id] ?? 0;
				this.actionBusy = true;
				try {
					await this.persistDraft(item, rawText);
					const updated = await this.enqueueMutation(() =>
						outboxMarkDone(item.id),
					);
					this.clearDirty(item.id, rev);
					this.replaceItem(updated);
					this.selectedId = nextSelectedId(this.items, this.tab, null);
					this.showToast(t('outbox.toast.markedDone'));
				} finally {
					this.actionBusy = false;
				}
			},
			async handleSnooze(preset: '2h' | 'tomorrow10') {
				const item = this.current;
				if (!item || this.actionBusy || this.isClosing) return;
				this.snoozeMenuOpen = false;
				const rawText = this.draftBuffer;
				const rev = this.draftRevById[item.id] ?? 0;
				const until = computeSnoozeUntil(preset);
				this.actionBusy = true;
				try {
					await this.persistDraft(item, rawText);
					const updated = await this.enqueueMutation(() =>
						outboxSnooze(item.id, until),
					);
					this.clearDirty(item.id, rev);
					this.replaceItem(updated);
					this.selectedId = nextSelectedId(this.items, this.tab, null);
					this.showToast(
						t('outbox.toast.snoozed', { time: this.formatClock(until) }),
					);
				} finally {
					this.actionBusy = false;
				}
			},
			async handleRestore() {
				const item = this.current;
				if (!item || this.actionBusy || this.isClosing) return;
				this.actionBusy = true;
				try {
					const updated = await outboxRestore(item.id);
					this.replaceItem(updated);
					this.selectedId = nextSelectedId(this.items, this.tab, null);
					this.showToast(t('outbox.toast.restored'));
				} finally {
					this.actionBusy = false;
				}
			},
			async handleDelete() {
				const item = this.current;
				if (!item || this.actionBusy || this.isClosing) return;
				const id = item.id;
				this.actionBusy = true;
				try {
					const removed = await outboxDelete(id);
					if (removed) {
						this.clearDirty(id);
						this.items = this.items.filter((i) => i.id !== id);
						this.selectedId = nextSelectedId(this.items, this.tab, null);
					}
				} catch (err) {
					void this.refresh();
					this.showToast(
						t('outbox.toast.error', {
							message: err instanceof Error ? err.message : String(err),
						}),
					);
				} finally {
					this.actionBusy = false;
				}
			},
			onWindowClick() {
				this.snoozeMenuOpen = false;
			},
			async popOut() {
				if (this.popping) return;
				this.popping = true;
				try {
					await invoke('screen_pop_out', { screen: 'outbox' });
				} catch (error) {
					console.error('Could not pop out outbox', error);
				} finally {
					this.popping = false;
				}
			},
			onKeydown(e: KeyboardEvent) {
				if (this.isClosing || this.isDeactivated || e.defaultPrevented) return;
				if (this.embedded) {
					const target = e.target as HTMLElement | null;
					if (
						target &&
						target !== document.body &&
						target !== document.documentElement &&
						!target.closest('.ob-shell')
					) {
						return;
					}
				}
				if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
					if (this.current?.state === 'pending') {
						e.preventDefault();
						void this.handleCopyAndOpen();
					}
					return;
				}
				if (isEditableElement(e.target)) return;
				if (e.metaKey || e.ctrlKey || e.altKey) return;
				const key = e.key.toLowerCase();
				if (key === 'f') {
					e.preventDefault();
					this.focusMode = !this.focusMode;
				} else if (key === 'j') {
					e.preventDefault();
					this.step(1);
				} else if (key === 'k') {
					e.preventDefault();
					this.step(-1);
				} else if (key === 's' && this.current?.state === 'pending') {
					e.preventDefault();
					void this.handleSnooze('2h');
				}
			},
		},
	});
</script>

<style src="../outbox.css"></style>
