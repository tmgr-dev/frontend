<template>
	<div class="pill-root" :class="{ visible: phase !== 'hidden' }">
		<div class="pill-shell" :class="`phase-${phase}`" role="status">
			<div
				v-if="phase === 'listening' || phase === 'transcribing'"
				class="pill-avatar"
			>
				<img
					:src="phase === 'listening' ? listeningImg : transcribingImg"
					alt=""
					class="pill-manul"
					draggable="false"
				/>
			</div>
			<div v-else-if="phase === 'done'" class="pill-badge pill-badge-done">
				<svg viewBox="0 0 20 20" fill="none" aria-hidden="true">
					<path
						d="M5 10.5L8.4 13.9L15 7.2"
						stroke="currentColor"
						stroke-width="2.2"
						stroke-linecap="round"
						stroke-linejoin="round"
					/>
				</svg>
			</div>
			<div v-else-if="phase === 'error'" class="pill-badge pill-badge-error">
				<svg viewBox="0 0 20 20" fill="none" aria-hidden="true">
					<path
						d="M10 6V10.5M10 14H10.01"
						stroke="currentColor"
						stroke-width="2.2"
						stroke-linecap="round"
					/>
				</svg>
			</div>

			<div class="pill-body">
				<span
					v-if="phase === 'listening'"
					class="pill-dot"
					aria-hidden="true"
				/>
				<span class="pill-text">{{ label }}</span>
			</div>

			<div v-if="phase === 'listening'" class="pill-bars" aria-hidden="true">
				<span
					v-for="(height, index) in bars"
					:key="index"
					class="pill-bar"
					:style="{ height: `${height}px` }"
				/>
			</div>
			<div
				v-else-if="phase === 'transcribing'"
				class="pill-dots"
				aria-hidden="true"
			>
				<span />
				<span />
				<span />
			</div>
		</div>
	</div>
</template>

<script setup lang="ts">
	import { listen, type UnlistenFn } from '@tauri-apps/api/event';
	import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
	import listeningImg from '../manager/assets/manul/manul_dictate_listening.webp';
	import transcribingImg from '../manager/assets/manul/manul_dictate_transcribing.webp';
	import {
		LEVEL_EVENT,
		levelBarHeights,
		PILL_EVENT,
		pillLabel,
		type PillPayload,
		type PillPhase,
	} from './pillState';

	const phase = ref<PillPhase>('hidden');
	const locale = ref<string>('en');
	const message = ref<string | null>(null);
	const level = ref<number>(0);
	const tick = ref<number>(0);

	const label = computed(() =>
		pillLabel(phase.value, locale.value, message.value),
	);
	const bars = computed(() => levelBarHeights(level.value, tick.value));

	let unlistenPill: UnlistenFn | null = null;
	let unlistenLevel: UnlistenFn | null = null;
	let animTimer: ReturnType<typeof setInterval> | null = null;

	onMounted(async () => {
		animTimer = setInterval(() => {
			if (phase.value === 'listening') {
				tick.value += 1;
				level.value = Math.max(0.08, level.value * 0.86);
			}
		}, 60);
		unlistenPill = await listen<PillPayload>(PILL_EVENT, (event) => {
			const payload = event.payload;
			phase.value = payload.phase;
			locale.value = payload.locale || 'en';
			message.value = payload.message ?? null;
			if (payload.phase !== 'listening') level.value = 0;
		});
		unlistenLevel = await listen<number>(LEVEL_EVENT, (event) => {
			if (typeof event.payload === 'number' && Number.isFinite(event.payload)) {
				level.value = Math.max(0.08, Math.min(1, event.payload));
			}
		});
	});

	onBeforeUnmount(() => {
		if (animTimer) clearInterval(animTimer);
		unlistenPill?.();
		unlistenLevel?.();
	});
</script>

<style>
	html,
	body,
	#root {
		margin: 0;
		padding: 0;
		width: 100%;
		height: 100%;
		background: transparent;
		overflow: hidden;
		user-select: none;
		-webkit-user-select: none;
		font-family:
			-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter', sans-serif;
	}

	.pill-root {
		width: 100%;
		height: 100%;
		display: flex;
		align-items: center;
		justify-content: center;
		opacity: 0;
		transform: translateY(6px) scale(0.96);
		transition:
			opacity 140ms ease,
			transform 160ms ease;
	}

	.pill-root.visible {
		opacity: 1;
		transform: translateY(0) scale(1);
	}

	.pill-shell {
		box-sizing: border-box;
		height: 54px;
		max-width: 268px;
		min-width: 176px;
		padding: 0 14px 0 8px;
		border-radius: 9999px;
		display: inline-flex;
		align-items: center;
		gap: 10px;
		background: rgba(18, 20, 26, 0.88);
		border: 1px solid rgba(255, 255, 255, 0.14);
		box-shadow:
			0 10px 28px rgba(0, 0, 0, 0.42),
			inset 0 1px 0 rgba(255, 255, 255, 0.08);
		backdrop-filter: blur(18px);
		-webkit-backdrop-filter: blur(18px);
		color: #f5f7fb;
	}

	.pill-avatar {
		width: 42px;
		height: 42px;
		flex: 0 0 42px;
		display: flex;
		align-items: center;
		justify-content: center;
	}

	.pill-manul {
		width: 42px;
		height: 42px;
		object-fit: contain;
	}

	.pill-badge {
		width: 28px;
		height: 28px;
		margin-left: 4px;
		border-radius: 9999px;
		flex: 0 0 28px;
		display: flex;
		align-items: center;
		justify-content: center;
	}

	.pill-badge svg {
		width: 16px;
		height: 16px;
	}

	.pill-badge-done {
		background: rgba(34, 197, 94, 0.22);
		color: #4ade80;
	}

	.pill-badge-error {
		background: rgba(245, 158, 11, 0.22);
		color: #fbbf24;
	}

	.pill-body {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-width: 0;
		flex: 1 1 auto;
	}

	.pill-dot {
		width: 7px;
		height: 7px;
		border-radius: 9999px;
		flex: 0 0 7px;
		background: #ef4444;
		box-shadow: 0 0 8px rgba(239, 68, 68, 0.85);
		animation: pill-pulse 1s ease-in-out infinite;
	}

	.pill-text {
		font-size: 13px;
		font-weight: 600;
		letter-spacing: -0.01em;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}

	.pill-bars {
		height: 22px;
		display: inline-flex;
		align-items: center;
		gap: 3px;
		flex: 0 0 auto;
	}

	.pill-bar {
		width: 3px;
		border-radius: 9999px;
		background: linear-gradient(180deg, #f87171 0%, #ef4444 100%);
		transition: height 60ms linear;
	}

	.pill-dots {
		display: inline-flex;
		align-items: center;
		gap: 3px;
		flex: 0 0 auto;
	}

	.pill-dots span {
		width: 4px;
		height: 4px;
		border-radius: 9999px;
		background: #60a5fa;
		animation: pill-bounce 1s ease-in-out infinite;
	}

	.pill-dots span:nth-child(2) {
		animation-delay: 0.16s;
	}

	.pill-dots span:nth-child(3) {
		animation-delay: 0.32s;
	}

	@keyframes pill-pulse {
		0%,
		100% {
			opacity: 1;
			transform: scale(1);
		}
		50% {
			opacity: 0.45;
			transform: scale(0.85);
		}
	}

	@keyframes pill-bounce {
		0%,
		80%,
		100% {
			opacity: 0.35;
			transform: translateY(0);
		}
		40% {
			opacity: 1;
			transform: translateY(-3px);
		}
	}
</style>
