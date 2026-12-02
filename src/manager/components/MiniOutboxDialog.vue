<template>
	<div
		v-if="open"
		class="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
		data-testid="mini-outbox-backdrop"
		@click.self="$emit('close')"
	>
		<div
			class="w-full max-w-lg rounded-xl border border-line bg-surface p-4 text-ink shadow-xl dark:border-line-strong"
			role="dialog"
			aria-modal="true"
			data-testid="mini-outbox-dialog"
		>
			<div class="mb-3 flex items-center gap-2">
				<b class="text-sm font-semibold">📤 {{ $t('outbox.mini.title') }}</b>
				<span
					class="rounded-full bg-surface-sunken px-2 py-0.5 text-[11px] text-ink-muted"
				>
					{{ $t('outbox.mini.fromManager') }}
				</span>
				<span class="flex-1"></span>
				<button
					type="button"
					class="h-7 w-7 rounded-md border border-line text-ink-muted hover:bg-surface-sunken"
					data-testid="mini-outbox-close"
					aria-label="Close"
					@click="$emit('close')"
				>
					✕
				</button>
			</div>

			<div
				class="mb-3 flex flex-wrap gap-1.5"
				data-testid="mini-outbox-channels"
			>
				<button
					v-for="ch in channels"
					:key="ch.id"
					type="button"
					class="rounded-full border px-2.5 py-1 text-xs font-medium transition-colors"
					:class="
						channel === ch.id
							? 'border-sky-500 bg-sky-500/15 text-sky-700 dark:text-sky-300'
							: 'border-line text-ink-muted hover:text-ink'
					"
					:data-testid="`mini-outbox-ch-${ch.id}`"
					@click="channel = ch.id"
				>
					{{ ch.label }}
				</button>
			</div>

			<div class="mb-3 grid grid-cols-1 gap-2 sm:grid-cols-2">
				<label class="flex flex-col gap-1 text-xs">
					<span class="text-ink-muted">{{ $t('outbox.mini.recipient') }}</span>
					<input
						v-model="who"
						type="text"
						class="rounded-lg border border-line bg-surface-sunken px-2.5 py-1.5 text-xs text-ink focus:border-sky-500 focus:outline-none"
						data-testid="mini-outbox-who"
						:placeholder="$t('outbox.mini.recipientPlaceholder')"
					/>
				</label>
				<label class="flex flex-col gap-1 text-xs">
					<span class="text-ink-muted">{{ $t('outbox.mini.where') }}</span>
					<input
						v-model="where"
						type="text"
						class="rounded-lg border border-line bg-surface-sunken px-2.5 py-1.5 text-xs text-ink focus:border-sky-500 focus:outline-none"
						data-testid="mini-outbox-where"
						:placeholder="$t('outbox.mini.wherePlaceholder')"
					/>
				</label>
			</div>

			<label class="mb-3 flex flex-col gap-1 text-xs">
				<span class="text-ink-muted">{{ $t('outbox.mini.deepLink') }}</span>
				<input
					v-model="deepLink"
					type="text"
					class="rounded-lg border border-line bg-surface-sunken px-2.5 py-1.5 text-xs text-ink focus:border-sky-500 focus:outline-none"
					data-testid="mini-outbox-deeplink"
					:placeholder="$t('outbox.mini.deepLinkPlaceholder')"
				/>
			</label>

			<div
				v-if="variants.length > 1"
				class="mb-2 flex flex-wrap gap-1.5"
				data-testid="mini-outbox-variants"
			>
				<button
					v-for="(v, idx) in variants"
					:key="idx"
					type="button"
					class="rounded-full border px-2.5 py-0.5 text-xs"
					:class="
						idx === activeVariantIndex
							? 'border-sky-500 bg-sky-500/15 text-sky-700 dark:text-sky-300'
							: 'border-line text-ink-muted'
					"
					@click="pickVariant(idx)"
				>
					{{ v.label }}
				</button>
			</div>

			<label class="mb-3 flex flex-col gap-1 text-xs">
				<span class="text-ink-muted">{{ $t('outbox.mini.draft') }}</span>
				<textarea
					v-model="draftText"
					rows="4"
					class="w-full rounded-lg border border-line bg-surface-sunken p-2.5 text-sm text-ink focus:border-sky-500 focus:outline-none"
					data-testid="mini-outbox-draft"
				></textarea>
			</label>

			<p
				v-if="errorMsg"
				class="mb-2 text-xs text-red-600 dark:text-red-400"
				role="alert"
			>
				{{ errorMsg }}
			</p>

			<div class="flex flex-wrap items-center justify-end gap-2">
				<button
					type="button"
					class="rounded-lg border border-line px-3 py-1.5 text-xs font-medium text-ink hover:bg-surface-sunken disabled:opacity-50"
					data-testid="mini-outbox-queue-btn"
					:disabled="busy || !canSubmit"
					@click="queueItem"
				>
					{{ $t('outbox.mini.queue') }}
				</button>
				<button
					type="button"
					class="rounded-lg bg-sky-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-sky-700 disabled:opacity-50"
					data-testid="mini-outbox-copy-open-btn"
					:disabled="busy || !draftText.trim()"
					@click="copyAndOpen"
				>
					📋 {{ $t('outbox.mini.copyAndOpen', { app: channelLabel }) }} ↗
				</button>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { t } from '@/i18n';
	import { copyAndOpenOutboxDraft, outboxCreate } from '@/outbox/api';
	import { channelDisplayName, isSafeDeepLink } from '@/outbox/logic';
	import type { OutboxChannel, OutboxVariant } from '@/outbox/types';
	import { defineComponent, type PropType } from 'vue';

	const CHANNELS: { id: OutboxChannel; label: string }[] = [
		{ id: 'telegram', label: 'Telegram' },
		{ id: 'rocketchat', label: 'Rocket.Chat' },
		{ id: 'jira', label: 'Jira' },
		{ id: 'gitlab', label: 'GitLab' },
		{ id: 'slack', label: 'Slack' },
		{ id: 'email', label: 'Email' },
		{ id: 'other', label: 'Other' },
	];

	export default defineComponent({
		name: 'MiniOutboxDialog',
		props: {
			open: { type: Boolean, default: false },
			initialDraft: { type: String, default: '' },
			initialWho: { type: String, default: '' },
			initialWhere: { type: String, default: 'Manager Chat' },
			initialVariants: {
				type: Array as PropType<OutboxVariant[]>,
				default: () => [],
			},
		},
		emits: ['close', 'queued'],
		data() {
			return {
				channels: CHANNELS,
				channel: 'telegram' as OutboxChannel,
				who: '',
				where: 'Manager Chat',
				deepLink: '',
				draftText: '',
				variants: [] as OutboxVariant[],
				activeVariantIndex: 0,
				busy: false,
				errorMsg: '',
			};
		},
		computed: {
			channelLabel(): string {
				return channelDisplayName(this.channel);
			},
			canSubmit(): boolean {
				return Boolean(this.who.trim() && this.draftText.trim());
			},
		},
		watch: {
			open: {
				immediate: true,
				handler(isOpen: boolean) {
					if (!isOpen) return;
					this.who = this.initialWho || '';
					this.where = this.initialWhere || 'Manager Chat';
					this.deepLink = '';
					this.draftText = this.initialDraft;
					this.variants = this.initialVariants.length
						? [...this.initialVariants]
						: [{ label: '1 · Direct', text: this.initialDraft }];
					this.activeVariantIndex = 0;
					this.errorMsg = '';
				},
			},
		},
		methods: {
			pickVariant(idx: number) {
				const v = this.variants[idx];
				if (!v) return;
				this.activeVariantIndex = idx;
				this.draftText = v.text;
			},
			async queueItem() {
				if (!this.canSubmit || this.busy) return;
				if (this.deepLink.trim() && !isSafeDeepLink(this.deepLink)) {
					this.errorMsg = t('outbox.toast.unsafeLink');
					return;
				}
				this.busy = true;
				this.errorMsg = '';
				try {
					const created = await outboxCreate({
						channel: this.channel,
						who: this.who.trim(),
						where: this.where.trim(),
						deepLink: this.deepLink.trim() || undefined,
						variants: this.variants,
						activeVariantIndex: this.activeVariantIndex,
						draftText: this.draftText.trim(),
					});
					this.$emit('queued', created);
					this.$emit('close');
				} catch (err) {
					this.errorMsg = err instanceof Error ? err.message : String(err);
				} finally {
					this.busy = false;
				}
			},
			async copyAndOpen() {
				const text = this.draftText.trim();
				if (!text || this.busy) return;
				const snapChannel = this.channel;
				const snapWho = this.who.trim();
				const snapWhere = this.where.trim();
				const snapDeepLink = this.deepLink.trim() || undefined;
				const snapVariants = [...this.variants];
				const snapVariantIndex = this.activeVariantIndex;
				if (snapDeepLink && !isSafeDeepLink(snapDeepLink)) {
					this.errorMsg = t('outbox.toast.unsafeLink');
					return;
				}
				this.busy = true;
				this.errorMsg = '';
				try {
					const res = await copyAndOpenOutboxDraft(text, snapDeepLink);
					if (!res.copied) {
						this.errorMsg = t('outbox.toast.clipboardFailed');
						return;
					}
					if (snapWho) {
						await outboxCreate({
							channel: snapChannel,
							who: snapWho,
							where: snapWhere,
							deepLink: snapDeepLink,
							variants: snapVariants,
							activeVariantIndex: snapVariantIndex,
							draftText: text,
							state: 'done',
						});
					}
					this.$emit('close');
				} catch (err) {
					this.errorMsg = err instanceof Error ? err.message : String(err);
				} finally {
					this.busy = false;
				}
			},
		},
	});
</script>
