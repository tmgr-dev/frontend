<template>
	<div
		v-if="open"
		class="trust-overlay"
		data-testid="mini-outbox-backdrop"
		@click.self="$emit('close')"
	>
		<div
			class="trust-dialog wide mob"
			role="dialog"
			aria-modal="true"
			data-testid="mini-outbox-dialog"
		>
			<div class="mob-head">
				<b class="mob-title">📤 {{ $t('outbox.mini.title') }}</b>
				<span class="mob-badge">{{ $t('outbox.mini.fromManager') }}</span>
				<span class="mob-spacer"></span>
				<button
					type="button"
					class="mob-close"
					data-testid="mini-outbox-close"
					aria-label="Close"
					@click="$emit('close')"
				>
					✕
				</button>
			</div>

			<div class="mob-chips" data-testid="mini-outbox-channels">
				<button
					v-for="ch in channels"
					:key="ch.id"
					type="button"
					class="mob-chip"
					:class="{ on: channel === ch.id }"
					:data-testid="`mini-outbox-ch-${ch.id}`"
					@click="channel = ch.id"
				>
					{{ ch.label }}
				</button>
			</div>

			<div class="mob-row">
				<label class="mob-field">
					<span>{{ $t('outbox.mini.recipient') }}</span>
					<input
						v-model="who"
						type="text"
						data-testid="mini-outbox-who"
						:placeholder="$t('outbox.mini.recipientPlaceholder')"
					/>
				</label>
				<label class="mob-field">
					<span>{{ $t('outbox.mini.where') }}</span>
					<input
						v-model="where"
						type="text"
						data-testid="mini-outbox-where"
						:placeholder="$t('outbox.mini.wherePlaceholder')"
					/>
				</label>
			</div>

			<label class="mob-field">
				<span>{{ $t('outbox.mini.deepLink') }}</span>
				<input
					v-model="deepLink"
					type="text"
					data-testid="mini-outbox-deeplink"
					:placeholder="$t('outbox.mini.deepLinkPlaceholder')"
				/>
			</label>

			<div
				v-if="variants.length > 1"
				class="mob-chips"
				data-testid="mini-outbox-variants"
			>
				<button
					v-for="(v, idx) in variants"
					:key="idx"
					type="button"
					class="mob-chip"
					:class="{ on: idx === activeVariantIndex }"
					@click="pickVariant(idx)"
				>
					{{ v.label }}
				</button>
			</div>

			<label class="mob-field">
				<span>{{ $t('outbox.mini.draft') }}</span>
				<textarea
					v-model="draftText"
					rows="4"
					data-testid="mini-outbox-draft"
				></textarea>
			</label>

			<p v-if="errorMsg" class="mob-error" role="alert">
				{{ errorMsg }}
			</p>

			<div class="trust-actions">
				<button
					type="button"
					class="btn"
					data-testid="mini-outbox-queue-btn"
					:disabled="busy || !canSubmit"
					@click="queueItem"
				>
					{{ $t('outbox.mini.queue') }}
				</button>
				<button
					type="button"
					class="btn primary"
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

<style scoped>
	.mob-head {
		display: flex;
		align-items: center;
		gap: 8px;
		margin-bottom: 12px;
	}
	.mob-title {
		font-size: 14px;
		font-weight: 700;
	}
	.mob-badge {
		padding: 2px 8px;
		border-radius: 999px;
		background: var(--sunken);
		color: var(--muted);
		font-size: 11px;
	}
	.mob-spacer {
		flex: 1;
	}
	.mob-close {
		width: 28px;
		height: 28px;
		border-radius: var(--r-sm);
		border: 1px solid var(--line);
		background: transparent;
		color: var(--muted);
	}
	.mob-close:hover {
		background: var(--hover);
		color: var(--ink);
	}
	.mob-chips {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
		margin-bottom: 12px;
	}
	.mob-chip {
		padding: 4px 10px;
		border-radius: 999px;
		border: 1px solid var(--line);
		background: transparent;
		color: var(--muted);
		font-size: 12px;
		font-weight: 500;
	}
	.mob-chip:hover {
		color: var(--ink);
	}
	.mob-chip.on {
		border-color: var(--brand);
		background: var(--brand-soft);
		color: var(--ink);
	}
	.mob-row {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 8px;
	}
	.mob-field {
		display: flex;
		flex-direction: column;
		gap: 4px;
		margin-bottom: 12px;
		font-size: 12px;
	}
	.mob-field > span {
		color: var(--muted);
	}
	.mob-field input,
	.mob-field textarea {
		width: 100%;
		padding: 6px 10px;
		font-size: 12.5px;
	}
	.mob-field textarea {
		resize: vertical;
		font-size: 13px;
	}
	.mob-field input:focus,
	.mob-field textarea:focus {
		outline: 2px solid var(--ring);
		outline-offset: 1px;
	}
	.mob-error {
		margin: 0 0 8px;
		color: var(--fix-fg);
		font-size: 12px;
	}
	.mob .trust-actions {
		flex-wrap: wrap;
	}
	.mob .trust-actions .btn.primary {
		color: #fff;
	}
	@media (max-width: 520px) {
		.mob-row {
			grid-template-columns: 1fr;
		}
	}
</style>
