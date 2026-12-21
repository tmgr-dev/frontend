<script setup lang="ts">
	import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
	import { useI18n } from 'vue-i18n';
	import { secretCreate } from '../api';
	import {
		formatSecretReference,
		MAX_SECRET_NOTE_LEN,
		validateSecretText,
	} from '../secretBox';
	import Icon from './Icon.vue';
	import { dialogKeydown, focusInitial } from './trust/trustHelpers';

	export interface SecretBoxCreatedPayload {
		reference: string;
		url: string;
		note?: string;
		expiresAtMs: number;
	}

	const emit = defineEmits<{
		(e: 'created', payload: SecretBoxCreatedPayload): void;
		(e: 'close'): void;
	}>();

	const { t } = useI18n();

	const dialog = ref<HTMLElement | null>(null);
	const secretText = ref('');
	const note = ref('');
	const revealed = ref(false);
	const busy = ref(false);
	const error = ref('');
	let opener: HTMLElement | null = null;

	const validationError = computed(() => validateSecretText(secretText.value));
	const canSubmit = computed(
		() => !busy.value && validationError.value === null,
	);

	const clearBuffers = (): void => {
		secretText.value = '';
		note.value = '';
		revealed.value = false;
		error.value = '';
	};

	const onClose = (): void => {
		if (busy.value) return;
		clearBuffers();
		emit('close');
	};

	const onKey = (e: KeyboardEvent): void => {
		if (dialog.value) dialogKeydown(dialog.value, e, onClose);
	};

	const onSubmit = async (): Promise<void> => {
		if (busy.value) return;
		const invalid = validateSecretText(secretText.value);
		if (invalid === 'empty') {
			error.value = t('manager.secretBox.emptyError');
			return;
		}
		if (invalid === 'too_large') {
			error.value = t('manager.secretBox.tooLargeError');
			return;
		}
		busy.value = true;
		error.value = '';
		const pending = secretCreate(secretText.value, note.value);
		clearBuffers();
		try {
			const res = await pending;
			const reference = formatSecretReference(res.url, res.note);
			emit('created', {
				reference,
				url: res.url,
				note: res.note,
				expiresAtMs: res.expires_at_ms,
			});
		} catch (e) {
			error.value =
				e instanceof Error && e.message
					? e.message
					: typeof e === 'string' && e
						? e
						: t('manager.secretBox.failed');
		} finally {
			busy.value = false;
		}
	};

	const onTextareaKey = (e: KeyboardEvent): void => {
		if ((e.metaKey || e.ctrlKey) && e.key === 'Enter' && canSubmit.value) {
			e.preventDefault();
			void onSubmit();
		}
	};

	onMounted(() => {
		opener = document.activeElement as HTMLElement | null;
		if (dialog.value) focusInitial(dialog.value);
	});

	onBeforeUnmount(() => {
		clearBuffers();
		if (opener?.isConnected) opener.focus();
	});
</script>

<template>
	<div class="trust-overlay" @click.self="onClose" @paste.stop>
		<div
			ref="dialog"
			class="trust-dialog secret-box-dialog"
			role="dialog"
			aria-modal="true"
			aria-labelledby="mgr-secret-box-title"
			@keydown="onKey"
		>
			<div class="secret-box-head">
				<span class="secret-box-icon" aria-hidden="true">
					<Icon name="lock" />
				</span>
				<h2 id="mgr-secret-box-title">
					{{ t('manager.secretBox.title') }}
				</h2>
			</div>
			<p class="secret-box-notice">
				{{ t('manager.secretBox.notice') }}
			</p>
			<label class="secret-box-field">
				<span class="secret-box-label">{{
					t('manager.secretBox.noteLabel')
				}}</span>
				<input
					v-model="note"
					type="text"
					class="secret-box-input"
					:maxlength="MAX_SECRET_NOTE_LEN"
					:placeholder="t('manager.secretBox.notePlaceholder')"
					:disabled="busy"
					autocomplete="off"
					spellcheck="false"
				/>
			</label>
			<div class="secret-box-field">
				<div class="secret-box-label-row">
					<label for="mgr-secret-box-value" class="secret-box-label">
						{{ t('manager.secretBox.secretLabel') }}
					</label>
					<button
						type="button"
						class="secret-box-toggle"
						:aria-pressed="revealed"
						:aria-label="
							revealed
								? t('manager.secretBox.hide')
								: t('manager.secretBox.show')
						"
						:disabled="busy"
						@click="revealed = !revealed"
					>
						<Icon :name="revealed ? 'eyeOff' : 'eye'" />
						<span>{{
							revealed
								? t('manager.secretBox.hide')
								: t('manager.secretBox.show')
						}}</span>
					</button>
				</div>
				<textarea
					id="mgr-secret-box-value"
					v-model="secretText"
					:class="['secret-box-textarea', { 'is-masked': !revealed }]"
					:data-masked="!revealed ? 'true' : 'false'"
					rows="5"
					data-autofocus
					:placeholder="t('manager.secretBox.secretPlaceholder')"
					:disabled="busy"
					autocomplete="off"
					autocorrect="off"
					autocapitalize="off"
					spellcheck="false"
					@keydown="onTextareaKey"
				></textarea>
			</div>
			<p v-if="error" class="secret-box-error" role="alert">{{ error }}</p>
			<div class="trust-actions">
				<button type="button" class="btn" :disabled="busy" @click="onClose">
					{{ t('manager.secretBox.cancel') }}
				</button>
				<button
					type="button"
					class="btn primary"
					:disabled="!canSubmit"
					@click="onSubmit"
				>
					{{
						busy
							? t('manager.secretBox.sending')
							: t('manager.secretBox.submit')
					}}
				</button>
			</div>
		</div>
	</div>
</template>
