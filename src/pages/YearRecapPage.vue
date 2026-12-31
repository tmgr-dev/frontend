<template>
	<div
		class="flex min-h-screen items-center justify-center bg-[#0a0a0c] text-[#f4f4f5]"
	>
		<YearRecapStories
			v-if="recap && recap.available"
			:recap="recap"
			:initial-slide="initialSlide"
			:auto-export="autoExport"
			@close="handleClose"
		/>

		<div
			v-else-if="loading"
			class="flex flex-col items-center gap-4 px-6 text-center"
		>
			<div
				class="h-12 w-12 animate-spin rounded-full border-2 border-[#f75e54]/30 border-t-[#f75e54]"
			/>
			<p class="text-sm font-medium text-[#f4f4f5]/75">
				{{ $t('recap.page.loading', { year }) }}
			</p>
		</div>

		<div
			v-else
			class="mx-4 flex max-w-md flex-col items-center rounded-3xl border border-white/10 bg-[#19191c] p-8 text-center shadow-2xl"
		>
			<div
				class="mb-4 flex h-14 w-14 items-center justify-center rounded-2xl border border-[#f75e54]/35 bg-[#f75e54]/15 text-[#ffa096]"
			>
				<Sparkles class="h-7 w-7" />
			</div>
			<h1 class="text-xl font-bold text-[#f4f4f5]">
				{{ $t('recap.page.unavailableTitle', { year }) }}
			</h1>
			<p class="mt-2 text-sm text-[#f4f4f5]/65">
				{{ $t('recap.page.unavailableSubtitle', { year }) }}
			</p>
			<button
				type="button"
				class="mt-6 inline-flex items-center gap-2 rounded-xl bg-[#f75e54] px-5 py-2.5 text-sm font-bold text-white transition hover:bg-[#df312f]"
				@click="handleClose"
			>
				{{ $t('recap.page.backToApp') }}
			</button>
		</div>
	</div>
</template>

<script lang="ts">
	import {
		DEFAULT_RECAP_YEAR,
		getYearRecap,
		type YearRecap,
	} from '@/actions/tmgr/recap';
	import YearRecapStories from '@/components/recap/YearRecapStories.vue';
	import { setDocumentTitle } from '@/composable/useDocumentTitle';
	import { t } from '@/i18n';
	import { Sparkles } from 'lucide-vue-next';
	import { computed, defineComponent, onMounted, ref, watch } from 'vue';
	import { useRoute, useRouter } from 'vue-router';

	export default defineComponent({
		name: 'YearRecapPage',
		components: {
			Sparkles,
			YearRecapStories,
		},
		setup() {
			const route = useRoute();
			const router = useRouter();

			const year = computed(() => {
				const parsed = Number(route.params.year);
				return Number.isInteger(parsed) && parsed >= 2020 && parsed <= 2100
					? parsed
					: DEFAULT_RECAP_YEAR;
			});

			const initialSlide = computed(() => {
				const parsed = Number(route.query.slide);
				return Number.isInteger(parsed) && parsed >= 0 ? parsed : 0;
			});

			const autoExport = computed<'video' | 'slide' | null>(() => {
				const value = route.query.export;
				if (value === 'video' || value === 'slide') return value;
				return null;
			});

			const loading = ref(true);
			const recap = ref<YearRecap | null>(null);

			const load = async () => {
				loading.value = true;
				setDocumentTitle(t('recap.page.title', { year: year.value }));
				recap.value = await getYearRecap(year.value);
				loading.value = false;
			};

			const handleClose = () => {
				if (window.history.length > 1) {
					router.back();
				} else {
					router.push('/app');
				}
			};

			watch(year, () => {
				void load();
			});

			onMounted(() => {
				void load();
			});

			return {
				year,
				initialSlide,
				autoExport,
				loading,
				recap,
				handleClose,
			};
		},
	});
</script>
