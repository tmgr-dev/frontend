<template>
	<div
		class="fixed inset-0 z-50 flex items-center justify-center overflow-hidden bg-[#0a0a0c] text-[#f4f4f5] select-none"
		role="dialog"
		aria-modal="true"
		:aria-label="$t('recap.page.title', { year: recap.year })"
	>
		<!-- Ambient backdrop glow -->
		<div
			class="pointer-events-none absolute inset-0 opacity-60 transition-all duration-700"
			:style="backdropGlowStyle"
		/>

		<!-- Centered 9:16 Story Stage -->
		<div
			class="relative flex h-full w-full max-w-[460px] flex-col overflow-hidden bg-[#111113] shadow-[0_24px_90px_rgba(0,0,0,0.8)] sm:h-[min(92vh,840px)] sm:rounded-[28px] sm:border sm:border-white/10"
			@pointerdown="handleStagePointerDown"
			@pointerup="handleStagePointerUp"
			@pointercancel="handleStagePointerCancel"
			@pointerleave="handleStagePointerCancel"
		>
			<!-- Internal coral glow -->
			<div
				class="pointer-events-none absolute inset-0 transition-all duration-700"
				:style="cardGlowStyle"
			/>

			<!-- Top Progress Segments -->
			<div class="relative z-20 flex items-center gap-1.5 px-4 pt-3.5">
				<button
					v-for="slide in slides"
					:key="slide.id"
					type="button"
					class="h-1 flex-1 overflow-hidden rounded-full bg-white/20 transition-opacity hover:bg-white/30"
					:aria-label="`${slide.index + 1} / ${slide.total}`"
					@pointerdown.stop
					@click.stop="goToSlide(slide.index)"
				>
					<div
						class="h-full rounded-full bg-[#f4f4f5] transition-none"
						:style="{ width: `${segmentFill(slide.index)}%` }"
					/>
				</button>
			</div>

			<!-- Top Chrome Bar -->
			<div
				class="relative z-20 flex items-center justify-between px-4 pt-3 pb-1"
				@pointerdown.stop
				@click.stop
			>
				<div
					class="inline-flex items-center gap-1.5 rounded-full border border-[#f75e54]/40 bg-[#f75e54]/15 px-3 py-1 font-mono text-[11px] font-bold tracking-wider text-[#ffa096]"
				>
					<Sparkles class="h-3.5 w-3.5 text-[#f75e54]" />
					<span>{{ $t('recap.slides.badge', { year: recap.year }) }}</span>
				</div>

				<div class="flex items-center gap-1.5">
					<button
						type="button"
						class="flex h-8 w-8 items-center justify-center rounded-full bg-white/10 text-[#f4f4f5] transition hover:bg-white/20"
						:aria-label="
							isMuted ? $t('recap.controls.unmute') : $t('recap.controls.mute')
						"
						@click="toggleMute"
					>
						<VolumeX v-if="isMuted" class="h-4 w-4" />
						<Volume2 v-else class="h-4 w-4" />
					</button>
					<button
						type="button"
						class="flex h-8 w-8 items-center justify-center rounded-full bg-white/10 text-[#f4f4f5] transition hover:bg-white/20"
						:aria-label="
							isPaused ? $t('recap.controls.play') : $t('recap.controls.pause')
						"
						@click="togglePause"
					>
						<Play v-if="isPaused" class="h-4 w-4 fill-current" />
						<Pause v-else class="h-4 w-4 fill-current" />
					</button>
					<button
						type="button"
						class="flex h-8 w-8 items-center justify-center rounded-full bg-white/10 text-[#f4f4f5] transition hover:bg-white/20"
						:aria-label="$t('recap.controls.close')"
						@click="$emit('close')"
					>
						<X class="h-4 w-4" />
					</button>
				</div>
			</div>

			<!-- Slide Body -->
			<div
				class="relative z-10 flex flex-1 flex-col justify-center overflow-hidden px-6 py-4"
			>
				<!-- SLIDE 1: INTRO -->
				<div
					v-if="currentSlide.id === 'intro'"
					:key="'intro'"
					class="recap-slide-enter flex flex-col items-center text-center"
				>
					<div
						class="mb-6 flex h-32 w-32 items-center justify-center rounded-[28px] border border-[#f75e54]/45 bg-[#f75e54]/12 shadow-[0_0_50px_rgba(247,94,84,0.22)]"
					>
						<RecapManulSprite :height="112" />
					</div>

					<h1 class="text-4xl font-extrabold tracking-tight text-[#f4f4f5]">
						{{ $t('recap.slides.introTitle', { year: recap.year }) }}
					</h1>
					<p class="mt-2 text-2xl font-bold text-[#ffa096]">
						{{ recap.user.name }}
					</p>
					<p class="mt-3 max-w-xs text-sm text-[#f4f4f5]/65">
						{{ $t('recap.slides.introSubtitle') }}
					</p>

					<div
						class="mt-8 w-full max-w-[260px] rounded-2xl border border-white/10 bg-[#19191c] px-6 py-5"
					>
						<div
							class="text-5xl font-black tracking-tight text-[#f75e54] tabular-nums"
						>
							{{ formatInt(animatedActiveDays) }}
						</div>
						<div
							class="mt-1 font-mono text-xs font-semibold tracking-widest text-[#f4f4f5]/60 uppercase"
						>
							{{ $t('recap.slides.activeDays') }}
						</div>
					</div>
				</div>

				<!-- SLIDE 2: COMPLETED TASKS -->
				<div
					v-else-if="currentSlide.id === 'tasks'"
					:key="'tasks'"
					class="recap-slide-enter flex flex-col"
				>
					<span
						class="font-mono text-xs font-bold tracking-widest text-[#f75e54] uppercase"
					>
						{{ $t('recap.slides.tasksEyebrow') }}
					</span>
					<div
						class="mt-2 text-7xl font-black tracking-tighter text-[#f4f4f5] tabular-nums"
					>
						{{ formatInt(animatedTasksCompleted) }}
					</div>
					<div class="mt-1 text-2xl font-bold text-[#f4f4f5]">
						{{ $t('recap.slides.tasksLabel') }}
					</div>
					<p class="mt-2 text-sm text-[#f4f4f5]/65">
						{{
							$t('recap.slides.tasksCreated', {
								count: formatInt(recap.tasks.created),
							})
						}}
					</p>

					<div class="mt-8 grid grid-cols-2 gap-3">
						<div
							class="rounded-2xl border border-[#f75e54]/40 bg-[#f75e54]/12 p-4"
						>
							<div
								class="font-mono text-[10px] font-bold tracking-wider text-[#ffa096] uppercase"
							>
								{{ $t('recap.slides.busiestMonth') }}
							</div>
							<div class="mt-2 truncate text-xl font-extrabold text-[#f4f4f5]">
								{{ busiestMonthLabel }}
							</div>
							<div
								v-if="recap.tasks.busiest_month"
								class="mt-1 text-xs font-semibold text-[#f4f4f5]/70"
							>
								{{ formatInt(recap.tasks.busiest_month.count) }}
								{{ $t('recap.slides.tasksUnit') }}
							</div>
						</div>

						<div class="rounded-2xl border border-white/10 bg-[#19191c] p-4">
							<div
								class="font-mono text-[10px] font-bold tracking-wider text-[#f4f4f5]/50 uppercase"
							>
								{{ $t('recap.slides.busiestDay') }}
							</div>
							<div class="mt-2 truncate text-xl font-extrabold text-[#f4f4f5]">
								{{ busiestDayLabel }}
							</div>
							<div
								v-if="recap.tasks.busiest_day"
								class="mt-1 text-xs font-bold text-[#f75e54]"
							>
								{{ formatInt(recap.tasks.busiest_day.count) }}
								{{ $t('recap.slides.tasksUnit') }}
							</div>
						</div>
					</div>
				</div>

				<!-- SLIDE 3: FOCUS & TIME -->
				<div
					v-else-if="currentSlide.id === 'focus'"
					:key="'focus'"
					class="recap-slide-enter flex flex-col"
				>
					<span
						class="font-mono text-xs font-bold tracking-widest text-[#f75e54] uppercase"
					>
						{{ $t('recap.slides.focusEyebrow') }}
					</span>
					<div
						class="mt-2 text-7xl font-black tracking-tighter text-[#f4f4f5] tabular-nums"
					>
						{{ formatDecimal(animatedFocusHours)
						}}<span class="text-[#f75e54]">{{
							$t('recap.slides.focusHoursUnit')
						}}</span>
					</div>
					<div class="mt-1 text-2xl font-bold text-[#f4f4f5]">
						{{ $t('recap.slides.focusLabel') }}
					</div>

					<div
						class="mt-6 rounded-2xl border border-[#f75e54]/40 bg-[#f75e54]/12 px-4 py-3.5 text-sm font-bold text-[#ffa096]"
					>
						{{
							$t('recap.slides.workWeeks', {
								weeks: formatDecimal(recap.focus.work_weeks_equivalent),
							})
						}}
					</div>

					<div class="mt-4 grid grid-cols-2 gap-3">
						<div class="rounded-2xl border border-white/10 bg-[#19191c] p-4">
							<div
								class="font-mono text-[10px] font-bold tracking-wider text-[#f4f4f5]/50 uppercase"
							>
								{{ $t('recap.slides.sessionsLabel') }}
							</div>
							<div
								class="mt-2 text-3xl font-extrabold text-[#f4f4f5] tabular-nums"
							>
								{{ formatInt(animatedFocusSessions) }}
							</div>
						</div>
						<div class="rounded-2xl border border-white/10 bg-[#19191c] p-4">
							<div
								class="font-mono text-[10px] font-bold tracking-wider text-[#f4f4f5]/50 uppercase"
							>
								{{ $t('recap.slides.avgSessionLabel') }}
							</div>
							<div
								class="mt-2 text-3xl font-extrabold text-[#f75e54] tabular-nums"
							>
								{{ formatInt(animatedAvgSession) }}
								<span class="text-base font-bold text-[#f4f4f5]/70">{{
									$t('recap.slides.minutesUnit')
								}}</span>
							</div>
						</div>
					</div>
				</div>

				<!-- SLIDE 4: YOUR RHYTHM (PEAK HOUR + 24H ENERGY) -->
				<div
					v-else-if="currentSlide.id === 'rhythm'"
					:key="'rhythm'"
					class="recap-slide-enter flex flex-col"
				>
					<span
						class="font-mono text-xs font-bold tracking-widest text-[#f75e54] uppercase"
					>
						{{ $t('recap.slides.rhythmEyebrow') }}
					</span>
					<div class="mt-2 text-4xl font-black tracking-tight text-[#f4f4f5]">
						{{ $t(`recap.slides.archetypes.${recap.rhythm.archetype}`) }}
					</div>

					<div
						class="mt-5 rounded-2xl border border-[#f75e54]/40 bg-[#f75e54]/12 p-4"
					>
						<div
							class="font-mono text-[10px] font-bold tracking-wider text-[#ffa096] uppercase"
						>
							{{ $t('recap.slides.peakHourLabel') }}
						</div>
						<div
							class="mt-1 font-mono text-4xl font-black text-[#f4f4f5] tabular-nums"
						>
							{{ formatHour(recap.rhythm.peak_hour) }}
						</div>
					</div>

					<!-- 24-hour energy bar chart -->
					<div
						class="mt-5 rounded-2xl border border-white/10 bg-[#19191c] px-3.5 pt-4 pb-3.5"
					>
						<div
							class="mb-3 font-mono text-[10px] font-bold tracking-wider text-[#f4f4f5]/50 uppercase"
						>
							{{ $t('recap.slides.energy24hLabel') }}
						</div>
						<div class="flex h-36 items-end justify-between gap-[3px]">
							<div
								v-for="bar in hourBars"
								:key="bar.hour"
								class="flex h-full flex-1 items-end"
							>
								<div
									class="w-full rounded-t transition-all duration-700"
									:class="
										bar.isPeak
											? 'bg-gradient-to-t from-[#df312f] to-[#f75e54] shadow-[0_0_16px_rgba(247,94,84,0.5)]'
											: 'bg-white/20'
									"
									:style="{ height: `${bar.heightPct}%` }"
								/>
							</div>
						</div>
						<div
							class="mt-2 flex items-center justify-between font-mono text-[10px] font-bold text-[#f4f4f5]/50"
						>
							<span>00</span>
							<span>06</span>
							<span>12</span>
							<span>18</span>
							<span>23</span>
						</div>
					</div>
				</div>

				<!-- SLIDE 5: FAVORITE WEEKDAY (7-DAY BAR CHART) -->
				<div
					v-else-if="currentSlide.id === 'weekdays'"
					:key="'weekdays'"
					class="recap-slide-enter flex flex-col"
				>
					<span
						class="font-mono text-xs font-bold tracking-widest text-[#f75e54] uppercase"
					>
						{{ $t('recap.slides.weekdaysEyebrow') }}
					</span>
					<div class="mt-2 text-5xl font-black tracking-tight text-[#f4f4f5]">
						{{ favoriteWeekdayFull }}
					</div>
					<p class="mt-2 text-sm text-[#f4f4f5]/65">
						{{ $t('recap.slides.weekdaysSubtitle') }}
					</p>

					<!-- 7-day vertical bar chart -->
					<div
						class="mt-7 rounded-2xl border border-white/10 bg-[#19191c] px-4 pt-6 pb-4"
					>
						<div class="flex h-48 items-end justify-between gap-2">
							<div
								v-for="bar in weekdayBars"
								:key="bar.label"
								class="flex h-full flex-1 flex-col items-center justify-end gap-2"
							>
								<div class="flex w-full flex-1 items-end justify-center">
									<div
										class="w-full max-w-[32px] rounded-t-lg transition-all duration-700"
										:class="
											bar.isFavorite
												? 'bg-gradient-to-t from-[#df312f] to-[#f75e54] shadow-[0_0_20px_rgba(247,94,84,0.45)]'
												: 'bg-white/20'
										"
										:style="{ height: `${bar.heightPct}%` }"
									/>
								</div>
								<span
									class="text-[11px] font-bold"
									:class="
										bar.isFavorite ? 'text-[#ffa096]' : 'text-[#f4f4f5]/55'
									"
								>
									{{ bar.label }}
								</span>
							</div>
						</div>
					</div>
				</div>

				<!-- SLIDE 5: DAILY ROUTINES & STREAK -->
				<div
					v-else-if="currentSlide.id === 'routines'"
					:key="'routines'"
					class="recap-slide-enter flex flex-col"
				>
					<span
						class="font-mono text-xs font-bold tracking-widest text-[#f75e54] uppercase"
					>
						{{ $t('recap.slides.routinesEyebrow') }}
					</span>
					<div
						class="mt-2 text-7xl font-black tracking-tighter text-[#f4f4f5] tabular-nums"
					>
						{{ formatInt(animatedRoutineCompletions) }}
					</div>
					<div class="mt-1 text-2xl font-bold text-[#f4f4f5]">
						{{ $t('recap.slides.routinesLabel') }}
					</div>

					<div
						class="mt-7 rounded-2xl border border-[#f75e54]/45 bg-[#f75e54]/14 p-5"
					>
						<div
							class="font-mono text-[11px] font-bold tracking-wider text-[#ffa096] uppercase"
						>
							{{ $t('recap.slides.longestStreakLabel') }}
						</div>
						<div class="mt-1.5 text-5xl font-black text-[#f4f4f5] tabular-nums">
							{{ formatInt(animatedLongestStreak) }}
							<span class="text-xl font-bold text-[#ffa096]">{{
								$t('recap.slides.daysUnit')
							}}</span>
						</div>
					</div>

					<div
						v-if="recap.routines.top_routine_title"
						class="mt-4 rounded-2xl border border-white/10 bg-[#19191c] p-5"
					>
						<div
							class="font-mono text-[11px] font-bold tracking-wider text-[#f4f4f5]/50 uppercase"
						>
							{{ $t('recap.slides.topRoutineLabel') }}
						</div>
						<div class="mt-1.5 text-xl font-bold text-[#f4f4f5]">
							{{ recap.routines.top_routine_title }}
						</div>
					</div>
				</div>

				<!-- SLIDE 7: TOP WORKSPACE & PROJECTS -->
				<div
					v-else-if="currentSlide.id === 'top'"
					:key="'top'"
					class="recap-slide-enter flex flex-col gap-4"
				>
					<span
						class="font-mono text-xs font-bold tracking-widest text-[#f75e54] uppercase"
					>
						{{ $t('recap.slides.topEyebrow') }}
					</span>

					<div
						v-if="recap.top.workspace"
						class="rounded-2xl border border-[#f75e54]/40 bg-[#f75e54]/12 p-5"
					>
						<div
							class="font-mono text-[10px] font-bold tracking-wider text-[#ffa096] uppercase"
						>
							{{ $t('recap.slides.topWorkspaceLabel') }}
						</div>
						<div class="mt-1.5 truncate text-3xl font-extrabold text-[#f4f4f5]">
							{{ recap.top.workspace.name }}
						</div>
						<div class="mt-1 text-xs font-semibold text-[#f4f4f5]/70">
							{{ formatInt(recap.top.workspace.tasks_completed) }}
							{{ $t('recap.slides.tasksUnit') }}
						</div>
					</div>

					<div class="rounded-2xl border border-white/10 bg-[#19191c] p-5">
						<div
							class="font-mono text-[10px] font-bold tracking-wider text-[#f4f4f5]/50 uppercase"
						>
							{{ $t('recap.slides.topProjectsLabel') }}
						</div>
						<div class="space-y-3 mt-3.5">
							<div
								v-for="(cat, idx) in topCategories"
								:key="cat.id"
								class="space-y-1.5"
							>
								<div
									class="flex items-center justify-between text-xs font-bold"
								>
									<span class="truncate pr-2 text-[#f4f4f5]"
										>{{ idx + 1 }}. {{ cat.name }}</span
									>
									<span class="font-mono text-[#ffa096] tabular-nums">{{
										formatInt(cat.tasks_completed)
									}}</span>
								</div>
								<div
									class="h-2.5 w-full overflow-hidden rounded-full bg-white/10"
								>
									<div
										class="h-full rounded-full transition-all duration-700"
										:class="idx === 0 ? 'bg-[#f75e54]' : 'bg-[#ffa096]/80'"
										:style="{ width: `${cat.widthPct}%` }"
									/>
								</div>
							</div>
						</div>
					</div>
				</div>

				<!-- SLIDE 8: DEDICATED ACTIVITY HEATMAP -->
				<div
					v-else-if="currentSlide.id === 'heatmap'"
					:key="'heatmap'"
					class="recap-slide-enter flex flex-col gap-3.5"
				>
					<span
						class="font-mono text-xs font-bold tracking-widest text-[#f75e54] uppercase"
					>
						{{ $t('recap.slides.heatmapEyebrow') }}
					</span>
					<h2 class="text-3xl font-black tracking-tight text-[#f4f4f5]">
						{{ $t('recap.slides.heatmapLabel', { year: recap.year }) }}
					</h2>

					<div
						class="space-y-3 rounded-2xl border border-white/10 bg-[#19191c] p-4"
					>
						<div>
							<div
								v-if="heatmapSecondHalfCells.length > 0"
								class="mb-1.5 font-mono text-[10px] font-bold tracking-wider text-[#f4f4f5]/45 uppercase"
							>
								{{ $t('recap.slides.heatmapFirstHalf') }}
							</div>
							<div class="grid grid-flow-col grid-rows-7 gap-[3px]">
								<div
									v-for="(cell, idx) in heatmapFirstHalfCells"
									:key="`h1-${idx}`"
									class="aspect-square rounded-[3px]"
									:style="{ backgroundColor: cell.color }"
								/>
							</div>
						</div>

						<div v-if="heatmapSecondHalfCells.length > 0">
							<div
								class="mb-1.5 font-mono text-[10px] font-bold tracking-wider text-[#f4f4f5]/45 uppercase"
							>
								{{ $t('recap.slides.heatmapSecondHalf') }}
							</div>
							<div class="grid grid-flow-col grid-rows-7 gap-[3px]">
								<div
									v-for="(cell, idx) in heatmapSecondHalfCells"
									:key="`h2-${idx}`"
									class="aspect-square rounded-[3px]"
									:style="{ backgroundColor: cell.color }"
								/>
							</div>
						</div>
					</div>

					<div class="grid grid-cols-2 gap-3">
						<div
							class="rounded-2xl border border-[#f75e54]/40 bg-[#f75e54]/12 p-4"
						>
							<div
								class="font-mono text-[10px] font-bold tracking-wider text-[#ffa096] uppercase"
							>
								{{ $t('recap.slides.activeDays') }}
							</div>
							<div
								class="mt-1.5 text-3xl font-black text-[#f4f4f5] tabular-nums"
							>
								{{ formatInt(animatedActiveDays) }}
							</div>
						</div>

						<div class="rounded-2xl border border-white/10 bg-[#19191c] p-4">
							<div
								class="font-mono text-[10px] font-bold tracking-wider text-[#f4f4f5]/50 uppercase"
							>
								{{ $t('recap.slides.busiestDay') }}
							</div>
							<div
								class="mt-1.5 truncate text-xl font-extrabold text-[#f4f4f5]"
							>
								{{ busiestDayLabel }}
							</div>
							<div
								v-if="recap.tasks.busiest_day"
								class="mt-0.5 text-xs font-bold text-[#f75e54]"
							>
								{{ formatInt(recap.tasks.busiest_day.count) }}
								{{ $t('recap.slides.tasksUnit') }}
							</div>
						</div>
					</div>
				</div>

				<!-- SLIDE 9: FINALE PERSONA CARD -->
				<div
					v-else-if="currentSlide.id === 'finale'"
					:key="'finale'"
					class="recap-slide-enter flex flex-col items-center text-center"
				>
					<RecapManulSprite :height="88" class="mb-3" />
					<span
						class="font-mono text-xs font-bold tracking-widest text-[#f75e54] uppercase"
					>
						{{ $t('recap.slides.finaleEyebrow', { year: recap.year }) }}
					</span>
					<h2
						class="mt-2 text-3xl font-black tracking-tight text-[#f4f4f5] sm:text-4xl"
					>
						{{ personaTitle }}
					</h2>
					<p class="mt-2 max-w-xs text-sm text-[#f4f4f5]/70">
						{{ personaTagline }}
					</p>

					<div class="mt-6 grid w-full grid-cols-2 gap-3 text-left">
						<div
							v-for="pill in finalePills"
							:key="pill.label"
							class="rounded-2xl border p-4"
							:class="
								pill.accent
									? 'border-[#f75e54]/45 bg-[#f75e54]/14'
									: 'border-white/10 bg-[#19191c]'
							"
						>
							<div
								class="font-mono text-[10px] font-bold tracking-wider uppercase"
								:class="pill.accent ? 'text-[#ffa096]' : 'text-[#f4f4f5]/50'"
							>
								{{ pill.label }}
							</div>
							<div
								class="mt-1.5 truncate text-2xl font-extrabold text-[#f4f4f5] tabular-nums"
							>
								{{ pill.value }}
							</div>
						</div>
					</div>

					<div
						class="mt-6 font-mono text-xs font-semibold tracking-wider text-[#f4f4f5]/45"
					>
						tmgr.dev · #TMGR{{ recap.year }}
					</div>
				</div>
			</div>

			<!-- Export Ready Gesture Fallback Banner (e.g. mobile Safari ?export=video) -->
			<div
				v-if="pendingDownload"
				class="relative z-30 mx-4 mb-2 rounded-2xl border border-[#f75e54]/50 bg-[#19191c] p-3 shadow-lg"
				@pointerdown.stop
				@click.stop
			>
				<div class="flex items-center justify-between gap-2">
					<div class="min-w-0">
						<div class="text-xs font-bold text-[#ffa096]">
							{{ $t('recap.controls.downloadReady') }}
						</div>
						<div class="truncate text-xs text-[#f4f4f5]/75">
							{{
								$t('recap.controls.tapToDownload', {
									filename: pendingDownload.filename,
								})
							}}
						</div>
					</div>
					<button
						type="button"
						class="shrink-0 rounded-xl bg-[#f75e54] px-3.5 py-2 text-xs font-bold text-white transition hover:bg-[#df312f]"
						@click="triggerPendingDownload"
					>
						<Download class="h-4 w-4" />
					</button>
				</div>
			</div>

			<!-- Export Error Banner -->
			<div
				v-if="exportError"
				class="relative z-30 mx-4 mb-2 rounded-xl border border-red-500/40 bg-red-500/15 px-3 py-2 text-xs text-red-200"
				@pointerdown.stop
				@click.stop
			>
				{{ exportError }}
			</div>

			<!-- Bottom Export Action Bar -->
			<div
				class="relative z-20 border-t border-white/10 bg-[#111113]/95 px-4 pt-3 pb-4 backdrop-blur"
				@pointerdown.stop
				@click.stop
			>
				<div v-if="exportingVideo" class="space-y-2">
					<div class="flex items-center justify-between text-xs font-semibold">
						<span class="text-[#ffa096]">
							{{
								$t('recap.controls.exportingVideo', {
									percent: videoProgress,
								})
							}}
						</span>
						<button
							type="button"
							class="rounded-lg bg-white/10 px-2.5 py-1 text-xs font-semibold text-[#f4f4f5] transition hover:bg-white/20"
							@click="cancelVideoExport"
						>
							{{ $t('recap.controls.cancelExport') }}
						</button>
					</div>
					<div class="h-2 w-full overflow-hidden rounded-full bg-white/10">
						<div
							class="h-full rounded-full bg-gradient-to-r from-[#df312f] to-[#f75e54] transition-all duration-150"
							:style="{ width: `${videoProgress}%` }"
						/>
					</div>
				</div>

				<div v-else class="grid grid-cols-2 gap-2.5">
					<button
						type="button"
						:disabled="savingSlide"
						class="flex items-center justify-center gap-2 rounded-xl border border-white/15 bg-[#19191c] px-3 py-2.5 text-xs font-bold text-[#f4f4f5] transition hover:border-white/30 hover:bg-white/10 disabled:opacity-50"
						@click="handleSaveSlide"
					>
						<ImageDown class="h-4 w-4 shrink-0 text-[#ffa096]" />
						<span class="truncate">{{
							savingSlide
								? $t('recap.controls.savingSlide')
								: $t('recap.controls.saveSlide')
						}}</span>
					</button>

					<button
						type="button"
						:disabled="savingSlide"
						class="flex items-center justify-center gap-2 rounded-xl bg-gradient-to-r from-[#df312f] to-[#f75e54] px-3 py-2.5 text-xs font-bold text-white shadow-[0_6px_20px_rgba(247,94,84,0.35)] transition hover:brightness-110 disabled:opacity-50"
						@click="handleExportVideo"
					>
						<Film class="h-4 w-4 shrink-0" />
						<span class="truncate">{{ $t('recap.controls.exportVideo') }}</span>
					</button>
				</div>
			</div>
		</div>
	</div>
