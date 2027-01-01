<template>
	<div
		data-testid="desktop-shell-layout"
		data-desktop-shell
		class="grid h-screen w-screen grid-rows-[1fr_var(--statusbar-h)] overflow-hidden"
	>
		<div class="flex min-h-0 min-w-0 overflow-hidden">
			<slot name="rail" />
			<slot name="docked" />
			<div
				data-testid="desktop-shell-main"
				class="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden"
			>
				<slot />
			</div>
		</div>
		<slot name="statusbar" />
	</div>
</template>

<script setup lang="ts"></script>
