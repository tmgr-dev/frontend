<template>
	<div v-if="visible" class="svpf">
		<h5>{{ $t('manager.systemVoice.power.title') }}</h5>

		<div class="svpf-block">
			<p class="svpf-label">
				{{ $t('manager.systemVoice.power.dictionaryTitle') }}
			</p>
			<p class="hint">{{ $t('manager.systemVoice.power.dictionaryHint') }}</p>
			<div class="svpf-add-row">
				<input
					v-model="newTerm"
					class="svpf-term-input"
					type="text"
					:placeholder="$t('manager.systemVoice.power.dictionaryPlaceholder')"
					@keydown.enter.prevent="addTerm"
				/>
				<button
					type="button"
					class="btn sm svpf-term-add"
					:disabled="!newTerm.trim()"
					@click="addTerm"
				>
					{{ $t('manager.systemVoice.power.add') }}
				</button>
			</div>
			<div
				v-if="systemVoice.settings.dictionaryTerms.length"
				class="svpf-chips"
			>
				<span
					v-for="(term, idx) in systemVoice.settings.dictionaryTerms"
					:key="term"
					class="svpf-chip"
				>
					<span>{{ term }}</span>
					<button
						type="button"
						class="svpf-chip-rm"
						:aria-label="$t('manager.systemVoice.power.remove')"
						@click="removeTerm(idx)"
					>
						×
					</button>
				</span>
			</div>
		</div>

		<div class="svpf-block">
			<p class="svpf-label">
				{{ $t('manager.systemVoice.power.replacementsTitle') }}
			</p>
			<p class="hint">{{ $t('manager.systemVoice.power.replacementsHint') }}</p>
			<div class="svpf-add-row">
				<input
					v-model="newFrom"
					class="svpf-rep-from"
					type="text"
					:placeholder="
						$t('manager.systemVoice.power.replacementFromPlaceholder')
					"
					@keydown.enter.prevent="addReplacement"
				/>
				<span class="svpf-arrow">→</span>
				<input
					v-model="newTo"
					class="svpf-rep-to"
					type="text"
					:placeholder="
						$t('manager.systemVoice.power.replacementToPlaceholder')
					"
					@keydown.enter.prevent="addReplacement"
				/>
				<button
					type="button"
					class="btn sm svpf-rep-add"
					:disabled="!newFrom.trim()"
					@click="addReplacement"
				>
					{{ $t('manager.systemVoice.power.add') }}
				</button>
			</div>
			<table v-if="systemVoice.settings.replacements.length" class="svpf-table">
				<tbody>
					<tr
						v-for="(rule, idx) in systemVoice.settings.replacements"
						:key="`${rule.from}-${idx}`"
						class="svpf-rep-row"
					>
						<td class="svpf-mono">{{ rule.from }}</td>
						<td class="svpf-arrow-cell">→</td>
						<td class="svpf-mono">{{ rule.to }}</td>
						<td class="svpf-act-cell">
							<button
								type="button"
								class="btn sm svpf-rep-rm"
								@click="removeReplacement(idx)"
							>
								{{ $t('manager.systemVoice.power.remove') }}
							</button>
						</td>
					</tr>
				</tbody>
			</table>
		</div>

		<div class="svpf-block">
			<label class="vt-row">
				<input
					class="svpf-auto-modes"
					type="checkbox"
					:checked="systemVoice.settings.autoModesEnabled"
					@change="onFlag('autoModesEnabled', $event)"
				/>
				<span>{{ $t('manager.systemVoice.power.autoModesTitle') }}</span>
			</label>
			<p class="hint">{{ $t('manager.systemVoice.power.autoModesHint') }}</p>
			<div class="svpf-modes-grid">
				<div
					v-for="mode in builtInModes"
					:key="mode"
					class="svpf-mode-card"
					:data-mode="mode"
				>
					<div class="svpf-mode-name">
						{{ $t(`manager.systemVoice.power.modes.${mode}.name`) }}
					</div>
					<div class="svpf-mode-apps">
						{{ $t(`manager.systemVoice.power.modes.${mode}.apps`) }}
					</div>
					<div class="hint svpf-mode-desc">
						{{ $t(`manager.systemVoice.power.modes.${mode}.desc`) }}
					</div>
				</div>
			</div>
		</div>

		<div class="svpf-block">
			<label class="vt-row">
				<input
					class="svpf-selected-rewrite"
					type="checkbox"
					:checked="systemVoice.settings.selectedTextRewriteEnabled"
					@change="onFlag('selectedTextRewriteEnabled', $event)"
				/>
				<span>{{ $t('manager.systemVoice.power.selectedRewriteTitle') }}</span>
			</label>
			<p class="hint">
				{{ $t('manager.systemVoice.power.selectedRewriteHint') }}
			</p>
		</div>

		<p v-if="saveError" class="mgr-error" role="alert">
			{{ $t('manager.systemVoice.saveFailed', { error: saveError }) }}
		</p>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import { isDesktopApp } from '../../utils/desktop';
	import {
		fetchSystemVoiceStatus,
		pushSystemVoiceSettings,
		systemVoice,
		type SystemVoiceSettings,
		type WritingMode,
	} from '../stt/systemVoice';

	type PowerFlagKey = 'autoModesEnabled' | 'selectedTextRewriteEnabled';

	export default defineComponent({
		name: 'SystemVoicePowerFeatures',
		data() {
			return {
				systemVoice,
				supported: false,
				newTerm: '',
				newFrom: '',
				newTo: '',
				saveError: null as string | null,
				builtInModes: ['chat', 'code', 'formal', 'default'] as WritingMode[],
			};
		},
		computed: {
			visible(): boolean {
				return this.supported;
			},
		},
		async mounted() {
			if (!isDesktopApp()) return;
			try {
				const status = await fetchSystemVoiceStatus();
				this.supported = status.supported === true;
			} catch {
				this.supported = false;
			}
		},
		methods: {
			async save(patch: Partial<SystemVoiceSettings>): Promise<void> {
				systemVoice.update(patch);
				this.saveError = null;
				try {
					await pushSystemVoiceSettings();
				} catch (e) {
					this.saveError = String(e);
				}
			},
			onFlag(key: PowerFlagKey, event: Event): void {
				const checked = (event.target as HTMLInputElement).checked;
				void this.save({ [key]: checked } as Partial<SystemVoiceSettings>);
			},
			addTerm(): void {
				const parts = this.newTerm
					.split(/[,\n]/)
					.map((s) => s.trim())
					.filter(Boolean);
				if (!parts.length) return;
				const next = [...this.systemVoice.settings.dictionaryTerms, ...parts];
				this.newTerm = '';
				void this.save({ dictionaryTerms: next });
			},
			removeTerm(index: number): void {
				const next = this.systemVoice.settings.dictionaryTerms.filter(
					(_, i) => i !== index,
				);
				void this.save({ dictionaryTerms: next });
			},
			addReplacement(): void {
				const from = this.newFrom.trim();
				if (!from) return;
				const next = [
					...this.systemVoice.settings.replacements,
					{ from, to: this.newTo },
				];
				this.newFrom = '';
				this.newTo = '';
				void this.save({ replacements: next });
			},
			removeReplacement(index: number): void {
				const next = this.systemVoice.settings.replacements.filter(
					(_, i) => i !== index,
				);
				void this.save({ replacements: next });
			},
		},
	});
