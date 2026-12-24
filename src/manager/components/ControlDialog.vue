<template>
	<div class="trust-overlay">
		<div
			ref="dialog"
			class="trust-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby="mgr-control-title"
			aria-describedby="mgr-control-body"
			:aria-busy="busy"
			@keydown="onKey"
		>
			<h2 id="mgr-control-title">
				{{ $t(`manager.control.${mode}Title`, { n: count }) }}
			</h2>
			<p id="mgr-control-body">
				{{ $t(`manager.control.${mode}Body`, { n: count }) }}
			</p>
			<p v-if="mode === 'delete'">
				<b>{{ $t('manager.control.deleteTarget', { title }) }}</b>
			</p>
			<div
				v-if="
					(mode === 'resume' || mode === 'restart') &&
					(showNoSandbox || showBypass)
				"
				class="swb-bypass-warn"
				role="alert"
			>
				<b>{{ $t('manager.control.elevatedTitle') }}</b>
				<p>{{ $t('manager.control.elevatedBody') }}</p>
				<label v-if="showNoSandbox" class="swb-bypass-check">
					<input
						type="checkbox"
						data-control-no-sandbox
						:checked="noSandbox"
						:disabled="busy"
						@change="
							$emit(
								'update:no-sandbox',
								($event.target as HTMLInputElement).checked,
							)
						"
					/>
					<span>{{ $t('manager.control.noSandboxLabel') }}</span>
				</label>
				<label v-if="showBypass" class="swb-bypass-check">
					<input
						type="checkbox"
						data-control-bypass
						:checked="bypass"
						:disabled="busy"
						@change="
							$emit(
								'update:bypass',
								($event.target as HTMLInputElement).checked,
							)
						"
					/>
					<span>{{ $t('manager.control.bypassLabel') }}</span>
				</label>
			</div>
			<p v-if="error" class="mgr-error" role="alert">{{ error }}</p>
			<p v-if="busy && waitHint" class="hint" role="status">
				{{ $t('manager.control.busyHint') }}
			</p>
			<div class="trust-actions">
				<button type="button" class="btn" data-autofocus @click="cancel">
					{{ $t('manager.trust.cancel') }}
				</button>
				<button
					type="button"
					:class="['btn', DANGER_MODES.includes(mode) ? 'danger' : 'primary']"
					:disabled="busy"
					@click="$emit('confirm')"
				>
					{{ busy ? $t('manager.control.working') : $t(CONFIRM_KEYS[mode]) }}
				</button>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { dialogKeydown, focusInitial } from './trust/trustHelpers';

	const CONFIRM_KEYS = {
		force: 'manager.control.confirmForce',
		delete: 'manager.control.confirmDelete',
		clearClosed: 'manager.control.confirmClearClosed',
		resume: 'manager.control.confirmResume',
		restart: 'manager.control.confirmRestart',
		interrupt: 'manager.control.confirmInterrupt',
		stop: 'manager.control.confirmStop',
		fork: 'manager.control.confirmFork',
	} as const;
	const DANGER_MODES: string[] = ['stop', 'force', 'delete', 'clearClosed'];

	export default defineComponent({
		name: 'ManagerControlDialog',
		props: {
			mode: {
				type: String as PropType<keyof typeof CONFIRM_KEYS>,
				required: true,
			},
			title: { type: String, default: '' },
			count: { type: Number, default: 0 },
			showNoSandbox: { type: Boolean, default: false },
			showBypass: { type: Boolean, default: false },
			noSandbox: { type: Boolean, default: false },
			bypass: { type: Boolean, default: false },
			busy: { type: Boolean, default: false },
			error: { type: String, default: '' },
		},
		emits: ['confirm', 'cancel', 'update:no-sandbox', 'update:bypass'],
		data: () => ({
			CONFIRM_KEYS,
			DANGER_MODES,
			waitHint: false,
			opener: null as HTMLElement | null,
		}),
		mounted() {
			this.opener = document.activeElement as HTMLElement | null;
			focusInitial(this.$refs.dialog as HTMLElement);
		},
		beforeUnmount() {
			if (this.opener?.isConnected) this.opener.focus();
		},
		methods: {
			cancel() {
				if (this.busy) this.waitHint = true;
				else this.$emit('cancel');
			},
			onKey(e: KeyboardEvent) {
				dialogKeydown(this.$refs.dialog as HTMLElement, e, this.cancel);
			},
		},
	});
</script>
