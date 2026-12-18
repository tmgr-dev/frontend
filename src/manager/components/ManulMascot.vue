<template>
	<div v-if="visible" class="manul-layer" aria-live="polite">
		<div
			class="manul-anchor"
			:class="{
				'is-dragging': dragging,
				'is-hopping': hopping,
				'is-easter-egg': activeEasterEgg !== null,
				'is-hovered': hovered,
				'is-left': pos.x < 180,
				'is-top': pos.y < 140,
			}"
			:style="anchorStyle"
			@mouseenter="hovered = true"
			@mouseleave="hovered = false"
		>
			<Transition name="manul-pop">
				<div
					v-if="quipText"
					class="manul-bubble"
					role="status"
					@click.stop="dismissQuip"
				>
					{{ quipText }}
				</div>
			</Transition>

			<div
				v-if="menuOpen"
				class="manul-menu"
				role="menu"
				@pointerdown.stop
				@click.stop
			>
				<button
					type="button"
					class="manul-menu-item"
					role="menuitem"
					@click="toggleMuted"
				>
					{{ muted ? 'Unmute quips' : 'Mute quips' }}
				</button>
				<button
					type="button"
					class="manul-menu-item"
					role="menuitem"
					@click="snapBackToRoam"
				>
					{{ pinned ? 'Resume roaming' : 'Snap to corner' }}
				</button>
				<button
					type="button"
					class="manul-menu-item danger"
					role="menuitem"
					@click="hideMascot"
				>
					Hide Manul
				</button>
			</div>

			<div class="manul-actions" :class="{ show: hovered || menuOpen }">
				<button
					type="button"
					class="manul-act-btn"
					:title="muted ? 'Unmute Manul quips' : 'Mute Manul quips'"
					:aria-label="muted ? 'Unmute Manul quips' : 'Mute Manul quips'"
					@click.stop="toggleMuted"
				>
					{{ muted ? '🔇' : '💬' }}
				</button>
				<button
					type="button"
					class="manul-act-btn"
					title="Hide Manul"
					aria-label="Hide Manul"
					@click.stop="hideMascot"
				>
					×
				</button>
			</div>

			<button
				type="button"
				class="manul-sprite"
				:aria-label="`TMGR Manul (${displayState}). Click for a quip, drag to move, right-click for options.`"
				:title="spriteTitle"
				@pointerdown="onPointerDown"
				@pointermove="onPointerMove"
				@pointerup="onPointerUp"
				@pointercancel="onPointerCancel"
				@dblclick.stop="snapBackToRoam"
				@contextmenu.prevent.stop="openMenu"
			>
				<img
					:src="spriteSrc"
					:alt="`Manul ${displayState}`"
					class="manul-img"
					width="84"
					height="84"
					draggable="false"
				/>
			</button>
		</div>
	</div>
</template>

