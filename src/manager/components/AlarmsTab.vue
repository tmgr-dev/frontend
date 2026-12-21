<template>
	<div class="alarms-tab">
		<div v-if="selectedAlarm" class="alarm-detail" data-testid="alarm-detail">
			<div class="alarm-detail-head">
				<button
					type="button"
					class="alarm-back"
					data-testid="alarm-back"
					@click="selectedId = null"
				>
					← {{ $t('manager.alarms.back') }}
				</button>
				<div class="alarm-detail-actions">
					<button
						type="button"
						class="alarm-open-chat"
						data-testid="alarm-open-chat"
						:disabled="!selectedRoomKey"
						:title="
							selectedRoomKey
								? $t('manager.alarms.openChat')
								: $t('manager.alarms.sessionUnavailable')
						"
						@click="openSession(selectedAlarm)"
					>
						{{ $t('manager.alarms.openChat') }}
					</button>
					<button
						type="button"
						class="alarm-del-btn"
						data-testid="alarm-detail-delete"
						:aria-label="$t('manager.alarms.deleteOne')"
						:title="$t('manager.alarms.deleteOne')"
						@click="onDelete(selectedAlarm.id)"
					>
						<Icon name="trash" />
					</button>
				</div>
			</div>

			<div class="alarm-detail-meta">
				<span :class="['alarm-status', `st-${selectedAlarm.status}`]">
					{{ $t(`manager.alarms.status.${selectedAlarm.status}`) }}
				</span>
				<time class="mono alarm-time">{{
					formatTimestamp(selectedAlarm.created_at_ms)
				}}</time>
				<span v-if="sessionLabel(selectedAlarm)" class="alarm-session-pill">
					{{ sessionLabel(selectedAlarm) }}
				</span>
			</div>

			<div class="alarm-detail-body">
				<h3 class="alarm-detail-title" data-testid="alarm-detail-title">
					{{ selectedAlarm.title || $t('manager.alarms.untitled') }}
				</h3>
				<p class="alarm-detail-desc" data-testid="alarm-detail-description">
					{{ selectedAlarm.description || $t('manager.alarms.noDescription') }}
				</p>
			</div>
		</div>

		<template v-else>
			<div class="alarms-head">
				<span class="alarms-count">
					{{ $t('manager.alarms.count', { count: sortedAlarms.length }) }}
				</span>
				<div class="alarms-head-actions">
					<button
						type="button"
						class="alarms-btn"
						data-testid="alarms-refresh"
						:disabled="loading"
						@click="$emit('refresh')"
					>
						{{ $t('manager.alarms.refresh') }}
					</button>
					<button
						type="button"
						class="alarms-btn danger"
						data-testid="alarms-clear-all"
						:disabled="!sortedAlarms.length"
						@click="confirmClear = true"
					>
						{{ $t('manager.alarms.clearAll') }}
					</button>
				</div>
			</div>

			<div
				v-if="confirmClear"
				class="alarms-confirm"
				role="alertdialog"
				data-testid="alarms-clear-confirm"
			>
				<span>{{ $t('manager.alarms.clearConfirm') }}</span>
				<div class="alarms-confirm-actions">
					<button
						type="button"
						class="alarms-btn"
						data-testid="alarms-clear-cancel"
						@click="confirmClear = false"
					>
						{{ $t('manager.alarms.cancel') }}
					</button>
					<button
						type="button"
						class="alarms-btn danger solid"
						data-testid="alarms-clear-confirm-btn"
						@click="onConfirmClear"
					>
						{{ $t('manager.alarms.clearAll') }}
					</button>
				</div>
			</div>

			<p v-if="error" class="mgr-error" role="alert">{{ error }}</p>

			<div v-if="loading && !sortedAlarms.length" class="empty">
				<b>{{ $t('manager.alarms.loading') }}</b>
			</div>

			<div v-else-if="!sortedAlarms.length && !error" class="empty">
				<b>{{ $t('manager.alarms.emptyTitle') }}</b>
				<small>{{ $t('manager.alarms.emptyHint') }}</small>
			</div>

			<ul v-else class="alarms-list" data-testid="alarms-list">
				<li
					v-for="alarm in sortedAlarms"
					:key="alarm.id"
					class="alarm-row"
					:data-testid="`alarm-row-${alarm.id}`"
					@click="selectedId = alarm.id"
				>
					<div class="alarm-row-top">
						<b class="alarm-row-title">{{
							alarm.title || $t('manager.alarms.untitled')
						}}</b>
						<span :class="['alarm-status', `st-${alarm.status}`]">
							{{ $t(`manager.alarms.status.${alarm.status}`) }}
						</span>
						<button
							type="button"
							class="alarm-del-btn"
							:data-testid="`alarm-delete-${alarm.id}`"
							:aria-label="$t('manager.alarms.deleteOne')"
							:title="$t('manager.alarms.deleteOne')"
							@click.stop="onDelete(alarm.id)"
						>
							<Icon name="trash" />
						</button>
					</div>
					<p v-if="alarm.description" class="alarm-row-preview">
						{{ alarm.description }}
					</p>
					<div class="alarm-row-foot">
						<time class="mono alarm-time">{{
							formatTimestamp(alarm.created_at_ms)
						}}</time>
						<button
							v-if="sessionLabel(alarm)"
							type="button"
							class="alarm-session-chip"
							:data-testid="`alarm-session-${alarm.id}`"
							:disabled="!roomKeyFor(alarm)"
							:title="
								roomKeyFor(alarm)
									? $t('manager.alarms.jumpToSession')
									: $t('manager.alarms.sessionUnavailable')
							"
							@click.stop="openSession(alarm)"
						>
							{{ sessionLabel(alarm) }}
						</button>
					</div>
				</li>
			</ul>
		</template>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import {
		resolveAlarmRoomKey,
		resolveAlarmSessionTitle,
		sortAlarmsNewestFirst,
		type AlarmHistoryEntry,
	} from '../alarmHistory';
	import type { RoomInfo } from '../types';
	import Icon from './Icon.vue';

	export default defineComponent({
		name: 'ManagerAlarmsTab',
		components: { Icon },
		props: {
			alarms: {
				type: Array as PropType<AlarmHistoryEntry[]>,
				default: () => [],
			},
			rooms: {
				type: Array as PropType<RoomInfo[]>,
				default: () => [],
			},
			loading: { type: Boolean, default: false },
			error: { type: String, default: '' },
		},
		emits: ['refresh', 'delete', 'clear-all', 'select'],
		data: () => ({
			selectedId: null as string | null,
			confirmClear: false,
		}),
		computed: {
			sortedAlarms(): AlarmHistoryEntry[] {
				return sortAlarmsNewestFirst(this.alarms);
			},
			selectedAlarm(): AlarmHistoryEntry | null {
				if (!this.selectedId) return null;
				return (
					this.sortedAlarms.find((item) => item.id === this.selectedId) ?? null
				);
			},
			selectedRoomKey(): string | null {
				return this.selectedAlarm
					? resolveAlarmRoomKey(this.selectedAlarm, this.rooms)
					: null;
			},
		},
		watch: {
			alarms() {
				if (
					this.selectedId &&
					!this.alarms.some((item) => item.id === this.selectedId)
				) {
					this.selectedId = null;
				}
				if (!this.alarms.length) {
					this.confirmClear = false;
				}
			},
		},
		methods: {
			formatTimestamp(tsMs: number): string {
				if (!Number.isFinite(tsMs) || tsMs <= 0) return '';
				return new Date(tsMs).toLocaleString(undefined, {
					month: 'short',
					day: 'numeric',
					hour: '2-digit',
					minute: '2-digit',
				});
			},
			roomKeyFor(alarm: AlarmHistoryEntry): string | null {
				return resolveAlarmRoomKey(alarm, this.rooms);
			},
			sessionLabel(alarm: AlarmHistoryEntry): string {
				return resolveAlarmSessionTitle(alarm, this.rooms);
			},
			openSession(alarm: AlarmHistoryEntry) {
				const key = this.roomKeyFor(alarm);
				if (!key) return;
				this.$emit('select', key);
			},
			onDelete(id: string) {
				if (this.selectedId === id) {
					this.selectedId = null;
				}
				this.$emit('delete', id);
			},
			onConfirmClear() {
				this.confirmClear = false;
				this.selectedId = null;
				this.$emit('clear-all');
			},
		},
	});
</script>
