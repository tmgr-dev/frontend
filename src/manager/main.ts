import '@/assets/styles/_design-tokens.scss';
import { detectLocale, i18n, setLocale, storedLocale } from '@/i18n';
import { followStoredLocale } from '@/i18n/followStoredLocale';
import { followStoredTheme } from '@/theme/followStoredTheme';
import { applyEmbeddedClass, disableDragRegions } from '@/utils/embedded';
import { installSwitchTrace } from '@/utils/switchTrace';
import '@fontsource/exo-2/400.css';
import '@fontsource/exo-2/600.css';
import '@fontsource/exo-2/700.css';
import '@fontsource/exo-2/800.css';
import '@fontsource/jetbrains-mono/400.css';
import '@fontsource/jetbrains-mono/500.css';
import '@fontsource/jetbrains-mono/700.css';
import { createApp } from 'vue';
import App from './App.vue';
import { parsePopoutParams } from './chatWindow';
import { applyMacOverlayClass } from './macOverlay';

installSwitchTrace();

followStoredTheme();

applyEmbeddedClass();
disableDragRegions();
if (!parsePopoutParams().popout) {
	applyMacOverlayClass();
}

followStoredLocale();

void setLocale(
	detectLocale({ stored: storedLocale(), browser: navigator.languages ?? [] }),
	{ persist: false },
)
	.catch(() => undefined)
	.then(() => createApp(App).use(i18n).mount('#root'));
