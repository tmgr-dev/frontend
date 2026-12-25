import { i18n, setLocale, storedLocale } from '@/i18n';
import { followStoredLocale } from '@/i18n/followStoredLocale';
import { createApp } from 'vue';
import App from './App.vue';

const initial = storedLocale();
if (initial) {
	void setLocale(initial, { persist: false });
}
followStoredLocale();

createApp(App).use(i18n).mount('#root');