<script setup lang="ts">
	import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
	import boxingImg from '../assets/manul/boxing.webp';
	import deployFridayImg from '../assets/manul/deploy_friday.webp';
	import errorImg from '../assets/manul/error.webp';
	import fireballImg from '../assets/manul/fireball.webp';
	import idleImg from '../assets/manul/idle.webp';
	import lgtmStampImg from '../assets/manul/lgtm_stamp.webp';
	import listeningImg from '../assets/manul/listening.webp';
	import metalGuitarImg from '../assets/manul/metal_guitar.webp';
	import needsAnswerImg from '../assets/manul/needs_answer.webp';
	import screenAssistImg from '../assets/manul/screen_assist.webp';
	import shippedImg from '../assets/manul/shipped.webp';
	import sleepingImg from '../assets/manul/sleeping.webp';
	import speakingImg from '../assets/manul/speaking.webp';
	import swarmImg from '../assets/manul/swarm.webp';
	import thinkingImg from '../assets/manul/thinking.webp';
	import thisIsFineImg from '../assets/manul/this_is_fine.webp';
	import uppercutImg from '../assets/manul/uppercut.webp';
	import workingImg from '../assets/manul/working.webp';
	import {
		createManulEasterEggTracker,
		MANUL_EASTER_EGG_DURATION_MS,
		onManulChatSent,
		pruneManulEasterEgg,
		triggerManulEasterEgg,
		type ManulEasterEggId,
		type ManulEasterEggTracker,
	} from '../mascot/manulEasterEggs';
	import {
		loadManulMuted,
		loadManulPos,
		saveManulMuted,
		saveManulPos,
	} from '../mascot/manulPrefs';
	import {
		createAutoQuipGate,
		emitPokeQuip,
		MANUL_QUIP_DISPLAY_MS,
		tryEmitAutoQuip,
		type AutoQuipGate,
		type ManulQuipContext,
	} from '../mascot/manulQuips';
	import {
		createManulTracker,
		stepManulState,
		type ManulSnapshot,
		type ManulState,
		type ManulTrackerState,
	} from '../mascot/manulState';
	import type { VoiceAgentState, VoiceCallPhase } from '../voice/types';

	const SPRITE_SIZE = 84;
	const EDGE_PAD = 16;
	const TOP_PAD = 56;
	const BOTTOM_PAD = 34;
	const DRAG_THRESHOLD_PX = 6;
	const ROAM_MIN_MS = 14_000;
	const ROAM_MAX_MS = 22_000;

	const SPRITE_BY_STATE: Record<ManulState, string> = {
		idle: idleImg,
		working: workingImg,
		needs_answer: needsAnswerImg,
		shipped: shippedImg,
		error: errorImg,
		thinking: thinkingImg,
		swarm: swarmImg,
		sleeping: sleepingImg,
		screen_assist: screenAssistImg,
		listening: listeningImg,
		speaking: speakingImg,
	};

	const EASTER_EGG_SPRITE_BY_ID: Record<ManulEasterEggId, string> = {
		deploy_friday: deployFridayImg,
		lgtm_stamp: lgtmStampImg,
		this_is_fine: thisIsFineImg,
		uppercut: uppercutImg,
		boxing: boxingImg,
		fireball: fireballImg,
		metal_guitar: metalGuitarImg,
	};

	const props = withDefaults(
		defineProps<{
			visible: boolean;
			voicePhase: VoiceCallPhase;
			voiceAgentState: VoiceAgentState;
			screenAssistActive: boolean;
			openDecisionsCount: number;
			activeWorkingCount: number;
			thinkingActive: boolean;
			lastErrorAtMs: number | null;
			lastShippedAtMs: number | null;
			lastActivityAtMs: number;
			roomName?: string;
		}>(),
		{
			roomName: '',
		},
	);

	const emit = defineEmits<{
		(e: 'hide'): void;
	}>();

	const tracker = ref<ManulTrackerState>(createManulTracker(Date.now()));
	const easterEggTracker = ref<ManulEasterEggTracker>(
		createManulEasterEggTracker(),
	);
	const quipGate = ref<AutoQuipGate>(createAutoQuipGate(Date.now()));
	const quipText = ref<string | null>(null);
	const muted = ref<boolean>(loadManulMuted());
	const hovered = ref(false);
	const hopping = ref(false);
	const dragging = ref(false);
	const menuOpen = ref(false);

	const savedPos = loadManulPos();
	const pinned = ref<boolean>(savedPos !== null);
	const pos = ref<{ x: number; y: number }>(savedPos ?? defaultCornerPos());

	let tickTimer: ReturnType<typeof setInterval> | null = null;
	let roamTimer: ReturnType<typeof setTimeout> | null = null;
	let quipTimer: ReturnType<typeof setTimeout> | null = null;
	let easterEggTimer: ReturnType<typeof setTimeout> | null = null;
	let hopTimer: ReturnType<typeof setTimeout> | null = null;
	let hopRafId: number | null = null;
	let stopChatSentListener: (() => void) | null = null;

	let dragPointerId: number | null = null;
	let dragStartClientX = 0;
	let dragStartClientY = 0;
	let dragStartPosX = 0;
	let dragStartPosY = 0;
	let dragMoved = false;

	const manulState = computed<ManulState>(() => tracker.value.state);
	const activeEasterEgg = computed(() => easterEggTracker.value.active);
	const displayState = computed<string>(
		() => activeEasterEgg.value?.id ?? manulState.value,
	);
	const spriteSrc = computed<string>(() =>
		activeEasterEgg.value
			? EASTER_EGG_SPRITE_BY_ID[activeEasterEgg.value.id]
			: SPRITE_BY_STATE[manulState.value],
	);
	const spriteTitle = computed<string>(() =>
		pinned.value
			? 'Click to poke · Drag to move · Double-click to resume roaming · Right-click for options'
			: 'Click to poke · Drag to move · Right-click for options',
	);
	const anchorStyle = computed(() => ({
		transform: `translate3d(${Math.round(pos.value.x)}px, ${Math.round(pos.value.y)}px, 0)`,
	}));

	function viewportBounds(): { maxX: number; maxY: number } {
		const vw = typeof window !== 'undefined' ? window.innerWidth : 1200;
		const vh = typeof window !== 'undefined' ? window.innerHeight : 800;
		return {
			maxX: Math.max(EDGE_PAD, vw - SPRITE_SIZE - EDGE_PAD),
			maxY: Math.max(TOP_PAD, vh - SPRITE_SIZE - BOTTOM_PAD),
		};
	}

	function clampPos(x: number, y: number): { x: number; y: number } {
		const { maxX, maxY } = viewportBounds();
		return {
			x: Math.min(Math.max(x, EDGE_PAD), maxX),
			y: Math.min(Math.max(y, TOP_PAD), maxY),
		};
	}

	function defaultCornerPos(): { x: number; y: number } {
		const { maxX, maxY } = viewportBounds();
		return clampPos(maxX - 14, maxY - 12);
	}

	function pickRoamTarget(): { x: number; y: number } {
		const { maxX, maxY } = viewportBounds();
		const roamMinX = Math.max(EDGE_PAD, maxX - 240);
		const roamMinY = Math.max(TOP_PAD, maxY - 104);
		const x = roamMinX + Math.random() * Math.max(0, maxX - roamMinX);
		const y = roamMinY + Math.random() * Math.max(0, maxY - roamMinY);
		return clampPos(x, y);
	}

	function shouldPauseRoaming(): boolean {
		if (
			!props.visible ||
			hovered.value ||
			dragging.value ||
			pinned.value ||
			activeEasterEgg.value !== null
		) {
			return true;
		}
		const s = manulState.value;
		return (
			s === 'sleeping' ||
			s === 'speaking' ||
			s === 'listening' ||
			s === 'screen_assist'
		);
	}

	function scheduleRoam(): void {
		if (roamTimer) {
			clearTimeout(roamTimer);
			roamTimer = null;
		}
		if (!props.visible) return;
		const delay = Math.round(
			ROAM_MIN_MS + Math.random() * (ROAM_MAX_MS - ROAM_MIN_MS),
		);
		roamTimer = setTimeout(() => {
			if (!shouldPauseRoaming()) {
				pos.value = pickRoamTarget();
			}
			scheduleRoam();
		}, delay);
	}

	function buildSnapshot(nowMs: number): ManulSnapshot {
		return {
			voicePhase: props.voicePhase,
			voiceAgentState: props.voiceAgentState,
			screenAssistActive: props.screenAssistActive,
			openDecisionsCount: props.openDecisionsCount,
			activeWorkingCount: props.activeWorkingCount,
			thinkingActive: props.thinkingActive,
			lastErrorAtMs: props.lastErrorAtMs,
			lastShippedAtMs: props.lastShippedAtMs,
			lastActivityAtMs: props.lastActivityAtMs,
			nowMs,
		};
	}

	function buildQuipContext(): ManulQuipContext {
		return {
			activeWorkingCount: props.activeWorkingCount,
			openDecisionsCount: props.openDecisionsCount,
			roomName: props.roomName,
		};
	}

	function showQuip(
		text: string,
		durationMs: number = MANUL_QUIP_DISPLAY_MS,
	): void {
		quipText.value = text;
		if (quipTimer) clearTimeout(quipTimer);
		quipTimer = setTimeout(() => {
			quipText.value = null;
			quipTimer = null;
		}, durationMs);
	}

	function clearEasterEggBurst(): void {
		if (easterEggTimer) {
			clearTimeout(easterEggTimer);
			easterEggTimer = null;
		}
		if (easterEggTracker.value.active) {
			easterEggTracker.value = {
				...easterEggTracker.value,
				active: null,
			};
		}
	}

	function handleChatSent(text: string): void {
		if (!props.visible) return;
		const nowMs = Date.now();
		const res = triggerManulEasterEgg(easterEggTracker.value, text, nowMs);
		easterEggTracker.value = res.tracker;
		if (!res.burst) return;
		if (easterEggTimer) clearTimeout(easterEggTimer);
		easterEggTimer = setTimeout(() => {
			easterEggTimer = null;
			easterEggTracker.value = pruneManulEasterEgg(
				easterEggTracker.value,
				Date.now(),
			);
		}, MANUL_EASTER_EGG_DURATION_MS);
		if (!muted.value) {
			showQuip(res.burst.quip, MANUL_EASTER_EGG_DURATION_MS);
		}
	}

	function dismissQuip(): void {
		quipText.value = null;
		if (quipTimer) {
			clearTimeout(quipTimer);
			quipTimer = null;
		}
	}

	function evaluateTick(): void {
		if (!props.visible) return;
		const nowMs = Date.now();
		easterEggTracker.value = pruneManulEasterEgg(easterEggTracker.value, nowMs);
		const nextTracker = stepManulState(tracker.value, buildSnapshot(nowMs));
		tracker.value = nextTracker;

		if (nextTracker.state === 'sleeping' || easterEggTracker.value.active) {
			return;
		}
		const res = tryEmitAutoQuip(
			quipGate.value,
			nextTracker.state,
			buildQuipContext(),
			nowMs,
			muted.value,
		);
		quipGate.value = res.gate;
		if (res.text) {
			showQuip(res.text);
		}
	}

	function triggerPoke(): void {
		hopping.value = false;
		if (hopTimer) {
			clearTimeout(hopTimer);
			hopTimer = null;
		}
		if (hopRafId !== null) {
			cancelAnimationFrame(hopRafId);
			hopRafId = null;
		}
		hopRafId = requestAnimationFrame(() => {
			hopRafId = null;
			hopping.value = true;
			hopTimer = setTimeout(() => {
				hopping.value = false;
				hopTimer = null;
			}, 360);
		});
		if (muted.value) return;
		const res = emitPokeQuip(
			quipGate.value,
			manulState.value,
			buildQuipContext(),
		);
		quipGate.value = res.gate;
		showQuip(res.text);
	}

	function onPointerDown(e: PointerEvent): void {
		if (e.button !== 0) return;
		menuOpen.value = false;
		dragPointerId = e.pointerId;
		dragStartClientX = e.clientX;
		dragStartClientY = e.clientY;
		dragStartPosX = pos.value.x;
		dragStartPosY = pos.value.y;
		dragMoved = false;
		(e.currentTarget as HTMLElement | null)?.setPointerCapture?.(e.pointerId);
	}

	function onPointerMove(e: PointerEvent): void {
		if (dragPointerId !== e.pointerId) return;
		const dx = e.clientX - dragStartClientX;
		const dy = e.clientY - dragStartClientY;
		if (!dragMoved && Math.hypot(dx, dy) >= DRAG_THRESHOLD_PX) {
			dragMoved = true;
			dragging.value = true;
		}
		if (dragMoved) {
			pos.value = clampPos(dragStartPosX + dx, dragStartPosY + dy);
		}
	}

	function finishDrag(e: PointerEvent, commit: boolean): void {
		if (dragPointerId !== e.pointerId) return;
		(e.currentTarget as HTMLElement | null)?.releasePointerCapture?.(
			e.pointerId,
		);
		const wasDrag = dragMoved;
		dragPointerId = null;
		dragMoved = false;
		dragging.value = false;

		if (!commit) return;
		if (wasDrag) {
			pos.value = clampPos(pos.value.x, pos.value.y);
			pinned.value = true;
			saveManulPos(pos.value);
		} else {
			triggerPoke();
		}
	}

	function onPointerUp(e: PointerEvent): void {
		finishDrag(e, true);
	}

	function onPointerCancel(e: PointerEvent): void {
		finishDrag(e, false);
	}

	function openMenu(): void {
		menuOpen.value = !menuOpen.value;
	}

	function toggleMuted(): void {
		muted.value = !muted.value;
		saveManulMuted(muted.value);
		if (muted.value) dismissQuip();
		menuOpen.value = false;
	}

	function snapBackToRoam(): void {
		pinned.value = false;
		saveManulPos(null);
		pos.value = defaultCornerPos();
		menuOpen.value = false;
		scheduleRoam();
	}

	function hideMascot(): void {
		menuOpen.value = false;
		dismissQuip();
		emit('hide');
	}

	function onWindowResize(): void {
		pos.value = clampPos(pos.value.x, pos.value.y);
	}

	function onWindowPointerDown(): void {
		if (menuOpen.value) menuOpen.value = false;
	}

	function onWindowKeydown(e: KeyboardEvent): void {
		if (e.key === 'Escape' && menuOpen.value) {
			menuOpen.value = false;
		}
	}

	watch(
		() => [
			props.visible,
			props.voicePhase,
			props.voiceAgentState,
			props.screenAssistActive,
			props.openDecisionsCount,
			props.activeWorkingCount,
			props.thinkingActive,
			props.lastErrorAtMs,
			props.lastShippedAtMs,
			props.lastActivityAtMs,
		],
		() => {
			evaluateTick();
		},
	);

	watch(
		() => props.visible,
		(vis) => {
			if (vis) {
				pos.value = clampPos(pos.value.x, pos.value.y);
				scheduleRoam();
			} else {
				menuOpen.value = false;
				dismissQuip();
				clearEasterEggBurst();
				if (roamTimer) {
					clearTimeout(roamTimer);
					roamTimer = null;
				}
			}
		},
	);

	onMounted(() => {
		pos.value = clampPos(pos.value.x, pos.value.y);
		evaluateTick();
		tickTimer = setInterval(evaluateTick, 1_000);
		scheduleRoam();
		stopChatSentListener = onManulChatSent(handleChatSent);
		window.addEventListener('resize', onWindowResize);
		window.addEventListener('pointerdown', onWindowPointerDown);
		window.addEventListener('keydown', onWindowKeydown);
	});

	onBeforeUnmount(() => {
		if (tickTimer) clearInterval(tickTimer);
		if (roamTimer) clearTimeout(roamTimer);
		if (quipTimer) clearTimeout(quipTimer);
		if (easterEggTimer) clearTimeout(easterEggTimer);
		if (hopTimer) clearTimeout(hopTimer);
		if (hopRafId !== null) cancelAnimationFrame(hopRafId);
		stopChatSentListener?.();
		stopChatSentListener = null;
		window.removeEventListener('resize', onWindowResize);
		window.removeEventListener('pointerdown', onWindowPointerDown);
		window.removeEventListener('keydown', onWindowKeydown);
	});