</template>

<script lang="ts">
	import type { YearRecap } from '@/actions/tmgr/recap';
	import RecapManulSprite from '@/components/recap/RecapManulSprite.vue';
	import { currentLocale, t } from '@/i18n';
	import {
		buildRecapSlides,
		exportRecapSlidePng,
		pickSupportedVideoMimeType,
		renderRecapSlideToPngBlob,
		renderRecapVideoBlob,
		resolveRecapLocale,
		shareOrDownloadBlob,
		type RecapExportResult,
	} from '@/utils/recapExporter';
	import { createRecapMusicPlayer } from '@/utils/recapMusic';
	import {
		Download,
		Film,
		ImageDown,
		Pause,
		Play,
		Sparkles,
		Volume2,
		VolumeX,
		X,
	} from 'lucide-vue-next';
	import {
		computed,
		defineComponent,
		onMounted,
		onUnmounted,
		ref,
		watch,
		type PropType,
	} from 'vue';

	const SLIDE_DURATION_MS = 5500;
	const HOLD_PAUSE_DELAY_MS = 180;

	const MONTHS_EN = [
		'January',
		'February',
		'March',
		'April',
		'May',
		'June',
		'July',
		'August',
		'September',
		'October',
		'November',
		'December',
	];
	const MONTHS_RU = [
		'Январь',
		'Февраль',
		'Март',
		'Апрель',
		'Май',
		'Июнь',
		'Июль',
		'Август',
		'Сентябрь',
		'Октябрь',
		'Ноябрь',
		'Декабрь',
	];
	const WEEKDAYS_SHORT_EN = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
	const WEEKDAYS_SHORT_RU = ['Пн', 'Вт', 'Ср', 'Чт', 'Пт', 'Сб', 'Вс'];
	const WEEKDAYS_FULL_EN = [
		'Monday',
		'Tuesday',
		'Wednesday',
		'Thursday',
		'Friday',
		'Saturday',
		'Sunday',
	];
	const WEEKDAYS_FULL_RU = [
		'Понедельник',
		'Вторник',
		'Среда',
		'Четверг',
		'Пятница',
		'Суббота',
		'Воскресенье',
	];

	export default defineComponent({
		name: 'YearRecapStories',
		components: {
			Download,
			Film,
			ImageDown,
			Pause,
			Play,
			RecapManulSprite,
			Sparkles,
			Volume2,
			VolumeX,
			X,
		},
		props: {
			recap: {
				type: Object as PropType<YearRecap>,
				required: true,
			},
			initialSlide: {
				type: Number,
				default: 0,
			},
			autoExport: {
				type: String as PropType<'video' | 'slide' | null>,
				default: null,
			},
		},
		emits: ['close'],
		setup(props, { emit }) {
			const slides = computed(() => buildRecapSlides(props.recap));
			const clampSlideIndex = (idx: number) =>
				Math.max(0, Math.min(slides.value.length - 1, idx));

			const activeIndex = ref(clampSlideIndex(props.initialSlide));
			const currentSlide = computed(
				() => slides.value[activeIndex.value] ?? slides.value[0],
			);

			const isPaused = ref(false);
			const isMuted = ref(false);
			const isHolding = ref(false);
			const elapsedMs = ref(0);
			const animProgress = ref(0);

			const musicPlayer = createRecapMusicPlayer();

			const savingSlide = ref(false);
			const exportingVideo = ref(false);
			const videoProgress = ref(0);
			const exportError = ref<string | null>(null);
			const pendingDownload = ref<RecapExportResult | null>(null);

			let videoAbortController: AbortController | null = null;
			let rafId: number | null = null;
			let lastFrameTime = 0;
			let holdTimer: ReturnType<typeof setTimeout> | null = null;
			let pointerDownX = 0;
			let pointerDownTargetWidth = 0;

			const locale = computed(() => resolveRecapLocale(currentLocale()));

			const formatInt = (value: number) =>
				Math.round(value).toLocaleString(
					locale.value === 'ru' ? 'ru-RU' : 'en-US',
				);

			const formatDecimal = (value: number) =>
				Number(value.toFixed(1)).toLocaleString(
					locale.value === 'ru' ? 'ru-RU' : 'en-US',
					{ maximumFractionDigits: 1 },
				);

			const formatHour = (hour: number) =>
				`${String(((Math.round(hour) % 24) + 24) % 24).padStart(2, '0')}:00`;

			const easeOut = (v: number) => 1 - Math.pow(1 - Math.min(1, v), 3);
			const countFactor = computed(() => easeOut(animProgress.value));

			const animatedActiveDays = computed(
				() => props.recap.active_days * countFactor.value,
			);
			const animatedTasksCompleted = computed(
				() => props.recap.tasks.completed * countFactor.value,
			);
			const animatedFocusHours = computed(
				() => props.recap.focus.total_hours * countFactor.value,
			);
			const animatedFocusSessions = computed(
				() => props.recap.focus.session_count * countFactor.value,
			);
			const animatedAvgSession = computed(
				() => props.recap.focus.avg_session_minutes * countFactor.value,
			);
			const animatedRoutineCompletions = computed(
				() => props.recap.routines.completions * countFactor.value,
			);
			const animatedLongestStreak = computed(
				() => props.recap.routines.longest_streak_days * countFactor.value,
			);

			const monthsList = computed(() =>
				locale.value === 'ru' ? MONTHS_RU : MONTHS_EN,
			);

			const busiestMonthLabel = computed(() => {
				const m = props.recap.tasks.busiest_month;
				if (!m) return '—';
				return monthsList.value[Math.max(0, Math.min(11, m.month - 1))];
			});

			const busiestDayLabel = computed(() => {
				const d = props.recap.tasks.busiest_day;
				if (!d) return '—';
				const parts = d.date.split('-').map(Number);
				if (parts.length !== 3 || parts.some(Number.isNaN)) return d.date;
				const monthName =
					monthsList.value[Math.max(0, Math.min(11, parts[1] - 1))];
				return `${parts[2]} ${monthName.slice(0, 3)}`;
			});

			const favoriteWeekdayIdx = computed(() =>
				Math.max(0, Math.min(6, props.recap.rhythm.favorite_weekday - 1)),
			);

			const favoriteWeekdayFull = computed(
				() =>
					(locale.value === 'ru' ? WEEKDAYS_FULL_RU : WEEKDAYS_FULL_EN)[
						favoriteWeekdayIdx.value
					],
			);

			const hourBars = computed(() => {
				const buckets = Array.from(
					{ length: 24 },
					(_, h) => props.recap.rhythm.hour_buckets[h] ?? 0,
				);
				const max = Math.max(1, ...buckets);
				const peakHour =
					((Math.round(props.recap.rhythm.peak_hour) % 24) + 24) % 24;
				return buckets.map((count, hour) => ({
					hour,
					isPeak: hour === peakHour,
					heightPct: Math.max(8, Math.round((count / max) * 100)),
				}));
			});

			const weekdayBars = computed(() => {
				const labels =
					locale.value === 'ru' ? WEEKDAYS_SHORT_RU : WEEKDAYS_SHORT_EN;
				const counts = Array.from(
					{ length: 7 },
					(_, i) => props.recap.rhythm.weekday_counts[i] ?? 0,
				);
				const max = Math.max(1, ...counts);
				return counts.map((count, i) => ({
					label: labels[i],
					isFavorite: i === favoriteWeekdayIdx.value,
					heightPct: Math.max(10, Math.round((count / max) * 100)),
				}));
			});

			const topCategories = computed(() => {
				const cats = props.recap.top.categories.slice(0, 5);
				const max = Math.max(1, ...cats.map((c) => c.tasks_completed));
				return cats.map((c) => ({
					...c,
					widthPct: Math.max(12, Math.round((c.tasks_completed / max) * 100)),
				}));
			});

			const buildHeatmapCells = (
				entries: YearRecap['top']['heatmap'],
				max: number,
			) => {
				const total = 26 * 7;
				return Array.from({ length: total }, (_, idx) => {
					const count = entries[idx]?.count ?? 0;
					const intensity = count === 0 ? 0 : Math.min(1, count / max);
					const color =
						intensity === 0
							? 'rgba(244, 244, 245, 0.08)'
							: intensity < 0.35
								? 'rgba(247, 94, 84, 0.35)'
								: intensity < 0.7
									? 'rgba(247, 94, 84, 0.72)'
									: '#f75e54';
					return { color };
				});
			};

			const heatmapFirstHalfCells = computed(() => {
				const raw = props.recap.top.heatmap;
				const max = Math.max(1, ...raw.map((d) => d.count));
				return buildHeatmapCells(raw.slice(0, 26 * 7), max);
			});

			const heatmapSecondHalfCells = computed(() => {
				const raw = props.recap.top.heatmap;
				if (raw.length <= 26 * 7) return [];
				const max = Math.max(1, ...raw.map((d) => d.count));
				return buildHeatmapCells(raw.slice(26 * 7, 52 * 7), max);
			});

			const personaTitle = computed(() =>
				locale.value === 'ru'
					? props.recap.persona.title_ru || props.recap.persona.title_en
					: props.recap.persona.title_en || props.recap.persona.title_ru,
			);

			const personaTagline = computed(() =>
				locale.value === 'ru'
					? props.recap.persona.tagline_ru || props.recap.persona.tagline_en
					: props.recap.persona.tagline_en || props.recap.persona.tagline_ru,
			);

			const finalePills = computed(() => [
				{
					label: t('recap.slides.statTasks'),
					value: formatInt(props.recap.tasks.completed),
					accent: true,
				},
				props.recap.focus.total_seconds > 0
					? {
							label: t('recap.slides.statFocus'),
							value: `${formatDecimal(props.recap.focus.total_hours)}${t(
								'recap.slides.focusHoursUnit',
							)}`,
							accent: false,
						}
					: {
							label: t('recap.slides.statActiveDays'),
							value: formatInt(props.recap.active_days),
							accent: false,
						},
				{
					label: t('recap.slides.statPeakHour'),
					value: formatHour(props.recap.rhythm.peak_hour),
					accent: false,
				},
				props.recap.routines.available
					? {
							label: t('recap.slides.statStreak'),
							value: `${formatInt(
								props.recap.routines.longest_streak_days,
							)} ${t('recap.slides.daysUnit')}`,
							accent: false,
						}
					: {
							label: t('recap.slides.statWorkspace'),
							value: props.recap.top.workspace?.name ?? 'TMGR',
							accent: false,
						},
			]);

			const backdropGlowStyle = computed(() => ({
				background:
					activeIndex.value % 2 === 0
						? 'radial-gradient(circle at 70% 25%, rgba(247,94,84,0.28), transparent 55%)'
						: 'radial-gradient(circle at 30% 35%, rgba(223,49,47,0.28), transparent 55%)',
			}));

			const cardGlowStyle = computed(() => ({
				background:
					activeIndex.value % 2 === 0
						? 'radial-gradient(circle at 85% 20%, rgba(247,94,84,0.22), transparent 52%), radial-gradient(circle at 15% 85%, rgba(255,160,150,0.12), transparent 48%)'
						: 'radial-gradient(circle at 18% 24%, rgba(247,94,84,0.22), transparent 52%), radial-gradient(circle at 85% 82%, rgba(255,160,150,0.12), transparent 48%)',
			}));

			const segmentFill = (idx: number): number => {
				if (idx < activeIndex.value) return 100;
				if (idx > activeIndex.value) return 0;
				return Math.min(100, (elapsedMs.value / SLIDE_DURATION_MS) * 100);
			};

			const goToSlide = (idx: number) => {
				activeIndex.value = clampSlideIndex(idx);
				elapsedMs.value = 0;
				animProgress.value = 0;
			};

			const nextSlide = () => {
				if (activeIndex.value < slides.value.length - 1) {
					goToSlide(activeIndex.value + 1);
				} else {
					isPaused.value = true;
					elapsedMs.value = SLIDE_DURATION_MS;
				}
			};

			const prevSlide = () => {
				if (activeIndex.value > 0) {
					goToSlide(activeIndex.value - 1);
				} else {
					elapsedMs.value = 0;
					animProgress.value = 0;
				}
			};

			const ensureMusicPlaying = () => {
				if (!isPaused.value && !exportingVideo.value) {
					musicPlayer.resume();
				}
			};

			const toggleMute = () => {
				isMuted.value = !isMuted.value;
				musicPlayer.setMuted(isMuted.value);
				if (!isMuted.value) {
					ensureMusicPlaying();
				}
			};

			const togglePause = () => {
				if (
					isPaused.value &&
					activeIndex.value === slides.value.length - 1 &&
					elapsedMs.value >= SLIDE_DURATION_MS
				) {
					goToSlide(0);
				}
				isPaused.value = !isPaused.value;
				if (!isPaused.value) {
					ensureMusicPlaying();
				}
			};

			const handleStagePointerDown = (event: PointerEvent) => {
				ensureMusicPlaying();
				const rect = (
					event.currentTarget as HTMLElement
				).getBoundingClientRect();
				pointerDownX = event.clientX - rect.left;
				pointerDownTargetWidth = rect.width;
				isHolding.value = false;
				if (holdTimer) clearTimeout(holdTimer);
				holdTimer = setTimeout(() => {
					isHolding.value = true;
				}, HOLD_PAUSE_DELAY_MS);
			};

			const handleStagePointerUp = () => {
				if (holdTimer) {
					clearTimeout(holdTimer);
					holdTimer = null;
				}
				if (isHolding.value) {
					isHolding.value = false;
					return;
				}
				if (pointerDownTargetWidth <= 0) return;
				const ratio = pointerDownX / pointerDownTargetWidth;
				if (ratio < 0.33) {
					prevSlide();
				} else if (ratio > 0.67) {
					nextSlide();
				}
			};

			const handleStagePointerCancel = () => {
				if (holdTimer) {
					clearTimeout(holdTimer);
					holdTimer = null;
				}
				isHolding.value = false;
			};

			const handleKeyDown = (event: KeyboardEvent) => {
				ensureMusicPlaying();
				if (event.key === 'ArrowRight') {
					event.preventDefault();
					nextSlide();
				} else if (event.key === 'ArrowLeft') {
					event.preventDefault();
					prevSlide();
				} else if (event.key === ' ' || event.code === 'Space') {
					event.preventDefault();
					togglePause();
				} else if (event.key === 'Escape') {
					event.preventDefault();
					emit('close');
				}
			};

			const tick = (now: number) => {
				if (lastFrameTime === 0) lastFrameTime = now;
				const dt = Math.min(100, now - lastFrameTime);
				lastFrameTime = now;

				if (animProgress.value < 1) {
					animProgress.value = Math.min(1, animProgress.value + dt / 700);
				}

				if (
					!isPaused.value &&
					!isHolding.value &&
					!exportingVideo.value &&
					!savingSlide.value
				) {
					elapsedMs.value += dt;
					if (elapsedMs.value >= SLIDE_DURATION_MS) {
						if (activeIndex.value < slides.value.length - 1) {
							activeIndex.value += 1;
							elapsedMs.value = 0;
							animProgress.value = 0;
						} else {
							elapsedMs.value = SLIDE_DURATION_MS;
							isPaused.value = true;
						}
					}
				}

				rafId = requestAnimationFrame(tick);
			};

			const handleSaveSlide = async () => {
				exportError.value = null;
				pendingDownload.value = null;
				savingSlide.value = true;
				try {
					await exportRecapSlidePng(
						props.recap,
						currentSlide.value,
						locale.value,
					);
				} catch (err: any) {
					if (err?.name === 'NotAllowedError') {
						const res = await renderRecapSlideToPngBlob(
							props.recap,
							currentSlide.value,
							locale.value,
						);
						pendingDownload.value = res;
					} else {
						exportError.value = t('recap.controls.exportFailed');
					}
				} finally {
					savingSlide.value = false;
				}
			};

			const handleExportVideo = async () => {
				exportError.value = null;
				pendingDownload.value = null;
				if (!pickSupportedVideoMimeType()) {
					exportError.value = t('recap.controls.videoUnsupported');
					return;
				}

				exportingVideo.value = true;
				videoProgress.value = 0;
				videoAbortController = new AbortController();

				try {
					const result = await renderRecapVideoBlob(props.recap, locale.value, {
						onProgress: (pct) => {
							videoProgress.value = pct;
						},
						signal: videoAbortController.signal,
						muted: isMuted.value,
					});
					try {
						await shareOrDownloadBlob(
							result.blob,
							result.filename,
							result.mimeType,
						);
					} catch (err: any) {
						if (err?.name === 'NotAllowedError') {
							pendingDownload.value = result;
						} else {
							throw err;
						}
					}
				} catch (err: any) {
					if (err?.name !== 'AbortError') {
						exportError.value = t('recap.controls.exportFailed');
					}
				} finally {
					exportingVideo.value = false;
					videoAbortController = null;
				}
			};

			const cancelVideoExport = () => {
				videoAbortController?.abort();
			};

			const triggerPendingDownload = async () => {
				if (!pendingDownload.value) return;
				const item = pendingDownload.value;
				pendingDownload.value = null;
				try {
					await shareOrDownloadBlob(item.blob, item.filename, item.mimeType);
				} catch {
					exportError.value = t('recap.controls.exportFailed');
				}
			};

			watch(
				() => props.initialSlide,
				(next) => {
					goToSlide(next);
				},
			);

			watch(
				() => [isPaused.value, exportingVideo.value] as const,
				([paused, exporting]) => {
					if (paused || exporting) {
						musicPlayer.pause();
					} else {
						musicPlayer.resume();
					}
				},
			);

			onMounted(() => {
				window.addEventListener('keydown', handleKeyDown);
				lastFrameTime = performance.now();
				rafId = requestAnimationFrame(tick);

				if (props.autoExport === 'video') {
					isPaused.value = true;
					void handleExportVideo();
				} else if (props.autoExport === 'slide') {
					isPaused.value = true;
					void handleSaveSlide();
				} else {
					musicPlayer.start();
				}
			});

			onUnmounted(() => {
				window.removeEventListener('keydown', handleKeyDown);
				if (rafId !== null) cancelAnimationFrame(rafId);
				if (holdTimer) clearTimeout(holdTimer);
				videoAbortController?.abort();
				musicPlayer.stop();
			});

			return {
				slides,
				activeIndex,
				currentSlide,
				isPaused,
				isMuted,
				savingSlide,
				exportingVideo,
				videoProgress,
				exportError,
				pendingDownload,
				animatedActiveDays,
				animatedTasksCompleted,
				animatedFocusHours,
				animatedFocusSessions,
				animatedAvgSession,
				animatedRoutineCompletions,
				animatedLongestStreak,
				busiestMonthLabel,
				busiestDayLabel,
				favoriteWeekdayFull,
				hourBars,
				weekdayBars,
				topCategories,
				heatmapFirstHalfCells,
				heatmapSecondHalfCells,
				personaTitle,
				personaTagline,
				finalePills,
				backdropGlowStyle,
				cardGlowStyle,
				formatInt,
				formatDecimal,
				formatHour,
				segmentFill,
				goToSlide,
				togglePause,
				toggleMute,
				handleStagePointerDown,
				handleStagePointerUp,
				handleStagePointerCancel,
				handleSaveSlide,
				handleExportVideo,
				cancelVideoExport,
				triggerPendingDownload,
			};
		},
	});
</script>

<style scoped>
	.recap-slide-enter {
		animation: recapFadeUp 360ms cubic-bezier(0.22, 1, 0.36, 1) both;
	}

	@keyframes recapFadeUp {
		from {
			opacity: 0;
			transform: translateY(14px);
		}
		to {
			opacity: 1;
			transform: translateY(0);
		}
	}
</style>
