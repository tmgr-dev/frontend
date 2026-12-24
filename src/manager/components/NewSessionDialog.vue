<template>
	<div class="trust-overlay">
		<form
			ref="dialog"
			class="trust-dialog wide nsf"
			role="dialog"
			aria-modal="true"
			aria-labelledby="mgr-new-title"
			@keydown="onKey"
			@submit.prevent="onSubmit"
		>
			<h2 id="mgr-new-title">{{ $t('manager.newSession.title') }}</h2>
			<div id="mgr-new-machine" class="lbl">
				{{ $t('manager.newSession.machine') }}
			</div>
			<div class="seg" role="radiogroup" aria-labelledby="mgr-new-machine">
				<button
					v-for="m in options"
					:key="m.id"
					type="button"
					role="radio"
					:aria-checked="form.machine === m.id"
					:class="['mchip', { on: form.machine === m.id }]"
					@click="pickMachine(m.id)"
				>
					{{ m.label
					}}<template v-if="m.linked">
						&middot; {{ $t('manager.newSession.linked') }}</template
					>
				</button>
			</div>
			<p v-if="isRemote" class="mgr-hint">
				{{ $t('manager.newSession.remoteApprovalNote') }}
			</p>
			<section
				v-if="unpaired"
				class="pair-box"
				aria-labelledby="mgr-pair-title"
			>
				<h3 id="mgr-pair-title">
					{{
						$t('manager.newSession.pair.title', { label: activeMachineLabel })
					}}
				</h3>
				<p class="mgr-hint">
					{{ $t('manager.newSession.pair.intro') }}
				</p>
				<div class="lbl">
					{{
						$t('manager.newSession.pair.stepRun', { label: activeMachineLabel })
					}}
				</div>
				<template v-if="lineState === 'ready'">
					<pre class="pair-code">{{ addCommand }}</pre>
					<button type="button" class="btn" @click="copy('add', addCommand)">
						{{
							copied === 'add'
								? $t('manager.newSession.pair.copied')
								: $t('manager.newSession.pair.copy')
						}}
					</button>
				</template>
				<p v-else-if="lineState === 'failed'" class="mgr-error pair-msg">
					{{ $t('manager.newSession.pair.lineFailed') }}
				</p>
				<p v-else class="mgr-hint">
					{{ $t('manager.newSession.pair.lineLoading') }}
				</p>
				<label class="lbl" for="mgr-pair-line">{{
					$t('manager.newSession.pair.stepPaste', { label: activeMachineLabel })
				}}</label>
				<input
					id="mgr-pair-line"
					v-model="pairLine"
					class="fld"
					type="text"
					autocomplete="off"
					spellcheck="false"
					placeholder='{"id":"mx_...","device_id":"...","fp":"..."}'
					@keydown.enter.prevent="onPair"
				/>
				<div class="pair-row">
					<input
						v-model="pairName"
						class="fld"
						type="text"
						maxlength="64"
						:aria-label="$t('manager.newSession.pair.labelField')"
						@keydown.enter.prevent="onPair"
					/>
					<button
						type="button"
						class="btn primary"
						:disabled="pairBusy || !pairLine.trim() || !pairName.trim()"
						@click="onPair"
					>
						{{ $t('manager.newSession.pair.pair') }}
					</button>
				</div>
				<p v-if="pairError" class="mgr-error pair-msg" role="alert">
					{{ pairError }}
				</p>
			</section>
			<p v-else-if="relayDown" class="mgr-hint pair-relay">
				{{ $t('manager.newSession.pair.relayDown') }}
			</p>
			<button
				v-if="blocked"
				type="button"
				class="btn pair-recheck"
				@click="$emit('recheck')"
			>
				{{ $t('manager.newSession.pair.recheck') }}
			</button>
			<section v-if="showPolicy" class="pair-box">
				<div class="lbl">
					{{
						$t('manager.newSession.pair.stepPolicy', {
							label: activeMachineLabel,
						})
					}}
				</div>
				<pre class="pair-code">{{ policySnippet }}</pre>
				<button
					type="button"
					class="btn"
					@click="copy('policy', policySnippet)"
				>
					{{
						copied === 'policy'
							? $t('manager.newSession.pair.copied')
							: $t('manager.newSession.pair.copy')
					}}
				</button>
				<p class="mgr-hint">{{ $t('manager.newSession.pair.policyNote') }}</p>
			</section>
			<div id="mgr-new-agent" class="lbl">
				{{ $t('manager.newSession.agent') }}
			</div>
			<div class="mods" role="radiogroup" aria-labelledby="mgr-new-agent">
				<button
					v-for="p in visibleProfiles"
					:key="p.id"
					type="button"
					role="radio"
					:aria-checked="activeAgent === p.id"
					:class="['mchip', { on: activeAgent === p.id }]"
					@click="pickAgent(p.id)"
				>
					{{ p.label }}
				</button>
			</div>
			<template v-if="modelChoices.length > 0">
				<label class="lbl" for="mgr-new-model">{{
					$t('manager.newSession.model')
				}}</label>
				<select
					id="mgr-new-model"
					class="fld"
					:value="form.model || ''"
					@change="set('model', ($event.target as HTMLSelectElement).value)"
				>
					<option value="">
						{{ $t('manager.newSession.modelDefault') }}
					</option>
					<option v-for="mc in modelChoices" :key="mc.value" :value="mc.value">
						{{ mc.label }}
					</option>
				</select>
			</template>
			<div class="lbl">{{ $t('manager.newSession.options') }}</div>
			<div class="safe">
				<button
					type="button"
					role="switch"
					:disabled="!cardsEligible"
					:aria-checked="cardsEligible && !!form.permissionCards"
					:class="['safe-row', { on: cardsEligible && !!form.permissionCards }]"
					@click="toggleCards"
				>
					<span class="tgl" aria-hidden="true"></span>
					<span class="safe-txt"
						><b>{{ $t('manager.newSession.permissionCards') }}</b
						><span>{{ cardsHint }}</span></span
					>
				</button>
				<button
					type="button"
					role="switch"
					:aria-checked="!!form.checkpoints"
					:class="['safe-row', { on: !!form.checkpoints }]"
					@click="set('checkpoints', !form.checkpoints)"
				>
					<span class="tgl" aria-hidden="true"></span>
					<span class="safe-txt"
						><b>{{ $t('manager.newSession.checkpoints') }}</b
						><span>{{ $t('manager.newSession.checkpointsHint') }}</span></span
					>
				</button>
			</div>
			<div class="lbl">{{ $t('manager.newSession.safety') }}</div>
			<div class="safe">
				<button
					type="button"
					role="switch"
					:disabled="!switchesEnabled"
					:aria-checked="switchesEnabled && !!form.noSandbox"
					:class="['safe-row', { on: switchesEnabled && !!form.noSandbox }]"
					@click="switchesEnabled && toggleSafety('noSandbox')"
				>
					<span class="tgl" aria-hidden="true"></span>
					<span class="safe-txt"
						><b>{{ $t('manager.newSession.noSandbox') }}</b
						><span>{{
							switchesEnabled
								? $t('manager.newSession.noSandboxHint')
								: $t('manager.newSession.localNeedsAll')
						}}</span></span
					>
				</button>
				<button
					type="button"
					role="switch"
					:disabled="!switchesEnabled || !canBypass"
					:aria-checked="switchesEnabled && canBypass && !!form.bypass"
					:class="[
						'safe-row',
						{ on: switchesEnabled && canBypass && !!form.bypass },
					]"
					@click="switchesEnabled && canBypass && toggleSafety('bypass')"
				>
					<span class="tgl" aria-hidden="true"></span>
					<span class="safe-txt"
						><b>{{ $t('manager.newSession.bypass') }}</b
						><span>{{
							!switchesEnabled
								? $t('manager.newSession.localNeedsAll')
								: canBypass
									? $t('manager.newSession.bypassHint')
									: $t('manager.newSession.bypassUnsupported')
						}}</span></span
					>
				</button>
			</div>
			<button
				v-if="!switchesEnabled"
				type="button"
				class="btn pair-recheck"
				@click="copy('run', runCommand)"
			>
				{{
					copied === 'run'
						? $t('manager.newSession.commandCopied')
						: $t('manager.newSession.copyCommand')
				}}
			</button>
			<label v-if="needsConfirm" class="safe-row" style="margin-top: 6px">
				<input
					type="checkbox"
					:checked="confirmed"
					@change="confirmed = ($event.target as HTMLInputElement).checked"
				/>
				<span class="safe-txt"
					><b>{{ $t('manager.newSession.confirmPrivileged') }}</b></span
				>
			</label>
			<div class="lbl fp-lbl-row">
				<label for="mgr-new-folder">{{
					$t('manager.newSession.folder')
				}}</label>
				<span class="fp-kbd-hint">{{
					$t('manager.folderPicker.kbdHint')
				}}</span>
			</div>
			<FolderPicker
				:machine="form.machine"
				:machine-label="activeMachineLabel"
				:is-remote="isRemote"
				:supports-folders="activeMachineSupportsFolders"
				:model-value="form.folder"
				@update:model-value="set('folder', $event)"
			/>
			<div class="two">
				<div>
					<label class="lbl" for="mgr-new-task">{{
						$t('manager.newSession.task')
					}}</label>
					<input
						id="mgr-new-task"
						class="fld"
						type="text"
						:value="form.task"
						placeholder="TM-1048"
						@input="set('task', ($event.target as HTMLInputElement).value)"
					/>
				</div>
				<div>
					<label class="lbl" for="mgr-new-name">{{
						$t('manager.newSession.name')
					}}</label>
					<input
						id="mgr-new-name"
						class="fld"
						type="text"
						:value="form.name"
						@input="set('name', ($event.target as HTMLInputElement).value)"
					/>
				</div>
			</div>
			<div class="lbl">{{ $t('manager.newSession.template') }}</div>
			<div class="mods">
				<button
					v-for="t in templates"
					:key="t.id"
					type="button"
					:class="['mchip', { on: selectedTemplate === t.id }]"
					:aria-pressed="selectedTemplate === t.id"
					@click="pick(t.id)"
				>
					{{ $t(`manager.newSession.templates.${t.id}`) }}
				</button>
			</div>
			<label class="lbl" for="mgr-new-prompt">{{
				$t('manager.newSession.prompt')
			}}</label>
			<textarea
				id="mgr-new-prompt"
				class="fld ta"
				rows="3"
				:value="form.prompt"
				:placeholder="$t('manager.newSession.promptPlaceholder')"
				@input="set('prompt', ($event.target as HTMLTextAreaElement).value)"
			></textarea>
			<p v-if="error" class="mgr-error" role="alert">{{ error }}</p>
			<div class="trust-actions">
				<button type="button" class="btn" @click="$emit('cancel')">
					{{ $t('manager.trust.cancel') }}
				</button>
				<button
					type="submit"
					class="btn primary"
					:disabled="
						busy ||
						blocked ||
						!form.machine ||
						!form.folder.trim() ||
						(needsConfirm && !confirmed)
					"
				>
					{{ $t('manager.newSession.start') }}
				</button>
			</div>
		</form>
	</div>
