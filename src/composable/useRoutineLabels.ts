import type { RoutineLabel } from '@/types/dailyRoutine';
import {
	effectiveLabels,
	primaryColor,
	type LabelCarrier,
} from '@/utils/dailyRoutines/categoryMap';
import { computed } from 'vue';
import { useStore } from 'vuex';

export function useRoutineLabels() {
	const store = useStore();
	const userLabels = computed<RoutineLabel[]>(
		() => store.state.routineLabels?.labels ?? [],
	);
	return {
		userLabels,
		labelsOf: (entry: LabelCarrier) => effectiveLabels(entry, userLabels.value),
		colorOf: (entry: LabelCarrier) => primaryColor(entry, userLabels.value),
	};
}
