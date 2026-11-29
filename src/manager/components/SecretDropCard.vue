<template>
	<div class="secret-drop" :data-card="message.id">
		<div class="secret-drop-heading"><Icon name="lock" />{{ title }}</div>
		<p>{{ $t('manager.secretDrop.description') }}</p>
		<p class="secret-drop-expiry">
			{{ $t('manager.secretDrop.expires', { time: expiry }) }}
		</p>
		<button
			v-if="pendingReveal"
			type="button"
			class="sp-btn primary"
			:disabled="busy"
			@click="unlockPending"
		>
			{{ $t('manager.secretDrop.unlockPending') }}
		</button>
		<p v-else-if="status === 'opened'" role="status">
			{{ $t('manager.secretDrop.opened') }}
		</p>
		<p v-else-if="status === 'expired'" role="status">
			{{ $t('manager.secretDrop.expired') }}
		</p>
		<p v-else-if="status === 'uncertain'" role="alert">
			{{ $t('manager.secretDrop.uncertain') }}
		</p>
		<p v-else-if="status === 'save_failed'" role="alert">
			{{ $t('manager.secretDrop.saveExpired') }}
		</p>
		<template v-else-if="status === 'save_pending'">
			<p role="alert">{{ $t('manager.secretDrop.savePending') }}</p>
			<button
				type="button"
				class="sp-btn primary"
				:disabled="busy"
				@click="retrySave"
			>
				{{ $t('manager.secretDrop.retrySave') }}
			</button>
		</template>
		<template v-else-if="status === 'preparing'">
			<p role="status">{{ $t('manager.secretDrop.preparing') }}</p>
			<button
				type="button"
				class="sp-btn"
				:disabled="checking"
				@click="refresh"
			>
				{{ $t('manager.secretDrop.check') }}
			</button>
		</template>
		<button
			v-else
			type="button"
			class="sp-btn primary"
			:disabled="busy"
			@click="confirming = true"
		>
			{{ $t('manager.secretDrop.open') }}
		</button>
		<p v-if="error" role="alert">{{ error }}</p>
	</div>
	<div
		v-if="confirming || revealed"
		class="secret-drop-backdrop"
		@click.self="close"
	>
		<section
			class="secret-drop-modal"
			role="dialog"
			aria-modal="true"
			:aria-label="title"
			@keydown.esc="close"
		>
			<h2>{{ title }}</h2>
			<template v-if="revealed?.kind === 'text'">
				<p>{{ $t('manager.secretDrop.oneTimeNotice') }}</p>
				<pre class="secret-drop-text">{{ revealed.text }}</pre>
				<button type="button" class="sp-btn" @click="copy">
					{{
						copied
							? $t('manager.secretDrop.copied')
							: $t('manager.secretDrop.copy')
					}}
				</button>
				<button type="button" class="sp-btn" @click="close">
					{{ $t('manager.secretDrop.close') }}
				</button>
			</template>
			<template v-else-if="revealed?.kind === 'file'">
				<p>
					{{ $t('manager.secretDrop.saved', { path: revealed.saved_path }) }}
				</p>
				<button type="button" class="sp-btn" @click="close">
					{{ $t('manager.secretDrop.close') }}
				</button>
			</template>
			<template v-else>
				<p>{{ $t('manager.secretDrop.confirm') }}</p>
				<p>{{ $t('manager.secretDrop.oneTimeNotice') }}</p>
				<button
					type="button"
					class="sp-btn primary"
					:disabled="busy"
					@click="reveal"
				>
					{{
						busy
							? $t('manager.secretDrop.opening')
							: $t('manager.secretDrop.confirmOpen')
					}}
				</button>
				<button type="button" class="sp-btn" :disabled="busy" @click="close">
					{{ $t('manager.secretDrop.cancel') }}
				</button>
			</template>
		</section>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import {
		secretDropReauth,
		secretDropRetrySave,
		secretDropReveal,
		secretDropStatus,
		type SecretDropReveal,
		type SecretDropStatus,
	} from '../api';
	import type { ChatMessage } from '../types';
	import Icon from './Icon.vue';
	// A consumed response arriving while hidden or unmounted survives only in this process.
	// Nothing is persisted, and stale plaintext is removed after two minutes.
	const pending = new Map<
		string,
		{ result: SecretDropReveal; timer: ReturnType<typeof setTimeout> }
	>();
	const pendingKey = (message: ChatMessage) =>
		`${message.room.machine}:${message.id}:${message.secret_drop?.cap_sha256 ?? ''}`;
	const remember = (key: string, result: SecretDropReveal) => {
		const old = pending.get(key);
		if (old) clearTimeout(old.timer);
		const timer = setTimeout(() => pending.delete(key), 120_000);
		pending.set(key, { result, timer });
	};
	const forget = (key: string) => {
		const old = pending.get(key);
		if (old) clearTimeout(old.timer);
		pending.delete(key);
	};

	export default defineComponent({
		name: 'ManagerSecretDropCard',
		components: { Icon },
		props: {
			message: { type: Object as PropType<ChatMessage>, required: true },
		},
		data() {
			return {
				status: 'preparing' as SecretDropStatus,
				checking: false,
				busy: false,
				confirming: false,
				revealed: null as SecretDropReveal | null,
				pendingReveal: false,
				copied: false,
				error: '',
				generation: 0,
			};
		},
		computed: {
			title(): string {
				return this.$t(
					this.message.secret_drop?.content_kind === 'file'
						? 'manager.secretDrop.file'
						: 'manager.secretDrop.text',
				);
			},
			expiry(): string {
				const ms = this.message.secret_drop?.expires_at_ms ?? 0;
				return Number.isFinite(ms) ? new Date(ms).toLocaleString() : '';
			},
		},
		mounted() {
			this.pendingReveal = pending.has(pendingKey(this.message));
			void this.refresh();
			document.addEventListener('visibilitychange', this.onVisibilityChange);
		},
		beforeUnmount() {
			document.removeEventListener('visibilitychange', this.onVisibilityChange);
			this.generation++;
			this.confirming = false;
			this.revealed = null;
		},
		methods: {
			async retrySave() {
				if (this.busy || document.hidden) return;
				this.busy = true;
				this.error = '';
				const generation = this.generation;
				try {
					const result = await secretDropRetrySave(
						this.message.id,
						this.message.room,
					);
					if (generation !== this.generation || document.hidden) {
						remember(pendingKey(this.message), result);
						this.pendingReveal = true;
					} else {
						this.revealed = result;
					}
					this.status = 'opened';
				} catch (e) {
					if (String(e).includes('FileSaveExpired'))
						this.status = 'save_failed';
					this.error = this.$t(
						String(e).includes('cancelled')
							? 'manager.secretDrop.cancelled'
							: 'manager.secretDrop.saveFailed',
					);
				} finally {
					this.busy = false;
				}
			},
			async unlockPending() {
				if (this.busy || document.hidden) return;
				const key = pendingKey(this.message);
				if (!pending.has(key)) {
					this.pendingReveal = false;
					return;
				}
				this.busy = true;
				this.error = '';
				const generation = this.generation;
				try {
					await secretDropReauth();
					if (document.hidden || generation !== this.generation) return;
					const entry = pending.get(key);
					if (!entry) {
						this.pendingReveal = false;
						return;
					}
					this.revealed = entry.result;
					forget(key);
					this.pendingReveal = false;
				} catch {
					this.error = this.$t('manager.secretDrop.authFailed');
				} finally {
					this.busy = false;
				}
			},
			async refresh() {
				if (this.checking || this.busy) return;
				this.checking = true;
				try {
					this.status = await secretDropStatus(
						this.message.id,
						this.message.room,
					);
				} catch {
					this.status = 'preparing';
				} finally {
					this.checking = false;
				}
			},
			async reveal() {
				if (this.busy || !this.confirming) return;
				this.busy = true;
				this.error = '';
				const generation = this.generation;
				try {
					const result = await secretDropReveal(
						this.message.id,
						this.message.room,
					);
					if (generation !== this.generation || document.hidden) {
						remember(pendingKey(this.message), result);
						this.pendingReveal = true;
						this.status = 'opened';
						return;
					}
					this.revealed = result;
					this.confirming = false;
					this.status = 'opened';
				} catch (e) {
					const code = String(e);
					if (code.includes('ReadUncertain')) this.status = 'uncertain';
					else if (code.includes('FileSavePending'))
						this.status = 'save_pending';
					else if (code.includes('ConsumedOrExpired')) this.status = 'expired';
					this.error = code.includes('FileSavePending')
						? ''
						: this.$t(
								code.includes('cancelled')
									? 'manager.secretDrop.cancelled'
									: 'manager.secretDrop.failed',
							);
					this.confirming = false;
				} finally {
					this.busy = false;
				}
			},
			async copy() {
				if (this.revealed?.kind !== 'text') return;
				try {
					await navigator.clipboard.writeText(this.revealed.text);
					this.copied = true;
				} catch {
					this.error = this.$t('manager.secretDrop.copyFailed');
				}
			},
			close() {
				if (this.busy) return;
				forget(pendingKey(this.message));
				this.pendingReveal = false;
				this.confirming = false;
				this.revealed = null;
				this.copied = false;
			},
			onVisibilityChange() {
				if (document.hidden) {
					this.generation++;
					this.confirming = false;
					if (this.revealed) {
						remember(pendingKey(this.message), this.revealed);
						this.pendingReveal = true;
					}
					this.revealed = null;
					this.copied = false;
				}
			},
		},
	});
</script>

<style scoped>
	.secret-drop {
		display: grid;
		gap: 6px;
		padding: 12px;
		border: 1px solid var(--border, #555);
		border-radius: 10px;
	}
	.secret-drop-heading {
		display: flex;
		align-items: center;
		gap: 8px;
		font-weight: 700;
	}
	.secret-drop p {
		margin: 0;
	}
	.secret-drop-expiry {
		opacity: 0.7;
		font-size: 0.85em;
	}
	.secret-drop-backdrop {
		position: fixed;
		inset: 0;
		z-index: 1000;
		display: grid;
		place-items: center;
		background: rgb(0 0 0 / 68%);
	}
	.secret-drop-modal {
		width: min(540px, calc(100vw - 32px));
		padding: 22px;
		border-radius: 12px;
		background: #202127;
		color: #fff;
		box-shadow: 0 18px 60px #0009;
	}
	.secret-drop-modal h2 {
		margin: 0 0 12px;
	}
	.secret-drop-modal button {
		margin: 12px 8px 0 0;
	}
	.secret-drop-text {
		max-height: 50vh;
		overflow: auto;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		user-select: text;
	}
</style>
