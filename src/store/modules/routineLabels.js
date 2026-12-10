import {
	createRoutineLabel,
	deleteRoutineLabel,
	getRoutineLabels,
	updateRoutineLabel,
} from '@/actions/tmgr/routine-labels';

let loadSeq = 0;
let committedSeq = 0;
const byPosition = (a, b) => (a.position ?? 0) - (b.position ?? 0);

const routineLabelsModule = {
	namespaced: true,
	state: () => ({ labels: [], loaded: false }),

	mutations: {
		reset(state) {
			state.labels = [];
			state.loaded = false;
		},
		setLabels(state, labels) {
			state.labels = [...labels].sort(byPosition);
			state.loaded = true;
		},
		upsert(state, label) {
			const i = state.labels.findIndex((l) => l.id === label.id);
			if (i >= 0) state.labels.splice(i, 1, label);
			else state.labels.push(label);
			state.labels.sort(byPosition);
		},
		remove(state, id) {
			state.labels = state.labels.filter((l) => l.id !== id);
		},
	},

	actions: {
		async load({ commit, rootState }) {
			const generation = rootState?.sessionGeneration;
			const seq = ++loadSeq;
			const labels = await getRoutineLabels();
			if (rootState?.sessionGeneration !== generation || seq !== loadSeq)
				return;
			commit('setLabels', labels);
		},
		async create({ commit }, payload) {
			const label = await createRoutineLabel(payload);
			commit('upsert', label);
			return label;
		},
		async update({ commit, dispatch }, { id, ...patch }) {
			const label = await updateRoutineLabel(id, patch);
			commit('upsert', label);
			await dispatch('refreshEntries');
			return label;
		},
		async remove({ commit, dispatch }, id) {
			await deleteRoutineLabel(id);
			commit('remove', id);
			await dispatch('refreshEntries');
		},
		async refreshEntries({ dispatch, rootState }) {
			const range = rootState?.dailyRoutines?.lastRange;
			if (range?.from && range?.to)
				await dispatch('dailyRoutines/loadRange', range, { root: true });
		},
	},
};

export default routineLabelsModule;
