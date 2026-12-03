<template>
	<div
		v-if="menu.open && menu.target"
		ref="menu"
		class="open-in-menu"
		role="menu"
		:aria-label="$t('manager.openIn.menu')"
		:style="{ top: `${top}px`, left: `${left}px` }"
		@keydown="onKeydown"
	>
		<button
			v-for="item in items"
			:key="item.key"
			type="button"
			role="menuitem"
			class="open-in-item"
			:aria-disabled="busy ? 'true' : undefined"
			@click="run(item)"
		>
			{{ item.label }}
		</button>
		<p v-if="error" class="open-in-error" role="alert">{{ error }}</p>
	</div>
</template>

<script lang="ts">
	import { defineComponent } from 'vue';
	import {
		managerOpenExternalUrl,
		managerOpenPath,
		managerOpenUrlIn,
	} from '../api';
	import { closeOpenInMenu, openApps, openInMenu } from '../openInApp';

	interface MenuItem {
		key: string;
		label: string;
		run: () => Promise<unknown>;
	}

	const ERROR_KEYS: Record<string, string> = {
		'only available on macos': 'macOnly',
		'invalid link': 'invalidLink',
		'invalid path': 'invalidPath',
		'app not found': 'appNotFound',
		'not allowed from this window': 'notAllowed',
		'this file cannot be opened in the default app': 'defaultAppBlocked',
		'could not open': 'failed',
	};

	const hasFileName = (path: string): boolean =>
		/\.[^./]+$/.test(path.slice(path.lastIndexOf('/') + 1));

	const messageOf = (e: unknown): string =>
		(typeof e === 'string'
			? e
			: e instanceof Error
				? e.message
				: String(e)
		).trim();

	const MARGIN = 8;

	export default defineComponent({
		name: 'ManagerOpenInMenu',
		data() {
			return {
				menu: openInMenu,
				busy: false,
				error: '',
				top: 0,
				left: 0,
			};
		},
		computed: {
			items(): MenuItem[] {
				const target = this.menu.target;
				if (!target) return [];
				const apps = openApps.value;
				if (target.kind === 'link') {
					const url = target.value;
					const list: MenuItem[] = [
						{
							key: 'default',
							label: this.$t('manager.openIn.defaultBrowser'),
							run: () => managerOpenExternalUrl(url),
						},
					];
					for (const browser of apps?.supported ? apps.browsers : []) {
						list.push({
							key: `browser:${browser.id}`,
							label: this.$t('manager.openIn.inApp', { app: browser.label }),
							run: () => managerOpenUrlIn(url, browser.id),
						});
					}
					return list;
				}
				const path = target.value;
				const list: MenuItem[] = [];
				if (apps?.finder)
					list.push({
						key: 'reveal',
						label: this.$t('manager.openIn.revealInFinder'),
						run: () => managerOpenPath({ path, action: 'reveal' }),
					});
				for (const editor of apps?.editors ?? []) {
					list.push({
						key: `open:${editor.id}`,
						label: this.$t('manager.openIn.inApp', { app: editor.label }),
						run: () =>
							managerOpenPath({
								path,
								action: 'open_in',
								appId: editor.id,
								scope: 'item',
							}),
					});
				}
				for (const editor of hasFileName(path) ? (apps?.editors ?? []) : []) {
					list.push({
						key: `folder:${editor.id}`,
						label: this.$t('manager.openIn.folderInApp', {
							app: editor.label,
						}),
						run: () =>
							managerOpenPath({
								path,
								action: 'open_in',
								appId: editor.id,
								scope: 'folder',
							}),
					});
				}
				list.push({
					key: 'default',
					label: this.$t('manager.openIn.defaultApp'),
					run: () => managerOpenPath({ path, action: 'open_default' }),
				});
				return list;
			},
		},
		watch: {
			'menu.anchor'(anchor: HTMLElement | null) {
				if (!anchor) {
					this.detach();
					return;
				}
				this.error = '';
				this.attach();
				void this.$nextTick(() => {
					this.place();
					this.itemEls()[0]?.focus();
				});
			},
		},
		beforeUnmount() {
			this.detach();
		},
		methods: {
			itemEls(): HTMLButtonElement[] {
				const el = this.$refs.menu as HTMLElement | undefined;
				return Array.from(
					el?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? [],
				);
			},
			place() {
				const el = this.$refs.menu as HTMLElement | undefined;
				const anchor = this.menu.anchor;
				if (!el || !anchor) return;
				if (!anchor.isConnected) {
					this.close(false);
					return;
				}
				const rect = anchor.getBoundingClientRect();
				const height = el.offsetHeight;
				const width = el.offsetWidth;
				let top = rect.bottom + 4;
				if (top + height > window.innerHeight - MARGIN)
					top = Math.max(MARGIN, rect.top - height - 4);
				this.top = top;
				this.left = Math.min(
					Math.max(rect.left, MARGIN),
					window.innerWidth - width - MARGIN,
				);
			},
			attach() {
				this.detach();
				window.addEventListener('scroll', this.onScroll, true);
				window.addEventListener('keydown', this.onWindowKeydown, true);
				document.addEventListener('mousedown', this.onOutsidePointer, true);
				window.addEventListener('resize', this.onResize);
			},
			detach() {
				window.removeEventListener('scroll', this.onScroll, true);
				window.removeEventListener('keydown', this.onWindowKeydown, true);
				document.removeEventListener('mousedown', this.onOutsidePointer, true);
				window.removeEventListener('resize', this.onResize);
			},
			close(restoreFocus: boolean) {
				const anchor = this.menu.anchor;
				closeOpenInMenu();
				this.error = '';
				if (restoreFocus && anchor?.isConnected) anchor.focus();
			},
			onResize() {
				this.close(false);
			},
			onScroll(e: Event) {
				const el = this.$refs.menu as HTMLElement | undefined;
				if (e.target instanceof Node && el?.contains(e.target)) return;
				this.close(false);
			},
			onWindowKeydown(e: KeyboardEvent) {
				if (e.key !== 'Escape') return;
				e.preventDefault();
				e.stopPropagation();
				this.close(true);
			},
			onOutsidePointer(e: MouseEvent) {
				const target = e.target as Node | null;
				const el = this.$refs.menu as HTMLElement | undefined;
				if (!target || el?.contains(target)) return;
				const anchor = this.menu.anchor;
				if (
					anchor?.classList.contains('open-in-btn') &&
					anchor.contains(target)
				)
					return;
				this.close(false);
			},
			onKeydown(e: KeyboardEvent) {
				if (e.key === 'Tab') {
					this.close(false);
					return;
				}
				const items = this.itemEls();
				if (items.length === 0) return;
				const index = items.indexOf(
					document.activeElement as HTMLButtonElement,
				);
				let next = -1;
				if (e.key === 'ArrowDown') next = (index + 1) % items.length;
				else if (e.key === 'ArrowUp')
					next = (index - 1 + items.length) % items.length;
				else if (e.key === 'Home') next = 0;
				else if (e.key === 'End') next = items.length - 1;
				if (next < 0) return;
				e.preventDefault();
				items[next].focus();
			},
			async run(item: MenuItem) {
				if (this.busy) return;
				this.busy = true;
				this.error = '';
				try {
					await item.run();
					this.close(true);
				} catch (e) {
					this.error = this.errorText(e);
				} finally {
					this.busy = false;
				}
			},
			errorText(e: unknown): string {
				const message = messageOf(e);
				if (!message) return this.$t('manager.openIn.errors.failed');
				const key = ERROR_KEYS[message.toLowerCase()];
				return this.$t(`manager.openIn.errors.${key ?? 'failed'}`);
			},
		},
	});
</script>
