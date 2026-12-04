import { ref } from 'vue';
import type { DockedScreen } from './railState';

export const activeScreen = ref<DockedScreen | null>(null);
export const poppedScreens = ref<DockedScreen[]>([]);
