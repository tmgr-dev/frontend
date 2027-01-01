<template>
	<div
		class="manager app-shell"
		:class="{ 'manager-embedded': embedded }"
		:style="shellStyle"
	>
		<Teleport
			v-if="embedded && active && topbarRightReady"
			to="#shell-topbar-right"
		>
			<button
				type="button"
				data-testid="embedded-screen-pop-out"
				class="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-line-strong bg-transparent px-2.5 py-1 text-[12px] text-ink-muted transition-colors hover:bg-sidebar-accent hover:text-ink focus-visible:ring-2 focus-visible:ring-sidebar-primary/40 focus-visible:outline-hidden disabled:opacity-50"
				:disabled="popping"
				:title="$t('desktop.rail.popOut')"
				:aria-label="$t('desktop.rail.popOut')"
				@click="popOutManager"
			>
				<svg
					class="h-3.5 w-3.5"
					viewBox="0 0 24 24"
					fill="none"
					stroke="currentColor"
					stroke-width="2"
					stroke-linecap="round"
					stroke-linejoin="round"
					aria-hidden="true"
				>
					<path d="M15 3h6v6" />
					<path d="M10 14 21 3" />
					<path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
				</svg>
				<span class="max-lg:hidden">{{ $t('desktop.rail.popOut') }}</span>
			</button>
		</Teleport>
		<template v-if="!sidebarCollapsed">
			<aside class="side">
				<div
					class="side-titlebar"
					data-tauri-drag-region
					aria-hidden="true"
				></div>
				<div class="top" data-tauri-drag-region>
					<b data-tauri-drag-region>{{ $t('manager.list.label') }}</b>
					<div class="top-actions">
						<DockBackButton
							v-if="!popoutMode && !embedded"
							screen="manager"
							icon-only
						/>
						<button
							type="button"
							class="btn pri sm"
							@click="store.openNewSession()"
						>
							{{ $t('manager.list.newSession') }}
						</button>
						<button
							type="button"
							class="ibd"
							:aria-label="$t('manager.trust.devices.open')"
							:title="$t('manager.trust.devices.open')"
							@click="trust.openPanel()"
						>
							<Icon name="gear" />
						</button>
					</div>
				</div>
				<button type="button" class="sidesrch" @click="store.openSearch()">
					<Icon name="search" />
					<span>{{ $t('manager.search.placeholder') }}</span>
					<kbd>&#8984;K</kbd>
				</button>
				<p v-if="sharedWithPhone" class="mgr-share">
					{{ $t('manager.list.sharedWithPhone') }}
				</p>
				<ConnectFollowers
					:followers="followers.followers.length"
					:pending="followers.pendingCount(pairing.machines)"
					:busy="followers.busy"
					:hints="followers.scopeHints"
					:results="followers.results"
					@connect="followers.connect()"
				/>
				<RemotePolicy
					:leaders="remotePolicy.leaders"
					:machines="pairing.machines"
					:busy="remotePolicy.busy"
					:error="remotePolicy.error"
					@toggle="remotePolicy.setAsk"
				/>
				<PermitPolicy
					v-if="permitPolicy.showInline && !trust.panelOpen"
					:value="permitPolicy.desktop"
					:warning="permitPolicy.warning"
					:outdated="permitPolicy.outdated"
					:busy="permitPolicy.busy"
					:error="permitPolicy.error"
					@change="permitPolicy.setDesktop"
				/>
				<ChatList
					:rooms="store.rooms"
					:machines="pairing.machines"
					:active-key="store.activeKey ?? undefined"
					:unread="store.unreadByRoom"
					:busy="store.control.busy"
					:manager-start-busy="store.managerStart.busy"
					:open-decisions="roomCardIds.length"
					:artifact-count="artifacts.length"
					:questions-open="questionsOpen"
					:talk-active="talk.active"
					:manul-visible="manulVisible"
					:ptt-active="talk.pttActive"
					:ptt-hotkey="sttSettings.settings.pttHotkey"
					:pinned-keys="pinnedRoomKeys"
					:popped-out-keys="poppedOutRoomKeys"
					:quota-by-room="quotaByRoom"
					@select="onSelectRoom"
					@open-in-window="openRoomInWindow"
					@new-session="store.openNewSession($event)"
					@room-action="onSidebarRoomAction"
					@rename="onSidebarRename"
					@toggle-pin="togglePinRoom"
					@clear-closed="store.openClearClosed($event)"
					@ptt-start="onSidebarPttStart"
					@ptt-end="onSidebarPttEnd"
				/>
			</aside>
		</template>
		<section
			class="main"
			:class="{
				'talk-live': talk.active || talk.pttActive,
				'talk-speaking': talk.speaking || talk.pttActive,
				'talk-paused': talk.muted || talk.pausedByTts,
				'is-file-drag': chatDragOver && !!activeInfo,
			}"
			@dragenter="onChatDragEnter"
			@dragover="onChatDragOver"
			@dragleave="onChatDragLeave"
			@drop="onChatDrop"
		>
			<div
				v-if="chatDragOver && activeInfo"
				class="drop-overlay"
				aria-hidden="true"
			>
				<div class="drop-overlay-card">
					<Icon name="clip" />
					<span>{{ $t('manager.composer.dropHint') }}</span>
				</div>
			</div>
			<GateBlockersBanner :labels="gateBlockers" />
			<RunnerAddedNotice
				v-if="pairing.notice"
				:label="pairing.notice.label"
				@revoke="revokeAddedRunner"
				@dismiss="pairing.dismiss()"
			/>
			<ChatHeader
				v-if="activeInfo"
				ref="chatHeader"
				:info="activeInfo"
				:quota="activeQuota"
				:sub="subtitle"
				:questions-open="questionsOpen"
				:open-decisions="roomCardIds.length"
				:artifact-count="artifacts.length"
				:voice-call-active="voiceCallLive || voiceBriefingCallStarting"
				:voice-briefing="voiceBriefing"
				:voice-briefing-loading="voiceBriefingLoading"
				:voice-briefing-speaking="voiceBriefingSpeaking"
				:speaker-available="speakerAvailable"
				:talk-active="talk.active"
				:manul-visible="manulVisible"
				:ptt-active="talk.pttActive"
				:ptt-hotkey="sttSettings.settings.pttHotkey"
				:view-mode="viewMode"
				:can-pty="canPty"
				:pty-shortcut="ptyShortcut"
				:manager-start-busy="store.managerStart.busy"
				:pinned="
					!!(store.activeKey && pinnedRoomKeys.includes(store.activeKey))
				"
				:can-open-in-window="!popoutMode"
				:show-sidebar-toggle="popoutMode"
				:sidebar-open="!sidebarCollapsed"
				@open-in-window="store.activeKey && openRoomInWindow(store.activeKey)"
				@toggle-sidebar="sidebarCollapsed = !sidebarCollapsed"
				@update:view-mode="setViewMode"
				@start-manager="onHeaderStartManager"
				@restart-manager="onRestartManager"
				@search="store.openSearch(store.activeKey ?? undefined)"
				:busy="store.control.busy"
				:effort-busy="
					!!(store.activeKey && store.effortPendingByRoom[store.activeKey])
				"
				@toggle-questions="toggleQuestions"
				@open-decisions="openRoomDecision"
				@open-artifacts="openArtifactsPanel"
				@open-files="openSilentFile()"
				@toggle-voice-call="toggleVoiceCall"
				@open-voice-briefing="openVoiceBriefing"
				@refresh-voice-briefing="loadVoiceBriefing"
				@start-voice-briefing-call="startVoiceBriefingCall"
				@read-voice-briefing="readVoiceBriefing"
				@stop-voice-briefing="stopVoiceBriefing"
				@toggle-talk="toggleTalkMode"
				@toggle-manul="toggleManulVisible"
				@toggle-pin="store.activeKey && togglePinRoom(store.activeKey)"
				@ptt-start="startPushToTalk"
				@ptt-end="endPushToTalk"
				@switch="store.openSwitch()"
				@effort="store.setEffort($event)"
				@interrupt="store.openControl('interrupt')"
				@stop="store.openControl('stop')"
				@force="store.openControl('force')"
				@resume="store.requestResume()"
				@restart="store.openControl('restart')"
				@fork="store.openControl('fork')"
				@delete="store.openControl('delete')"
				@rename="store.renameActive($event)"
			/>
			<VoiceCallPanel
				v-if="voiceCall.state.phase !== 'idle' || voiceCall.state.error"
				:phase="voiceCall.state.phase"
				:agent-state="voiceCall.state.agentState"
				:muted="voiceCall.state.muted"
				:input-level="voiceCall.state.inputLevel"
				:duration-sec="voiceCall.state.durationSec"
				:error="voiceCall.state.error"
				:transcript="voiceCall.state.transcript"
				:actions="voiceCall.state.actions"
				:pending-confirm="voiceCall.state.pendingConfirm"
				:input-devices="voiceCall.state.inputDevices"
				:output-devices="voiceCall.state.outputDevices"
				:selected-input-id="voiceCall.state.selectedInputId"
				:selected-output-id="voiceCall.state.selectedOutputId"
				:screen-share-mode="voiceCall.state.screenShareMode"
				:screen-error="voiceCall.state.screenError"
				@toggle-mute="voiceCall.toggleMute()"
				@toggle-screen-share="voiceCall.toggleScreenShare()"
				@set-screen-mode="voiceCall.setScreenShareMode($event)"
				@refresh-screen="voiceCall.refreshScreenFrame()"
				@hangup="voiceCall.endCall()"
				@confirm="voiceCall.respondConfirm($event)"
				@open-ref="openVoiceActionRef"
				@refresh-devices="voiceCall.refreshDevices()"
				@select-input="voiceCall.setInputDevice($event)"
				@select-output="voiceCall.setOutputDevice($event)"
				@dismiss-error="voiceCall.clearError()"
			/>
			<TalkModeHud
				v-if="talk.active || talk.pttActive || talk.error"
				:active="talk.active"
				:muted="talk.muted"
				:standby="talk.standby"
				:wake-phrases="sttSettings.settings.wakePhrases"
				:paused-by-tts="talk.pausedByTts"
				:speaking="talk.speaking || talk.pttActive"
				:badge="talk.badge"
				:target-label="talkTargetLabel"
				:bars="talk.bars"
				:last-transcript="talk.lastTranscript"
				:has-draft="
					!!store.draft.text.trim() || store.draft.pastedBlocks.length > 0
				"
				:send-mode="sttSettings.settings.sendMode"
				:auto-send-progress="talk.autoSendProgress"
				:auto-send-remaining-ms="talk.autoSendRemainingMs"
				:pending-action-kind="talk.pendingActionKind"
				:pending-action-target="talk.pendingActionTarget"
				:pending-action-progress="talk.pendingActionProgress"
				:pending-action-remaining-ms="talk.pendingActionRemainingMs"
				:pending-confirm-stop="!!talk.pendingConfirmRoomKey"
				:help-open="talk.helpOpen"
				:error="talk.error"
				:notice="talk.notice"
				:rescue-text="talk.rescueText"
				:walk-active="talk.walkActive"
				:llm-status="talk.llmStatus"
				:compact="viewport < 640"
				@toggle-walk="toggleTalkWalk"
				@rescue-wake="rescueWakeTalk"
				@rescue-ignore="rescueIgnoreTalk"
				@stop="stopTalkMode"
				@toggle-mute="toggleTalkMute"
				@sleep="sleepTalkMode"
				@wake="wakeTalkMode"
				@toggle-help="talk.helpOpen = !talk.helpOpen"
				@cancel-autosend="cancelTalkAutoSend"
				@cancel-pending-action="cancelTalkPendingAction"
				@execute-pending-action="executeTalkPendingActionNow"
				@send-draft="sendTalkDraftNow"
				@clear-draft="clearTalkDraftNow"
				@confirm-stop="confirmTalkStopAgent"
				@cancel-stop="cancelTalkStopAgent"
				@open-voice-settings="openVoiceSettings"
			/>
			<QuestionsPocketPopover
				v-if="questionsOpen && activeInfo && activeInfo.questions?.length"
				:questions="activeInfo.questions"
				:local="activeInfo.local === true"
				:can-dismiss="
					activeInfo.local === true || activeInfo.can_dismiss_questions === true
				"
				:busy="
					!!(store.activeKey && store.questionsBusyByRoom[store.activeKey])
				"
				@answer="answerOpenQuestion"
				@dismiss="store.dismissQuestion(activeInfo.room, $event)"
				@drop-all="store.dismissAllQuestions(activeInfo.room)"
				@close="closeQuestions(true)"
			/>
			<p
				v-if="
					!store.control.open &&
					(store.control.error || store.control.stillRunning)
				"
				class="mgr-error"
				role="alert"
			>
				{{ store.control.error || $t('manager.control.stillRunning') }}
			</p>
			<SearchPanel
				v-if="store.search.open"
				:query="store.search.text"
				:scope="searchScope"
				:chat-label="activeTitle"
				:can-manager="!!managerKey && managerKey !== store.activeKey"
				:hits="store.search.hits"
				:room-titles="roomTitles"
				:room-agents="roomAgents"
				@update:query="store.runSearch"
				@update:scope="onScope"
				@select="onHit"
				@close="store.closeSearch()"
			/>
			<template v-else-if="activeInfo">
				<ManagerPtyView
					v-if="showPty && activeInfo.room.kind !== 'plugin'"
					:key="store.activeKey ?? activeSessionId"
					:session-id="activeSessionId"
					:room-kind="activeInfo.room.kind"
					:machine="activePtyMachine"
					:shortcut="ptyShortcut"
					@back="setViewMode('chat')"
				/>
				<template v-else>
					<MessageList
						ref="list"
						:messages="shownMessages"
						:body-html="bodyHtml"
						:room-local="activeInfo?.local === true"
						:room-cwd="activeSessionCwd"
						:empty-hint="
							activeInfo?.room.kind === 'session'
								? $t('manager.messages.emptySession')
								: undefined
						"
						:queued-ids="store.queuedIds"
						:queued-why="store.queuedWhy"
						:delivery-by-id="store.delivery"
						:delivery-who="deliveryWho"
						:delivery-machine="deliveryMachine"
						:manager-running="activeInfo?.manager_running === true"
						:manager-start-busy="store.managerStart.busy"
						@retry="store.retry"
						@start-and-resend="store.startManagerAndResend"
						@copy-start-command="copyManagerStartCommand"
						:tools-by-message="store.toolsByMessage"
						:calls-by-message="store.callsByMessage"
						:activity="
							store.activeKey ? store.activityByRoom[store.activeKey] : null
						"
						@reply="onReplyMessage"
						@copy="copy"
						@expand="openReader"
						@to-outbox="openMiniOutbox"
						@quote-selection="onQuoteSelection"
						@add-pending-reply="onAddPendingReply"
						@send-immediate-reply="onSendImmediateReply"
						:pending-replies="activePendingReplies"
						:room-key="store.activeKey ?? ''"
						:handoff-predecessor-keys="activeHandoffPredecessorKeys"
						:shown-rooms="store.shownRooms"
						:load-older="store.loadOlder"
						@cancel-queued="store.cancelQueued"
						:origin="activeInfo"
						:mention-supported="store.mention.supported"
						:mention-busy="store.mention.injecting"
						:mention-done="store.mention.injected"
						:plugin-actions="store.pluginActions"
						:plugin-action-busy="store.pluginActionBusy"
						@open-room="openRoom"
						@open-decision="openDecisionCard"
						@inject="store.requestInject"
						@open-artifact="openArtifact"
						@open-file="openSilentFile"
						@draft-with-ai="onDraftWithAi"
						@send-to-agent="onSendToAgent"
						@create-task="onCreateTaskFromMessage"
						@run-plugin-action="onRunPluginAction"
					>
						<template #decision="{ message }">
							<template v-if="dialogRefOf(message)">
								<template v-if="liveDialogOf(message)">
									<InteractiveDialogCard
										:dialog="liveDialogOf(message)!.dialog"
										:can-resolve="
											liveDialogOf(message)!.room.local === true ||
											liveDialogOf(message)!.room.can_resolve_dialog === true
										"
										:local="liveDialogOf(message)!.room.local === true"
										:busy="!!store.dialogBusyByRoom[dialogKey(message)]"
										:error="store.dialogErrorByRoom[dialogKey(message)] || ''"
										@choose="
											(idx) =>
												store.resolveDialog(
													liveDialogOf(message)!.room.room,
													liveDialogOf(message)!.dialog.dialog_id,
													idx,
												)
										"
										@cancel="
											store.resolveDialog(
												liveDialogOf(message)!.room.room,
												liveDialogOf(message)!.dialog.dialog_id,
												undefined,
												true,
											)
										"
										@open-settings="focusPermitPolicy"
									/>
									<button
										type="button"
										class="btn sm"
										@click="openRoom(liveDialogOf(message)!.room.room)"
									>
										{{ $t('manager.interactiveDialog.openSession') }}
									</button>
								</template>
								<p v-else class="mgr-remote-decision">
									{{
										$t('manager.interactiveDialog.closed', {
											session: dialogRefOf(message)!.session,
										})
									}}
								</p>
							</template>
							<template v-else-if="message.poll">
								<PollCard
									v-if="pollGroupByMessage[message.id]"
									:poll="pollGroupByMessage[message.id].card.poll"
									:closed="pollGroupByMessage[message.id].closed"
									:room="message.room"
								/>
							</template>
							<template v-else-if="message.decision?.card_id">
								<template v-if="message.decision.permit">
									<PermitCard
										v-if="permitGroupByMessage[message.id]"
										:card-id="message.decision.card_id"
										:permit="permitGroupByMessage[message.id].decision.permit"
										:closed="permitGroupByMessage[message.id].closed"
										:answerable="activeInfo?.local === false"
										:live="
											permitGroupByMessage[message.id].decision.live === true
										"
										:self-fp="trust.trust?.self_fp ?? ''"
										@open-encryption="openEncryptionPanel"
									/>
								</template>
								<template v-else-if="message.decision.closed"></template>
								<template v-else>
									<SpawnApprovalCard
										v-if="message.decision.spawn"
										:card-id="message.decision.card_id"
										:spawn="message.decision.spawn"
										:remote="activeInfo?.local === false"
										:live="message.decision.live === true"
										@open-encryption="openEncryptionPanel"
									/>
									<template v-else>
										<DecisionCard
											v-if="activeInfo?.local !== false"
											:card-id="message.decision.card_id"
										/>
										<p v-else class="mgr-remote-decision">
											{{ $t('manager.decision.otherMachine') }}
										</p>
									</template>
								</template>
							</template>
						</template>
					</MessageList>
					<InteractiveDialogCard
						v-if="activeInfo?.active_dialog"
						:dialog="activeInfo.active_dialog"
						:can-resolve="
							activeInfo.local === true ||
							activeInfo.can_resolve_dialog === true
						"
						:local="activeInfo.local === true"
						:busy="
							!!(store.activeKey && store.dialogBusyByRoom[store.activeKey])
						"
						:error="
							(store.activeKey && store.dialogErrorByRoom[store.activeKey]) ||
							''
						"
						@choose="
							(idx) =>
								store.resolveDialog(
									activeInfo!.room,
									activeInfo!.active_dialog!.dialog_id,
									idx,
								)
						"
						@cancel="
							store.resolveDialog(
								activeInfo!.room,
								activeInfo!.active_dialog!.dialog_id,
								undefined,
								true,
							)
						"
						@open-settings="focusPermitPolicy"
					/>
					<ManagerStoppedBanner
						v-if="
							activeInfo?.room.kind === 'manager' &&
							(activeInfo.manager_running === false ||
								activeInfo.state === 'exited')
						"
						:machine-label="deliveryMachine"
						:local="activeInfo.local === true"
						:agents="store.managerStart.agents"
						:agents-loaded="store.managerStart.loaded"
						:agent="store.managerStart.agent"
						:top="store.managerStart.top"
						:busy="store.managerStart.busy"
						:error="store.managerStart.error"
						:copied="managerCmdCopied"
						@update:agent="store.managerStart.agent = $event"
						@update:top="store.managerStart.top = $event"
						@start="onStartManager"
						@copy-command="copyManagerStartCommand"
					/>
					<RateLimitBanner
						v-if="activeInfo?.limit_hit && activeInfo.room.kind === 'session'"
						:limit="activeInfo.limit_hit"
						:can-switch="
							activeInfo.local === true || activeInfo.switch_available === true
						"
						:busy="store.switcher.busy"
						@switch="store.openSwitch()"
					/>
					<CaptureBlockedBanner
						v-if="
							activeInfo?.capture_blocked && activeInfo.room.kind === 'session'
						"
						:key="`${activeInfo.room.machine}/${activeInfo.room.session ?? ''}`"
						:room="activeInfo.room"
						:blocked="activeInfo.capture_blocked"
						:local="activeInfo.local === true"
					/>
					<TerminalDraftBanner
						v-if="activeInfo?.terminal_draft"
						:draft="activeInfo.terminal_draft"
						:state="activeInfo.state ?? ''"
						:local="activeInfo.local === true"
						:busy="
							!!(
								store.activeKey &&
								store.terminalDraftBusyByRoom[store.activeKey]
							)
						"
						@submit="store.submitTerminalDraft(activeInfo.room)"
						@pull="store.pullTerminalDraft(activeInfo.room)"
					/>
					<Composer
						ref="composer"
						v-model="store.draft.text"
						:reply-to="store.replyTo ?? undefined"
						:quotes="store.selectedQuotes"
						:pending-replies="activePendingReplies"
						:pasted-blocks="store.draft.pastedBlocks"
						:attachments="store.draft.attachments"
						:previews="store.attachmentPreviews"
						:placeholder="composerVoicePlaceholder"
						:voice-state="composerVoiceState"
						:voice-level="talk.level"
						:hint="hint"
						:read-only="isActivePluginReadOnly"
						:allow-attachments="!isActivePluginRoom"
						@update:model-value="onDraftInput"
						@send="store.send"
						@clear-reply="store.setReply(null)"
						@remove-quote="store.removeQuote"
						@update-pending-reply="onUpdatePendingReply"
						@remove-pending-reply="store.removePendingReply"
						@paste-block="store.addPastedBlock"
						@update-pasted-block="onUpdatePastedBlock"
						@remove-pasted-block="store.removePastedBlock"
						@remove-attachment="store.removeAttachment"
						@attach="pick"
						@drop="onDropFiles"
						@drop-error="onDropError"
						@paste="onPasteFiles"
						@keydown="onKey"
					>
						<template #popover
							><SlashMenu
								v-if="store.slash.open"
								:commands="store.slash.items"
								:active-index="store.slash.index"
								@select="store.pickSlash" /><MentionMenu
								v-if="store.mention.open"
								:items="store.mention.items"
								:active-index="store.mention.index"
								@hover="store.mention.index = $event"
								@select="store.pickMention"
						/></template>
					</Composer>
				</template>
			</template>
			<WelcomeState
				v-else
				:has-rooms="store.rooms.length > 0"
				@new-session="store.openNewSession()"
			/>
			<p v-if="store.error" class="mgr-error" role="alert">
				{{ store.error }}
			</p>
			<p v-if="historyResetAt" class="mgr-notice" role="status">
				{{ $t('manager.historyReset.notice') }}
				<button
					type="button"
					class="mgr-notice-dismiss"
					@click="dismissHistoryReset"
				>
					{{ $t('manager.historyReset.dismiss') }}
				</button>
			</p>
		</section>
		<DetailPanel
			:tab="store.panel.tab"
			:rooms="store.rooms"
			:machines="pairing.machines"
			:info="activeInfo"
			:quota="activeQuota"
			:active-key="store.activeKey ?? undefined"
			:messages="messages"
			:audit="store.panel.audit"
			:audit-loading="store.panel.auditLoading"
			:audit-error="store.panel.auditError"
			:alarms="store.panel.alarms"
			:alarms-loading="store.panel.alarmsLoading"
			:alarms-error="store.panel.alarmsError"
			:trust="trust.trust"
			:artifacts="artifacts"
			:artifacts-loading="artifactsLoading"
			:artifacts-error="artifactsError"
			:artifact-name="inlineArtifact.name"
			:artifact-version="inlineArtifact.version"
			:artifact-view-mode="inlineArtifact.viewMode"
			:artifact-refresh-token="inlineArtifactRefreshToken"
			:artifact-busy="inlineArtifactBusy"
			:pending-replies="activePendingReplies"
			@tab="onSelectTab"
			@select="store.selectFromHierarchy"
			@refresh-alarms="store.loadAlarms()"
			@delete-alarm="store.deleteAlarm"
			@clear-alarms="store.clearAllAlarms()"
			@devices="trust.openPanel()"
			@open-artifact="openArtifact"
			@list-artifacts="showArtifactsList"
			@create-artifact="openNewArtifact"
			@expand-artifact="expandArtifact"
			@refresh-artifacts="loadArtifacts"
			@refresh-audit="store.loadAudit()"
			@artifact-saved="onArtifactSaved"
			@artifact-quote="onArtifactQuote"
			@add-pending-reply="onAddPendingReply"
			@send-immediate-reply="onSendImmediateReply"
			@artifact-state="onArtifactState"
			@artifact-busy="inlineArtifactBusy = $event"
			@copy="copy"
		/>
		<StatusBar
			v-if="!embedded"
			:scope="$t('manager.statusbar.scope')"
			:chat="activeTitle"
			:live="live"
		/>
		<div
			v-if="!sidebarCollapsed"
			class="rz rz-left"
			role="separator"
			aria-orientation="vertical"
			:style="{ left: `${leftW - 3}px` }"
			@pointerdown="startResize('left', $event)"
			@dblclick="resetWidth('left')"
		></div>
		<div
			v-if="viewport > RIGHT_PANEL_HIDE_AT"
			class="rz rz-right"
			role="separator"
			aria-orientation="vertical"
			:style="{ right: `${rightW - 3}px` }"
			@pointerdown="startResize('right', $event)"
			@dblclick="resetWidth('right')"
		></div>
		<input ref="file" type="file" multiple hidden @change="onFiles" />
		<NewSessionDialog
			v-if="store.newSession.open"
			:form="store.newSession.form"
			:template="store.newSession.template"
			:machines="store.machines"
			:machine-info="pairing.machines"
			:profiles="store.newSession.profiles"
			:busy="store.newSession.busy"
			:error="store.newSession.error"
			:targets="store.newSession.targets"
			:desktop-policy="permitPolicy.desktop"
			:local-line="store.newSession.localLine"
			:line-state="store.newSession.lineState"
			:pair-busy="store.newSession.pairBusy"
			:pair-error="store.newSession.pairError"
			:paired="store.newSession.paired"
			@update:template="store.newSession.template = $event"
			@submit="store.submitNewSession()"
			@need-line="store.loadLocalLine()"
			@recheck="store.recheckPairing()"
			@pair="(line, label) => store.pairMachine(line, label)"
			@cancel="store.closeNewSession()"
		/>
		<ControlDialog
			v-else-if="store.control.open"
			:mode="store.control.open"
			:title="controlTitle"
			:count="store.control.keys.length"
			:show-no-sandbox="store.control.showNoSandbox"
			:show-bypass="store.control.showBypass"
			:no-sandbox="store.control.noSandbox"
			:bypass="store.control.bypass"
			:busy="store.control.busy"
			:error="store.control.error"
			@update:no-sandbox="store.setControlNoSandbox"
			@update:bypass="store.setControlBypass"
			@confirm="store.confirmControl()"
			@cancel="store.closeControl()"
		/>
		<MentionConfirmDialog
			v-else-if="store.mention.confirm"
			:kind="store.mention.confirm.kind"
			@confirm="store.confirmMention()"
			@cancel="store.cancelMention()"
		/>
		<SwitchAgentDialog
			v-else-if="store.switcher.open"
			:agent="store.switcher.agent"
			:model="store.switcher.model"
			:models="store.switchModels"
			:labels="store.switchLabels"
			:current="switchTargetInfo?.agent"
			:current-model="switchTargetInfo?.model"
			:source-bypass="switchTargetInfo?.switch_bypass === true"
			:keep-bypass="store.switcher.keepBypass"
			:busy="store.switcher.busy"
			:error="store.switcher.error"
			@pick="store.pickSwitchAgent"
			@update:model="store.pickSwitchModel"
			@update:keep-bypass="store.setSwitchKeepBypass"
			@submit="store.submitSwitch()"
			@cancel="store.closeSwitch()"
		/>
		<JoinConfirmDialog
			v-else-if="trust.current?.type === 'join'"
			:label="trust.current.join.label"
			:kind="trust.current.join.kind"
			:fp="trust.current.join.fp"
			:busy="trust.busy"
			:error="trust.error"
			@approve="trust.decideJoin(true)"
			@reject="trust.decideJoin(false)"
		/>
		<RevokeConfirmDialog
			v-else-if="trust.current?.type === 'revoke'"
			:revoker-label="trust.current.revoke.revoker_label"
			:revoker-fp="trust.current.revoke.revoker_fp"
			:target-label="trust.current.revoke.target_label"
			:target-fp="trust.current.revoke.target_fp"
			:busy="trust.busy"
			:error="trust.error"
			@approve="trust.decideRevoke(true)"
			@reject="trust.decideRevoke(false)"
			@dismiss="trust.deferRevoke()"
		/>
		<RevokeConfirmDialog
			v-else-if="revokeDevice"
			:target-label="revokeDevice.label"
			:target-fp="revokeDevice.fp"
			:busy="trust.busy"
			:error="trust.error"
			@approve="trust.confirmRevoke()"
			@reject="trust.cancelRevoke()"
			@dismiss="trust.cancelRevoke()"
		/>
		<ConfirmKindDialog
			v-else-if="confirmKindDevice && trust.confirmKindTarget"
			:label="confirmKindDevice.label"
			:fp="confirmKindDevice.fp"
			:kind="trust.confirmKindTarget.kind"
			:busy="trust.busy"
			:error="trust.error"
			@approve="trust.submitConfirmKind()"
			@cancel="trust.cancelConfirmKind()"
		/>
		<ResetIdentityDialog
			v-else-if="trust.resetOpen"
			v-model="trust.resetText"
			:busy="trust.busy"
			:error="trust.error"
			@confirm="trust.resetIdentity()"
			@cancel="trust.cancelReset()"
		/>
		<PairDeviceDialog
			v-else-if="trust.pair.mode"
			v-model="trust.pair.text"
			:mode="trust.pair.mode"
			:code="trust.pair.code"
			:qr="trust.pair.qr"
			:seconds-left="trust.pair.secondsLeft"
			:expired="trust.pair.expired"
			:loading="trust.pair.loading"
			:busy="trust.busy"
			:error="trust.error"
			@submit="trust.submitCode()"
			@renew="trust.openAddDevice()"
			@close="trust.closePair()"
		/>
		<DevicesPanel
			v-else-if="trust.panelOpen"
			:devices="trust.trust?.devices ?? []"
			:key-mismatch="trust.trust?.key_mismatch ?? []"
			:alerts="trust.trust?.alerts ?? []"
			:seq-gaps="trust.trust?.seq_gaps ?? []"
			:can-join="trust.trust?.can_join_with_code ?? false"
			:joining="trust.trust?.joining ?? false"
			:auto-join-error="trust.trust?.auto_join_error ?? null"
			:busy="trust.busy"
			:error="trust.error"
			@revoke="trust.revoke"
			@confirm-kind="trust.askConfirmKind"
			@reset="trust.openReset()"
			@add-device="trust.openAddDevice()"
			@enter-code="trust.openEnterCode()"
			@close="trust.closePanel()"
		>
			<template #settings>
				<PermitPolicy
					:value="permitPolicy.desktop"
					:warning="permitPolicy.warning"
					:outdated="permitPolicy.outdated"
					:busy="permitPolicy.busy"
					:error="permitPolicy.error"
					@change="permitPolicy.setDesktop"
				/>
			</template>
		</DevicesPanel>
		<MessageReaderDialog
			v-else-if="expandedMessage"
			:message="expandedMessage"
			:html="bodyHtml[expandedMessage.id]"
			:room-local="expandedRoomLocal"
			@copy="copy"
			@open-decision="openDecisionCard"
			@close="closeReader"
		/>
		<MiniOutboxDialog
			v-else-if="miniOutboxOpen"
			:open="miniOutboxOpen"
			:initial-draft="miniOutboxDraft"
			:initial-where="miniOutboxWhere"
			@close="closeMiniOutbox"
		/>
		<SendToAgentDialog
			v-else-if="sendToAgentMessage"
			:rooms="agentTargets"
			:excerpt="sendToAgentExcerpt"
			@pick="onPickSendToAgentRoom"
			@cancel="closeSendToAgentDialog"
		/>
		<ArtifactDialog
			v-else-if="artifactDialog && activeInfo"
			:room="activeInfo.room"
			:initial-name="artifactDialog.name"
			:initial-version="artifactDialog.version"
			:initial-mode="artifactDialog.mode"
			:initial-draft-name="artifactDialog.draftName"
			:initial-draft-content="artifactDialog.draftContent"
			:initial-draft-summary="artifactDialog.draftSummary"
			:create="artifactDialog.create"
			:refresh-token="inlineArtifactRefreshToken"
			:pending-replies="activePendingReplies"
			@close="closeArtifactDialog"
			@saved="onArtifactSaved"
			@quote="onArtifactQuote"
			@add-pending-reply="onAddPendingReply"
			@send-immediate-reply="onSendImmediateReply"
			@copy="copy"
		/>
		<OpenInMenu />
		<SilentFileDrawer
			v-if="silentFile.open && activeSessionCwd"
			:cwd="activeSessionCwd"
			:initial-path="silentFile.path"
			@close="closeSilentFile"
		/>
		<ManulMascot
			:visible="manulVisible"
			:voice-phase="voiceCall.state.phase"
			:voice-agent-state="voiceCall.state.agentState"
			:screen-assist-active="manulScreenAssistActive"
			:open-decisions-count="manulOpenDecisionsCount"
			:active-working-count="manulActiveWorkingCount"
			:thinking-active="manulThinkingActive"
			:last-error-at-ms="manulLastErrorAtMs"
			:last-shipped-at-ms="manulLastShippedAtMs"
			:last-activity-at-ms="manulLastActivityAtMs"
			:room-name="activeTitle"
			@hide="setManulVisible(false)"
		/>
	</div>
