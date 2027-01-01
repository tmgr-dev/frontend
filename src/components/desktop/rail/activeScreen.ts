import type { TerminalHeaderState } from '@/terminal/titlebarHeader';
import { ref } from 'vue';
import type { DockedScreen } from './railState';

export const activeScreen = ref<DockedScreen | null>(null);
export const poppedScreens = ref<DockedScreen[]>([]);
export const pendingDecisions = ref(0);
export const pendingOutbox = ref(0);
export const pendingDecisionFocusId = ref<string | null>(null);
export const terminalTitle = ref('');
export const terminalHeader = ref<TerminalHeaderState | null>(null);
