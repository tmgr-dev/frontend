import type { DecisionsTabsState } from '@/decisions/titlebarTabs';
import { ref } from 'vue';
import type { DockedScreen } from './railState';

export const activeScreen = ref<DockedScreen | null>(null);
export const poppedScreens = ref<DockedScreen[]>([]);
export const pendingDecisions = ref(0);
export const pendingOutbox = ref(0);
export const terminalTitle = ref('');
export const decisionsTabs = ref<DecisionsTabsState | null>(null);
