<template>
	<div
		ref="root"
		class="artifact-milkdown"
		@click="onClick"
		@mouseup="$emit('selection-change')"
		@keyup="$emit('selection-change')"
	>
		<div
			v-if="!ready && fallbackHtml"
			class="txt artifact-milkdown-fallback"
			v-html="fallbackHtml"
		></div>
	</div>
</template>

<script lang="ts">
	import type { Crepe } from '@milkdown/crepe';
	import { defineComponent, type PropType } from 'vue';
	import { renderMarkdown } from '@/decisions/markdown';
	import { managerOpenExternalUrl } from '../api';
	import { clickedExternalLink } from '../format';
	import {
		applyLiveBlockHighlights,
		LIVE_HIGHLIGHT_MS,
	} from '../artifactLiveEdit';

	type ReplaceAllFn = (markdown: string) => (ctx: unknown) => void;

	let themeOwners = 0;
	let sharedThemeStyle: HTMLStyleElement | null = null;
	let sharedThemeObserver: MutationObserver | null = null;
	let loadedDarkTheme = '';
	let loadedLightTheme = '';

	function syncSharedMilkdownTheme(): void {
		if (!sharedThemeStyle) return;
		const isDark = document.documentElement.classList.contains('dark');
		sharedThemeStyle.textContent = isDark ? loadedDarkTheme : loadedLightTheme;
	}

	function acquireSharedTheme(): void {
		themeOwners += 1;
		if (themeOwners === 1) {
			sharedThemeStyle = document.createElement('style');
			sharedThemeStyle.dataset.artifactMilkdownTheme = '';
			syncSharedMilkdownTheme();
			document.head.appendChild(sharedThemeStyle);
			sharedThemeObserver = new MutationObserver(() => {
				syncSharedMilkdownTheme();
			});
			sharedThemeObserver.observe(document.documentElement, {
				attributes: true,
				attributeFilter: ['class'],
			});
		}
	}

	function releaseSharedTheme(): void {
		themeOwners = Math.max(0, themeOwners - 1);
		if (themeOwners === 0) {
			sharedThemeObserver?.disconnect();
			sharedThemeObserver = null;
			sharedThemeStyle?.remove();
			sharedThemeStyle = null;
		}
	}

	export default defineComponent({
		name: 'ManagerArtifactMilkdownEditor',
		props: {
			modelValue: { type: String, default: '' },
			readonly: { type: Boolean, default: false },
			placeholder: { type: String, default: '' },
			liveChangedBlocks: {
				type: Array as PropType<string[]>,
				default: () => [],
			},
			liveHighlightToken: { type: Number, default: 0 },
		},
		emits: ['update:modelValue', 'selection-change'],
		data() {
			return {
				lastMarkdown: this.modelValue ?? '',
				ready: false,
				destroyed: false,
				highlightTimer: 0,
			};
		},
		computed: {
			fallbackHtml(): string {
				return this.modelValue ? renderMarkdown(this.modelValue) : '';
			},
		},
		watch: {
			modelValue(next: string) {
				const value = next ?? '';
				if (value === this.lastMarkdown) return;
				this.lastMarkdown = value;
				const self = this as unknown as {
					_crepe?: Crepe | null;
					_replaceAll?: ReplaceAllFn;
				};
				if (self._crepe && self._replaceAll && this.ready) {
					self._crepe.editor.action(
						self._replaceAll(value) as unknown as Parameters<
							Crepe['editor']['action']
						>[0],
					);
				}
			},
			readonly(next: boolean) {
				const crepe = (this as unknown as { _crepe?: Crepe | null })._crepe;
				if (crepe && this.ready) {
					crepe.setReadonly(next);
				}
			},
			liveHighlightToken() {
				this.flashChangedBlocks();
			},
		},
		async mounted() {
			acquireSharedTheme();
			const root = this.$refs.root as HTMLElement | undefined;
			if (!root) return;
			const initialMarkdown = this.modelValue ?? '';
			this.lastMarkdown = initialMarkdown;
			try {
				const [crepeMod, utilsMod, , darkMod, lightMod] = await Promise.all([
					import('@milkdown/crepe'),
					import('@milkdown/kit/utils'),
					import('@milkdown/crepe/theme/common/style.css'),
					import('@milkdown/crepe/theme/frame-dark.css?inline'),
					import('@milkdown/crepe/theme/frame.css?inline'),
				]);
				if (this.destroyed) return;
				loadedDarkTheme = darkMod.default;
				loadedLightTheme = lightMod.default;
				syncSharedMilkdownTheme();

				const { Crepe: CrepeCtor } = crepeMod;
				const crepe = new CrepeCtor({
					root,
					defaultValue: initialMarkdown,
					features: {
						[CrepeCtor.Feature.CodeMirror]: false,
						[CrepeCtor.Feature.Latex]: false,
						[CrepeCtor.Feature.ImageBlock]: false,
					},
					featureConfigs: {
						[CrepeCtor.Feature.BlockEdit]: {
							blockHandle: {
								getPlacement: () => 'right-start',
								getOffset: () => ({ mainAxis: 4 }),
							},
						},
						...(this.placeholder
							? {
									[CrepeCtor.Feature.Placeholder]: {
										text: this.placeholder,
										mode: 'block',
									},
								}
							: {}),
					},
				});
				const self = this as unknown as {
					_crepe: Crepe | null;
					_replaceAll?: ReplaceAllFn;
				};
				self._crepe = crepe;
				self._replaceAll = utilsMod.replaceAll as unknown as ReplaceAllFn;
				crepe.on((listener) => {
					listener.markdownUpdated((_ctx, markdown) => {
						if (markdown === this.lastMarkdown) return;
						this.lastMarkdown = markdown;
						this.$emit('update:modelValue', markdown);
					});
				});
				await crepe.create();
				if (this.destroyed) {
					crepe.destroy();
					return;
				}
				const latestValue = this.modelValue ?? '';
				if (latestValue !== initialMarkdown) {
					this.lastMarkdown = latestValue;
					crepe.editor.action(
						self._replaceAll(latestValue) as unknown as Parameters<
							Crepe['editor']['action']
						>[0],
					);
				}
				this.ready = true;
				if (this.readonly) {
					crepe.setReadonly(true);
				}
				if (this.liveChangedBlocks.length > 0) {
					this.flashChangedBlocks();
				}
			} catch {
				// Graceful fallback in headless/test DOM environments.
			}
		},
		beforeUnmount() {
			this.destroyed = true;
			window.clearTimeout(this.highlightTimer);
			const clear = (this as unknown as { _clearHighlight?: () => void })
				._clearHighlight;
			clear?.();
			const crepe = (this as unknown as { _crepe?: Crepe | null })._crepe;
			crepe?.destroy();
			(this as unknown as { _crepe: Crepe | null })._crepe = null;
			releaseSharedTheme();
		},
		methods: {
			onClick(e: MouseEvent) {
				const href = clickedExternalLink(e);
				if (!href) return;
				const selection = window.getSelection();
				if (selection && !selection.isCollapsed) return;
				void managerOpenExternalUrl(href).catch(() => undefined);
			},
			flush(): string {
				const crepe = (this as unknown as { _crepe?: Crepe | null })._crepe;
				if (!crepe || !this.ready) return this.lastMarkdown;
				const markdown = crepe.getMarkdown();
				if (markdown !== undefined && markdown !== this.lastMarkdown) {
					this.lastMarkdown = markdown;
					this.$emit('update:modelValue', markdown);
				}
				return this.lastMarkdown;
			},
			flashChangedBlocks() {
				window.clearTimeout(this.highlightTimer);
				const prevClear = (this as unknown as { _clearHighlight?: () => void })
					._clearHighlight;
				prevClear?.();
				if (this.liveChangedBlocks.length === 0) return;
				void this.$nextTick(() => {
					const root = this.$refs.root as HTMLElement | undefined;
					const pm = root?.querySelector<HTMLElement>('.ProseMirror');
					if (!pm) return;
					const clear = applyLiveBlockHighlights(pm, this.liveChangedBlocks);
					(
						this as unknown as { _clearHighlight?: () => void }
					)._clearHighlight = clear;
					this.highlightTimer = window.setTimeout(() => {
						clear();
						(
							this as unknown as { _clearHighlight?: () => void }
						)._clearHighlight = undefined;
					}, LIVE_HIGHLIGHT_MS);
				});
			},
		},
	});
</script>
