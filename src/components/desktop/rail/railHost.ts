import { ref } from 'vue';
import { readRailCollapsed } from './railState';

export const railBottomEl = ref<HTMLElement | null>(null);
export const railCollapsed = ref(readRailCollapsed());
