<template>
	<div class="mgr-policy mgr-permit-policy">
		<fieldset :disabled="busy || outdated">
			<legend>{{ $t('manager.permitPolicy.title') }}</legend>
			<label
				v-for="o in options"
				:key="o"
				class="mgr-permit-opt"
				:data-value="o"
			>
				<input
					type="radio"
					name="mgr-permit-policy"
					:value="o"
					:checked="value === o"
					@change="onPick(o, $event)"
					@click="o === value && onPick(o, $event)"
				/>
				<span
					>{{ $t(`manager.permitPolicy.${o}`)
					}}<small>{{ $t(`manager.permitPolicy.${o}Hint`) }}</small></span
				>
			</label>
		</fieldset>
		<p v-if="outdated" class="mgr-followers-line">
			{{ $t('manager.permitPolicy.outdated') }}
		</p>
		<p v-if="warning" class="mgr-followers-line">{{ warning }}</p>
		<p v-if="error" class="mgr-followers-line" role="alert">
			{{ $t('manager.permitPolicy.failed', { message: error }) }}
		</p>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { DesktopPermitPolicy } from '../types';

	export default defineComponent({
		name: 'ManagerPermitPolicy',
		props: {
			value: {
				type: String as PropType<DesktopPermitPolicy>,
				default: 'presence',
			},
			warning: { type: String, default: '' },
			outdated: { type: Boolean, default: false },
			busy: { type: Boolean, default: false },
			error: { type: String, default: '' },
		},
		emits: ['change'],
		data: () => ({
			options: ['none', 'safe', 'presence', 'all'] as DesktopPermitPolicy[],
		}),
		watch: {
			busy(now: boolean) {
				if (!now) this.syncChecked();
			},
		},
		methods: {
			syncChecked() {
				for (const input of this.$el.querySelectorAll(
					'input[type=radio]',
				) as NodeListOf<HTMLInputElement>) {
					input.checked = input.value === this.value;
				}
			},
			confirmAll(): boolean {
				return window.confirm(this.$t('manager.permitPolicy.confirmAll'));
			},
			onPick(next: DesktopPermitPolicy, ev: Event) {
				if (next === this.value) {
					if (next !== 'all') this.$emit('change', next);
					return;
				}
				if (next === 'all' && !this.confirmAll()) {
					(ev.target as HTMLInputElement).checked = false;
					const prev = this.$el.querySelector(
						`input[value="${this.value}"]`,
					) as HTMLInputElement | null;
					if (prev) prev.checked = true;
					return;
				}
				this.$emit('change', next);
			},
		},
	});
</script>
