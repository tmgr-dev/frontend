import '@/assets/styles/_design-tokens.scss';
import { detectLocale, i18n, setLocale, storedLocale } from '@/i18n';
import { followStoredLocale } from '@/i18n/followStoredLocale';
import { followStoredTheme } from '@/theme/followStoredTheme';
import '@fontsource/exo-2/400.css';
import '@fontsource/exo-2/600.css';
import { createApp } from 'vue';
import App from './App.vue';

followStoredTheme();

followStoredLocale();

void setLocale(
	detectLocale({ stored: storedLocale(), browser: navigator.languages ?? [] }),
	{ persist: false },
)
	.catch(() => undefined)
	.then(() => createApp(App).use(i18n).mount('#root'));