</template>

<script lang="ts">
	import { defineComponent, type PropType } from 'vue';
	import { managerAgentModels } from '../api';
	import {
		DEFAULT_SPAWN_PROFILES,
		SESSION_TEMPLATES,
		addMachineCommand,
		applyTemplate,
		canonicalAgentId,
		localRunCommand,
		machineOptions,
		pairLabel,
		profilesForMachine,
		remotePolicySnippet,
		supportsBypass,
	} from '../newSession';
	import type {
		ManagerMachine,
		ModelChoice,
		SpawnProfile,
		SpawnRequest,
		SpawnTargets,
	} from '../types';
	import FolderPicker from './FolderPicker.vue';
	import { dialogKeydown, focusInitial } from './trust/trustHelpers';

	const CARD_AGENTS = ['claude-code', 'codex'];

	const modelQueryAgent = (profileId: string): string | null => {
		switch (canonicalAgentId(profileId)) {
			case 'claude-code':
				return 'claude';
			case 'codex':
				return 'codex';
			case 'opencode':
				return 'opencode';
			case 'agy':
				return 'agy';
			default:
				return null;
		}
	};

	export default defineComponent({
		name: 'ManagerNewSessionDialog',
		components: { FolderPicker },
		props: {
			form: { type: Object as PropType<SpawnRequest>, required: true },
			machines: { type: Array as PropType<string[]>, required: true },
			machineInfo: {
				type: Array as PropType<ManagerMachine[]>,
				default: () => [],
			},
			profiles: {
				type: Array as PropType<SpawnProfile[]>,
				default: () => DEFAULT_SPAWN_PROFILES,
			},
			loadModels: {
				type: Function as PropType<(agent: string) => Promise<ModelChoice[]>>,
				default: undefined,
			},
			busy: { type: Boolean, default: false },
			error: { type: String, default: '' },
			targets: {
				type: Object as PropType<SpawnTargets | null>,
				default: null,
			},
			localLine: { type: String, default: '' },
			lineState: { type: String, default: 'idle' },
			pairBusy: { type: Boolean, default: false },
			pairError: { type: String, default: '' },
			paired: { type: Boolean, default: false },
			desktopPolicy: { type: String, default: 'presence' },
			template: { type: String, default: 'blank' },
		},
		emits: [
			'submit',
			'cancel',
			'need-line',
			'pair',
			'recheck',
			'update:template',
		],
		data() {
			return {
				templates: SESSION_TEMPLATES,
				selectedTemplate: this.template,
				modelChoices: [] as ModelChoice[],
				modelLoadSeq: 0,
				confirmed: false,
				pairLine: '',
				pairName: '',
				copied: '',
				cardsOff: false,
			};
		},
		computed: {
			options() {
				return machineOptions(this.machines, this.machineInfo);
			},
			isRemote(): boolean {
				const opt = this.options.find((o) => o.id === this.form.machine);
				return !!opt?.linked;
			},
			activeMachineLabel(): string {
				const opt = this.options.find((o) => o.id === this.form.machine);
				return opt?.label ?? this.form.machine;
			},
			activeMachineSupportsFolders(): boolean {
				const info = this.machineInfo.find(
					(m) => m.machine === this.form.machine,
				);
				if (!info) return !this.isRemote;
				return info.supports_folders !== false;
			},
			visibleProfiles(): SpawnProfile[] {
				return profilesForMachine(this.profiles, this.isRemote);
			},
			activeAgent(): string {
				return canonicalAgentId(this.form.agent);
			},
			canBypass(): boolean {
				return supportsBypass(this.visibleProfiles, this.activeAgent);
			},
			cardsEligible(): boolean {
				return (
					CARD_AGENTS.includes(this.activeAgent) &&
					!(this.canBypass && this.form.bypass)
				);
			},
			cardsHint(): string {
				if (!CARD_AGENTS.includes(this.activeAgent))
					return this.$t('manager.newSession.permissionCardsAgents');
				if (this.cardsEligible)
					return this.$t('manager.newSession.permissionCardsHint');
				return this.$t('manager.newSession.permissionCardsBypass');
			},
			unpaired(): boolean {
				const t = this.targets;
				return (
					this.isRemote &&
					!!t &&
					!t.machines.some((m) => m.id === this.form.machine)
				);
			},
			policyNeeded(): boolean {
				return this.isRemote && this.error.includes('manager-remote.toml');
			},
			callerId(): string {
				return (
					this.targets?.machine ??
					this.machineInfo.find((m) => m.local)?.machine ??
					''
				);
			},
			showPolicy(): boolean {
				return (
					!!this.callerId &&
					(this.unpaired || this.policyNeeded || (this.isRemote && this.paired))
				);
			},
			relayDown(): boolean {
				const t = this.targets;
				return this.isRemote && !!t && !this.unpaired && !t.relay_ready;
			},
			blocked(): boolean {
				return this.unpaired || this.relayDown;
			},
			localLabel(): string {
				const info = this.machineInfo.find((m) => m.local);
				return pairLabel(info?.label || 'This computer');
			},
			addCommand(): string {
				return addMachineCommand(this.localLine, this.localLabel);
			},
			policySnippet(): string {
				return remotePolicySnippet(this.callerId);
			},
			switchesEnabled(): boolean {
				return this.isRemote || this.desktopPolicy === 'all';
			},
			runCommand(): string {
				return localRunCommand(this.form, { bypass: this.canBypass });
			},
			needsConfirm(): boolean {
				return (
					this.switchesEnabled &&
					!!(this.form.noSandbox || (this.canBypass && this.form.bypass))
				);
			},
		},
		watch: {
			template(v: string) {
				this.selectedTemplate = v;
			},
			unpaired: {
				immediate: true,
				handler(v: boolean) {
					if (v) this.$emit('need-line');
				},
			},
			'form.machine': {
				immediate: true,
				handler() {
					this.pairLine = '';
					this.pairName = pairLabel(this.activeMachineLabel);
				},
			},
			cardsEligible: {
				immediate: true,
				handler() {
					this.syncCards();
				},
			},
			isRemote: {
				immediate: true,
				handler(remote: boolean) {
					if (
						remote &&
						!this.visibleProfiles.some((p) => p.id === this.activeAgent)
					) {
						this.pickAgent(this.visibleProfiles[0]?.id ?? 'claude-code');
					}
				},
			},
			switchesEnabled: {
				immediate: true,
				handler(enabled: boolean) {
					if (!enabled) {
						this.set('noSandbox', false);
						this.set('bypass', false);
						this.confirmed = false;
					}
				},
			},
		},
		mounted() {
			focusInitial(this.$refs.dialog as HTMLElement);
			void this.refreshModels();
		},
		methods: {
			set<K extends keyof SpawnRequest>(key: K, value: SpawnRequest[K]) {
				this.form[key] = value;
			},
			pickMachine(id: string) {
				this.set('machine', id);
				this.confirmed = false;
			},
			pickAgent(id: string) {
				this.set('agent', id);
				this.set('model', '');
				if (!supportsBypass(this.visibleProfiles, id)) {
					this.set('bypass', false);
				}
				this.confirmed = false;
				void this.refreshModels();
			},
			syncCards() {
				this.set('permissionCards', this.cardsEligible && !this.cardsOff);
			},
			toggleCards() {
				if (!this.cardsEligible) return;
				this.cardsOff = !!this.form.permissionCards;
				this.syncCards();
			},
			toggleSafety(key: 'noSandbox' | 'bypass') {
				this.set(key, !this.form[key]);
				this.confirmed = false;
			},
			pick(id: string) {
				this.selectedTemplate = id;
				this.$emit('update:template', id);
				this.set('prompt', applyTemplate(this.form, id).prompt);
			},
			async refreshModels() {
				const query = modelQueryAgent(this.activeAgent);
				const seq = ++this.modelLoadSeq;
				if (!query) {
					this.modelChoices = [];
					return;
				}
				const loader = this.loadModels ?? managerAgentModels;
				try {
					const list = await loader(query);
					if (seq !== this.modelLoadSeq) return;
					this.modelChoices = (list ?? []).filter((m) => m.value !== 'default');
				} catch {
					if (seq === this.modelLoadSeq) this.modelChoices = [];
				}
			},
			async copy(which: string, text: string) {
				try {
					await navigator.clipboard.writeText(text);
					this.copied = which;
				} catch {
					this.copied = '';
				}
			},
			onPair() {
				const line = this.pairLine.trim();
				const label = this.pairName.trim();
				if (!line || !label || this.pairBusy) return;
				this.$emit('pair', line, label);
			},
			onSubmit() {
				if (!this.cardsEligible) this.set('permissionCards', false);
				if (!this.switchesEnabled) {
					this.set('noSandbox', false);
					this.set('bypass', false);
				}
				if (this.needsConfirm && !this.confirmed) return;
				this.$emit('submit');
			},
			onKey(e: KeyboardEvent) {
				dialogKeydown(this.$refs.dialog as HTMLElement, e, () =>
					this.$emit('cancel'),
				);
			},
		},
	});
</script>