</script>

<style scoped>
	.svpf {
		margin-top: 14px;
		padding-top: 12px;
		border-top: 1px solid var(--border, rgba(255, 255, 255, 0.08));
	}
	.svpf-block {
		margin-top: 10px;
	}
	.svpf-label {
		font-weight: 600;
		margin: 6px 0 2px;
	}
	.svpf-add-row {
		display: flex;
		align-items: center;
		gap: 6px;
		margin-top: 6px;
	}
	.svpf-add-row input {
		flex: 1;
		min-width: 0;
	}
	.svpf-arrow {
		opacity: 0.7;
	}
	.svpf-chips {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
		margin-top: 8px;
	}
	.svpf-chip {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		padding: 2px 8px;
		border-radius: 999px;
		background: var(--bg-soft, rgba(255, 255, 255, 0.08));
		font-size: 12px;
	}
	.svpf-chip-rm {
		background: none;
		border: 0;
		color: inherit;
		cursor: pointer;
		padding: 0 2px;
		opacity: 0.75;
	}
	.svpf-table {
		width: 100%;
		margin-top: 8px;
		border-collapse: collapse;
		font-size: 12px;
	}
	.svpf-table td {
		padding: 4px 6px;
		border-bottom: 1px solid var(--border, rgba(255, 255, 255, 0.06));
	}
	.svpf-mono {
		font-family: var(--mono, ui-monospace, monospace);
	}
	.svpf-arrow-cell {
		width: 24px;
		text-align: center;
		opacity: 0.7;
	}
	.svpf-act-cell {
		width: 1%;
		text-align: right;
	}
	.svpf-modes-grid {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 8px;
		margin-top: 6px;
	}
	.svpf-mode-card {
		padding: 8px;
		border-radius: 6px;
		background: var(--bg-soft, rgba(255, 255, 255, 0.04));
		border: 1px solid var(--border, rgba(255, 255, 255, 0.08));
	}
	.svpf-mode-name {
		font-weight: 600;
		font-size: 12px;
	}
	.svpf-mode-apps {
		font-size: 11px;
		opacity: 0.8;
		margin-top: 2px;
	}
	.svpf-mode-desc {
		margin-top: 4px;
		font-size: 11px;
	}
</style>