</template>

<script lang="ts">
	import DockBackButton from '@/components/desktop/DockBackButton.vue';
	import {
		resetShellSidebarWidth,
		setShellSidebarWidth,
		shellSidebarWidth,
	} from '@/components/desktop/sidebarWidth';
	import type { ManagerChatActionSnapshot } from '@/pluginSystem/host';
	import { installManagerChatRelayClient } from '@/pluginSystem/managerChatRelay';
	import { toAppLink } from '@/utils/appLinks';
	import {
		desktopPlatform,
		desktopWindowLabel,
		isDesktopApp,
	} from '@/utils/desktop';
	import {
		sendToMainWindow,
		TASK_WINDOW_CREATE_TASK,
	} from '@/utils/taskWindowBridge';
	import { computed, defineComponent, ref } from 'vue';
	import { onDecisionsChanged } from '../decisions/api';
	import { currentLocale } from '../i18n';
	import {
		decisionsFocusCard,
		decisionsOpenForSession,
		managerArtifactList,
		managerOpenAppLink,
		managerOpenExternalUrl,
		managerOpenPath,
		managerOpenUrlIn,
		managerStageDraft,
		managerTakeFocusRoom,
		managerTakeStagedDraft,
		onManagerFocusRoom,
		onManagerResync,
		onManagerStageDraft,
		type StagedDraft,
	} from './api';
	import { extractDroppedFiles, hasDraggedFiles } from './attachmentChips';
	import {
		bindPopoutRooms,
		openManagerChatWindow,
		parsePopoutParams,
		setChatWindowTitle,
	} from './chatWindow';
	import { attachFilesToStore } from './clipboard';
	import ArtifactDialog from './components/ArtifactDialog.vue';
	import CaptureBlockedBanner from './components/CaptureBlockedBanner.vue';
	import ChatHeader from './components/ChatHeader.vue';
	import ChatList from './components/ChatList.vue';
	import Composer from './components/Composer.vue';
	import ConnectFollowers from './components/ConnectFollowers.vue';
	import ControlDialog from './components/ControlDialog.vue';
	import DecisionCard from './components/DecisionCard.vue';
	import DetailPanel from './components/DetailPanel.vue';
	import GateBlockersBanner from './components/GateBlockersBanner.vue';
	import Icon from './components/Icon.vue';
	import InteractiveDialogCard from './components/InteractiveDialogCard.vue';
	import ManagerPtyView from './components/ManagerPtyView.vue';
	import ManagerStoppedBanner from './components/ManagerStoppedBanner.vue';
	import ManulMascot from './components/ManulMascot.vue';
	import MentionConfirmDialog from './components/MentionConfirmDialog.vue';
	import MentionMenu from './components/MentionMenu.vue';
	import MessageList from './components/MessageList.vue';
	import MessageReaderDialog from './components/MessageReaderDialog.vue';
	import MiniOutboxDialog from './components/MiniOutboxDialog.vue';
	import NewSessionDialog from './components/NewSessionDialog.vue';
	import OpenInMenu from './components/OpenInMenu.vue';
	import PermitCard from './components/PermitCard.vue';
	import PermitPolicy from './components/PermitPolicy.vue';
	import PollCard from './components/PollCard.vue';
	import QuestionsPocketPopover from './components/QuestionsPocketPopover.vue';
	import RateLimitBanner from './components/RateLimitBanner.vue';
	import RemotePolicy from './components/RemotePolicy.vue';
	import RunnerAddedNotice from './components/RunnerAddedNotice.vue';
	import SearchPanel from './components/SearchPanel.vue';
	import SendToAgentDialog from './components/SendToAgentDialog.vue';
	import SilentFileDrawer from './components/SilentFileDrawer.vue';
	import SlashMenu from './components/SlashMenu.vue';
	import SpawnApprovalCard from './components/SpawnApprovalCard.vue';
	import StatusBar from './components/StatusBar.vue';
	import SwitchAgentDialog from './components/SwitchAgentDialog.vue';
	import TalkModeHud from './components/TalkModeHud.vue';
	import TerminalDraftBanner from './components/TerminalDraftBanner.vue';
	import ConfirmKindDialog from './components/trust/ConfirmKindDialog.vue';
	import DevicesPanel from './components/trust/DevicesPanel.vue';
	import JoinConfirmDialog from './components/trust/JoinConfirmDialog.vue';
	import PairDeviceDialog from './components/trust/PairDeviceDialog.vue';
	import ResetIdentityDialog from './components/trust/ResetIdentityDialog.vue';
	import RevokeConfirmDialog from './components/trust/RevokeConfirmDialog.vue';
	import {
		composerPlaceholder,
		headerSubtitle,
		isOwnerMessage,
		roomAgent,
		slashHint,
		truncate,
		type RoomMenuAction,
	} from './components/viewHelpers';
	import VoiceCallPanel from './components/VoiceCallPanel.vue';
	import WelcomeState from './components/WelcomeState.vue';
	import {
		EXPLICIT_REPLY_FOCUS_OPTIONS,
		focusComposerIfAllowed,
		type ComposerFocusOptions,
	} from './composerFocus';
	import { refreshDecisionCardIndex } from './decisionCardTitles';
	import { localSessionOf, localSessionRoomKey } from './decisionLinks';
	import { buildManagerStartCommand } from './delivery';
	import { dialogRefOf, liveDialogFor } from './dialogRefs';
	import {
		findMessageForCard,
		normalizeFocusTarget,
		shouldCancelFocusJumpOnRoomChange,
		shouldCancelFocusJumpOnUserSelect,
		type FocusRoomTarget,
		type PendingFocusJump,
	} from './focusJump';
	import { useFollowersStore } from './followersStore';
	import { copyText, renderBody } from './format';
	import { handoffChain, resolveLatestSuccessorKey } from './handoff';
	import { loadResetSeen, saveResetSeen, unseenResetAt } from './historyReset';
	import {
		loadPinnedRooms,
		savePinnedRooms,
		toggleCollapsed,
	} from './machineCollapse';
	import { sharedWithPhone } from './machineTree';
	import { loadManulVisible, saveManulVisible } from './mascot/manulPrefs';
	import { createNumbersController } from './numbersMode';
	import {
		closeOpenInMenu,
		loadOpenApps,
		openApps,
		resolveOpenTarget,
		type OpenInAppApp,
		type OpenInAppCommand,
		type OpenMessage,
		type ResolvedOpenTarget,
	} from './openInApp';
	import { usePairingStore } from './pairingStore';
	import {
		composeWidths,
		DEFAULT_WIDTH,
		loadWidth,
		RIGHT_PANEL_HIDE_AT,
		saveWidth,
		shellColumns,
		type PanelSide,
	} from './panelWidths';
	import { permitGroups } from './permitCards';
	import { usePermitPolicyStore } from './permitPolicyStore';
	import {
		agentTargetRooms,
		buildPluginTaskPrefill,
		defaultDraftTargetRoom,
		formatPluginDraftWithAiPrompt,
		formatPluginSendToAgentDraft,
	} from './pluginBridge';
	import { pollGroups, pollHidden } from './pollCards';
	import {
		resolveRoomQuota,
		useProviderLimitsStore,
		type ProviderQuotaSummary,
	} from './providerLimits';
	import {
		canShowPty,
		isPtyToggleShortcut,
		ptyShortcutLabel,
		type RoomViewMode,
	} from './ptyView';
	import { quickRepliesStore } from './quickReplies';
	import type { MessageSelection } from './quoteSelection';
	import { useRemotePolicyStore } from './remotePolicyStore';
	import { bindManagerResync } from './resync';
	import { createVoiceRoutine, readStoredToken } from './routinesClient';
	import { infoTitle } from './sessionTitle';
	import { useManagerStore } from './store';
	import { findMessageByFragment } from './stt/copyTargets';
	import { isPttRelease, matchesPttHotkey } from './stt/pttHotkey';
	import { setSystemVoiceInAppActive } from './stt/systemVoice';
	import { sttModels, sttSettings, talkMode } from './stt/talkMode';
	import { useTrustStore } from './trustStore';
	import { externalVoice } from './tts/externalVoice';
	import { speaker } from './tts/speaker';
	import {
		roomKey,
		type ChatMessage,
		type OpenQuestion,
		type RoomInfo,
		type RoomRef,
	} from './types';
	import {
		buildVoiceCallContext,
		detectSessionTransitions,
		snapshotSessions,
		type SessionSnapshot,
	} from './voice/toolBridge';
	import type { VoiceActionRef } from './voice/types';
	import { createVoiceCallController } from './voice/useVoiceCall';
	import {
		buildVoiceBriefing,
		VOICE_BRIEFING_SPEAKER_ID,
		type VoiceBriefingResult,
	} from './voice/voiceBriefing';

	const numbersController = createNumbersController();

	export default defineComponent({
		name: 'ManagerApp',
		components: {
			ChatHeader,
			DockBackButton,
			ControlDialog,
			ChatList,
			Composer,
			ConfirmKindDialog,
			DecisionCard,
			PermitCard,
			InteractiveDialogCard,
			CaptureBlockedBanner,
			ManagerPtyView,
			PollCard,
			QuestionsPocketPopover,
			SpawnApprovalCard,
			ArtifactDialog,
			DetailPanel,
			DevicesPanel,
			ConnectFollowers,
			PermitPolicy,
			RemotePolicy,
			GateBlockersBanner,
			PairDeviceDialog,
			Icon,
			JoinConfirmDialog,
			MentionConfirmDialog,
			MentionMenu,
			MessageList,
			MessageReaderDialog,
			OpenInMenu,
			MiniOutboxDialog,
			NewSessionDialog,
			RateLimitBanner,
			ManagerStoppedBanner,
			ManulMascot,
			ResetIdentityDialog,
			RunnerAddedNotice,
			RevokeConfirmDialog,
			SearchPanel,
			SendToAgentDialog,
			SilentFileDrawer,
			SlashMenu,
			StatusBar,
			SwitchAgentDialog,
			TalkModeHud,
			TerminalDraftBanner,
			VoiceCallPanel,
			WelcomeState,
		},
		setup(_props, { attrs }) {
			const embedded = computed(
				() => attrs.embedded !== undefined && attrs.embedded !== false,
			);
			const active = computed(() => attrs.active !== false);
			const topbarRightReady = ref(false);
			const popping = ref(false);
			const popOutManager = async (): Promise<void> => {
				if (popping.value) return;
				popping.value = true;
				try {
					const { invoke } = await import('@tauri-apps/api/core');
					await invoke('screen_pop_out', { screen: 'manager' });
				} catch (error) {
					console.error('Could not pop out manager', error);
				} finally {
					popping.value = false;
				}
			};
			const trust = useTrustStore();
			const pairing = usePairingStore();
			const store = useManagerStore();
			const resolveVoiceRoom = (
				originRoom: RoomRef | null,
			): RoomRef | undefined =>
				originRoom ??
				store.rooms.find((r) => roomKey(r.room) === store.activeKey)?.room ??
				store.rooms.find((r) => r.room.kind === 'manager')?.room ??
				store.rooms[0]?.room;

			const voiceCall = createVoiceCallController({
				apiBase: import.meta.env.VITE_API_BASE_URL ?? '',
				getRooms: () => store.rooms,
				getRoomMessages: (room) => store.messagesByRoom[roomKey(room)] ?? [],
				onSummary: (summary, md, originRoom) => {
					const targetRoom = resolveVoiceRoom(originRoom);
					if (targetRoom) {
						store.appendVoiceSummary(targetRoom, summary.call_id, md);
					}
				},
				onPostNote: ({ id, markdown, originRoom }) => {
					const targetRoom = resolveVoiceRoom(originRoom);
					if (targetRoom) {
						store.appendLocalMessage(targetRoom, id, markdown);
					}
				},
			});
			return {
				embedded,
				active,
				topbarRightReady,
				popping,
				popOutManager,
				store,
				voiceCall,
				talk: talkMode.state,
				sttSettings,
				RIGHT_PANEL_HIDE_AT,
				trust,
				pairing,
				providerLimits: useProviderLimitsStore(),
				remotePolicy: useRemotePolicyStore(),
				permitPolicy: usePermitPolicyStore(),
				followers: useFollowersStore(async () => {
					await pairing.refreshMachines();
					await trust.refresh();
				}),
			};
		},
		computed: {
			activeSessionCwd(): string | undefined {
				return this.activeInfo?.local === true && this.activeInfo.cwd?.trim()
					? this.activeInfo.cwd
					: undefined;
			},
			activePendingReplies() {
				const key = this.store.activeKey;
				if (!key) return [];
				return this.store.pendingReplies.filter((r) => r.roomKey === key);
			},
			voiceCallLive(): boolean {
				const p = this.voiceCall.state.phase;
				return (
					p === 'connecting' ||
					p === 'connected' ||
					p === 'reconnecting' ||
					p === 'ending'
				);
			},
			voiceBriefingSpeaking(): boolean {
				return speaker.speakingId === VOICE_BRIEFING_SPEAKER_ID;
			},
			speakerAvailable(): boolean {
				return speaker.available;
			},
			inAppVoiceActive(): boolean {
				return (
					this.talk.active ||
					this.talk.pttActive ||
					this.talk.walkActive ||
					this.voiceCallLive
				);
			},
			historyResetAt(): number {
				return unseenResetAt(this.trust.trust?.alerts ?? [], this.resetSeen);
			},
			widths(): { left: number; right: number } {
				return composeWidths(
					this.embedded ? shellSidebarWidth.value : this.wantLeft,
					this.wantRight,
					this.viewport,
				);
			},
			leftW(): number {
				return this.widths.left;
			},
			rightW(): number {
				return this.widths.right;
			},
			shellStyle(): Record<string, string> {
				return {
					gridTemplateColumns: shellColumns(
						this.leftW,
						this.rightW,
						this.viewport,
						!this.sidebarCollapsed,
					),
				};
			},
			gateBlockers(): string[] {
				return this.trust.trust?.gate_blockers ?? this.pairing.blockers;
			},
			sharedWithPhone(): boolean {
				return sharedWithPhone(this.trust.trust?.devices);
			},
			revokeDevice() {
				return (
					this.trust.trust?.devices.find(
						(d) => d.id === this.trust.revokeTarget,
					) ?? null
				);
			},
			confirmKindDevice() {
				return (
					this.trust.trust?.devices.find(
						(d) => d.id === this.trust.confirmKindTarget?.id,
					) ?? null
				);
			},
			managerKey(): string | null {
				const rooms = this.store.rooms.filter((r) => r.room.kind === 'manager');
				const active = this.store.activeKey;
				const pick =
					rooms.find((r) => roomKey(r.room) === active) ??
					rooms.find((r) => r.room.machine === this.activeInfo?.room.machine) ??
					rooms[0];
				return pick ? roomKey(pick.room) : null;
			},
			searchScope(): 'chat' | 'all' | 'manager' {
				const key = this.store.search.scopeKey;
				if (!key) return 'all';
				if (key.startsWith('manager:') && key !== this.store.activeKey)
					return 'manager';
				return 'chat';
			},
			activeInfo() {
				return this.store.rooms.find(
					(r) => roomKey(r.room) === this.store.activeKey,
				);
			},
			quotaByRoom(): Record<string, ProviderQuotaSummary> {
				const snapshot = {
					localLimits: this.providerLimits.localLimits,
					machines: this.providerLimits.machines,
				};
				const nowMs = this.providerLimits.nowMs;
				const out: Record<string, ProviderQuotaSummary> = {};
				for (const r of this.store.rooms) {
					const q = resolveRoomQuota(r, snapshot, nowMs);
					if (q) out[roomKey(r.room)] = q;
				}
				return out;
			},
			activeQuota(): ProviderQuotaSummary | null {
				if (!this.activeInfo) return null;
				return this.quotaByRoom[roomKey(this.activeInfo.room)] ?? null;
			},
			canPty(): boolean {
				return canShowPty(this.activeInfo);
			},
			activeSessionId(): string {
				return this.activeInfo?.room.session ?? '';
			},
			activePtyMachine(): string {
				if (!this.activeInfo || this.activeInfo.local === true) return '';
				return this.activeInfo.room.machine;
			},
			ptyShortcut(): string {
				return ptyShortcutLabel();
			},
			showPty(): boolean {
				return (
					this.activeInfo?.room.kind !== 'plugin' &&
					this.viewMode === 'pty' &&
					this.canPty
				);
			},
			deliveryWho(): string {
				const info = this.activeInfo;
				if (!info) return '';
				return info.agent
					? `${info.agent} on ${info.room.machine}`
					: info.room.machine;
			},
			deliveryMachine(): string {
				const id = this.activeInfo?.room.machine;
				if (!id) return '';
				const known = this.pairing.machines.find((m) => m.machine === id);
				return known?.label || id.slice(0, 12);
			},
			subtitle(): string {
				return this.activeInfo
					? headerSubtitle(this.activeInfo, this.store.rooms, (k, n) =>
							this.$t(k, { count: n }, n),
						)
					: '';
			},
			composerVoiceState(): 'listening' | 'asleep' | '' {
				if (!this.talk.active) return '';
				if (this.talk.standby) return 'asleep';
				if (
					this.talk.muted ||
					this.talk.pausedByTts ||
					!this.talk.windowFocused
				) {
					return '';
				}
				return 'listening';
			},
			composerVoicePlaceholder(): string {
				return this.composerVoiceState === 'asleep'
					? this.$t('manager.talkV4.asleepPlaceholder')
					: this.placeholder;
			},
			placeholder(): string {
				return composerPlaceholder(this.activeInfo, (k, p) =>
					this.$t(k, p ?? {}),
				);
			},
			isActivePluginRoom(): boolean {
				return this.activeInfo?.room.kind === 'plugin';
			},
			isActivePluginReadOnly(): boolean {
				return (
					this.activeInfo?.room.kind === 'plugin' &&
					(this.activeInfo.read_only === true ||
						this.activeInfo.can_send !== true)
				);
			},
			hasBlockingOverlay(): boolean {
				return Boolean(
					this.store.newSession.open ||
					this.store.control.open ||
					this.store.mention.confirm ||
					this.store.switcher.open ||
					this.trust.current ||
					this.revokeDevice ||
					(this.confirmKindDevice && this.trust.confirmKindTarget) ||
					this.trust.resetOpen ||
					this.trust.pair.mode ||
					this.trust.panelOpen ||
					this.expandedMessage ||
					this.miniOutboxOpen ||
					this.sendToAgentMessage ||
					this.artifactDialog ||
					this.questionsOpen,
				);
			},
			agentTargets(): RoomInfo[] {
				return agentTargetRooms(this.store.rooms);
			},
			sendToAgentExcerpt(): string {
				if (!this.sendToAgentMessage) return '';
				return truncate(this.sendToAgentMessage.body_md.trim(), 200);
			},
			hint() {
				return (
					slashHint(this.store.slash.picked, this.store.draft.text) ?? undefined
				);
			},
			live(): boolean {
				const key = this.store.activeKey;
				return !!key && this.store.activityByRoom[key]?.state === 'working';
			},
			activeHandoffPredecessorKeys(): string[] {
				if (!this.store.activeKey) return [];
				const chain = handoffChain(this.store.rooms, this.store.activeKey);
				return chain.slice(0, -1).map((r) => roomKey(r.room));
			},
			messages() {
				return this.store.timelineMessages(this.store.activeKey);
			},
			permitGroupByMessage() {
				return permitGroups(this.messages);
			},
			pollGroupByMessage() {
				return pollGroups(this.messages);
			},
			shownMessages() {
				const groups = this.permitGroupByMessage;
				const polls = this.pollGroupByMessage;
				return this.messages.filter((m) => {
					if (pollHidden(m, polls)) return false;
					const d = m.decision;
					if (!d?.card_id) return true;
					return d.permit ? !!groups[m.id] : !d.closed;
				});
			},
			bodyHtml(): Record<string, string> {
				return Object.fromEntries(
					this.messages.map((m) => [m.id, renderBody(m.body_md)]),
				);
			},
			expandedRoomLocal(): boolean {
				const message = this.expandedMessage;
				if (!message) return false;
				const key = roomKey(message.room);
				return (
					this.store.rooms.find((r) => roomKey(r.room) === key)?.local === true
				);
			},
			expandedMessage(): ChatMessage | null {
				if (!this.expandedMessageId) return null;
				return (
					this.messages.find((m) => m.id === this.expandedMessageId) ?? null
				);
			},
			roomTitles(): Record<string, string> {
				return Object.fromEntries(
					this.store.rooms.map((r) => [roomKey(r.room), this.roomTitle(r)]),
				);
			},
			roomAgents(): Record<string, string | undefined> {
				return Object.fromEntries(
					this.store.rooms.map((r) => [roomKey(r.room), roomAgent(r)]),
				);
			},
			activeTitle(): string {
				return this.activeInfo ? this.roomTitle(this.activeInfo) : '';
			},
			controlTitle(): string {
				const key = this.store.control.key;
				const info = key
					? this.store.rooms.find((r) => roomKey(r.room) === key)
					: undefined;
				return info ? this.roomTitle(info) : this.activeTitle;
			},
			switchTargetInfo(): RoomInfo | undefined {
				const key = this.store.switcher.key;
				return (
					(key
						? this.store.rooms.find((r) => roomKey(r.room) === key)
						: undefined) ?? this.activeInfo
				);
			},
			talkTargetLabel(): string {
				const info = this.activeInfo;
				if (!info) return '';
				const machine = this.deliveryMachine;
				const title = this.roomTitle(info);
				return machine ? `${title} · ${machine}` : title;
			},
			manulScreenAssistActive(): boolean {
				return this.voiceCall.state.screenShareMode !== 'off';
			},
			manulActiveWorkingCount(): number {
				let count = 0;
				for (const r of this.store.rooms) {
					const key = roomKey(r.room);
					const state = (r.state ?? '').toLowerCase();
					if (
						state === 'working' ||
						this.store.activityByRoom[key]?.state === 'working'
					) {
						count += 1;
					}
				}
				return count;
			},
			manulOpenDecisionsCount(): number {
				let count = this.roomCardIds.length;
				for (const r of this.store.rooms) {
					const state = (r.state ?? '').toLowerCase();
					if (
						r.active_dialog ||
						(r.questions?.length ?? 0) > 0 ||
						state === 'needs_answer' ||
						state === 'blocked'
					) {
						count += 1;
					}
				}
				return count;
			},
			manulThinkingActive(): boolean {
				const phase = this.voiceCall.state.phase;
				const agentState = this.voiceCall.state.agentState;
				return (
					phase === 'connecting' ||
					phase === 'reconnecting' ||
					agentState === 'thinking' ||
					agentState === 'tool_call' ||
					this.store.control.busy ||
					this.store.managerStart.busy
				);
			},
		},
		data() {
			const popout = parsePopoutParams();
			return {
				popoutMode: popout.popout,
				popoutRoomKey: popout.popout ? popout.roomKey : null,
				pendingPopoutRoomKey: popout.roomKey,
				selectingPopoutRoom: false,
				sidebarCollapsed: popout.popout,
				voiceBriefing: null as VoiceBriefingResult | null,
				voiceBriefingLoading: false,
				voiceBriefingLoadGen: 0,
				voiceBriefingCallStarting: false,
				sidebarPttGen: 0,
				sidebarPttHolding: false,
				chatDragDepth: 0,
				chatDragOver: false,
				wantLeft: this.embedded ? shellSidebarWidth.value : loadWidth('left'),
				wantRight: loadWidth('right'),
				viewport: window.innerWidth,
				unlistenResync: null as (() => void) | null,
				unlistenFocusRoom: null as (() => void) | null,
				unlistenStageDraft: null as (() => void) | null,
				unlistenPopoutRooms: null as (() => void) | null,
				unlistenDecisions: null as (() => void) | null,
				unlistenWindowFocus: null as (() => void) | null,
				disposePluginChatRelay: null as (() => void) | null,
				focusTarget: null as FocusRoomTarget | null,
				pendingFocusJump: null as PendingFocusJump | null,
				focusJumpSeq: 0,
				pendingStagedDrafts: [] as StagedDraft[],
				drainingStagedDrafts: false,
				drainStagedDraftsAgain: false,
				applyingStagedDraft: false,
				roomCardIds: [] as string[],
				roomCardsReq: 0,
				gone: false,
				stopWatch: null as (() => void) | null,
				stopMachines: null as (() => void) | null,
				stopProviderLimits: null as (() => void) | null,
				resetSeen: loadResetSeen(),
				expandedMessageId: null as string | null,
				miniOutboxOpen: false,
				miniOutboxDraft: '',
				miniOutboxWhere: 'Manager Chat',
				questionsOpen: false,
				viewMode: 'chat' as RoomViewMode,
				artifacts: [] as import('./types').ArtifactSummary[],
				artifactsLoading: false,
				artifactsError: '',
				artifactsReqId: 0,
				inlineArtifact: {
					name: '',
					version: undefined as number | undefined,
					mode: 'view' as import('./artifacts').ArtifactMode,
					viewMode: 'viewer' as 'viewer' | 'list' | 'create',
				},
				inlineArtifactRefreshToken: 0,
				managerCmdCopied: false,
				managerCmdCopiedTimer: null as ReturnType<typeof setTimeout> | null,
				inlineArtifactBusy: false,
				manulVisible: loadManulVisible(),
				pinnedRoomKeys: loadPinnedRooms(),
				poppedOutRoomKeys: [] as string[],
				manulLastErrorAtMs: null as number | null,
				manulLastShippedAtMs: null as number | null,
				manulLastActivityAtMs: Date.now(),
				manulSessionSnapshot: new Map<string, SessionSnapshot>(),
				manulEmittedEvents: new Set<string>(),
				artifactDialog: null as {
					name: string;
					version?: number;
					mode?: import('./artifacts').ArtifactMode;
					draftName?: string;
					draftContent?: string;
					draftSummary?: string;
					create: boolean;
				} | null,
				sendToAgentMessage: null as ChatMessage | null,
				sendToAgentSourceRoom: null as RoomInfo | null,
				silentFile: {
					open: false,
					path: null as string | null,
				},
			};
		},
		watch: {
			activeSessionCwd(next: string | undefined, prev: string | undefined) {
				if (next !== prev && this.silentFile.open) {
					this.silentFile = { open: false, path: null };
				}
			},
			shownMessages() {
				if (this.pendingFocusJump) {
					void this.applyPendingFocusJump(this.pendingFocusJump.token);
				}
			},
			'store.rooms'() {
				this.applyFocusSession();
				this.applyPopoutRoom();
				void this.applyStagedDraft();
				this.voiceCall.syncRooms(this.store.rooms);
				this.syncManulRoomEvents();
			},
			'store.control.error'(next: string | null) {
				if (next) {
					const now = Date.now();
					this.manulLastErrorAtMs = now;
					this.manulLastActivityAtMs = now;
				}
			},
			'voiceCall.state.error'(next: string | null) {
				if (next) {
					const now = Date.now();
					this.manulLastErrorAtMs = now;
					this.manulLastActivityAtMs = now;
				}
			},
			'voiceCall.state.phase'(next: string, prev: string) {
				if (next !== prev) {
					this.touchManulActivity();
				}
				if (next !== 'idle' && speaker.speakingId) {
					speaker.stop();
				}
			},
			inAppVoiceActive(next: boolean) {
				void setSystemVoiceInAppActive(next);
			},
			manulActiveWorkingCount(next: number, prev: number) {
				if (next !== prev) {
					this.touchManulActivity();
				}
			},
			'store.activeKey'(next: string | null) {
				if (shouldCancelFocusJumpOnRoomChange(this.pendingFocusJump, next)) {
					this.pendingFocusJump = null;
				}
				if (this.popoutMode) {
					void setChatWindowTitle(this.activeTitle);
				}
				void this.refreshRoomCards();
				talkMode.onRoomChanged();
				closeOpenInMenu();
				this.expandedMessageId = null;
				this.questionsOpen = false;
				this.viewMode = 'chat';
				this.artifactDialog = null;
				this.inlineArtifact = {
					name: '',
					version: undefined,
					mode: 'view',
					viewMode: 'viewer',
				};
				this.inlineArtifactRefreshToken = 0;
				this.inlineArtifactBusy = false;
				this.artifactsReqId += 1;
				this.artifacts = [];
				this.artifactsLoading = false;
				this.artifactsError = '';
				if (this.store.panel.tab === 'artifacts') {
					void this.loadArtifacts();
				}
				if (next) {
					this.scheduleComposerFocus();
				}
			},
			showPty(next: boolean, prev: boolean) {
				if (prev && !next) {
					this.scheduleComposerFocus();
				}
			},
			'activeInfo.questions'(next?: OpenQuestion[]) {
				if (!next?.length) {
					this.questionsOpen = false;
				}
			},
			canPty(next: boolean) {
				if (!next && this.viewMode === 'pty') {
					this.viewMode = 'chat';
				}
			},
			activeTitle(next: string) {
				if (this.popoutMode) {
					void setChatWindowTitle(next);
				}
			},
			messages(next: ChatMessage[], prev: ChatMessage[]) {
				if (next.length > prev.length) {
					this.manulLastActivityAtMs = Date.now();
					const addedArtifacts = next
						.slice(prev.length)
						.map((m) => m.artifact)
						.filter((a): a is import('./types').ArtifactCard => !!a);
					if (addedArtifacts.length > 0) {
						void this.loadArtifacts();
						const matchesInline =
							this.inlineArtifact.viewMode === 'viewer' &&
							this.inlineArtifact.version === undefined &&
							this.inlineArtifact.name &&
							addedArtifacts.some((a) => a.name === this.inlineArtifact.name);
						const matchesDialog =
							this.artifactDialog &&
							!this.artifactDialog.create &&
							this.artifactDialog.version === undefined &&
							addedArtifacts.some((a) => a.name === this.artifactDialog?.name);
						if (matchesInline || matchesDialog) {
							this.inlineArtifactRefreshToken += 1;
						}
					}
				}
				if (
					this.talk.active &&
					!this.talk.walkActive &&
					!this.talk.pttActive &&
					this.sttSettings.settings.autoReadReplies &&
					prev.length > 0 &&
					next.length > prev.length
				) {
					const fresh = next
						.slice(prev.length)
						.filter(
							(m) =>
								m.kind === 'text' && !isOwnerMessage(m) && m.body_md.trim(),
						);
					const last = fresh[fresh.length - 1];
					if (last) {
						speaker.toggle(last.id, last.body_md);
					}
				}
			},
		},
		mounted() {
			this.topbarRightReady = Boolean(
				document.getElementById('shell-topbar-right'),
			);
			this.$watch('active', (now: boolean) => {
				if (!this.embedded) return;
				this.syncTalkWindowFocus();
				if (now) {
					this.scheduleComposerFocus();
				} else {
					talkMode.endPtt();
				}
			});
			this.unlistenResync = bindManagerResync(onManagerResync, () => {
				void this.store.refreshActive();
				void this.pairing.refreshMachines();
			});
			void this.store.init({
				initialRoomKey: this.pendingPopoutRoomKey,
				lockedRoomKey: this.popoutRoomKey,
				persistPlace: !this.popoutMode,
			});
			void this.store.loadManagerAgents();
			if (this.popoutMode) {
				void setChatWindowTitle(this.activeTitle);
			} else {
				void this.takeFocusSession();
				void this.takeStagedDraft();
				void onManagerFocusRoom(() => void this.takeFocusSession())
					.then((off) => {
						if (this.gone) off();
						else this.unlistenFocusRoom = off;
					})
					.catch(() => undefined);
				void onManagerStageDraft(() => void this.takeStagedDraft())
					.then((off) => {
						if (this.gone) off();
						else this.unlistenStageDraft = off;
					})
					.catch(() => undefined);
				this.unlistenPopoutRooms = bindPopoutRooms((keys) => {
					if (!this.gone) this.poppedOutRoomKeys = keys;
				});
			}
			void onDecisionsChanged(() => {
				void this.refreshRoomCards();
				refreshDecisionCardIndex();
			})
				.then((off) => {
					if (this.gone) off();
					else this.unlistenDecisions = off;
				})
				.catch(() => undefined);
			void this.trust.init();
			void this.pairing.start().then(() => this.trust.refresh());
			void this.followers.refresh();
			void this.remotePolicy.refresh();
			void this.permitPolicy.refresh();
			void loadOpenApps();
			void externalVoice.load();
			void sttSettings.load();
			void sttModels.refresh();
			void quickRepliesStore.syncFromCloud().catch(() => undefined);
			this.bindTalkHost();
			this.stopMachines = this.pairing.watch(5000);
			void this.providerLimits.refresh();
			this.stopProviderLimits = this.providerLimits.watch(60_000);
			window.addEventListener('keydown', this.onGlobalKey);
			window.addEventListener('focus', this.syncTalkWindowFocus);
			window.addEventListener('blur', this.syncTalkWindowFocus);
			document.addEventListener('visibilitychange', this.syncTalkWindowFocus);
			this.syncTalkWindowFocus();
			window.addEventListener('keyup', this.onGlobalKeyUp);
			window.addEventListener('blur', this.onWindowBlur);
			window.addEventListener('focus', this.onWindowFocus);
			window.addEventListener('resize', this.onWindowResize);
			window.addEventListener('dragover', this.preventWindowFileDrop);
			window.addEventListener('drop', this.preventWindowFileDrop);
			window.addEventListener('pointerdown', this.touchManulActivity, {
				passive: true,
			});
			window.addEventListener('keydown', this.touchManulActivity, {
				passive: true,
			});
			document.addEventListener('visibilitychange', this.onVisibilityChange);
			this.stopWatch = this.store.watchRooms(5000);
			if (isDesktopApp()) {
				void import('@tauri-apps/api/window')
					.then(({ getCurrentWindow }) =>
						getCurrentWindow().onFocusChanged(({ payload: focused }) => {
							if (
								focused &&
								!document.hidden &&
								(this.popoutMode || document.hasFocus())
							) {
								this.scheduleComposerFocus();
							}
						}),
					)
					.then((off) => {
						if (this.gone) off();
						else this.unlistenWindowFocus = off;
					})
					.catch(() => undefined);
				const label = desktopWindowLabel() ?? 'manager';
				void installManagerChatRelayClient(label)
					.then(({ client, dispose }) => {
						if (this.gone) {
							dispose();
							return;
						}
						this.store.setPluginChatBridge(client);
						const offSnap = client.subscribeSnapshot((snap) => {
							this.store.ingestPluginSnapshot(snap);
							this.applyPopoutRoom();
						});
						if (
							client.snapshot.value.providers.length > 0 ||
							client.snapshot.value.actions.length > 0
						) {
							this.store.ingestPluginSnapshot(client.snapshot.value);
							this.applyPopoutRoom();
						}
						const offMsgs = client.subscribeMessages((pushed) => {
							this.store.ingestPluginMessages(pushed);
						});
						this.disposePluginChatRelay = () => {
							offSnap();
							offMsgs();
							this.store.setPluginChatBridge(null);
							dispose();
						};
					})
					.catch(() => undefined);
			}
		},
		beforeUnmount() {
			this.gone = true;
			this.disposePluginChatRelay?.();
			this.disposePluginChatRelay = null;
			this.unlistenFocusRoom?.();
			this.unlistenStageDraft?.();
			this.unlistenPopoutRooms?.();
			this.unlistenDecisions?.();
			this.unlistenWindowFocus?.();
			talkMode.stop();
			if (speaker.speakingId === VOICE_BRIEFING_SPEAKER_ID) {
				speaker.stop();
			}
			void this.voiceCall.dispose();
			void setSystemVoiceInAppActive(false);
			window.removeEventListener('keydown', this.onGlobalKey);
			window.removeEventListener('dragover', this.preventWindowFileDrop);
			window.removeEventListener('drop', this.preventWindowFileDrop);
			window.removeEventListener('focus', this.syncTalkWindowFocus);
			window.removeEventListener('blur', this.syncTalkWindowFocus);
			document.removeEventListener(
				'visibilitychange',
				this.syncTalkWindowFocus,
			);
			talkMode.bindHost(null);
			this.unlistenResync?.();
			this.stopWatch?.();
			this.store.stopQueuePoll();
			this.stopMachines?.();
			this.stopProviderLimits?.();
			this.store.clearAttachmentPreviews();
			window.removeEventListener('keydown', this.onGlobalKey);
			window.removeEventListener('dragover', this.preventWindowFileDrop);
			window.removeEventListener('drop', this.preventWindowFileDrop);
			window.removeEventListener('keyup', this.onGlobalKeyUp);
			window.removeEventListener('blur', this.onWindowBlur);
			window.removeEventListener('focus', this.onWindowFocus);
			window.removeEventListener('resize', this.onWindowResize);
			window.removeEventListener('pointerdown', this.touchManulActivity);
			window.removeEventListener('keydown', this.touchManulActivity);
			document.removeEventListener('visibilitychange', this.onVisibilityChange);
			if (this.managerCmdCopiedTimer) {
				clearTimeout(this.managerCmdCopiedTimer);
				this.managerCmdCopiedTimer = null;
			}
			this.trust.dispose();
		},
		methods: {
			openSilentFile(path?: string) {
				if (!this.activeSessionCwd) return;
				this.silentFile = { open: true, path: path ?? null };
			},
			closeSilentFile() {
				this.silentFile = { open: false, path: null };
			},
			async takeFocusSession() {
				const raw = await managerTakeFocusRoom().catch(() => null);
				const target = normalizeFocusTarget(raw);
				if (!target) return;
				this.focusTarget = target;
				this.applyFocusSession();
			},
			applyFocusSession() {
				if (!this.focusTarget) return;
				const key = localSessionRoomKey(
					this.store.rooms,
					this.focusTarget.session,
				);
				if (!key) return;
				const target = this.focusTarget;
				this.focusTarget = null;
				const wantsJump =
					Boolean(target.card_id) || target.created_at_ms !== undefined;
				const expectedKey = resolveLatestSuccessorKey(this.store.rooms, key);
				let token = 0;
				if (wantsJump) {
					this.focusJumpSeq += 1;
					token = this.focusJumpSeq;
					this.pendingFocusJump = {
						requestedKey: key,
						roomKey: expectedKey,
						cardId: target.card_id,
						createdAtMs: target.created_at_ms,
						token,
						historyLoaded: false,
					};
				} else {
					this.pendingFocusJump = null;
				}
				void this.store
					.select(key)
					.then(() => {
						if (!wantsJump) return;
						const pending = this.pendingFocusJump;
						if (!pending || pending.token !== token) return;
						if (this.store.activeKey !== expectedKey) {
							this.pendingFocusJump = null;
							return;
						}
						this.pendingFocusJump = {
							...pending,
							historyLoaded: true,
						};
						void this.applyPendingFocusJump(token);
					})
					.catch(() => {
						if (this.pendingFocusJump?.token === token) {
							this.pendingFocusJump = null;
						}
					});
			},
			async applyPendingFocusJump(token: number) {
				const pending = this.pendingFocusJump;
				if (!pending || pending.token !== token || !pending.historyLoaded) {
					return;
				}
				if (this.store.activeKey !== pending.roomKey) {
					this.pendingFocusJump = null;
					return;
				}
				const match = findMessageForCard(this.shownMessages, {
					cardId: pending.cardId,
					createdAtMs: pending.createdAtMs,
				});
				if (!match) {
					if (this.shownMessages.length > 0) {
						this.pendingFocusJump = null;
					}
					return;
				}
				await this.$nextTick();
				const current = this.pendingFocusJump;
				if (
					!current ||
					current.token !== token ||
					!current.historyLoaded ||
					this.store.activeKey !== current.roomKey
				) {
					this.pendingFocusJump = null;
					return;
				}
				const list = this.$refs.list as
					{ jumpToMessage?: (id: string) => boolean } | undefined;
				const jumped = list?.jumpToMessage?.(match.id) ?? false;
				if (jumped) {
					this.pendingFocusJump = null;
				}
			},
			applyPopoutRoom() {
				const key = this.popoutRoomKey ?? this.pendingPopoutRoomKey;
				if (!key || this.selectingPopoutRoom) return;
				if (this.store.activeKey === key) {
					this.pendingPopoutRoomKey = null;
					return;
				}
				if (!this.store.rooms.some((r) => roomKey(r.room) === key)) return;
				this.pendingPopoutRoomKey = null;
				this.selectingPopoutRoom = true;
				void this.store.select(key).finally(() => {
					this.selectingPopoutRoom = false;
				});
			},
			onSelectRoom(key: string) {
				if (shouldCancelFocusJumpOnUserSelect(this.pendingFocusJump, key)) {
					this.pendingFocusJump = null;
				}
				if (!this.popoutMode && this.poppedOutRoomKeys.includes(key)) {
					this.openRoomInWindow(key);
					return;
				}
				if (
					this.popoutMode &&
					this.popoutRoomKey &&
					key !== this.popoutRoomKey
				) {
					this.openRoomInWindow(key);
					return;
				}
				void this.store.select(key);
				this.scheduleComposerFocus();
			},
			openRoomInWindow(key: string) {
				const info = this.store.rooms.find((r) => roomKey(r.room) === key);
				const title = info ? this.roomTitle(info) : null;
				void openManagerChatWindow({ roomKey: key, title }).catch(() => {
					/* desktop window open errors are non-fatal */
				});
			},
			async takeStagedDraft() {
				if (this.drainingStagedDrafts) {
					this.drainStagedDraftsAgain = true;
					return;
				}
				this.drainingStagedDrafts = true;
				try {
					do {
						this.drainStagedDraftsAgain = false;
						while (true) {
							const draft = await managerTakeStagedDraft().catch(() => null);
							if (!draft) break;
							this.pendingStagedDrafts.push(draft);
						}
					} while (this.drainStagedDraftsAgain);
				} finally {
					this.drainingStagedDrafts = false;
				}
				if (this.pendingStagedDrafts.length > 0) {
					await this.applyStagedDraft();
				}
			},
			async applyStagedDraft() {
				if (this.applyingStagedDraft) return;
				this.applyingStagedDraft = true;
				try {
					const failedRooms = new Set<string>();
					while (true) {
						const entry = this.pendingStagedDrafts.find((d) => {
							const k = roomKey(d.room);
							return (
								!failedRooms.has(k) &&
								this.store.rooms.some((r) => roomKey(r.room) === k)
							);
						});
						if (!entry) break;
						const key = roomKey(entry.room);
						try {
							await this.store.select(key);
						} catch {
							failedRooms.add(key);
							continue;
						}
						if (this.store.activeKey !== key) {
							failedRooms.add(key);
							continue;
						}
						const idx = this.pendingStagedDrafts.indexOf(entry);
						if (idx !== -1) this.pendingStagedDrafts.splice(idx, 1);
						const cur = this.store.draft.text;
						const sep =
							cur === '' || cur.endsWith('\n') || cur.endsWith(' ')
								? ''
								: '\n\n';
						this.store.draft.text = cur + sep + entry.text;
					}
				} finally {
					this.applyingStagedDraft = false;
				}
			},
			async refreshRoomCards() {
				const session = localSessionOf(this.activeInfo);
				const req = ++this.roomCardsReq;
				const ids = session
					? await decisionsOpenForSession(session).catch(() => [])
					: [];
				if (req === this.roomCardsReq) this.roomCardIds = ids;
			},
			openRoomDecision() {
				const id = this.roomCardIds[0];
				if (id) void decisionsFocusCard(id).catch(() => undefined);
			},
			openDecisionCard(id: string) {
				if (id) void decisionsFocusCard(id).catch(() => undefined);
			},
			dismissHistoryReset() {
				this.resetSeen = this.historyResetAt;
				saveResetSeen(this.resetSeen);
			},
			revokeAddedRunner() {
				const id = this.pairing.notice?.deviceId;
				this.pairing.dismiss();
				if (id) this.trust.revoke(id);
			},
			onWindowResize() {
				this.viewport = window.innerWidth;
			},
			startResize(side: PanelSide, e: PointerEvent) {
				e.preventDefault();
				const el = e.currentTarget as HTMLElement;
				el.setPointerCapture?.(e.pointerId);
				const startX = e.clientX;
				const startW = side === 'left' ? this.leftW : this.rightW;
				const move = (ev: PointerEvent) => {
					if (ev.buttons === 0) return;
					const delta = ev.clientX - startX;
					if (side === 'left') {
						const next = startW + delta;
						this.wantLeft = this.embedded ? setShellSidebarWidth(next) : next;
					} else {
						this.wantRight = startW - delta;
					}
				};
				const up = () => {
					el.removeEventListener('pointermove', move);
					el.removeEventListener('pointerup', up);
					el.removeEventListener('pointercancel', up);
					el.removeEventListener('lostpointercapture', up);
					if (side === 'left' && this.embedded) {
						this.wantLeft = setShellSidebarWidth(this.leftW);
					} else {
						this.wantLeft = this.leftW;
						this.wantRight = this.rightW;
						saveWidth(side, side === 'left' ? this.leftW : this.rightW);
					}
				};
				el.addEventListener('pointermove', move);
				el.addEventListener('pointerup', up);
				el.addEventListener('pointercancel', up);
				el.addEventListener('lostpointercapture', up);
			},
			resetWidth(side: PanelSide) {
				if (side === 'left') {
					if (this.embedded) {
						this.wantLeft = resetShellSidebarWidth();
						return;
					}
					this.wantLeft = DEFAULT_WIDTH.left;
				} else {
					this.wantRight = DEFAULT_WIDTH.right;
				}
				saveWidth(side, DEFAULT_WIDTH[side]);
			},
			scheduleComposerFocus(options?: ComposerFocusOptions) {
				void this.$nextTick(() => {
					if (this.gone || (this.embedded && !this.active)) return;
					const composer = this.$refs.composer as
						{ inputElement?: () => HTMLTextAreaElement | null } | undefined;
					focusComposerIfAllowed(
						{
							hasActiveRoom: Boolean(this.activeInfo),
							ptyActive: this.showPty,
							searchOpen: this.store.search.open,
							readOnly: this.isActivePluginReadOnly,
							hasBlockingOverlay: this.hasBlockingOverlay,
						},
						composer?.inputElement?.() ?? null,
						document,
						window,
						options,
					);
				});
			},
			onReplyMessage(message: ChatMessage | null) {
				this.store.setReply(message);
				if (!message) return;
				window.getSelection()?.removeAllRanges();
				this.scheduleComposerFocus(EXPLICIT_REPLY_FOCUS_OPTIONS);
			},
			onQuoteSelection(selection: MessageSelection) {
				this.store.quoteSelection(selection);
				window.getSelection()?.removeAllRanges();
				this.scheduleComposerFocus(EXPLICIT_REPLY_FOCUS_OPTIONS);
			},
			onAddPendingReply(payload: import('./pendingReplies').NewPendingReply) {
				this.store.addPendingReply(payload);
				this.scheduleComposerFocus(EXPLICIT_REPLY_FOCUS_OPTIONS);
			},
			onWindowFocus() {
				if (this.embedded && !this.active) return;
				void this.store.loadRooms().catch(() => undefined);
				this.scheduleComposerFocus();
			},
			onDraftInput(text: string) {
				talkMode.onUserTyped();
				this.store.onInput(text);
			},
			isEditableTarget(target: EventTarget | null): boolean {
				const el = target as HTMLElement | null;
				if (!el) return false;
				const tag = el.tagName?.toLowerCase();
				if (
					tag === 'input' ||
					tag === 'textarea' ||
					tag === 'select' ||
					tag === 'button' ||
					tag === 'a'
				) {
					return true;
				}
				return Boolean(
					el.isContentEditable || el.closest?.('[contenteditable]'),
				);
			},
			matchesPttHotkey(e: KeyboardEvent): boolean {
				return matchesPttHotkey(this.sttSettings.settings.pttHotkey, e);
			},
			syncTalkWindowFocus() {
				const focused =
					(!this.embedded || this.active) &&
					(typeof document === 'undefined'
						? true
						: document.hasFocus() && document.visibilityState !== 'hidden');
				talkMode.setWindowFocused(focused);
			},
			onGlobalKey(e: KeyboardEvent) {
				if (this.embedded && !this.active) return;
				if (e.isComposing) return;
				if (!e.repeat && isPtyToggleShortcut(e)) {
					if (this.viewMode === 'pty' || this.canPty) {
						e.preventDefault();
						if (this.store.search.open && this.viewMode === 'chat') {
							this.store.closeSearch();
						}
						this.setViewMode(this.viewMode === 'pty' ? 'chat' : 'pty');
						return;
					}
				}
				if (!this.isEditableTarget(e.target) && this.matchesPttHotkey(e)) {
					e.preventDefault();
					if (!e.repeat) void talkMode.startPtt();
					return;
				}
				if (
					e.code === 'Space' &&
					!e.altKey &&
					!e.ctrlKey &&
					!e.metaKey &&
					!e.shiftKey &&
					!e.repeat &&
					this.talk.active &&
					!this.isEditableTarget(e.target)
				) {
					e.preventDefault();
					talkMode.toggleMute();
					return;
				}
				if (!this.embedded && (e.metaKey || e.ctrlKey) && e.key === 'k') {
					e.preventDefault();
					this.store.openSearch();
				} else if (
					(e.metaKey || e.ctrlKey) &&
					((!e.shiftKey && e.key.toLowerCase() === 'p') ||
						(e.shiftKey && e.key.toLowerCase() === 'o')) &&
					this.activeSessionCwd &&
					this.viewMode !== 'pty'
				) {
					e.preventDefault();
					this.openSilentFile();
				} else if (e.key === 'Escape' && this.silentFile.open) {
					e.preventDefault();
					this.closeSilentFile();
				} else if (e.key === 'Escape' && this.talk.pendingActionKind) {
					e.preventDefault();
					talkMode.cancelPendingAction();
				} else if (e.key === 'Escape' && this.store.search.open) {
					this.store.closeSearch();
				}
			},
			onGlobalKeyUp(e: KeyboardEvent) {
				if (this.embedded && !this.active) return;
				const released = isPttRelease(this.sttSettings.settings.pttHotkey, e);
				if (released) {
					talkMode.endPtt();
				}
			},
			onWindowBlur() {
				talkMode.endPtt();
			},
			onVisibilityChange() {
				if (document.hidden) {
					talkMode.endPtt();
				} else if (!this.embedded || this.active) {
					this.scheduleComposerFocus();
				}
			},
			machineLabel(id: string): string {
				const known = this.pairing.machines.find((m) => m.machine === id);
				return known?.label || id.slice(0, 12);
			},
			roomTitle(info: RoomInfo): string {
				return infoTitle(info, this.machineLabel(info.room.machine), (k, p) =>
					this.$t(k, p ?? {}),
				).text;
			},
			bindTalkHost() {
				talkMode.bindHost({
					getRooms: () =>
						this.store.rooms.map((r) => {
							const machineEntry = this.pairing.machines.find(
								(m) => m.machine === r.room.machine,
							);
							return {
								key: roomKey(r.room),
								title: this.roomTitle(r),
								slug: r.room.kind === 'session' ? r.room.session : 'manager',
								agent: r.agent,
								machine: machineEntry?.label ?? r.room.machine,
								machineId: r.room.machine,
								lastActivityMs: r.last?.ts_ms,
							};
						}),
					getActiveRoomKey: () => this.store.activeKey,
					getDraftText: () => this.store.draft.text,
					setDraftText: (text: string) => {
						this.store.draft.text = text;
						this.store.onInput(text);
					},
					sendDraft: () =>
						this.activeInfo?.room.kind === 'plugin'
							? Promise.resolve()
							: this.store.send(),
					selectRoom: (key: string) => this.store.select(key),
					scrollBy: (direction) => {
						(
							this.$refs.list as
								{ scrollByStep?: (d: 'up' | 'down') => void } | undefined
						)?.scrollByStep?.(direction);
					},
					scrollTo: (edge) => {
						const list = this.$refs.list as
							{ scrollToTop?: () => void; jumpToEnd?: () => void } | undefined;
						if (edge === 'top') list?.scrollToTop?.();
						else list?.jumpToEnd?.();
					},
					scrollMessage: (direction) => {
						(
							this.$refs.list as
								{ scrollMessage?: (d: 'prev' | 'next') => void } | undefined
						)?.scrollMessage?.(direction);
					},
					startAutoScroll: () => {
						(
							this.$refs.list as { startAutoScroll?: () => void } | undefined
						)?.startAutoScroll?.();
					},
					adjustAutoScroll: (delta) => {
						(
							this.$refs.list as
								{ adjustAutoScrollSpeed?: (d: number) => void } | undefined
						)?.adjustAutoScrollSpeed?.(delta);
					},
					stopAutoScroll: () => {
						(
							this.$refs.list as { stopAutoScroll?: () => void } | undefined
						)?.stopAutoScroll?.();
					},
					isAutoScrolling: () =>
						(this.$refs.list as { autoScrollActive?: boolean } | undefined)
							?.autoScrollActive === true,
					expandLast: () => {
						const list = this.shownMessages;
						for (let i = list.length - 1; i >= 0; i--) {
							const m = list[i];
							if (m.kind === 'text' && !isOwnerMessage(m)) {
								this.openReader(m);
								return;
							}
						}
						const last = list[list.length - 1];
						if (last) this.openReader(last);
					},
					closeModal: () => {
						if (this.expandedMessageId) this.closeReader();
						else if (this.artifactDialog) this.closeArtifactDialog();
						else if (this.questionsOpen) this.closeQuestions(false);
						else if (this.store.search.open) this.store.closeSearch();
						else if (this.store.control.open) this.store.closeControl();
						else if (this.store.switcher.open) this.store.closeSwitch();
						else if (this.store.newSession.open) this.store.closeNewSession();
					},
					nextChat: (step) => {
						const rooms = this.store.rooms;
						if (!rooms.length) return;
						const idx = rooms.findIndex(
							(r) => roomKey(r.room) === this.store.activeKey,
						);
						const nextIdx =
							idx < 0 ? 0 : (idx + step + rooms.length) % rooms.length;
						void this.store.select(roomKey(rooms[nextIdx].room));
					},
					jumpChat: (edge) => {
						const rooms = this.store.rooms;
						if (!rooms.length) return;
						const target =
							edge === 'first' ? rooms[0] : rooms[rooms.length - 1];
						void this.store.select(roomKey(target.room));
					},
					nextUnread: () => {
						const rooms = this.store.rooms;
						const target = rooms.find((r) => {
							const k = roomKey(r.room);
							return (
								k !== this.store.activeKey &&
								(this.store.unreadByRoom[k] ?? 0) > 0
							);
						});
						if (target) void this.store.select(roomKey(target.room));
					},
					nextQuestions: () => {
						const rooms = this.store.rooms;
						const target = rooms.find((r) => {
							const k = roomKey(r.room);
							return (
								k !== this.store.activeKey && (r.questions?.length ?? 0) > 0
							);
						});
						if (target) void this.store.select(roomKey(target.room));
					},
					readAloud: () => {
						if (this.activeInfo?.room.kind === 'plugin') return;
						const list = this.shownMessages;
						for (let i = list.length - 1; i >= 0; i--) {
							const m = list[i];
							if (m.kind === 'text' && !isOwnerMessage(m) && m.body_md.trim()) {
								speaker.toggle(m.id, m.body_md);
								return;
							}
						}
					},
					getCopyCandidates: () =>
						this.shownMessages
							.filter(
								(m) =>
									m.kind === 'text' && !isOwnerMessage(m) && m.body_md.trim(),
							)
							.map((m) => ({ id: m.id, body: m.body_md })),
					copyToClipboard: (text: string) => copyText(text),
					resolveOpenTarget: (cmd: OpenInAppCommand) =>
						this.resolveVoiceOpenTarget(cmd),
					runOpenTarget: (target, app, scope) =>
						this.runVoiceOpenTarget(target, app, scope),
					walk: {
						listChats: () => {
							const rows = this.store.rooms.map((r) => {
								const n = this.store.unreadByRoom[roomKey(r.room)] ?? 0;
								const title = this.roomTitle(r);
								return n > 0 ? `${title}, ${n} unread` : title;
							});
							return rows.length ? rows.slice(0, 12).join('. ') : 'No chats.';
						},
						threadText: (key: string) =>
							(this.store.messagesByRoom[key] ?? [])
								.filter((m) => m.kind === 'text' && m.body_md.trim())
								.slice(-5)
								.map(
									(m) =>
										`${isOwnerMessage(m) ? 'You' : 'They'}: ${m.body_md
											.trim()
											.slice(0, 600)}`,
								)
								.join('\n'),
						sendToRoom: (key: string, text: string) =>
							this.store.sendTextToRoom(key, text),
					},
					replyToFragment: (query: string) => {
						const hit = findMessageByFragment(
							this.shownMessages
								.filter((m) => m.kind === 'text' && m.body_md.trim())
								.map((m) => ({ id: m.id, body: m.body_md })),
							query,
						);
						const target = hit
							? this.shownMessages.find((m) => m.id === hit.id)
							: null;
						if (!target) return false;
						this.onReplyMessage(target);
						return true;
					},
					createRoutine: (input) =>
						createVoiceRoutine(input, {
							baseUrl: import.meta.env.VITE_API_BASE_URL ?? '',
							token: readStoredToken(window.localStorage),
						}),
					showNumbers: () => {
						const root = (this.$refs.list as { $el?: HTMLElement } | undefined)
							?.$el;
						return root ? numbersController.show(root).length : 0;
					},
					hideNumbers: () => numbersController.hide(),
					refreshNumbers: () => {
						if (numbersController.active) numbersController.refresh();
					},
					numberAction: async (action, n) => {
						const target = numbersController.get(n);
						if (!target || !target.el.isConnected) return 'missing';
						const message = target.messageId
							? this.shownMessages.find((m) => m.id === target.messageId)
							: undefined;
						if (action === 'open') {
							if (target.kind === 'message') {
								if (!message) return 'missing';
								this.openReader(message);
							} else {
								target.el.click();
							}
							return 'ok';
						}
						if (action === 'reply') {
							if (!message) return 'unsupported';
							this.onReplyMessage(message);
							return 'ok';
						}
						if (target.kind === 'message') {
							if (!message) return 'missing';
							return (await copyText(message.body_md)) ? 'ok' : 'unsupported';
						}
						const href =
							target.kind === 'link'
								? (target.el as HTMLAnchorElement).href
								: target.label;
						return href && (await copyText(href)) ? 'ok' : 'unsupported';
					},
					showQuestions: () => {
						if (this.activeInfo?.questions?.length) {
							this.questionsOpen = true;
						}
					},
					dropAllQuestions: () => {
						if (this.activeInfo?.questions?.length) {
							void this.store.dismissAllQuestions(this.activeInfo.room);
							this.questionsOpen = false;
						}
					},
					openArtifacts: () => {
						this.onSelectTab('artifacts');
					},
					stopAgent: (targetRoomKey: string) => {
						if (this.store.activeKey === targetRoomKey) {
							void this.store.stopActive();
						}
					},
				});
			},
			voiceOpenMessages(): OpenMessage[] {
				const local = this.activeInfo?.local === true;
				return this.shownMessages
					.filter(
						(m) => m.kind === 'text' && !isOwnerMessage(m) && m.body_md.trim(),
					)
					.map((m) => ({ id: m.id, body: m.body_md, roomLocal: local }));
			},
			resolveVoiceOpenTarget(cmd: OpenInAppCommand): ResolvedOpenTarget {
				return resolveOpenTarget(cmd, {
					messages: this.voiceOpenMessages(),
					expandedId: this.expandedMessageId,
					apps: openApps.value,
				});
			},
			async runVoiceOpenTarget(
				target: Extract<ResolvedOpenTarget, { ok: true }>,
				app: OpenInAppApp,
				scope: 'file' | 'folder' | 'this' | null,
			): Promise<boolean> {
				try {
					if (target.kind === 'link') {
						if (app === null) await managerOpenExternalUrl(target.value);
						else await managerOpenUrlIn(target.value, app);
						return true;
					}
					const pathScope = scope === 'folder' ? 'folder' : 'item';
					if (app === 'finder') {
						await managerOpenPath({
							path: target.value,
							action: 'reveal',
							scope: pathScope,
						});
					} else if (app !== null) {
						await managerOpenPath({
							path: target.value,
							action: 'open_in',
							appId: app,
							scope: pathScope,
						});
					} else {
						return false;
					}
					return true;
				} catch {
					return false;
				}
			},
			toggleVoiceCall() {
				if (this.voiceCallLive) {
					void this.voiceCall.endCall();
					return;
				}
				if (this.voiceBriefingCallStarting) return;
				if (speaker.speakingId) {
					speaker.stop();
				}
				if (this.talk.active || this.talk.pttActive) {
					talkMode.stop();
				}
				const info = this.activeInfo;
				const activeKey = info ? roomKey(info.room) : undefined;
				const context = buildVoiceCallContext({
					activeRoom: info,
					messages: activeKey
						? (this.store.messagesByRoom[activeKey] ?? [])
						: [],
					rooms: this.store.rooms,
				});
				this.voiceBriefingCallStarting = true;
				void this.voiceCall
					.startCall({
						originRoom: info?.room ?? null,
						roomId: activeKey,
						machine: info?.room.machine,
						language:
							typeof navigator !== 'undefined' && navigator.language
								? navigator.language.slice(0, 2)
								: 'en',
						context,
					})
					.catch(() => undefined)
					.finally(() => {
						this.voiceBriefingCallStarting = false;
					});
			},
			async loadVoiceBriefing() {
				const gen = ++this.voiceBriefingLoadGen;
				this.voiceBriefingLoading = true;
				try {
					const locale =
						currentLocale() ||
						(typeof navigator !== 'undefined' && navigator.language) ||
						'en';
					const result = await buildVoiceBriefing({
						locale,
						rooms: this.store.rooms,
						unreadByRoom: this.store.unreadByRoom,
						messagesByRoom: this.store.messagesByRoom,
						routinesAuth: {
							baseUrl: import.meta.env.VITE_API_BASE_URL ?? '',
							token: readStoredToken(window.localStorage),
						},
					});
					if (gen !== this.voiceBriefingLoadGen) return;
					this.voiceBriefing = result;
				} catch {
					// buildVoiceBriefing catches per-source errors; guard unexpected failures.
				} finally {
					if (gen === this.voiceBriefingLoadGen) {
						this.voiceBriefingLoading = false;
					}
				}
			},
			openVoiceBriefing() {
				void this.loadVoiceBriefing();
			},
			startVoiceBriefingCall() {
				if (
					this.voiceCallLive ||
					this.voiceBriefingCallStarting ||
					!this.voiceBriefing
				) {
					return;
				}
				if (speaker.speakingId) {
					speaker.stop();
				}
				if (this.talk.active || this.talk.pttActive) {
					talkMode.stop();
				}
				const info = this.activeInfo;
				const activeKey = info ? roomKey(info.room) : undefined;
				this.voiceBriefingCallStarting = true;
				void this.voiceCall
					.startCall({
						originRoom: info?.room ?? null,
						roomId: activeKey,
						machine: info?.room.machine,
						language: this.voiceBriefing.locale,
						context: this.voiceBriefing.callContext,
					})
					.catch(() => undefined)
					.finally(() => {
						this.voiceBriefingCallStarting = false;
					});
			},
			readVoiceBriefing() {
				if (
					this.voiceCallLive ||
					this.voiceBriefingCallStarting ||
					!this.voiceBriefing
				) {
					return;
				}
				if (this.talk.active || this.talk.pttActive) {
					talkMode.stop();
				}
				speaker.toggle(
					VOICE_BRIEFING_SPEAKER_ID,
					this.voiceBriefing.spokenScript,
				);
			},
			stopVoiceBriefing() {
				if (speaker.speakingId === VOICE_BRIEFING_SPEAKER_ID) {
					speaker.stop();
				}
			},
			openVoiceActionRef(ref: VoiceActionRef) {
				if (ref.kind === 'session' && ref.id) {
					const match = this.store.rooms.find(
						(r) => r.room.kind === 'session' && r.room.session === ref.id,
					);
					if (match) {
						void this.store.select(roomKey(match.room));
						return;
					}
				}
				if (ref.url) {
					if (toAppLink(ref.url) !== null) {
						void managerOpenAppLink(ref.url).catch(() =>
							managerOpenExternalUrl(ref.url!).catch(() => undefined),
						);
					} else {
						void managerOpenExternalUrl(ref.url).catch(() => undefined);
					}
				}
			},
			toggleTalkMode() {
				void talkMode.toggleHandsFree();
			},
			stopTalkMode() {
				talkMode.stop();
				void this.voiceCall.dispose();
			},
			toggleTalkMute() {
				talkMode.toggleMute();
			},
			toggleTalkWalk() {
				void talkMode.toggleWalk();
			},
			sleepTalkMode() {
				talkMode.enterStandby();
			},
			wakeTalkMode() {
				talkMode.wakeFromStandby();
			},
			rescueWakeTalk() {
				void talkMode.rescueWake();
			},
			rescueIgnoreTalk() {
				talkMode.rescueIgnore();
			},
			startPushToTalk() {
				void talkMode.startPtt();
			},
			endPushToTalk() {
				talkMode.endPtt();
			},
			cancelTalkAutoSend() {
				talkMode.cancelAutoSend();
			},
			cancelTalkPendingAction() {
				talkMode.cancelPendingAction();
			},
			executeTalkPendingActionNow() {
				talkMode.executePendingActionNow();
			},
			sendTalkDraftNow() {
				talkMode.sendDraftNow();
			},
			clearTalkDraftNow() {
				talkMode.clearDraftNow();
			},
			confirmTalkStopAgent() {
				talkMode.confirmStopAgent();
			},
			cancelTalkStopAgent() {
				talkMode.cancelStopAgent();
			},
			async focusPermitPolicy() {
				this.trust.openPanel();
				await this.$nextTick();
				const box = document.querySelector('.mgr-permit-policy');
				box?.scrollIntoView({ block: 'center' });
				(
					box?.querySelector<HTMLInputElement>('input:checked') ??
					box?.querySelector<HTMLInputElement>('input')
				)?.focus();
			},
			openEncryptionPanel() {
				if (!this.wantRight) this.wantRight = DEFAULT_WIDTH.right;
				this.onSelectTab('encryption');
			},
			openVoiceSettings() {
				this.onSelectTab('voice');
			},
			openArtifactsPanel() {
				if (!this.wantRight) this.wantRight = DEFAULT_WIDTH.right;
				this.onSelectTab('artifacts');
			},
			dialogRefOf,
			liveDialogOf(message: ChatMessage) {
				const ref = dialogRefOf(message);
				return ref ? liveDialogFor(message, ref, this.store.rooms) : null;
			},
			dialogKey(message: ChatMessage): string {
				const live = this.liveDialogOf(message);
				return live ? roomKey(live.room.room) : '';
			},
			openRoom(room: RoomRef) {
				this.onSelectRoom(roomKey(room));
			},
			onKey(e: KeyboardEvent) {
				if (this.store.mention.open) {
					if (e.key === 'ArrowDown') {
						e.preventDefault();
						this.store.moveMention(1);
					} else if (e.key === 'ArrowUp') {
						e.preventDefault();
						this.store.moveMention(-1);
					} else if (e.key === 'Tab' || e.key === 'Enter') {
						e.preventDefault();
						this.store.pickMention();
					} else if (e.key === 'Escape') {
						this.store.closeMention();
					}
					return;
				}
				if (!this.store.slash.open) return;
				if (e.key === 'ArrowDown') {
					e.preventDefault();
					this.store.moveSlash(1);
				} else if (e.key === 'ArrowUp') {
					e.preventDefault();
					this.store.moveSlash(-1);
				} else if (e.key === 'Tab' || e.key === 'Enter') {
					e.preventDefault();
					this.store.pickSlash();
				} else if (e.key === 'Escape') {
					this.store.closeSlash();
				}
			},
			onScope(scope: 'chat' | 'all' | 'manager') {
				this.store.search.scopeKey =
					scope === 'chat'
						? this.store.activeKey
						: scope === 'manager'
							? this.managerKey
							: null;
				void this.store.runSearch(this.store.search.text);
			},
			async onHit(hit: Parameters<typeof this.store.jumpToHit>[0]) {
				this.store.closeSearch();
				const hitKey = roomKey(hit.room);
				if (
					this.popoutMode &&
					this.popoutRoomKey &&
					hitKey !== this.popoutRoomKey
				) {
					this.openRoomInWindow(hitKey);
					return;
				}
				await this.store.jumpToHit(hit);
			},
			copy(text: string) {
				void copyText(text);
			},
			onStartManager(payload: {
				agent: import('./types').ManagerAgentId;
				top: boolean;
			}) {
				void this.store.startManager(payload.agent, payload.top);
			},
			onHeaderStartManager() {
				void this.store.startManager();
			},
			onRestartManager() {
				void this.store.startManager(undefined, undefined, true);
			},
			onSidebarRename(payload: { key: string; name: string }) {
				void this.store.renameActive(payload.name, payload.key);
			},
			async onSidebarPttStart(key: string) {
				const gen = ++this.sidebarPttGen;
				this.sidebarPttHolding = true;
				if (key && key !== this.store.activeKey) {
					await this.store.select(key);
					if (
						!this.sidebarPttHolding ||
						gen !== this.sidebarPttGen ||
						this.store.activeKey !== key
					)
						return;
				}
				this.startPushToTalk();
			},
			onSidebarPttEnd() {
				this.sidebarPttHolding = false;
				this.sidebarPttGen += 1;
				this.endPushToTalk();
			},
			async onSidebarRoomAction(payload: {
				key: string;
				action: RoomMenuAction;
			}) {
				const { key, action } = payload;
				if (action === 'open-in-window') {
					this.openRoomInWindow(key);
					return;
				}
				if (action === 'switch') {
					this.store.openSwitch(key);
					return;
				}
				if (
					action === 'interrupt' ||
					action === 'stop' ||
					action === 'force' ||
					action === 'restart' ||
					action === 'fork' ||
					action === 'delete'
				) {
					this.store.openControl(action, key);
					return;
				}
				if (action === 'resume') {
					void this.store.requestResume(key);
					return;
				}
				if (action === 'start-manager' || action === 'restart-manager') {
					const info = this.store.rooms.find((r) => roomKey(r.room) === key);
					if (!info || info.room.kind !== 'manager' || info.local !== true)
						return;
					if (action === 'start-manager') this.onHeaderStartManager();
					else this.onRestartManager();
					return;
				}
				if (action === 'toggle-talk') {
					if (key !== this.store.activeKey) {
						await this.store.select(key);
						if (this.store.activeKey !== key) return;
						if (!this.talk.active) this.toggleTalkMode();
					} else {
						this.toggleTalkMode();
					}
					return;
				}
				if (action === 'toggle-manul') {
					this.toggleManulVisible();
					return;
				}
				if (action === 'search') {
					if (key !== this.store.activeKey) await this.store.select(key);
					if (this.store.activeKey !== key) return;
					this.store.openSearch(key);
					return;
				}
				if (action === 'open-decisions') {
					if (key !== this.store.activeKey) await this.store.select(key);
					if (this.store.activeKey !== key) return;
					await this.refreshRoomCards();
					if (this.store.activeKey !== key) return;
					this.openRoomDecision();
					return;
				}
				if (action === 'toggle-questions') {
					if (key !== this.store.activeKey) {
						await this.store.select(key);
						if (this.store.activeKey !== key) return;
						this.questionsOpen = true;
					} else {
						this.toggleQuestions();
					}
					return;
				}
				if (action === 'open-artifacts') {
					if (key !== this.store.activeKey) await this.store.select(key);
					if (this.store.activeKey !== key) return;
					this.openArtifactsPanel();
					return;
				}
				if (action === 'open-files') {
					if (key !== this.store.activeKey) await this.store.select(key);
					if (this.store.activeKey !== key) return;
					this.openSilentFile();
				}
			},
			copyManagerStartCommand(cmd?: string) {
				const text =
					typeof cmd === 'string' && cmd.length > 0
						? cmd
						: buildManagerStartCommand(
								this.store.managerStart.agent,
								this.store.managerStart.top,
							);
				void copyText(text);
				this.managerCmdCopied = true;
				if (this.managerCmdCopiedTimer) {
					clearTimeout(this.managerCmdCopiedTimer);
				}
				this.managerCmdCopiedTimer = setTimeout(() => {
					this.managerCmdCopied = false;
					this.managerCmdCopiedTimer = null;
				}, 2000);
			},
			openReader(message: ChatMessage) {
				this.expandedMessageId = message.id;
			},
			closeReader() {
				this.expandedMessageId = null;
			},
			openMiniOutbox({ text }: { message: ChatMessage; text: string }) {
				const p = desktopPlatform();
				if (!isDesktopApp() || (p !== 'macos' && p !== 'linux')) return;
				this.miniOutboxDraft = text;
				this.miniOutboxWhere = this.activeTitle
					? `Manager Chat · ${this.activeTitle}`
					: 'Manager Chat';
				this.miniOutboxOpen = true;
			},
			closeMiniOutbox() {
				this.miniOutboxOpen = false;
			},
			toggleQuestions() {
				this.questionsOpen = !this.questionsOpen;
			},
			setViewMode(mode: RoomViewMode) {
				if (mode === 'pty' && !this.canPty) {
					this.viewMode = 'chat';
					return;
				}
				this.viewMode = mode;
			},
			closeQuestions(restoreFocus = false) {
				this.questionsOpen = false;
				if (restoreFocus) {
					void this.$nextTick(() => {
						(
							this.$refs.chatHeader as
								{ focusQuestionsTrigger?: () => void } | undefined
						)?.focusQuestionsTrigger?.();
					});
				}
			},
			answerOpenQuestion(question: OpenQuestion) {
				if (!this.activeInfo) return;
				this.store.answerQuestion(this.activeInfo.room, question);
				this.questionsOpen = false;
			},
			onSelectTab(tab: import('./store').PanelTab) {
				if (this.inlineArtifactBusy && tab !== this.store.panel.tab) return;
				void this.store.setTab(tab);
				if (tab === 'artifacts') {
					void this.loadArtifacts();
				}
			},
			async loadArtifacts() {
				const room = this.activeInfo?.room;
				const key = this.store.activeKey;
				const reqId = ++this.artifactsReqId;
				if (!room || !key) {
					this.artifacts = [];
					this.artifactsLoading = false;
					this.artifactsError = '';
					return;
				}
				this.artifactsLoading = true;
				this.artifactsError = '';
				try {
					const items = await managerArtifactList(room);
					if (reqId !== this.artifactsReqId || this.store.activeKey !== key) {
						return;
					}
					this.artifacts = items;
				} catch (e) {
					if (reqId !== this.artifactsReqId || this.store.activeKey !== key) {
						return;
					}
					this.artifactsError = e instanceof Error ? e.message : String(e);
				} finally {
					if (reqId === this.artifactsReqId && this.store.activeKey === key) {
						this.artifactsLoading = false;
					}
				}
			},
			openArtifact(payload: { name: string; version?: number }) {
				if (this.inlineArtifactBusy) return;
				if (this.viewport <= RIGHT_PANEL_HIDE_AT) {
					this.artifactDialog = {
						name: payload.name,
						version: payload.version,
						mode: 'view',
						create: false,
					};
					return;
				}
				const sameTarget =
					this.inlineArtifact.name === payload.name &&
					this.inlineArtifact.version === payload.version &&
					this.inlineArtifact.viewMode === 'viewer';
				if (sameTarget && this.inlineArtifact.mode === 'edit') {
					if (this.store.panel.tab !== 'artifacts') {
						void this.store.setTab('artifacts');
					}
					void this.loadArtifacts();
					return;
				}
				this.inlineArtifact = {
					name: payload.name,
					version: payload.version,
					mode: 'view',
					viewMode: 'viewer',
				};
				if (sameTarget) {
					this.inlineArtifactRefreshToken += 1;
				}
				if (this.store.panel.tab !== 'artifacts') {
					void this.store.setTab('artifacts');
				}
				void this.loadArtifacts();
			},
			openNewArtifact() {
				if (this.inlineArtifactBusy) return;
				if (this.viewport <= RIGHT_PANEL_HIDE_AT) {
					this.artifactDialog = { name: '', create: true };
					return;
				}
				this.inlineArtifact = {
					...this.inlineArtifact,
					mode: 'edit',
					viewMode: 'create',
				};
				if (this.store.panel.tab !== 'artifacts') {
					void this.store.setTab('artifacts');
				}
			},
			showArtifactsList() {
				if (this.inlineArtifactBusy) return;
				this.inlineArtifact = {
					...this.inlineArtifact,
					viewMode: 'list',
				};
			},
			expandArtifact(payload: {
				name: string;
				version?: number;
				mode?: import('./artifacts').ArtifactMode;
				create: boolean;
				draftName?: string;
				draftContent?: string;
				draftSummary?: string;
			}) {
				if (this.inlineArtifactBusy) return;
				this.artifactDialog = {
					name: payload.name,
					version: payload.version,
					mode: payload.mode,
					draftName: payload.draftName,
					draftContent: payload.draftContent,
					draftSummary: payload.draftSummary,
					create: payload.create,
				};
			},
			onArtifactState(state: {
				name: string;
				version?: number;
				mode: import('./artifacts').ArtifactMode;
				create: boolean;
			}) {
				if (
					this.inlineArtifact.viewMode === 'create' &&
					!state.create &&
					state.name
				) {
					this.inlineArtifact = {
						name: state.name,
						version: undefined,
						mode: state.mode,
						viewMode: 'viewer',
					};
					return;
				}
				this.inlineArtifact.mode = state.mode;
				if (!state.create && state.name) {
					this.inlineArtifact.name = state.name;
				}
			},
			closeArtifactDialog() {
				this.artifactDialog = null;
			},
			onArtifactSaved(saved?: import('./types').ArtifactDocument) {
				if (saved) {
					const fromDialog = this.artifactDialog !== null;
					const sameInlineTarget =
						this.inlineArtifact.name === saved.name &&
						this.inlineArtifact.version === undefined &&
						this.inlineArtifact.viewMode === 'viewer';
					this.inlineArtifact = {
						name: saved.name,
						version: undefined,
						mode: 'view',
						viewMode: 'viewer',
					};
					if (fromDialog && sameInlineTarget) {
						this.inlineArtifactRefreshToken += 1;
					}
				}
				void this.loadArtifacts();
				void this.store.loadRooms().catch(() => undefined);
			},
			onArtifactQuote(text: string) {
				const cur = this.store.draft.text;
				const sep =
					cur === '' || cur.endsWith('\n') || cur.endsWith(' ') ? '' : '\n';
				this.store.draft.text = cur + sep + text;
				this.artifactDialog = null;
			},
			onUpdatePendingReply(payload: { id: string; comment: string }) {
				this.store.updatePendingReply(payload.id, payload.comment);
			},
			onUpdatePastedBlock(payload: { id: string; text: string }) {
				this.store.updatePastedBlock(payload.id, payload.text);
			},
			onSendImmediateReply(
				payload: import('./pendingReplies').NewPendingReply,
			) {
				void this.store.sendImmediateReply(payload);
			},
			async stageInTargetRoom(target: RoomInfo, text: string) {
				const key = roomKey(target.room);
				const staged = await this.store.stageDraftInRoom(key, text);
				if (staged) {
					void this.$nextTick(() =>
						(
							this.$refs.composer as { focus?: () => void } | undefined
						)?.focus?.(),
					);
					return;
				}
				try {
					await managerStageDraft(target.room, text);
					if (this.popoutMode) this.openRoomInWindow(key);
				} catch {
					this.store.error = this.$t(
						'manager.messages.pluginActions.stageFailed',
					);
				}
			},
			async onDraftWithAi(message: ChatMessage) {
				const target = defaultDraftTargetRoom(this.store.rooms);
				if (!target) {
					this.store.error = this.$t(
						'manager.messages.pluginActions.noAgentRooms',
					);
					return;
				}
				const prompt = formatPluginDraftWithAiPrompt(message, this.activeInfo);
				await this.stageInTargetRoom(target, prompt);
			},
			onSendToAgent(message: ChatMessage) {
				if (this.agentTargets.length === 0) {
					this.store.error = this.$t(
						'manager.messages.pluginActions.noAgentRooms',
					);
					return;
				}
				this.sendToAgentMessage = message;
				this.sendToAgentSourceRoom = this.activeInfo ?? null;
			},
			closeSendToAgentDialog() {
				this.sendToAgentMessage = null;
				this.sendToAgentSourceRoom = null;
			},
			async onPickSendToAgentRoom(targetKey: string) {
				const message = this.sendToAgentMessage;
				const sourceRoom = this.sendToAgentSourceRoom ?? this.activeInfo;
				this.closeSendToAgentDialog();
				if (!message) return;
				const target = this.store.rooms.find(
					(r) => roomKey(r.room) === targetKey,
				);
				if (!target) return;
				const text = formatPluginSendToAgentDraft(message, sourceRoom);
				await this.stageInTargetRoom(target, text);
			},
			async onCreateTaskFromMessage(message: ChatMessage) {
				const prefill = buildPluginTaskPrefill(message, this.activeInfo);
				try {
					await sendToMainWindow(TASK_WINDOW_CREATE_TASK, prefill);
				} catch {
					this.store.error = this.$t(
						'manager.messages.pluginActions.createTaskFailed',
					);
				}
			},
			onRunPluginAction(payload: {
				action: ManagerChatActionSnapshot;
				message: ChatMessage;
			}) {
				void this.store.runPluginMessageAction(payload.action, payload.message);
			},
			pick() {
				(this.$refs.file as HTMLInputElement).click();
			},
			onFiles(e: Event) {
				const input = e.target as HTMLInputElement;
				void this.addFiles(Array.from(input.files ?? []));
				input.value = '';
			},
			onPasteFiles(files: File[]) {
				void this.addFiles(files, true);
			},
			onDropError(message: string) {
				this.resetChatDrag();
				this.store.error = message;
			},
			preventWindowFileDrop(e: DragEvent) {
				if (this.embedded && !this.active) return;
				if (hasDraggedFiles(e.dataTransfer)) {
					e.preventDefault();
				}
			},
			resetChatDrag() {
				this.chatDragDepth = 0;
				this.chatDragOver = false;
			},
			onChatDragEnter(e: DragEvent) {
				if (!this.activeInfo || !hasDraggedFiles(e.dataTransfer)) return;
				e.preventDefault();
				this.chatDragDepth += 1;
				this.chatDragOver = true;
			},
			onChatDragOver(e: DragEvent) {
				if (!this.activeInfo || !hasDraggedFiles(e.dataTransfer)) return;
				e.preventDefault();
				if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
				this.chatDragOver = true;
			},
			onChatDragLeave() {
				if (!this.chatDragOver && this.chatDragDepth <= 0) return;
				this.chatDragDepth = Math.max(0, this.chatDragDepth - 1);
				if (this.chatDragDepth === 0) this.chatDragOver = false;
			},
			async onDropFiles(files: File[], skippedDirectories = 0) {
				await this.addFiles(files);
				if (skippedDirectories > 0 && !this.store.error) {
					this.store.error = this.$t('manager.composer.folderNotSupported');
				}
			},
			onChatDrop(e: DragEvent) {
				this.resetChatDrag();
				if (!this.activeInfo || !hasDraggedFiles(e.dataTransfer)) return;
				e.preventDefault();
				const { files, skippedDirectories } = extractDroppedFiles(
					e.dataTransfer,
				);
				if (files.length > 0) {
					void this.onDropFiles(files, skippedDirectories);
				} else if (skippedDirectories > 0) {
					this.store.error = this.$t('manager.composer.folderNotSupported');
				}
			},
			async addFiles(files: File[], fromClipboard = false) {
				this.resetChatDrag();
				await attachFilesToStore(this.store, files, fromClipboard);
			},
			setManulVisible(visible: boolean) {
				this.manulVisible = visible;
				saveManulVisible(visible);
			},
			toggleManulVisible() {
				this.setManulVisible(!this.manulVisible);
			},
			togglePinRoom(key: string) {
				this.pinnedRoomKeys = toggleCollapsed(this.pinnedRoomKeys, key);
				savePinnedRooms(this.pinnedRoomKeys);
			},
			touchManulActivity() {
				this.manulLastActivityAtMs = Date.now();
			},
			syncManulRoomEvents() {
				const nextSnap = snapshotSessions(this.store.rooms);
				const events = detectSessionTransitions(
					this.manulSessionSnapshot,
					nextSnap,
					this.manulEmittedEvents,
				);
				this.manulSessionSnapshot = nextSnap;
				if (!events.length) return;
				const now = Date.now();
				this.manulLastActivityAtMs = now;
				for (const ev of events) {
					if (ev.event === 'error') {
						this.manulLastErrorAtMs = now;
					} else if (ev.event === 'completed') {
						this.manulLastShippedAtMs = now;
					}
				}
			},
		},
	});
</script>

<style src="./manager.css"></style>
<style src="../components/pages/editor/imageLightbox.css"></style>
