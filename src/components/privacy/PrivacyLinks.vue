<template>
	<p
		class="flex flex-wrap items-center justify-center gap-x-4 gap-y-1 text-xs text-muted-foreground"
	>
		<router-link to="/privacy" class="hover:text-foreground hover:underline">
			{{ $t('settingsPages.privacyLinks.privacy') }}
		</router-link>
		<router-link to="/docs" class="hover:text-foreground hover:underline">
			{{ $t('settingsPages.privacyLinks.docs') }}
		</router-link>
		<router-link to="/docs/cli" class="hover:text-foreground hover:underline">
			{{ $t('settingsPages.privacyLinks.commandLine') }}
		</router-link>
		<a
			href="https://status.tmgr.dev"
			target="_blank"
			rel="noopener noreferrer"
			data-testid="public-status-link"
			class="inline-flex items-center gap-1.5 hover:text-foreground hover:underline"
		>
			<span
				class="h-1.5 w-1.5 shrink-0 rounded-full bg-emerald-500 dark:bg-emerald-400"
				aria-hidden="true"
			/>
			{{ $t('settingsPages.privacyLinks.status') }}
		</a>
		<button
			v-if="!desktop"
			type="button"
			class="hover:text-foreground hover:underline"
			@click="reopenChoice"
		>
			{{ $t('settingsPages.privacyLinks.cookieSettings') }}
		</button>
	</p>
</template>

<script setup lang="ts">
	import { useConsent } from '@/privacy/useConsent';
	import { isDesktopApp } from '@/utils/desktop';

	const { reopenChoice } = useConsent();
	const desktop = import.meta.env.MODE === 'desktop' || isDesktopApp();
</script>