</script>

<style scoped>
	.manul-layer {
		position: fixed;
		inset: 0;
		z-index: 45;
		pointer-events: none;
		overflow: hidden;
	}

	.manul-anchor {
		position: fixed;
		left: 0;
		top: 0;
		width: 84px;
		height: 84px;
		pointer-events: none;
		will-change: transform;
		transition: transform 2.4s cubic-bezier(0.22, 1, 0.36, 1);
	}

	.manul-anchor.is-dragging {
		transition: none;
	}

	@media (prefers-reduced-motion: reduce) {
		.manul-anchor {
			transition: none;
		}
	}

	.manul-sprite {
		pointer-events: auto;
		width: 84px;
		height: 84px;
		padding: 0;
		border: 0;
		background: transparent;
		cursor: grab;
		display: flex;
		align-items: center;
		justify-content: center;
		user-select: none;
		-webkit-user-select: none;
		filter: drop-shadow(0 6px 14px rgba(0, 0, 0, 0.22));
		transition: transform 0.16s ease;
	}

	.manul-sprite:hover {
		transform: scale(1.04);
	}

	.manul-anchor.is-dragging .manul-sprite {
		cursor: grabbing;
		transform: scale(1.06);
	}

	.manul-anchor.is-hopping .manul-sprite {
		animation: manul-hop 0.34s cubic-bezier(0.22, 1, 0.36, 1);
	}

	.manul-anchor.is-easter-egg .manul-sprite {
		transform: scale(1.08);
		animation: manul-easter-pop 0.42s cubic-bezier(0.22, 1, 0.36, 1);
	}

	@keyframes manul-easter-pop {
		0% {
			transform: scale(0.92);
		}
		45% {
			transform: scale(1.18) translateY(-6px);
		}
		75% {
			transform: scale(1.04) translateY(0);
		}
		100% {
			transform: scale(1.08);
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.manul-anchor.is-easter-egg .manul-sprite {
			animation: none;
		}
	}

	@keyframes manul-hop {
		0% {
			transform: translateY(0) scale(1);
		}
		35% {
			transform: translateY(-12px) scale(1.06, 0.96);
		}
		70% {
			transform: translateY(2px) scale(0.97, 1.03);
		}
		100% {
			transform: translateY(0) scale(1);
		}
	}

	.manul-img {
		width: 84px;
		height: 84px;
		object-fit: contain;
		pointer-events: none;
		display: block;
	}

	.manul-actions {
		pointer-events: none;
		position: absolute;
		top: -6px;
		right: -6px;
		display: flex;
		gap: 3px;
		opacity: 0;
		transform: translateY(2px);
		transition:
			opacity 0.16s ease,
			transform 0.16s ease;
	}

	.manul-actions.show {
		pointer-events: auto;
		opacity: 1;
		transform: translateY(0);
	}

	.manul-act-btn {
		width: 20px;
		height: 20px;
		border-radius: 999px;
		border: 1px solid var(--line-strong, rgba(128, 128, 140, 0.35));
		background: var(--raised, #1f1f24);
		color: var(--muted, #9a9aa4);
		font-size: 11px;
		line-height: 1;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		cursor: pointer;
		padding: 0;
		box-shadow: 0 2px 6px rgba(0, 0, 0, 0.18);
	}

	.manul-act-btn:hover {
		color: var(--ink, #f4f4f5);
		background: var(--hover, #2b2b32);
	}

	.manul-bubble {
		pointer-events: auto;
		position: absolute;
		bottom: calc(100% + 8px);
		right: 0;
		max-width: 230px;
		min-width: 120px;
		width: max-content;
		padding: 7px 10px;
		border-radius: var(--r-md, 10px);
		border: 1px solid var(--line-strong, rgba(128, 128, 140, 0.35));
		background: var(--raised, #1f1f24);
		color: var(--ink, #f4f4f5);
		font-size: 12px;
		line-height: 1.35;
		box-shadow: 0 8px 24px rgba(0, 0, 0, 0.24);
		cursor: pointer;
	}

	.manul-anchor.is-left .manul-bubble {
		right: auto;
		left: 0;
	}

	.manul-anchor.is-top .manul-bubble {
		bottom: auto;
		top: calc(100% + 8px);
	}

	.manul-menu {
		pointer-events: auto;
		position: absolute;
		bottom: calc(100% + 6px);
		right: 0;
		min-width: 146px;
		padding: 4px;
		border-radius: var(--r-md, 10px);
		border: 1px solid var(--line-strong, rgba(128, 128, 140, 0.35));
		background: var(--raised, #1f1f24);
		box-shadow: 0 10px 28px rgba(0, 0, 0, 0.28);
		display: flex;
		flex-direction: column;
		gap: 2px;
		z-index: 2;
	}

	.manul-anchor.is-left .manul-menu {
		right: auto;
		left: 0;
	}

	.manul-anchor.is-top .manul-menu {
		bottom: auto;
		top: calc(100% + 6px);
	}

	.manul-menu-item {
		border: 0;
		background: transparent;
		color: var(--ink, #f4f4f5);
		font-size: 12px;
		text-align: left;
		padding: 6px 8px;
		border-radius: var(--r-sm, 6px);
		cursor: pointer;
		white-space: nowrap;
	}

	.manul-menu-item:hover {
		background: var(--hover, rgba(128, 128, 140, 0.16));
	}

	.manul-menu-item.danger {
		color: var(--fix, #ef4444);
	}

	.manul-pop-enter-active,
	.manul-pop-leave-active {
		transition:
			opacity 0.18s ease,
			transform 0.18s ease;
	}

	.manul-pop-enter-from,
	.manul-pop-leave-to {
		opacity: 0;
		transform: translateY(4px) scale(0.96);
	}
</style>
