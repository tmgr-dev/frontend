<template>
	<div
		:class="['idialog', { danger: isDangerous }]"
		role="region"
		:aria-label="$t('manager.interactiveDialog.label')"
		:data-dialog-id="dialog.dialog_id"
	>
		<div class="idialog-head">
			<span class="idialog-badge">
				{{
					isDangerous
						? $t('manager.interactiveDialog.badgeDanger')
						: $t('manager.interactiveDialog.badge')
				}}
			</span>
			<span class="idialog-title">{{ dialog.title }}</span>
		</div>
		<pre v-if="dialog.body" class="idialog-body">{{ dialog.body }}</pre>
		<div v-if="dialog.warning" class="idialog-warn" role="alert">
			{{ dialog.warning }}
		</div>
		<div class="idialog-question">{{ dialog.question }}</div>
		<div v-if="dialog.presence && canResolve" class="idialog-warn">
			{{ $t('manager.interactiveDialog.touchIdHint') }}
		</div>
		<div v-else-if="isDangerous && canResolve" class="idialog-warn">
			{{
				local
					? $t('manager.interactiveDialog.dangerHintLocal')
					: $t('manager.interactiveDialog.dangerHint')
			}}
			<button
				v-if="local"
				type="button"
				class="btn sm idialog-settings"
				@click="$emit('open-settings')"
			>
				{{ $t('manager.interactiveDialog.openSettings') }}
			</button>
		</div>
		<div v-if="!canResolve" class="idialog-readonly">
			{{ $t('manager.interactiveDialog.readOnly') }}
		</div>
		<div v-else class="idialog-actions">
			<button
				v-for="opt in dialog.options"
				:key="opt.index"
				type="button"
				:class="[
					'btn',
					'sm',
					'idialog-opt',
					{
						pri: opt.selected && !isDangerous,
						'idialog-opt-danger': opt.selected && isDangerous,
					},
				]"
				:disabled="busy"
				@click="$emit('choose', opt.index)"
			>
				<span class="idialog-key">{{ opt.key }}.</span>
				<span>{{ opt.label }}</span>
			</button>
			<button
				v-if="dialog.cancelable"
				type="button"
				class="btn sm idialog-cancel"
				:disabled="busy"
				@click="$emit('cancel')"
			>
				{{ $t('manager.interactiveDialog.cancel') }}
			</button>
			<span v-if="busy" class="idialog-busy">
				{{ $t('manager.interactiveDialog.resolving') }}
			</span>
		</div>
		<div v-if="error" class="idialog-err" role="alert">{{ error }}</div>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import type { InteractiveDialog } from '../types';

	export default defineComponent({
		name: 'InteractiveDialogCard',
		props: {
			dialog: {
				type: Object as PropType<InteractiveDialog>,
				required: true,
			},
			canResolve: { type: Boolean, default: true },
			local: { type: Boolean, default: true },
			busy: { type: Boolean, default: false },
			error: { type: String, default: '' },
		},
		emits: ['choose', 'cancel', 'open-settings'],
		computed: {
			isDangerous(): boolean {
				return this.dialog.dangerous === true || !!this.dialog.warning;
			},
		},
	});
</script>
