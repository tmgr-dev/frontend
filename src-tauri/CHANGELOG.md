## 0.9.379 — 2027-01-02

- Authoritative Runner-Captured Command Blocks Output: capture complete command output directly inside `tmgr-runner` between OSC 133 `C` and `D` (up to 2,000 lines / 192 KiB, immune to viewport overflow and consecutive identical runs like `ls -la`, with instant alt-screen TUI detection) and use it as the primary source of truth in Terminal Command Blocks (#1447).

## 0.9.378 — 2027-01-01

- Unified Desktop Sidebar Width & Chrome Polish: align left sidebar width across Tasks, Pages, Manager, Decisions, Outbox, and Terminal to a shared resizable `300px` (`240–440px`) width, hide duplicate bottom status bars inside embedded Manager and Decisions, show the active embedded screen in `StatusBar.vue`, and prevent deactivated `<KeepAlive>` Decisions/Outbox controls from leaking into the TopBar (#1445).

## 0.9.377 — 2027-01-01

- Desktop Single-WebView App Shell (Steps 2–4): embed Outbox, Decisions, Manager, and Terminal directly in the `main` WebView, remove all `add_child` child-webview plumbing (`DockedScreenBar`, `screen_header.rs`, `screens_suspend`), keep standalone Pop-out windows (`↗`) working cleanly, and add the resizable Right Context Drawer (`◫` / `⌘.`) plus unified `⌘K` Command Palette desktop navigation (#1443, #1444).

## 0.9.376 — 2027-01-01

- Desktop App Shell Step 1: add `ShellLayout` CSS Grid foundation, in-flow `StatusBar` with Local/Cloud mode dot, unified TopBar Teleport slots + `⌘K` search pill, and reusable `DesktopSplitPane` (#1441).

## 0.9.374 — 2027-01-01

- Manager Hierarchy Active vs Expired Subagents: keep live and recently active (<15m) subagents at the top sorted newest-first and collapse older/historical subagents under a default-collapsed `Expired (N)` / `Неактивные (N)` toggle (#1434).
- 2026 Year in Review Polish: replace placeholder badge with the real 30-frame animated 16-bit Manul sprite (in Stories, PNG, and MP4 export), expand to 9 slides (dedicated 24h rhythm, favorite weekday, and 2026 heatmap), auto-open Stories once on first visit while keeping the Dashboard banner, and add a cozy 16-bit synth soundtrack with Mute toggle and MP4 audio export (#1433).

## 0.9.373 — 2027-01-01

- 2026 Year in Review Stories & Exporter: interactive 7-slide Year in Review (`/recap/2026`, Dashboard banner & UserMenu entry) with animated counters, 7-day rhythm chart, 2026 mini-heatmap, persona card, per-slide `1080×1920` PNG export, and full `1080×1920` 30 FPS MP4/WebM video export (#1432).
- Attachment Upload Proxy Fallback: add 8s timeout on direct S3 `PUT` uploads and automatically fall back to `POST /api/tasks/{id}/files/upload` via `api.tmgr.dev` when direct object storage is unreachable, remembering the fallback per session (#1430).
- API Freeze UX Resilience: show profile loading state while `/api/user` is in flight, surface inline timeout/network errors with `Retry`, cancel stale in-flight requests on navigation via `AbortController`, stop post-unmount Dashboard retries, and add a loading indicator on Board (#1428).

## 0.9.372 — 2026-12-26

- Voice Call Auth & Direct WebRTC CSP Fix: allow `https://api.tmgr.dev` and `https://api.openai.com` in `manager.html` & `tauri.conf.json` CSP `connect-src` and add cross-window token refresh bridge so Manager Chat Voice Calls connect directly over WebRTC without HTTP 401 errors (#1423).
- Voice Call WebRTC, Audio Lifecycle & Voice Briefing Hardening: eliminate dual concurrent mic streams in WebRTC mode, fix mid-call mic/speaker device switching, reset mute cleanly across calls & reconnects, send `output_audio_buffer.clear` on WebRTC barge-in, queue confirmations FIFO with 45s timeout and revision-agnostic approval keys, and fix Voice Briefing routines fetch & opening spoken turn (#1425).
- Screen Assist (`Show me` / `Do`) Reliability & Security Hardening: fix `Show me -> Do` stale-revision / missing-capture loops (#1424), replace variadic `CGEventCreateScrollWheelEvent` with non-variadic `CGEventCreateScrollWheelEvent2` + target scroll focus, focus target fields before `type`/`key` with safe UTF-16 chunking & cleared HID modifiers, enforce `is_manager_label` on all `screen_assist_*` commands, resolve bundle IDs for localized macOS exclusions (Passwords/Keychain), block terminals/settings/self in `open_app`, bind AX element IDs to capture revision (`r{rev}-e{n}`), prevent double local+LLM command execution, and align multi-display & Retina coordinates (#1426).

## 0.9.370 — 2026-12-25

- Meetings macOS System Audio Sample-Rate Fix: read actual aggregate input stream format & nominal sample rate in `tap.rs` and automatically rebuild audio capture on mid-call Bluetooth A2DP↔HFP rate switches (`48 kHz ↔ 24/16 kHz`), eliminating sped-up/chipmunk `system.wav` recordings (#1420).
- Meetings Transcription & VAD Hardening: align `VAD_BLOCK` to Silero's 512-sample window, use 12s windows for `GigaAM` (`24s` for Whisper), add energy-based fallback rescue for missed speech gaps, relax Russian repetition hallucination filtering, and fix false `systemSilent: true` (#1418).
- Meetings Built-In Audio Player & Finder Reveal: play mixed `mic + system` audio right above the transcript (`Play/Pause`, seek bar, `1×–2×` speed, clickable `[MM:SS]` timestamp seeking) and open/reveal the recording folder in Finder (#1419).
- Crash-Safe Meeting Persistence & Single `meeting.mp3`: record `endedAt` start–end time ranges, flush WAV buffers every 5s, append all live captions, notes, `Ask Chat` prompts, and agent replies immediately to `events.jsonl` (with live-caption fallback if final transcription fails), and generate a single compact `meeting.mp3` after stop (#1421).
- Manul Meeting HUD Copilot Polish: include timestamped `Notes` with per-session delta tracking in `Ask Chat`, stream agent replies back into the floating HUD (`Thinking…` + reply cards) and save them to `notes.jsonl`, and sort live captions chronologically (#1417).
- Active Timer Pop-Out Fix: ensure clicking the active task pill from Manager Chat / docked screens loads workspaces on demand, opens the task pop-out window on first click without dropping the pill, and shows the multi-timer dropdown above docked views (#1422).

## 0.9.369 — 2026-12-25

- Pre-Meeting Brief: 1-click `Prepare brief` before starting a meeting pulls matching open Tasks, past Pages, and open Promises/Decisions with `Copy brief`, `Send to Manager Chat`, and `Start recording` (#1414).
- Morning / Evening Voice Briefing: 1-click `Voice Briefing` button in Manager Chat header gathers top open Decisions, today's Routines, and unread/waiting agent replies into a 60-second spoken briefing or interactive Voice Call Briefing (#1415).
- macOS Call Auto-Detector & Promise Detector: detect active calls (Zoom, Meet, Teams, Slack, Telegram, FaceTime, Discord) with 1-click `Start recording` / 30-min snooze, and extract `You promised` / `Promised to you` commitments in `RecorderInsights` with explicit `+ Promise` / `+ Waiting` approval buttons (#1413).

## 0.9.368 — 2026-12-25

- Voice Call Direct WebRTC & Live Chat Sync: connect directly to OpenAI Realtime over WebRTC using backend-minted ephemeral client secrets (~300ms latency, automatic WS fallback) and sync live Manager Chat messages into active calls + post concise call recaps back into the chat timeline (#1405, #1407).
- Manul Meeting HUD, Live Captions & Live Chat Copilot: redesign the floating meeting recorder into a 2-state animated Manul pill / expanded HUD with rolling live captions, clear `Task / Decision / Explain / Deep dive` chips, 1-click `Mark moment` bookmarks, live `Ask Active Chat` with per-session delta watermark & session picker, and global `Control+Shift+M` Start/Stop recording hotkey (#1408).
- Meetings Model Selector & Re-transcribe: choose any installed STT model (`GigaAM v4`, `Whisper`, or External STT) in Meetings, display model badges, and re-transcribe finished recordings from saved audio (#1406).
- Post-Meeting Autopilot: explicit `Save / Update Page` with Workspace + Parent Page picker (Insights + full timestamped transcript without duplicates), approval-gated `+ Task` / `+ Promise` per Action Item, single-card `Decisions` digest, and Manager Chat handoff (#1410).
- Manager Chat & Decisions UX: add up to 5 customizable Quick Reply chips in the text-selection `Reply ↩` popover (empty by default, synced across Macs) (#1409), add `Split` (`Раздробить`) action on Decisions cards (#1411), and fix left-rail `... More` / `Cmd+K` flashing Tasks underneath docked Manager Chat / Terminal views (#1412).

## 0.9.367 — 2026-12-25

- Dictation Power Pack: add Voice Snippets (`trigger → verbatim multiline/URL`), RU/EN filler cleanup & self-correction, on-the-fly translation (`translateTargetLang`), custom per-mode prompts, 1-click `+ Dictionary` from history, and fix stray template lines in `RecorderConsent.vue` (#1401).
- Global Voice Inbox (`Control+Shift+A`): second global hotkey to create Tasks, Routines, append timestamped bullets to matching Pages, or save to Quick Notes from any app without touching the focused text field (#1402).
- Dictation Reliability & Power Pack: fix clipboard race with 180ms settle + `NSPasteboard.changeCount` guard, add Chromium AX `Edit > Paste` fallback, silence VAD guard, target-window pinning at record-start, `Hold + Space` hands-free lock, safe `Esc` cancel, `Retry last` failed audio cache, opt-in keyboard-layout language & live pill streaming preview toggles, and macOS Accessibility `+` setup hint (#1403).
- Local STT IPC & Cross-Mac Voice Sync: expose Desktop's installed GigaAM v4 + DPDFNet engine over local Unix socket for `tmgr transcribe <file>`, and sync portable dictionary/snippets/mode settings across Macs via TMGR `user/settings` with 1-click JSON Export/Import (#1404).

## 0.9.366 — 2026-12-24

- System-Wide Voice inside TMGR Desktop: allow the global dictation hotkey to work inside TMGR Desktop itself (Manager Chat composer, task forms, comments, search inputs) while automatically suppressing it whenever an in-app voice session (Hands-Free Talk, in-app PTT, Walk Mode, or Voice Call) is active (#1398).
- System-Wide Voice Toggle Mode & Browser URL-Aware App Modes: support tap-to-toggle trigger mode alongside hold-to-talk and detect active browser URLs for automatic Formal/Code/Chat style selection.
- System-Wide Voice Setup Wizard: 4-step guided onboarding and collapsible sections in Voice settings.

## 0.9.365 — 2026-12-24

- System-Wide Voice on macOS: dictate into any app (Telegram, Cursor, Jira, Mail, browsers) with a global hotkey, clipboard backup/restore, and voice app switching (#1181).
- Floating Manul Dictation Pill & Media Auto-Pause: non-activating overlay starring our animated pixel-art Manul (headphones + mic while listening, glowing `>_` glasses typing while transcribing) with live audio level bars and automatic Spotify/Music/MediaRemote pause-and-resume (#1393).
- Offline Local GigaAM v4 (RU+EN + punctuation, ~236 MB): 1-click installable local STT model inside Voice settings with automatic DPDFNet denoiser preprocessing (#1395).
- Personal Dictionary, Context-Aware App Modes & Selected-Text Rewrite: custom IT glossary & deterministic replacements, automatic Chat/Code/Formal style presets by frontmost app, and read-only Accessibility `AXSelectedText` rewrite (#1392).
- Local Dictation Stats & History Dashboard: 100% local SQLite stats (Time saved, Words, Avg WPM, Streak, Top Apps, Models) and last 20 dictations with 1-click Copy (#1394).
- Manager Chat UX: allow deleting ghost/archived remote closed sessions, add `Clear all` with confirmation in `CLOSED (N)` (#1396), fix the Touch ID approve command in `Encryption` (+ Copy button), add 1-click `Open Encryption →` on approval cards, and preserve New Session modal drafts until `Start session` succeeds (#1397).

## 0.9.364 — 2026-12-22

- Decisions: add a 1-click bulk `Still relevant? (N)` button in the queue header to check open/deferred cards older than 8 hours with bounded concurrency, live progress, completion status, and idempotency against duplicate checks.

## 0.9.363 — 2026-12-22

- Decisions: add a 4-second Undo countdown before sending Decision card approvals, answers, or dismissals to Tauri IPC across Decisions (including Action cards), Manager inline Decision cards, and Tray Popover Decision cards, with per-card timers for rapid-fire safety and full state restoration on Undo.

## 0.9.362 — 2026-12-22

- Manager Chat: constrain the `Tools used` block (`.tools`, `.calls`, `.call`, `.call-box`) to the message column width (`min(100%, 800px)`) so long tool summaries truncate cleanly instead of overflowing past the chat edge.

## 0.9.361 — 2026-12-21

- Decisions: enable similar-card deduplication by default (`force_new: true` / `--force-new` opts out) to stop duplicate card spam.
- Decisions: add append-only `decision_events` SQLite log (transactional Rust writes, accurate incoming duplicate caller attribution, owner vs `agent:relay` latency separation, and `Op::Stats` IPC endpoint for `tmgr decisions stats`).

## 0.9.360 — 2026-12-21

- Voice Call: prefer fresh caller JWT in Tauri `resolve_credentials` and proactively refresh/retry once on HTTP 401 so calls never fail with expired 1-hour tokens.

## 0.9.359 — 2026-12-21

- Manager Chat: click an attached image, in the composer or in a sent message, to open it full screen. Sent images now show thumbnails.
- Manager Chat: tool calls show their output in a compact scrollable block with an expand button; file edits show a colored diff. Diffs stay on this computer and are not synced to phones.
- Manager Chat: the PTY view is now called Terminal.
- Manager Chat header: the model label no longer overlaps the Chat/Terminal switch; attachment name and size no longer run together.

## 0.9.358 — 2026-12-21

- Desktop header: render the active timer pill in flex flow inside the titlebar so it never overlaps Filters, Refresh, or the Update/Notification bell on Board and other views.

## 0.9.357 — 2026-12-21

- Manager Chat: real Audit log tab wired to runner RPC and lifecycle events (#11764).
- Manager Chat: silent local file viewer and editor drawer (`Hidden from chat`, `Cmd/Ctrl+P`, `Cmd/Ctrl+S`, click-to-open file paths) (#11760) + E2EE runner RPC (`fs.list`, `fs.read`, `fs.write`) for Mobile & remote sessions (#11762).
- Secret Box: `tmgr secret send/read` CLI and Desktop Manager Chat one-time secret modal (#11761).
- Manager Chat Hierarchy: focused top-down session chain (`Main Manager -> Sub-manager -> This Session -> live Subagents` across `agy`, `claude`, `codex`, `opencode`) (#11763).
- Manager Chat Alarms: Desktop Alarms History tab with full detail, delete one, and Clear All (#11765).
- Voice & STT: on-demand DPDFNet ONNX speech denoiser for dictation and Voice Call (#11728).

## 0.9.356 — 2026-12-21

- Decisions: multi-select answers with per-option comments, one-click "Still relevant?" status check, and "Open chat" jumping directly to the card creation message in Manager Chat.
- Manager Chat: resolve unique short Decisions card prefixes (`c_<8..31hex>`) into clickable titled pills and jump targets.
- Manager Chat: display remaining provider rate limits alongside context fill in Session tab, three-dots popover, and chat list rows.

## 0.9.354 — 2026-12-21

- Manager Chat: clickable Decisions card pills (`c_<32hex>`) now resolve and display the human-readable card title (with full title + card ID in tooltip, cleanly falling back to the raw ID while loading or if deleted).

## 0.9.353 — 2026-12-20

- Manager Chat sidebar: chats currently open in a separate pop-out window now appear dimmed with a pop-out indicator, and clicking them focuses the existing window instead of opening a duplicate in the main window (restoring normal behavior when the separate window closes).
- Manager Chat sidebar: fixed duplicate pin icons appearing side-by-side on hovered pinned rows.

## 0.9.352 — 2026-12-20

- Manager Chat: fixed live session Fork failing on `--no-sandbox` sessions (bundled CLI `1.0.276`) and stopped masking missing conversation/launch `not_found` errors as "This chat no longer exists in the runner."

## 0.9.351 — 2026-12-20

- Manager Chat sidebar: added a one-click Pin/Unpin button directly to the left of `...` on hover/focus, and right-clicking any sidebar chat row now opens the same actions dropdown menu at the cursor.
- Manager Chat header: double-clicking the chat title opens an inline rename input (`Enter` / blur to save, `Esc` to cancel).

## 0.9.350 — 2026-12-20

- Manager Chat: numbered Smart Paste chips (`Pasted #1 · N words`) with a one-click Insert button to place `[Pasted #N]` at the exact cursor position in your message (expanded inline on send, with full backward compatibility for unreferenced chips).

## 0.9.349 — 2026-12-20

- Manager Chat: auto-focus the composer immediately when clicking Reply (whole message or floating selection quote), and click any reply quote preview to smoothly scroll to and briefly highlight the original message.

## 0.9.348 — 2026-12-19

- Desktop navigation: fixed Cmd/Alt-Tab, Dock activation, and tray "Open" kicking you out of Manager / Decisions / Outbox / Terminal back to Tasks, and persisted the last active rail screen across restarts.
- Desktop task windows: opening a task from the top timer, hotkeys, links, or plugins now opens in a separate native window whenever you are on a docked screen or outside Tasks List / Board (never trapped behind Manager Chat).
- Manager Chat: auto-focus the message composer on window focus, room switch, and PTY-to-Chat toggle without stealing focus from dialogs, search, or text selections; fixed remote machine pairing (`tmgr manager machine show|add`).
- Terminal: show the real follower-side leader name with a one-click Copy button for `tmgr link scope <leader> --allow-shell` (bundled CLI `1.0.275`).

## 0.9.347 — 2026-12-19

- Manager Chat Plugin API (`tmgr.managerChat` v1.15): external inbox plugins (`tmgr-tg-inbox`, `tmgr-rc-inbox`, `tmgr-slack-inbox`) can register chat providers with collapsible sidebar sections, unread badges, Pin/Unpin, search, and separate `Cmd/Ctrl+Click` windows.
- Manager Chat Plugin AI Bridge: one-click `Draft with AI`, `Send to Agent`, `Create Task`, and custom plugin message actions on messages from plugin rooms (strictly draft-only, never auto-sends to humans).

## 0.9.346 — 2026-12-19

- Manager Chat: open any session in a separate native window via `Cmd/Ctrl+Click` or `Open in new window` in the `...` menu (supports multiple side-by-side session windows with live event fan-out).
- Manager Chat: Drag & Drop any file type as an attachment chip, numbered attachment badges (`Image #1`, `File #1`) with optional one-click inline reference tokens (`[Image #1]`, `[File #1: name]`), and clickable `c_<32hex>` Decisions card pills in messages.
- Bundled CLI `1.0.274` with instant PTY attach snapshots and structured runner lifecycle audit logs.

## 0.9.345 — 2026-12-19

- Manager Chat: added sidebar `...` session row actions menu, Pin/Unpin chats (`Pinned` section), collapsible `Active (N)` toggle, Antigravity (`agy`) Manager & remote spawn support, Markdown-aware composer shortcuts (`Shift+Enter` lists, `Tab`/`Shift+Tab`, selection wrap, `Cmd/Ctrl+B/I/E`), smart paste chips (`[Pasted · N words]`), and auto-wrap for `text`/`plaintext`/`md` code blocks with a `Wrap` toggle.
- Manager Chat fixes: restored contrast and vertical clearance on the floating `Reply` selection pill and deduplicated `agy` user_turn transcript echoes.
- Added System Status (`https://status.tmgr.dev`) links in Auth footer, `/docs`, and Desktop Settings → About.

## 0.9.344 — 2026-12-18

- Manager Chat: added 7 Siberian Manul chat-keyword easter-egg burst animations (`deploy`, `lgtm`, `this is fine`, `uppercut`, `boxing`, `fireball`, `metal guitar`) with 3.2-second celebratory pop bursts, sarcastic quips, and 6-second anti-spam cooldown.

## 0.9.343 — 2026-12-17

- Manager Chat: fixed the Siberian Manul mascot getting pinned in `needs_answer` when old Decision cards are open — `needs_answer` now triggers as a 15-second burst on new cards and Manul curls up to sleep after 3 minutes of inactivity.

## 0.9.342 — 2026-12-17

- Manager Chat: added the floating, roaming Siberian Manul mascot with 11 animated states (Idle, Working, Needs Answer, Shipped, Error, Thinking, Swarm, Sleeping, Screen Assist, Listening, Speaking), anti-spam hysteresis, dynamic sarcastic quips on poke, drag & pin support, and a toggle in the chat menu.

## 0.9.341 — 2026-12-17

- Voice Call Stage 2 (Screen Assist): live smart screen-diff sharing with Show me (highlight-only overlay) and Do (guarded macOS AX/CGEvent actions), zero-LLM AX fast path, sensitive app exclusions, barge-in cancellation, and global Esc kill-switch.

## 0.9.340

- Ultra-low-latency PTY (Stages 1–3): WebSocket ephemeral fast-path, direct raw VT + zstd xterm.write streaming, batched remote acks, quiet auto-reattach, and Zero-Hop Direct LAN/Tailscale WS with Direct indicator.

# TMGR Desktop changelog

Each release needs a `## X.Y.Z — YYYY-MM-DD` section here before its `desktop-vX.Y.Z` tag is pushed. The release
workflow copies that section into the GitHub release and the in-app update notes, and fails without it.

## 0.9.339 — 2026-12-15

- Decisions Inbox: added workspace-delegated card withdrawal & priority updates (including linked Git worktrees and legacy cards without creator identity) with full actor/superseded_by audit trail, bulk withdrawal (`ids`, `key_prefix`, `pr`, `dry_run`), cross-agent PR + head SHA deduplication with automatic `Superseded by` linkage, and date + time display on non-today card timestamps. Pairs with CLI 1.0.268.

## 0.9.338 — 2026-12-15

- Manager Voice Call: fixed `Failed to save voice call note: invalid_params: invalid message id` by always allocating valid `m_<32 hex>` wire IDs for persisted voice notes and summaries while preserving logical deduplication.
- Manager Voice Call: added `"current"` session routing in `send_to_session`, path and manager-status guards in `spawn_session`, and full active-room agent reply relay (up to 1,450 chars) back into live voice calls.

## 0.9.337 — 2026-12-15

- Manager Chat Header: collapsed the chat header into a clean single-row bar (`Chat | PTY`, `Call`, and `⋯` popover with room telemetry, quick actions, and session controls).
- Manager Voice Call: added live room context on `call.start` (room metadata, recent decrypted messages, and active sessions), `post_to_chat` notes, deduplicated live action logs in Manager Chat, and rich structured end-of-call summaries.

## 0.9.336 — 2026-12-15

- Manager Chat: enabled live local and remote PTY (`Chat | PTY`) on Manager rooms when the manager session is running or blocked, and added Start Manager / Restart Manager controls directly in the Manager header and menu.

## 0.9.335 — 2026-12-15

- Manager Voice Call (Stage 1): added full-duplex voice orchestrator in Manager Chat with WebAudio PCM16 24kHz streaming, instant barge-in, macOS input/output device picker, immediate mic release on hangup, E2EE-safe session tool bridge (`list_sessions`, `read_session_status`, `spawn_session`, `send_to_session`), inline Approve/Deny confirmation cards, live session event announcements, and automatic call summary persistence in Manager Chat.

## 0.9.334 — 2026-12-14

- Manager Chat & Remote PTY: added WebSocket fast-path (`/api/chat-relay/ws`) across Desktop and Runner with automatic reconnect and seamless HTTP polling fallback, lowered remote PTY screen push tick (`100ms` → `25ms`) with immediate input wakeup, and raised `MAX_UNACKED` (`4` → `16`) for low-latency cross-device PTY streaming.

## 0.9.333 — 2026-12-13

- Terminal (Blocks Mode): renamed Warp Mode to Blocks Mode across the UI and docs, widened `session_ctrl` TTL for reliable cross-machine restarts, and improved Manager stop/restart controls.
- Manager: collapsed closed/exited sessions now surface an unread badge when new activity arrives, and dropped session rooms are cleanly marked as exited.
- CLI & Runner (`tmgr attach`): mobile-shell friendly narrow layout (`< 90` cols) starts with a 100%-width active pane and toggles a full-width `SESSIONS` list via `Ctrl-] b`, plus `Ctrl-] r` on exited `bypass`/`no_sandbox` sessions now opens the confirmation prompt.

## 0.9.332 — 2026-12-12

- Terminal (Warp Mode): eliminated UI flicker and layout jumps on normal foreground commands — the blocks surface and bottom Warp Input dock stay rock-solid while commands run (with a subtle running indicator, `Ctrl+C` interrupt, and `Raw PTY` escape hatch), while fullscreen TUIs and interactive commands (`top`, `vim`, `less`, `tmgr attach`, `sudo`, REPLs) still drop instantly to 100% fullscreen xterm and return cleanly on exit.
- Terminal (Warp Mode): `clear`, `reset`, `Cmd+K` (`Ctrl+Shift+K` on non-Mac), and `Ctrl+L` at the prompt now cleanly clear all Warp blocks instead of adding a `clear` block, and bare shell prompts (`user@host ~ %`) no longer leak into zero-output command blocks.
- Terminal & Manager: exiting a shell session cleanly removes it without `not_running` kill errors, Manager composer drafts are now isolated and persisted per room, and resuming/restarting sessions confirms inherited `no_sandbox` and permission bypass flags.

## 0.9.331 — 2026-12-11

- Terminal (Warp Mode): fixed fast commands whose output exceeds one viewport (such as `ls -la ~` or `seq 1 60`, including identical consecutive runs) rendering empty blocks instead of their captured output.
- Terminal (Warp Mode): brand-new terminals now open with a clean dark canvas above the Warp Input dock (no duplicate raw shell prompt at the top) and immediately focus the Warp Input editor on creation or tab/session switch.
- Terminal: killing a terminal session now immediately closes its pane/tab instead of leaving an empty tab in the tab bar.

## 0.9.330 — 2026-12-11

- Terminal: redesigned Warp Mode in the **Warp Classic × TMGR Agentic** hybrid aesthetic — seamless dark surface with hairline dividers, hover-only left-gutter selection checkboxes and floating block actions, expanded ANSI-colored command output by default, 1-click `✦ Ask agent what's wrong →` pill on failed commands, docked multi-select bar (`Send to Manager Chat ▾`), and a borderless bottom dock with a `$ Shell | # AI` mode switcher.
- Terminal: enabled Warp Mode by default out of the box, with instant Classic `xterm` switching via `Cmd+Shift+I` (`Ctrl+Alt+Shift+I`) and a synced **Settings → Desktop → Terminal → Warp Mode (Blocks & Editor)** toggle.

## 0.9.329 — 2026-12-11

- Terminal: restored Classic PTY (`xterm`) as the default mode out of the box (Warp Mode remains opt-in via the toggle or `Cmd+Shift+I`).
- Terminal: fixed keyboard input being blocked when running foreground commands or fullscreen TUI apps (`tmgr attach`, `top`, `vim`) in Warp Mode, and prevented mouse-wheel scrolling from scrolling alternate-screen apps off into blank rows.

## 0.9.328 — 2026-12-11

- Terminal: replaced the separate top `Blocks` drawer with a seamless single-surface Warp blocks layout growing right above the pinned bottom input editor, with hover-only floating block actions, a 1-click `Raw PTY` switch on running commands, and automatic 100% fullscreen `xterm` mode whenever alternate-screen TUI apps (`tmgr attach`, `vim`, `htop`, `claude`, `codex`) run (`#11723`).

## 0.9.327 — 2026-12-11

- Manager: paired Desktop apps can now sign remote Manager approval cards with macOS Touch ID (`presence-keys` + `LAContext`) just like Mobile Face ID. Approval cards now support `propose_resume` and `propose_switch` alongside `propose_spawn`, render a clean structured config preview (`Agent`, `Model`, `Folder`, `Mode`, `Prompt`, `Keep Bypass`) above Approve/Decline, execute immediately on valid signature, and post a confirmation with a direct clickable link to open the session room (`#11719`). Needs tmgr 1.0.262.

## 0.9.326 — 2026-12-11

- Manager: `Chat | PTY` live terminal view switch (`Cmd+Shift+T` / `Ctrl+Alt+Shift+T`) now works for remote agent sessions over the E2E encrypted chat relay on paired Desktop and Mobile devices, with per-stream FIFO input ordering, contiguous frame sync, keepalive timeout detection, and clean detach on mode switch, room change, session exit, or window close (`#11716`). Needs tmgr 1.0.261.

## 0.9.325 — 2026-12-11

- Manager: agent handoff now happens seamlessly in place — switching agents keeps you in the same continuous conversation with prior messages stitched above a `"Handed off from <old> → <new>"` divider, preserves your draft and scroll position, and folds replaced predecessor sessions out of the sidebar across single-hop and multi-hop chains (`#11720`). Needs tmgr 1.0.260.

## 0.9.324 — 2026-12-11

- Manager: opening a `Manager` room while its manager agent is stopped now shows an inline "Manager isn't running on <machine>" banner with an installed-agent picker (`Claude Code`, `Codex`, `Antigravity`), an optional `Top manager` toggle, a one-click **Start Manager** button on this Mac (or copyable `tmgr manager start` command on remote machines), and a one-click **Start Manager & resend** action on failed `"no manager is running."` messages (`#11718`). Needs tmgr 1.0.259.
- Manager: added a `Chat | PTY` toggle on local session rooms so you can switch directly between structured Manager Chat and the live interactive terminal view (`#11715`).
- Terminal: added Warp-style popup command predictions, fuzzy `Ctrl+R` history search, and `#` / `Cmd+K` AI command generation (`#11712`).
- Terminal: added a pinned CodeMirror 6 Input Editor with safe xterm stdin gating while editing commands (`#11713`).
- Runner: automatically skips blocking interactive feedback survey prompts in managed `agy` and `claude-code` sessions (`#11714`). Needs tmgr 1.0.258+.

## 0.9.323 — 2026-12-10

- Manager: Approvals (permission cards) can now be turned on when starting sessions on remote and linked machines, not only on this Mac (`#11710`). Remote signed spawns and linked runs with `--remote-control on` deliver tool approval cards while keeping Touch ID confirmation for "Desktop may answer = All" (`TM-1283`) and local Manager restrictions intact. Needs tmgr 1.0.257.
- Terminal: added Warp-style command blocks with OSC 133 tracking, automatic secret redaction, and a multi-select picker to send selected command blocks directly to Manager Chat or ask an agent (`#11711`).
- Manager: hardened desktop dialog runner validation across room routing, unlock, and local relay handling (`TM-1294`, `TM-1295`).

## 0.9.322 — 2026-12-10

- Manager: Remote Switch Agent now works over relay for bypass, no-sandbox, task-bound sessions, and sessions reporting display model names with spaces or parentheses (`#11708`). Switching a bypass/unrestricted session shows a clear warning and checkbox to preserve bypass mode, and handoff packets now include an active background work snapshot, fallback transcript lookup instructions, and an independent live-state verification rule. Needs tmgr 1.0.256.
- Manager: session chats now display a "Rate limit" badge in the sessions list and a "Usage limit reached" banner with a quick "Switch agent" action inside the chat when an agent hits its provider quota (`#11708`).
- Manager: scrolling through earlier days in Manager chat now shows a compact floating date pill near the top of the message list that fades out smoothly after scrolling stops (`#11709`).

## 0.9.321 — 2026-12-10

- Manager: Approvals (permission cards) can now be turned on only for a plain session started by hand on this Mac (`TM-1276`). Remote machines and non-manual runs (Manager, queue, team, link, clone, handoff, bypass) start without Approvals. Needs tmgr 1.0.254.
- Manager: switching "Desktop may answer" to **All** on macOS now asks for Touch ID first before saving (`TM-1283`).

## 0.9.320 — 2026-12-10

- Manager: the primary "Add device" button in the Devices panel (and other primary buttons in the trust dialogs) now has readable white text on the brand fill in dark theme (`TM-1298`).

## 0.9.319 — 2026-12-10

- Meetings: turning on the Meeting recorder switch now shows the recorder controls (consent, privacy note, Record, Self-test); before, nothing appeared below the switch (`TM-1297`).

## 0.9.318 — 2026-12-10

- Manager: the "Desktop may answer" setting is asked once in the sidebar, then lives behind the gear; the "open settings" links on dangerous-prompt cards open it there (`TM-1293`). 0.9.317 was skipped: the tag was pushed without a release commit.

## 0.9.316 — 2026-12-10

- Manager: the desktop confirms a dangerous prompt with Touch ID only when the prompt comes from the runner of that chat (`TM-1291`). A prompt from another runner is refused with a clear error and no Touch ID window.

## 0.9.315 — 2026-12-10

- Move to cloud: routine labels and the labels on each routine now go to the cloud with a local workspace (`TM-1287`). Moving a workspace that has routine labels needs this version; an older desktop is told to update TMGR.

## 0.9.314 — 2026-12-10

- Manager: a dangerous interactive prompt (for example a risky Bash command) can be answered from this Mac after Touch ID when "Desktop may answer" is Presence, from a local or a remote runner (`TM-1285`). The card says so; one Touch ID window covers the next answers. Cancel never asks. Needs tmgr 1.0.252.
- Manager: when a dangerous prompt cannot be answered from the desktop, the card now has an **Open Manager chat settings** button instead of text about editing a file (`TM-1285`).

## 0.9.313 — 2026-12-09

- Manager: chat settings get a **Desktop may answer** setting (`TM-1283`): None, Safe, Presence (default) or All. It changes what this Mac's runner lets the desktop answer, with no file editing, and applies at once. Choosing All asks first. Needs tmgr 1.0.250; an older runner says "Update the tmgr runner to change this here."
- Manager: a new session started on This Mac can use Approvals under every "Desktop may answer" value (`TM-1284`). No sandbox and Bypass are available only while "Desktop may answer" is All; otherwise the dialog explains why and offers **Copy command** to start the session from a terminal. Approvals stay on this Mac.
- Decisions: sort the queue by priority, date created, date updated or title, with a direction toggle (`TM-1281`).

## 0.9.312 — 2026-12-09

- Routines: your own routine labels replace the five fixed categories (`TM-1279`). Create, rename, recolor and delete labels in **Manage labels**; a routine can carry up to 10 labels. The first label colors the block and the others show as dots; the label filter shows routines with any chosen label, or with no label. Existing routines keep their category as a label. Works in local-only workspaces too: the local database moves to schema 16, and moving a workspace to the cloud carries the labels over.

## 0.9.311 — 2026-12-09

- Manager: Interrupt, Stop, Restart, Fork and Delete in a session chat now ask first and say what happens next (`TM-1276`). Cancel is focused by default; Stop, Force stop and Delete are shown as destructive. Resume runs right away, and the spoken "stop" in Talk mode still acts immediately.

## 0.9.310 — 2026-12-09

- Manager: a session room can now be resumed, restarted, forked or deleted from the chat (`TM-1276`). A stopped session shows **Resume**; **Restart** and **Fork** are in the room's "…" menu, and **Delete** now also works for stopped sessions on other machines. Restart and Delete ask first. The new session opens when it starts. Shell sessions, link sessions and agent sessions in bypass mode or without the sandbox are refused with the reason. Needs tmgr 1.0.249 on the machine that runs the session; an older runner answers "Restart the tmgr runner" (this machine) or "Update tmgr on that machine" (other machines).

## 0.9.309 — 2026-12-09

- The rail remembers where you were in each section. Switching back to Tasks or Pages returns to the board, list or page you left (clicking the active section again goes to its start). Manager reopens the room you were in, Decisions the card and tab, Outbox the tab and item. This also holds after a restart, and falls back to the section's start when the saved place is gone.

## 0.9.308 — 2026-12-09

- Active timers: every running task is always shown in the status bar and at the top right: one task shows its title and time, several show how many are active and their total time. Click the counter for a list of the tasks (title, time, stop); in the status bar it opens upward.
- Clicking a running task opens it in its own window unless you are on the task list or dashboard of that task's workspace, so it no longer takes you to the dashboard or another workspace's list. The tray and notifications do the same when the task has no window yet.

## 0.9.307 — 2026-12-09

- Manager chat: new Interrupt button in the chat header cancels the agent's current turn without stopping the session, like pressing Esc in the terminal. It is shown while the agent is working, for Claude Code, Codex, opencode, agy and aider, and needs the 1.0.248 runner.
- Manager chat: when Claude Code finishes a plan in plan mode, its plan-approval screen comes to the chat as a card with the plan and Claude's own options (needs the 1.0.248 runner). Options that auto-accept edits mark the card as dangerous, so it follows the same one-tap rules as other dangerous prompts. **No, keep planning** returns Claude to planning; to type feedback, use the terminal.

## 0.9.306 — 2026-12-09

- Manager chat: the Approvals toggle in New session is now on by default for linked machines running Claude Code or Codex (not in bypass mode), so the agent's tool permission requests come to TMGR as cards. Switch it off in the dialog. If the other machine's link scope lacks `--remote-control on`, it refuses approval cards; the dialog then switches Approvals off, says why, and you start the session again. Sessions on this machine still need the tmgr CLI for Approvals (`tmgr run`, where they are now on by default too).

## 0.9.305 — 2026-12-09

- Decisions: when an agent sends an update to a card you already answered or dismissed, the card comes back to the queue marked "Updated after close", with the new content and your previous answer shown. It also pops a notification, and on a paired iPhone it returns with "Updated after close:" in its title. The agent only receives the new answer, never the old one. Resending the same content unchanged leaves the card closed. Answering the card clears the mark.

## 0.9.304 — 2026-12-09

- Decisions and Manager chat are now linked both ways. On a Decisions card that came from a runner session, "Open chat" opens Manager chat on that agent's session room, opening the window if it is closed. In Manager chat, a decision card has an "Open in Decisions" link, and a room with open decisions shows an "N open decisions" button in its header that jumps to the first one. Cards from sessions started outside the runner have no chat, and the button is disabled. Limitation: cards raised by the Manager agent itself do not open a room yet.

## 0.9.303 — 2026-12-09

- Decisions: drag the handles between the queue, the card and the side panel to set their widths. Double-click a handle to reset it, or focus it and use the Left and Right arrow keys (hold Shift for bigger steps). The widths are kept after a restart.

## 0.9.302 — 2026-12-08

- Decisions: move a card to the top or bottom of the queue with the arrow buttons on its row, or with Alt+Up and Alt+Down; the order is kept after a restart. Moved cards sit in "Moved to top" and "Moved to bottom" sections, and a reset button returns a card to its normal place. New cards still arrive by priority. The queue can now be filtered by kind, priority and project with chips under the search box; they combine with the search. Cards have no free-form labels, so these are the filters.

## 0.9.301 — 2026-12-08

- Manager chat: when an agent in a session waits on a choice (a Claude permission prompt or question, a Codex approval or menu, and the agy and OpenCode equivalents), the Manager room shows a card with the options; answer it there or open the session. This also works for sessions where you started the agent yourself from a shell. An answer goes only to the prompt that is on screen now; a tap on a card whose prompt was already answered or has changed is refused and nothing is typed. Behaviour change: a prompt marked dangerous (for example a command that deletes files) can no longer be answered from the desktop unless `desktop_may_answer = "all"` is set in the runner's `permit.toml`; answer it on the phone (it asks once more) or in the terminal. Cancelling a prompt is always allowed. Known issue: `desktop_may_answer = "none"` does not block safe prompts yet. Needs CLI 1.0.245.

## 0.9.300 — 2026-12-07

- Manager chat: New session on another computer now checks pairing before Start. When this computer is not paired with the chosen one, the dialog shows the exact command to run there, a field to paste that computer's pairing line with a Pair button, and the `manager-remote.toml` lines that allow remote sessions; Start stays off until pairing is done. If the other computer refuses because spawning is not allowed, the error shows the same lines. Errors no longer start with "busy:". Needs CLI 1.0.241.

## 0.9.299 — 2026-12-07

- Manager chat: when an agent's replies cannot be captured because reading its local logs is off, the room shows a banner "<Agent> replies need permission to read its local logs" with Allow and Not now. Allow turns on reading for that agent only on this computer (after a short confirmation when log reading was not on yet); replies sent after that appear without restarting the runner. Rooms of another computer show the command to run there instead. Needs CLI 1.0.239 for the banner.

## 0.9.298 — 2026-12-07

- Manager: the chat list has a "Group by machine" switch next to the sort button. On (the default) keeps the machine sections. Off shows one list of all managers and sessions from every machine, sorted the same way, with a small machine badge on each row. The choice is remembered on this computer.

## 0.9.297 — 2026-12-07

- Decisions: a card says "Agent online" when the agent's session is alive and can receive your reply, even if the agent is not waiting on the card right now. "Agent offline" now means the session is really gone. The phone shows the same label.
- Decisions: cards show their priority (Urgent, High, Low) and the queue is sorted by it. Cards an agent withdrew stay visible for 24 hours in a "Withdrawn" section with the agent's reason; a reply you were typing on such a card is kept read-only with a Copy button. Needs CLI 1.0.236 for agents to set priority and withdraw cards.

## 0.9.296 — 2026-12-07

- Manager Chat: a "not delivered" receipt that arrives before the app knows which runner owns the room is kept until that runner shows up, and the app log now records a warning with the reason. Needs runner 1.0.234 for faster delivery on slow networks.

## 0.9.295 — 2026-12-06

- Manager Chat: a message the runner could not deliver shows "Not delivered" with the reason in its bubble, and the app log records a warning for every failed send or failed delivery. Needs runner 1.0.233 for the reason from the runner side.

## 0.9.294 — 2026-12-06

- Manager: closed sessions are grouped into a collapsed "Closed (N)" row at the bottom of each machine, so they no longer crowd the list. Click it to expand; the choice is remembered per machine. A closed session you open (for example from search) expands its group automatically.

## 0.9.293 — 2026-12-06

- Manager: the Hierarchy tab lists one session per row with its name and the session id in parentheses, so sessions of the same agent can be told apart. Unnamed sessions show the agent name and the id.

## 0.9.292 — 2026-12-06

- Meeting recorder: floating overlay that stays above other apps while you are in a call. It shows the recording time, You and Others level meters, a Mute button (mutes only the TMGR recording, not the call app; the muted audio is never written), a Note field with clarify, task and dig tags, and Stop. After Stop it shows transcription progress with Cancel, then Open, Process locally and Copy. The tray menu can start and stop a recording and mute the microphone once the recorder is enabled and the consent box was ticked on the Meetings page.
- Meeting recorder: timestamped notes are saved with the recording the moment you press Enter, appear inline in the transcript and in the Markdown export.
- Meeting recorder: Process locally turns a finished transcript into a summary, decisions, action items with timecodes and open questions using your local Voice LLM; long calls are split into chunks and merged, with progress and Cancel, and the result is saved with the recording. Notes steer it: every task note becomes an action item. If no local model is set up the panel says so; a remote server needs an explicit confirmation of its host.
- Meeting recorder: export the transcript as Markdown or text, send it (or the action items) to Meeting transcripts to make tasks with timecodes.
- Meeting recorder: a transcription interrupted by a crash or an error can be resumed from the saved partial instead of starting over; a recording that was cut off is recovered on the next start.

## 0.9.291 — 2026-12-06

- Voice settings redesign: the Voice tab is now five collapsible sections (Speech-to-text, Voice LLM, Talk mode, Read aloud, Commands), each with its state in words in the header. Problems such as a failing Voice LLM server, a failing external voice or a blocked microphone show a banner at the top with a Fix button.
- Whisper models are one list: pick a model and download, cancel, delete or retry it in the same row. The Voice LLM shows its server state (running, starting, stopped, error with Retry) and model downloads inline.
- Toggles, selects and pickers apply immediately. Server addresses, models and API keys have their own Apply and Cancel strip; the two Save buttons are gone.
- Fixed: choosing a built-in Voice LLM model or clearing an API key no longer saves other half-typed fields, and unrelated changes no longer interrupt a llama-server download.

## 0.9.290 — 2026-12-06

- Manager chat redesign: sessions and search results show an agent tile and a readable title instead of a grey "?" and a raw session id; search results are grouped by session with day sections and a calm highlight; the session list marks state with a dot and a left rail; the chat header is one 56 px row aligned across the sidebar, chat and right panel, with status, agent, model, effort and context in a slim bar below it.

## 0.9.289 — 2026-12-06

- Windows: Manager and Terminal open with content instead of a blank, frozen window; Decisions and Outbox, which are not available on Windows yet, are hidden from the rail.

## 0.9.288 — 2026-12-06

- Manager chat: a floating scroll-to-latest button appears when you scroll up, with a count of new messages that arrived meanwhile.

## 0.9.287 — 2026-12-05

- Smoother screen switching: theme-correct first paint for docked screens; switch timing log.

## 0.9.286 — 2026-12-05

- The bottom status bar is back: running task, plugin items, Local badge, breadcrumb and version are in the footer again, as before 0.9.282. The compact headers of Pages, Outbox, Terminal and Decisions stay.
- Minimize and fullscreen buttons are visible next to Close on every screen, including Manager, Decisions, Outbox and Terminal.

## 0.9.285 — 2026-12-05

- Terminal: the mouse wheel now goes to the program inside `tmgr attach` (and other full-screen programs that track the mouse) instead of scrolling the runner scrollback; with mouse reporting off the wheel scrolls as before. Clicks from programs that use the old X10 mouse encoding are now delivered too.

## 0.9.284 — 2026-12-05

- Manager Chat: New session offers Bypass permissions for opencode (it runs `opencode --auto`; the runner on that machine must be updated too). Desktop-side prompts that start with `-` after invisible characters are removed are refused by the runner.

## 0.9.283 — 2026-12-05

- Terminal: the mouse now works inside full-screen programs such as `tmgr attach` (clicks, hover, drag). The desktop terminal never told xterm that a program had switched mouse reporting on, so every click was treated as plain text selection.

## 0.9.282 — 2026-12-05

- More room on every desktop screen: the header rows are folded into the titlebar.
  - Pages: Archive, Import, Export all and Create page (a "+" button) sit in the titlebar; the big "Pages" heading row is gone.
  - Outbox: the progress ("x / y") and the Focus button moved into the titlebar when the screen is docked.
  - Terminal: the tabs, "+" and the voice state are in the titlebar; Autocomplete and Polish are now icon toggles with tooltips. On narrow windows the tabs scroll instead of overlapping.
  - Tasks: the bottom status bar is gone. The running task, plugin items, Do Not Disturb, updates, Ask AI and the connection status (a small dot with a menu for version and update check) live in the titlebar.

## 0.9.280 — 2026-12-04

- Decisions screen gains vertical space: the empty header row is gone. The Changes / Checks / Chat tabs now sit in the titlebar next to Pop out (docked) or inline in the window titlebar (popped out), and the queue and the card start right under it. At narrow widths the tab counts and the C hint hide first.
- Diff totals and Refresh moved into a slim bar above the diff; the playful subtitle moved to the status bar.

## 0.9.279 — 2026-12-04

- Decisions chat remembers where you were: each card keeps its scroll position when you switch cards or reopen the screen. If you were at the bottom, new messages keep it there; if you scrolled up, the view stays put and a jump-to-latest button shows how many new messages arrived.
- Every chat message shows when it was sent (time today, date and time otherwise; hover for the full date).
- Reply to a specific message, like in a messenger: the reply button on a message puts a "Replying to" chip over the composer, the sent message shows the quoted original, and clicking the quote scrolls to it. The agent sees which message you replied to.
- Replies from the phone app reach the agent once the phone app is updated; older phones keep working without them.

## 0.9.278 — 2026-12-04

- One sidebar on the desktop: the left list now follows the screen. Tasks shows Main and Categories, Pages shows the pages tree, and More has no list. The duplicate global sidebar is gone.
- The workspace switcher moved into the titlebar, and the user menu (with Create account for local-only users) and More (Settings, Chats, Docs and other tools) sit at the bottom of the rail.
- Menus open over docked screens (Manager, Decisions, Outbox, Terminal) instead of behind them, and the docked screen comes back when the menu closes.
- The titlebar of a docked Terminal shows the active tab name.
- Opening Settings or another page from the user or workspace menu while a docked screen is open now switches to the page instead of showing it hidden.

## 0.9.277 — 2026-12-04

- Terminal: optional AI command suggestions. In Manager, Voice, turn on "Suggest shell commands in the terminal (AI)" (off by default; needs the Voice LLM to be set up). After you pause typing in a local terminal tab, the gray text shows a suggested next command, or turns a line starting with `#` into a command. Press Right arrow to accept; nothing runs until you press Enter. Only the text you are typing, the folder (home shown as `~`) and up to 5 recent commands of that tab are sent to the model you chose; anything that looks like a secret is never sent. Not used for remote machines.

## 0.9.276 — 2026-12-04

- Pop out and dock back (macOS): every screen in the main window (Manager, Decisions, Outbox, Terminal) has a Pop out button in the titlebar that moves it into its own window. The rail item of a popped screen is dimmed; click it to bring that window to the front. Press Dock back in the window to return the screen to the main window. Closing a popped window docks the screen again next time. The popped state is remembered across restarts (the window opens when you next open that screen).
- Manager: machine groups in the chat list collapse (a collapsed group shows how many sessions it hides, and the choice is remembered), and each group has a "+" to start a new agent session on that machine.

## 0.9.275 — 2026-12-04

- Command line tool: TMGR now carries the `tmgr` command line tool and can install it to `~/.local/bin/tmgr`. Open Settings, Desktop, and press "Install command line tool". An existing `tmgr` (for example from install.sh) is never replaced silently: you are asked first, and a same or newer version is left alone. If the background agent runner service points at another copy, the dialog shows where and asks before switching it to `~/.local/bin/tmgr`; running agent sessions keep running. A new background service is only created if you tick "Also run the agent runner in the background at login". macOS and Linux only (not the Snap build). On Linux the .deb and .rpm now also put a `tmgr-cli` file next to the app in `/usr/bin`.

## 0.9.274 — 2026-12-04

- Manager Chat: you can now rename a session on another machine from the chat header (Rename). The tmgr runner on that machine must be updated to 1.0.229 and restarted; older runners show "This runner does not support renaming sessions yet". Session names no longer accept invisible look-alike characters, and the display strips them from older names.

## 0.9.272 — 2026-12-04

- One window, complete (macOS): the Terminal now opens inside the main window too, next to Manager, Decisions and Outbox. Alt+Shift+X, the tray and the rail Terminal item dock it to the right of the rail. Your shells keep running when you switch to another screen. Only the Terminal itself can open shells; the rest of the app still has no access to them. Windows and Linux keep the separate Terminal window.

## 0.9.269 — 2026-12-04

- One window (macOS): Manager, Decisions and Outbox now open inside the main window, to the right of the left rail, instead of as separate windows. The screen title sits in the titlebar. Click Tasks or Pages in the rail to go back to the main app. The tray, the Window menu, the global shortcuts and Decisions toasts open the same docked screens. Terminal still opens in its own window. Windows and Linux keep the separate windows for now.

## 0.9.268 — 2026-12-04

- The Terminal and Outbox windows now use the same theme as the main app: the same background, sidebar, borders, accent, font and light/dark setting, instead of their own navy palette.
- Terminal: autocomplete. While you type at a shell prompt, a gray suggestion appears after the cursor, taken from your command history, the files and git branches in the folder, npm scripts and make targets. Press the Right arrow to accept it; the text is only typed into the line, never run. It stays off inside full-screen programs such as vim, claude and codex, and when your shell already has its own autosuggestions (zsh-autosuggestions). Turn it off with the Autocomplete switch in the Terminal window. Commands that look like secrets are never suggested. Needs tmgr CLI 1.0.228 or newer; on a remote Mac it needs 1.0.228 there too.

## 0.9.267 — 2026-12-04

- One-window groundwork: the main window now has a left rail with Tasks, Pages, Manager, Decisions, Outbox and Terminal. Click Manager, Decisions, Outbox or Terminal to open or focus that window. Collapse the rail to icons with the chevron at the bottom or Cmd+\ (remembered). Option+Shift+H, P, O and X jump to Tasks, Pages, Outbox and Terminal (Option+Shift+M and D keep opening Manager and Decisions through their shortcuts); hold Option+Shift to see the letter on each icon. Decisions and Outbox show their pending counts on the rail.

## 0.9.266 — 2026-12-04

- Meeting recorder (beta, macOS): on the Meetings page, turn on "Meeting recorder (beta)", tick "I told the participants" and press Record to capture your microphone ("You") and the audio playing on your Mac ("Others") from any call app, with no bot joining. Press Stop and the recording is transcribed on this Mac with the local Whisper model (large-v3-turbo when installed, with a progress bar and Cancel). Recordings stay in a local list with timecoded You/Others transcripts you can view and copy; audio can be deleted separately. Nothing is uploaded. System audio needs macOS 14.2 or newer and the Audio Recording permission; on macOS 13.3 to 14.1 only the microphone is recorded. A self-test button checks both channels. Install a speech model first in Manager, Voice.

## 0.9.265 — 2026-12-04

- Terminal: open shells on your other Macs from the Terminal window. Every machine linked with `tmgr link` gets its own group with a "+"; a new remote terminal asks for that machine's PIN (needed to create a shell, never stored) and an absolute folder path. If a machine is offline, runs an old tmgr, or has remote shells turned off, its "+" is disabled and a hint explains why (turn them on there with `tmgr link scope <this-mac> --allow-shell`). Needs tmgr CLI 1.0.225 or newer on both Macs. Remote tabs are not reopened when you reopen the Terminal window; the shells keep running and stay listed under their machine.

## 0.9.264 — 2026-12-04

- Terminal: dictation works in the Terminal window. Hold the same push-to-talk key as in Manager while a terminal has focus; the text is pasted into the active pane and is never submitted, so you press Enter yourself. It also works inside claude and codex prompts. An optional Polish toggle (off by default, needs an LLM set up in Manager settings) cleans up the text before it is pasted.

## 0.9.263 — 2026-12-04

- Terminal: a new Terminal window with real shells on this Mac. Open it from the tray, the Window menu, or Option+Shift+X while TMGR is focused (a system-wide shortcut can be turned on in Shortcuts). Tabs, split panes (Cmd+D right, Shift+Cmd+D down), a session list grouped by machine with "+" for a new terminal, a Cmd+K switcher and a status dot per tab. Closing a tab or the window keeps the shell running; reopening it reattaches with the scrollback. Shells are only reachable from the Terminal window.

## 0.9.262 — 2026-12-04

- Manager Chat: a click on a tmgr.dev link in a message, the message reader or an artifact (task, ticket, page, board, list, dashboard and other workspace pages) now opens inside TMGR and brings the main window to the front, instead of the browser. If the app cannot open the link (unknown page or workspace, not signed in, no answer in 4 seconds) it opens in the browser as before. Cmd/Ctrl/Shift/Alt-click and the right-click "Open in" menu still open the browser. Query strings and anchors are dropped for non-task pages.

## 0.9.261 — 2026-12-04

- Manager Chat: you can rename a session on this machine. Use the Rename button in the chat header; Enter saves, Esc cancels. Sessions on another machine can be renamed once their runner supports it.

## 0.9.260 — 2026-12-03

- Agents and the Manager now know what a tmgr artifact is. The hint tells them to create an artifact themselves for plans, reports and drafts you should read or edit, to read the latest version before changing it (you edit in the desktop), to write with `--expected-version`, to name the artifact in the reply, and to read the `[artifact:name vN]` marker from "Ask agent". The Manager gets it too and writes to the Manager room. Needs CLI 1.0.222 and a restart of the runner and of agent sessions.
- Manager voice: "open artifacts" now works only as a standalone command ("открой артефакты", "покажи артефакты пожалуйста", "артефакты"). A sentence to the agent such as "сделай артефакт с планом" or "положи это в артефакт" is dictated, and the LLM can no longer open the Artifacts tab.

## 0.9.259 — 2026-12-03

- Walk Mode: phrases are no longer answered with "Not available by voice" when the chat title or message contains emoji, links or underscores. What you hear in the confirmation is exactly what is sent.
- Walk Mode: if the assistant cannot match a phrase, it now tells you what Walk can do: list chats, read or summarize a chat, send a message, create a routine.
- Walk Mode: the planner understands Russian and English examples better, such as "прочитай чат X", "что нового в X", "напиши в X ...", "напомни завтра в 10 ...".
- Manager voice: hover the LLM indicator in the Talk Mode panel to see the Walk Mode planner reply and why a phrase was refused.

## 0.9.258 — 2026-12-03

- Manager voice: with the LLM on and "Polish dictated text" enabled, every dictated phrase is now polished (punctuation, filler words, typos) before it lands in the draft. If the LLM is slow or fails, the original text is used. Voice commands are never polished. "Undo" first returns the phrase to the raw text, the next "undo" removes it. "Polish" still works on the whole draft.
- Manager voice: the Talk Mode panel shows the last LLM call, for example "LLM 850 ms", "LLM timeout" or "LLM error".
- Voice settings: "Test command" now calls the real LLM when it would be used in Talk Mode (with the room list when Talk Mode is open) and shows the resolved command, the raw LLM answer and the latency or error. New "Test polish" button shows the polished text.
- Built-in LLM: the first requests after the server starts get a longer timeout, and a small warm-up request is sent when the server is running, so the first dictation no longer times out.
- Voice settings: the "Confirmation delay" has a new "Off — run immediately" choice. Voice actions (send, clear draft, delete paragraph, switch room) and auto-send then run at once with no countdown or overlay. "Undo" still works for draft actions.

## 0.9.257 — 2026-12-03

- Manager voice scroll: "up" / "down" (and "scroll up", "прокрути вниз", "message down", "на одно сообщение вверх") now move exactly one message; a message taller than the window is scrolled through first. Page scroll: "page up" / "page down", "страницу вверх" / "страницу вниз".
- Slow reading auto-scroll: starts at about 20 px/s ("читаю", "прокручивай медленно", "листай медленно"); "faster" / "slower" change the speed by about 40% per step; "стоп" alone stops it while it runs.

## 0.9.256 — 2026-12-03

- Manager voice: while an action is about to run (send, clear draft, delete paragraph, switch room) or auto-send is counting down, a translucent overlay covers the whole Manager window with the action, seconds left and a progress bar. Click anywhere, press Esc or say "cancel" to stop it; press Enter or Space to run it right away. Without input it runs when the countdown ends. In a narrow window the small bar in the Talk Mode panel is kept.
- Voice settings: new "Confirmation delay" (1.5 / 3 / 5 / 10 s) for voice actions and auto-send. The default keeps the current timings.

## 0.9.255 — 2026-12-03

- Manager chat: "To Outbox" moved from the message toolbar to each code block, next to Copy. The Mini-Outbox draft is filled with that block's code instead of the whole message.

## 0.9.254 — 2026-12-03

- Manager chat: the Mini-Outbox ("Send to Outbox") opens as a proper dialog again, with the Manager theme in light and dark mode. It used to render as an unstyled block at the bottom of the chat.

## 0.9.253 — 2026-12-03

- Open In App for Manager chat (`TM-1200`, macOS): every web link gets a small arrow menu with "Open in default browser" and "Open in" any installed browser (Chrome, Safari, Firefox, Arc, Brave, Edge, Zen, Opera, Vivaldi); right-click works too. Absolute file and folder paths in messages from local sessions get "Show in Finder", "Open in VS Code / Cursor / Zed", "Open folder in..." and "Open in default app" (plain documents and normal folders only). By voice: "open the last link in Chrome", "show the last file in Finder", "open the folder in VS Code", "open this in Cursor" (also in Russian); the target is shown for 3 seconds and can be cancelled before it opens. Apps are matched against a built-in list by bundle id, and nothing from a message ever reaches the system `open` command as an option. Windows and Linux do not show these menus yet.

## 0.9.252 — 2026-12-03

- Voice settings get a Test command box (`TM-1206`): type a phrase and see which voice command Talk Mode would pick, with its arguments, or that it would be dictated as text. Nothing is executed. A toggle simulates the numbers overlay, and a note appears when the LLM router may resolve the phrase.

## 0.9.251 — 2026-12-03

- Walk Mode (`TM-1207`, macOS): a hands-free spoken dialog with the Manager that keeps listening while the window is in the background. Turn it on from the Voice bar, the tray menu or by saying "walk mode"; it needs the voice language model. You can list chats, hear or summarize a thread, send a message and create a routine; sending and routines are read back and need a spoken "yes" for that exact text. The tray icon gets a red dot and the Voice bar a badge while it is on. It turns off after 10 minutes of silence (5–30 in settings), on sleep, screen lock, microphone loss, or when you say "stop walk mode". It is never restored after a restart, and background speech never goes to the chat input or clipboard.

## 0.9.250 — 2026-12-03

- Voice LLM Router can run fully on this device (`TM-1199`): pick Built-in in Voice settings and TMGR downloads a pinned, SHA-256-checked llama.cpp server on first use and runs it on loopback only while the router is enabled. Choose a model with one-click download, progress and delete: Gemma 4 E4B, Qwen 3.5 4B (recommended), Qwen 3.5 9B, Gemma 4 12B, Ministral 3 8B, or your own `.gguf` (local file or HuggingFace link). Models are downloaded on demand and never bundled. Custom URL mode (Ollama, Spark, OpenAI) is unchanged.

## 0.9.249 — 2026-12-03

- Talk Mode v4, part 3 (`TM-1198`): numbers mode (say "numbers" to show badges on visible messages, links and buttons, then "open 3", "reply 2", "copy 4"; "hide numbers" removes them; approval cards are never numbered) and voice routines ("promised Pete in an hour to send the logs" creates a routine with a reminder 5 minutes before, after a 3-second undo window; cancelling puts the text back into the draft).

## 0.9.248 — 2026-12-03

- Talk Mode v4, part 2 (`TM-1198`): quiet whisper mode (more sensitive microphone for soft dictation), optional barge-in (speaking interrupts the voice reading; best with headphones), standby rescue (a long phrase said while the voice is asleep is kept in a banner with Wake & insert / Ignore), a live accent border on the input while listening, a dimmed input with a hint while the voice is asleep, and a soft sound when you talk for over 2 seconds while asleep. Settings are in Voice → Talk Mode extras.

## 0.9.247 — 2026-12-03

- Talk Mode v4, part 1 (`TM-1198`): self-correction while dictating ("deploy to stage, oh no, to prod" keeps the final thought), spoken lists ("first, second, third" become a numbered list), spoken line breaks, a personal dictionary of replacements (Voice settings), voice cursor editing ("new line", "to the start of the text", "after the word X insert Y"), voice reply to a message by a fragment of its text, and voice copy ("copy the last message" with "as plain text", "copy code", "copy the first snippet"). These settings are in Voice → Talk Mode extras.

## 0.9.246 — 2026-12-02

- Talk Mode v3 (`TM-1197`): add microphone input device picker (`devicechange` hot-plug refresh and automatic fallback to system default), message-by-message scroll and slow teleprompter auto-scroll (with speed control and auto-stop on user scroll, room change, blur, or bottom), first/last chat navigation and conversational aliases, trailing send trigger stripping, 3-second Action Undo Countdown toast (`Cancel (Esc)` / `Now`) with soft WebAudio earcons, and opt-in background window wake-focus (`эй менеджер` / `hey manager` / `тмгр фокус`).
- Talk Mode v2: foreground-focus gating, custom send triggers and Whisper drift variants, `delete-last-sentence` / `delete-last-paragraph`, dynamic Whisper `initial_prompt`, and opt-in Tier-2 Voice LLM router.
- Manager Chat (`TM-1196`): fix white-on-white `<input>`, `<select>`, `<textarea>`, and `::placeholder` contrast in Dark Mode.

## 0.9.245 — 2026-12-02

- Outbox v1 (`TM-1195`): add the **Outbox** window (`outbox.html`), 3-tab desktop header pill (`Manager | Decisions (N) | Outbox (M)`), Focus Mode (`F`), `Latest topic` TL;DR card, `Reply target` banner, smart `5 + summary + 5` context drawer, variant switcher, `Copy & open` (`⌘↵`) with strict deep-link scheme allowlist, `Done`, `Snooze` (`2h` / `tomorrow 10:00`) with background expiry wake, and Manager Chat **Mini-Outbox** (`📤 В Outbox` on agent messages).
- Manager Chat (`TM-1194`): unified Claude-style inline multi-reply (`Reply ↩` on text selection in messages & artifacts with `CSS.highlights` and composer chips) and always-ready Milkdown WYSIWYG live co-editing artifacts with debounced autosave, optimistic-lock conflict banner, and 5-second live agent-diff highlighting.
- Desktop Auto-Update: opt-in automatic update checks with Pusher trigger and safe restart toast.
- Voice / STT: add Whisper `medium` and `large-v3-turbo` local STT models plus Silero/Cloud voice guides.
- Runner / Policy (`#11558`, `TM-1187`): enforce manual-only `agy` automation policy and owner-only `agy` manager mode.

## 0.9.244 — 2026-12-02

- Desktop status bar: add a manual "Check for updates" refresh icon button next to the app version (`v0.9.244`) with spinning/disabled in-flight state, temporary up-to-date/error feedback, and seamless handoff to the update installer.
- Manager chat / Talk Mode: add Voice Sleep/Wake standby mode (RU/EN sleep & wake phrases, custom wake/sleep phrases, `Standby`/`Спит` HUD pill) and improve multi-machine RU/EN `"open/открой"` room matching.
- Manager chat: add a dedicated macOS overlay titlebar band above the sidebar header so window traffic lights stay clear of `Agents` and header actions.

## 0.9.243 — 2026-12-02

- Manager chat: the window no longer scrolls sideways or clips the sidebar on narrow windows; right-panel tabs stay on one line and scroll; a first-run welcome screen with **New session** shows when no chat is open; message search has a visible close button (`Esc`); a titlebar strip keeps the macOS window buttons clear of the content.
- Manager chat: interactive agent dialogs (Interactive Prompt Card) now resolve — the desktop app was missing the `manager_resolve_dialog` permission.
- Manager chat: view and edit artifacts inline in the right panel, with a list switcher and a modal expand (#11566).
- Desktop header: the Manager button becomes a Manager + Decisions tab tray.
- Tasks: show, set and filter the "blocked" flag; the board ignores the blocked filter in local workspaces (TM-1142).
- Board: WIP limit per column, and queues that do not count as in progress (TM-1135).
- Docs: new guide "AI agents in Manager Chat".

## 0.9.242 — 2026-12-02

- Manager chat: resolve interactive agent PTY dialogs directly in chat across all 6 built-in agents (`claude-code`, `codex`, `agy`, `opencode`, `cursor-agent`, `aider`) — pinned Interactive Prompt Card above the composer for local and E2E-encrypted remote sessions with dangerous-action warning banners, scrollable monospace command context, one-click option buttons + `Esc · Cancel`, and ABA-safe race-guarded resolution (#11509).
- Desktop header: add a prominent Manager Chat launch button (`Manager` / `Менеджер` with shortcut tooltip) to the top-right desktop titlebar on every page (#11564).
- Manager chat / Talk Mode: always show a one-click `×` close button on the Voice Control HUD (including unconfigured/error states), allow a second click on `Talk` to close the HUD cleanly, and accept `"отправить"` / `"да отправить"` in Russian voice confirm-send commands.

## 0.9.241 — 2026-12-02

- Manager chat: add **Talk Mode** hands-free voice control with glowing active-chat aura, dedicated Voice Control HUD (target room, live waveform, mode badge, `?` commands cheat-sheet, quick Mute/Pause, and big Turn off Hands-Free button), Push-to-Talk hotkey, optional auto-read replies with echo suppression, bilingual RU+EN voice command router (scroll/UI, fuzzy room switching, combo one-shot, explicit voice confirmation default with draft replace/rewrite/undo/cancel, and two-step confirmed stop-agent), and bilingual RU+EN STT supporting both on-demand local Whisper ONNX models (0 bytes bundled) and custom/self-hosted/cloud OpenAI-compatible Whisper servers (#11562).
- Manager chat: add inline copy-link icon next to validated `http://`/`https://` links in message bubbles and the full-message reader dialog with green checkmark feedback while keeping text selection and external link clicks clean (#11563).

## 0.9.240 — 2026-12-02

- Auth: stop forcing sign-out (`Your session has expired. Please sign in again.`) when a token refresh hits a transient failure (sleep/wake offline, network blip, timeout, 5xx, 429, malformed proxy response, or Web Locks error) or when an adopted token from another window is itself expired; serialize terminal logout checks under the cross-tab refresh lock to prevent session-wipe races (#11561).

## 0.9.239 — 2026-12-02

- Manager chat: upgrade `+ New session` with **Project / Folder Picker v2** across local and E2E-encrypted remote machines — machine tag badge, smart fuzzy-search / `/path` autocomplete with existence indicator, 3 tabs (`Projects` with Pinned `★` + Recent & Active + live session counts + git branch/dirty badges, `Browse` with clickable path breadcrumbs and `+ Folder`, `Worktrees` with sibling `+ Worktree`), full keyboard navigation, and `en`/`ru` i18n (#11557).
- Manager chat: full remote session feature parity — remote stop, question dismissal, switch agent/model discovery, and session metadata over E2E encrypted relay (#11556).
- Manager chat: universal cross-agent session conversion and pre-spawn staging for reliable switching across agents (#11555).

## 0.9.238 — 2026-12-02

- Manager chat: add versioned **Artifacts** end-to-end across local and E2E-encrypted remote runners — new `Artifacts` right-panel tab with count badge and `+ New artifact`, full Artifact viewer/editor modal with Markdown/code rendering, optimistic-locking Edit & Save, line Diff, version history (`v1..vN`) with non-destructive Rollback, Quote / Ask agent composer insertion, and clickable artifact-update cards in the chat feed (#11552).

## 0.9.237 — 2026-12-02

- Manager chat: wire `+ New session` end-to-end for local and remote machines with all six built-in agents (`claude-code`, `codex`, `opencode`, `agy`, `cursor-agent`, `aider`), custom local profiles, model selector, `Rewind`, and signed remote approval cards for `Approvals` / `No sandbox` / `Bypass` (#11551).
- Manager chat: add the Questions pocket and `Drop all` action for dismissing stale agent questions individually or in bulk (#11550).
- Manager chat: support multi-quote selection in the composer (#11549) and persist remote rooms index snapshots across reconnects (#11548).
- GitHub PR Watcher: add desktop UI for watching GitHub pull requests (#11537).

## 0.9.236 — 2026-12-01

- Manager chat: widen desktop message bubbles by 25%, move message action icons inline next to the timestamp below each bubble, and add a full-message reader modal with markdown/table/code-copy support (#11544).
- Manager chat: fix glitchy mouse text selection in WKWebView by deferring selection capture until pointer release, pausing auto-scroll during drag selection, and scoping `user-select` boundaries (#11546).
- Manager chat: add a terminal draft banner above the composer to send, move, or clear unsent drafts stuck in a session's terminal input box (#11542).

## 0.9.235 — 2026-12-01

- Manager chat: open external links in the system browser instead of navigating inside the Manager webview (#11541).
- Manager chat: forward `RelayPort::blob_put` in `SwitchRelay` so remote attachment uploads reach the active encrypted relay instead of failing with "chat sync is not set up".

## 0.9.234 — 2026-12-01

- Manager chat: send attachments (screenshots, images, files up to 6 MiB per file / 25 MiB total) to sessions on another machine over the encrypted chat relay, and allow `blob:` previews in Manager CSP so pasted image thumbnails render cleanly (#11538).
- Manager chat: show masked tool-call details (commands, file paths, patch lists, search queries, MCP arguments) for Codex, Antigravity CLI (`agy`), and OpenCode (#11539), and ignore echoed user input during post-typing dialog detection (#11540).

## 0.9.233 — 2026-12-01

- Secret Drop: receive one-time secrets and files in Manager chat with OS credential storage, fresh local auth, and safe file recovery (#11510).
- Manager chat: switch local agent sessions with confirmed model handoff (#11501), show and change Codex reasoning effort (#11499), and report when the local agent runner is off instead of blaming another machine for attachments (#1105).
- Release CI: harden CLI and Desktop release workflows with timeouts, retries, and failure alerts (#11526).

## 0.9.232 — 2026-12-01

- Manager chat: paste images and files directly from the clipboard with inline raster previews (#11507), preserve `user_turn` across Tauri wire types so terminal-mirrored prompts render on the owner side (#1095), and support OpenCode replies and live tool activity (#11494).
- Decisions: add pending-delivery drain, expiry, pickup, and reassign support with race-free delivery guards (#11530).
- Runner: auto-detect Codex CLI session names from `session_index.jsonl` (#11493).

## 0.9.231 — 2026-12-01

- Agent terminal: stabilize cursor rendering in `agy` sessions by wrapping full/diff frames in DEC 2026 synchronized output + hidden cursor + DECAWM off (`\x1b[?7l`), trimming trailing blank spaces, and enabling `xterm.js` Unicode 11 emoji width alignment (#11534, #1093).
- Manager chat: show live tool-call activity from local and remote runners (#11504).

## 0.9.230 — 2026-12-01

- Agent terminal: prevent jumping text and line wrapping in `agy` (Antigravity CLI) sessions by clamping rendered output to the Desktop terminal viewport (bottom/cursor-anchored), recovering early window resizes after attach, and delivering rapid keystrokes in FIFO batches (#11523).

## 0.9.229 — 2026-11-30

- Manager chat: select text directly in one message to copy just that part or reply with it quoted. The composer shows the selected excerpt, and the reply stays linked to its source message. Works for your messages and agent replies with mouse or keyboard.

## 0.9.228 — 2026-11-29

- Pairing: the QR code for connecting an iPhone now uses the secure `https://tmgr.dev/pair` link. Install TMGR iPhone 1.22.0 or newer to open it directly from the Camera app.

## 0.9.227 — 2026-11-26

- Manager chat: the chat history and sync state are now kept in an encrypted file in the app data folder instead of the keychain, so saving a long history takes milliseconds instead of up to a minute. Approving a device, pairing and sending no longer wait on it. Existing history moves over once on the first start, and the keychain copy is removed only after the file is checked.
- Manager chat: the history keeps up to 20,000 messages (was 2,000). If the history file can't be read, it is set aside, not deleted, and the Manager shows a notice that the history was reset.

## 0.9.226 — 2026-11-26

- Manager: Add a device opens the pairing code right away again. It used to wait for the chat history to be saved to the keychain, which with a long history took longer than 15 seconds and ended in a timeout.

## 0.9.225 — 2026-11-26

- Manager: a slow or failing chat relay no longer freezes the Manager. Approving or revoking a device, confirming a device kind, joining with a code and resetting the chat identity now run without blocking rooms, history and the device list, and a relay error leaves the request in place to try again.

## 0.9.224 — 2026-11-26

- Manager: Add a device no longer stays on "Creating a pairing code…" when the chat relay is slow. Chat sync no longer holds pairing while it republishes device intros, and after 15 seconds the dialog shows an error with Try again.

## 0.9.223 — 2026-11-26

- Manager chat: every message now sits in its own bubble with the time under it; the author name and avatar show once above a run of messages, hovering a time shows the full date, and each day starts with a date chip.

## 0.9.222 — 2026-11-26

- Manager chat: a reply the manager posts and the same reply from its transcript no longer appear as two messages, even when the copies differ in bold text or have one extra short line. This needs tmgr CLI 1.0.196 and a restarted runner.

## 0.9.221 — 2026-11-26

- Manager chat shows Claude Code question pickers as poll cards that can be answered with a tap, for sessions on this computer and on paired machines. This needs tmgr CLI 1.0.195 or newer and a restarted runner.

## 0.9.220 — 2026-11-26

- Manager: links in chat messages are now readable in dark mode (themed color, underline, long URLs wrap).

## 0.9.219 — 2026-11-26

- Session chats again show the agent's replies when Claude Code agent teams or a nested `claude` write their own transcripts next to the session's: the bundled runner now follows the session's own conversation instead of the newest file.

## 0.9.218 — 2026-11-25

- Manager: the voice download and remove controls moved to the Voice tab; messages no longer show a Remove voice link under every reply.

## 0.9.217 — 2026-11-25

- Manager: Chat devices → Add device shows the QR code and pairing code even when "Run agents" is off on this computer. Before, chat sync never started without the local runner, so the dialog stayed empty.
- Manager: while a pairing code is being created, the dialog says so. If it fails, it explains why and offers Try again.
- Manager: with "Run agents" off, chat from your other machines' rooms still arrives here.

## 0.9.216 — 2026-11-25

- Manager: dangerous permission cards can be answered here with Touch ID. Set it up under Touch ID approvals in the Manager's Encryption tab, then run the shown `tmgr runner manager presence-keys approve` command on the runner host. One Touch ID prompt covers answers for 10 minutes; sleep, screen lock or switching users ends it. Needs tmgr CLI 1.0.192.
- Touch ID approvals are not yet verified on real hardware. If an answer fails right after Touch ID, answer on the phone or in `tmgr attach`.
- Manager: Copy on a message copies its text instead of "[object Object]", and the composer shrinks back after sending a long message.

## 0.9.215 — 2026-11-25

- Manager: when a runner is paired again on the same machine, the chat moves that machine's rooms to the new runner while the old runner's removal is still pending. Replies from the re-paired runner show up instead of a room conflict. Pairs with tmgr CLI 1.0.191.

## 0.9.214 — 2026-11-25

- Manager: a join approval from a runner or a terminal, and a device kind confirmation from a terminal, are refused. Approve `tmgr attach` terminals paired with `tmgr device pair` (tmgr CLI 1.0.190) here as before.

## 0.9.213 — 2026-11-25

- Manager: permission dialogs from your sessions show as cards in the chat. Safe cards can be answered here (Allow, Always allow, Deny); cards with a warning or danger flag say to answer on the phone or in `tmgr attach`. Expired cards offer Refresh. Needs tmgr CLI 1.0.189.

## 0.9.212 — 2026-11-24

- Manager: message receipts arrive in about 2 seconds instead of hanging for up to 15 seconds while an agent works. A re-paired runner takes over its machine, a removed runner no longer blocks chat, revoking a device works even if the cleanup is refused, and rate-limited sends retry after the time the server asks for. Codex sessions started without the sandbox now mirror their replies. Needs tmgr CLI 1.0.188.

## 0.9.211 — 2026-11-24

- Manager: knows the new "Terminal" device kind and shows it in Chat devices. Removals sent by a runner or terminal for another device are ignored; only a desktop, a phone or the device itself can remove a device. Needs tmgr CLI 1.0.187.

## 0.9.210 — 2026-11-24

- Manager: a message to a working agent is typed right away instead of waiting for its turn to end. It waits only for a dialog in the session, unsent text in the input box or earlier input still being typed, and the Manager shows that reason. Aider and sessions without a profile still wait while working: "Queued: this agent can't take input mid-turn, sends when its turn ends". OpenCode, Agy and Cursor Agent are not checked on a real session yet. Needs tmgr CLI 1.0.185.

## 0.9.209 — 2026-11-24

- Added: spawn cards that start a session without the sandbox now show a red "No sandbox" chip, so you can see it before you approve.
- Fixed: a stale runner on another machine no longer blocks sending.
- Added: the Manager shows "Device not trusted on <machine>, re-pair" when a machine refuses a message.
- Fixed: the other machine's Manager room now shows delivery states.
- Added: the Manager shows "Device revoke pending on <machine>" when a machine refuses a message because a device there is being revoked.

## 0.9.208 — 2026-11-24

- Fixed: Manager chat replies from a runner whose clock is more than 5 minutes ahead of this computer were silently dropped. Clocks may now differ by up to 31 days. For messages from this desktop to a runner with a different clock, also update the tmgr CLI to 1.0.180 and restart the runner.

## 0.9.207 — 2026-11-23

- Manager: a message waiting because the session's input box has unsent text now says "Waiting: the input box has unsent text" instead of "the agent is busy". Needs tmgr CLI 1.0.179.

## 0.9.206 — 2026-11-23

- Tray popover: AI Usage now sits right under the quick add field. The "Switch to" list shows at most 3 tasks, and titles without a ticket code start at the left edge.
- Tray popover: two icon buttons left of "Open TMGR" open the Decisions window and the Manager chats window (the Decisions icon is hidden where Decisions are not available, for example on Windows). The items at the bottom stay as they were.

## 0.9.202 — 2026-11-23

- Added: attach files and photos in the Manager chat to a session on this machine (up to 25 MiB per file). The agent gets their paths in its turn. Sending files to a session on another machine is not supported yet. Needs tmgr CLI 1.0.177; with an older CLI the Manager says "Update tmgr on this machine to send files".

## 0.9.201 — 2026-11-23

- Fixed: a message from the Manager no longer fails for all your devices when the phone app has been in the background long enough for its relay queue to fill up. A desktop or phone with a full queue is skipped, and the others still get the message. For replies from sessions on other machines, also update the tmgr CLI to 1.0.176 and restart the runner.
- Fixed: a Manager message to a session on another machine could stay in "Sending" for minutes. Sending no longer waits for the chat history to be saved or for incoming messages to be processed. If the relay does not answer within 30 seconds, the message shows as not sent, and retrying it does not create a duplicate.
- Faster updates: while the Manager window is open, new messages and delivery states are checked every second.
- A queued message now says why it waits (the agent is busy, a dialog is open, or the session prompt has not appeared yet).
- Fixed: after a failed send, other devices no longer warn that messages may be missing, and later messages are not held back.

## 0.9.200 — 2026-11-23

- Fixed: messages in the Manager failed with "ts_ms is required with id" (0.9.199 regression).
- Tray popover: at most 3 decision cards are shown, with a last item "Open Decisions" ("+N more" when there are more) that opens the Decisions window.
- Decision notifications: the toast and the system notification have an "Open in Decisions" button, and clicking the notification opens the Decisions window on that card.
- Decisions window: a copy button on every code block, quote and agent message; code without a language (or text/plaintext) wraps long lines.
- Global hotkeys for Manager and Decisions are now set in Settings → Desktop → Keyboard shortcuts, with record, reset and on/off. New defaults are ⌥⇧M for Manager and ⌥⇧D for Decisions (Alt+Shift+M and Alt+Shift+D on Windows and Linux), because ⌘⇧M and ⌘⇧D clash with Warp, browsers and editors. A key taken by another app is shown in Settings. The tray and popover show the current keys.

## 0.9.199 — 2026-11-23

- Approvals: when a manager session wants to stop another session or type into it, an approval card appears ("Requested by session X", with the text for a send). Nothing happens until you approve it; Reject or expiry leaves the session as it is. Your own Stop and input work as before, without a card. Stop and send cards are approved on the desktop; the phone cannot approve them yet. Needs tmgr CLI 1.0.173 or newer; restart the runner after updating.
- Manager window: a message you send to a session on another machine shows whether it is sending, was delivered (typed in or queued while the agent is busy) or was not delivered, with a short reason. Needs tmgr CLI 1.0.175 or newer on the receiving machine; older runners send no states, and the message looks as before.

## 0.9.198 — 2026-11-23

- Manager window: new Voice tab. Read replies aloud with your own voice program: an OpenAI-compatible speech server on this computer (a remote server only after an explicit switch and a confirmation) or a local command that turns text on standard input into a WAV file. Use "Test voice" to check it; errors stay visible and the next message uses the next voice. Guide: docs/tts-external.md ("How to use Silero locally"). Nothing from Silero is bundled.
- Manager window: Russian messages can be read by a natural Piper voice (Denis, about 64 MB, downloaded once after you click "Download Russian voice"). Pronunciation uses built-in rules, so no word is skipped. Order of voices: external voice, Piper for the message language, system voice.

## 0.9.197 — 2026-11-23

- Manager window: each accepted leader machine has an "Allow asks from <name>" switch. When it is on, `@` mentions from that leader can reach this machine's manager chat. The desktop can only turn it off; turning it on needs `tmgr chat remote allow-ask` with the follower PIN. Needs tmgr CLI 1.0.172 or newer; restart the runner after updating.

## 0.9.196 — 2026-11-23

- Manager window: English agent messages can be read aloud by a natural Piper voice. Press Speak on a message, then choose "Download English voice" (about 23 MB, downloaded once after you click, speech is generated on this device). Without the voice, or for Russian, the system voice is used as before. The voice can be removed from the same place.
- Manager window: the activity under a reply lists each tool call with details (secrets are masked). Needs tmgr CLI 1.0.168 or newer.
- Manager window: messages from your own paired desktop or phone reach an unrestricted manager chat. Needs tmgr CLI 1.0.169 or newer.

## 0.9.195 — 2026-11-23

- Manager window: type `@` in the composer to ask another local chat a question. The answer comes back under your question with its status. "Add to context" passes it to your agent as data, and bypass, no-sandbox and manager chats ask you to confirm first. Needs CLI 1.0.167 or newer; restart the runner after updating.

## 0.9.194 — 2026-11-23

- Manager window: messages you type into a Claude Code session show as yours in the chat list preview ("You: ...") and no longer count as new messages in the open chat.

## 0.9.193 — 2026-11-23

- Manager window: spawn cards from the local manager have Approve, Edit and Reject buttons. Edit lets you change the folder, permissions, name and task; the runner then issues a new card for you to approve. Needs tmgr CLI 1.0.165 or newer; with an older CLI the buttons are disabled and say to update it.
- Manager window: a card that was approved but whose session failed to start shows "Failed" after a reload instead of "Rejected".

## 0.9.192 — 2026-11-22

- Manager window: below 1100 px the chat no longer leaves an empty column where the right panel was.
- Manager window: search filters that are not available yet can be reached with the keyboard and read out their hint, and the machine, agent and filter groups have names for screen readers.
- Manager window: the session and machine counts in the header are translatable.

## 0.9.191 — 2026-11-22

- Manager window: the right panel shows hierarchy cards for the Manager, its sessions and linked sub-managers, with session details next to them.
- Manager window: the header shows who is in the room, there is a status bar at the bottom, the composer placeholder fits the selected session, and slash commands show an argument hint.
- Manager window: the New session dialog has a This Mac / linked machine switch, agent chips, No sandbox and Bypass permissions toggles with warnings, and templates for the first prompt. Search has filter chips, an "N results in M chats" line and a privacy note. Starting a session from the dialog is still not available.

## 0.9.190 — 2026-11-22

- Manager window: approval cards show what exactly is being asked. A shield title says what the Manager wants to do, red and amber chips warn about actions that cannot be undone or that bypass permissions, a table lists the machine, target, effect and undo, and an Exact payload block shows the request as it is signed. Cards for stopping a session and for a session asking to type into another one use the same layout. After the decision the card collapses to Approved, Rejected or Expired. Approval itself still happens on your phone.

## 0.9.189 — 2026-11-22

- Manager window: the sidebar now reads like a control room. It is titled "Agents", session rows show the agent and task, the context as used / max with a percent, a Bypass chip for sessions without restrictions, and an orange unread count. Under Pinned there are counters of working, waiting and failed sessions, and a "Needs you" list that jumps to a session waiting for you or failed.

## 0.9.188 — 2026-11-22

- Manager window: a "Connect follower machines" button adds the machines this computer reaches over `tmgr link` to the manager chat in one click. Each follower then shows up with its sub-manager and sessions on the desktop and the phone. Needs `tmgr` CLI 1.0.162 or later on this computer and on each follower.
- Manager window: a follower whose link scope does not allow chat enrolment is named, with the `tmgr link scope` command to run on it.

## 0.9.187 — 2026-11-22

- Manager window: while an agent works, a live line under the chat shows the tool it is using now, and each finished reply has a "Tools used" list. This stays on this computer: nothing goes to the relay or the server, and it only works while transcript reading is allowed for the chat. Needs runner 1.0.164 or newer.

## 0.9.186 — 2026-11-22

- Manager window: a local chat header has a menu with Stop, Force stop and Delete. Stop interrupts the agent and waits for it to exit, Force stop kills it, and Delete removes an exited session from the runner. Both ask for confirmation, and neither is offered for the Manager session or for chats on other computers.

## 0.9.185 — 2026-11-22

- Manager window: a session's header shows which agent and model it runs, for example "Claude Code · opus". It appears once the session has reported a model, and needs runner 1.0.163 or newer.

## 0.9.184 — 2026-11-22

- Manager window: this computer's runner is paired with the manager chat automatically on first open (a notice says so, and you can revoke it in Devices). Needs `tmgr` CLI 1.0.160 or later.
- Manager window: the chat list groups rooms by machine: the main machine's manager and sessions first, then each follower machine with its sub-manager and sessions.
- Manager window: a banner names the devices that block new runner joins when the gate is closed.

## 0.9.183 — 2026-11-22

- Manager window: Exo 2 bold and extra-bold and JetBrains Mono now ship with the app. Tables, quotes and code blocks in messages are styled in light and dark, and new messages flash briefly (off with reduced motion).

## 0.9.182 — 2026-11-22

- Manager window: a Speak button under agent replies reads the message aloud with the system voice (Russian or English), press again to stop. Code blocks are skipped, text never leaves the device.
- Manager window: the model switcher lists the models your installed Codex, agy and opencode report, instead of a fixed list.

## 0.9.181 — 2026-11-22

- Manager window: a message sent while the agent is busy now waits in a queue and shows "Queued" with a Cancel button, instead of the "busy" error. It is typed when the agent is back at its prompt.
- Manager window: when a message cannot be delivered, the chat says the real reason.

## 0.9.180 — 2026-11-22

- Manager window: a chat opens at its last message and stays at the bottom while new messages arrive.
- Manager window: when you have scrolled up, a floating "↓" button shows how many new messages arrived and jumps to the bottom.
- Manager window: older messages load as you scroll to the top without jumping the view.

## 0.9.179 — 2026-11-22

- Manager window: every code block and quote in agent messages has a Copy button that copies only that block's text.

## 0.9.178 — 2026-11-22

- Manager window: the model switcher now offers Fable and shows versions (Fable 5.2, Opus 5.5, Sonnet 5.5, Haiku 5.5).
- Manager window: the Codex model list is updated to the current models.

## 0.9.177 — 2026-11-22

- Manager window: the window can be moved by dragging the top bars (the chat header, the sessions header and the panel tabs).
- Manager window: drag the inner edge of the left and right panels to resize them; the widths are remembered, a double click on the edge resets the width, and the chat keeps at least 400 px.
- Manager window: the session list can be sorted by the latest message ("Recent"); the choice is remembered and the list does not jump while the pointer is over it.
- Manager window: replies the manager writes in its terminal now show in the pinned Manager chat, and the manager has no second room in the list (needs tmgr 1.0.157).

## 0.9.176 — 2026-11-22

- Manager window: an unrestricted manager (started with `tmgr manager start --unrestricted`: no sandbox, bypass mode) shows an "Unrestricted" badge in the chat header (needs tmgr 1.0.155).

## 0.9.174 — 2026-11-21

- Manager window: a spawn card from the manager shows what it wants to start and its state: waiting for approval on your phone, approved, started (with the session id), or closed with the reason. Approval happens on the phone only; the desktop has no approve button. Cards show only in rooms of this machine.
- Manager window: a session chat now shows what you typed into the session, labelled "You" and drawn like your own messages, next to what the agent said (needs tmgr 1.0.150 or later).

## 0.9.173 — 2026-11-21

- Manager window: Chat devices now has "Add device" (shows a join code as a QR and text that works once and expires in 10 minutes, so a phone can scan it and you approve it here) and "Enter code from phone" (paste the code the phone shows).
- Manager window: a phone's join request and its approval now show up right away instead of only after another action.
- Manager window: a device that is waiting for approval is shown as Pending and can try a different code. It refuses its own code, and closing the dialog burns an unused code.

## 0.9.172 — 2026-11-21

- Manager window: clicking a session in the list now opens it (before, only the Manager chat could be selected).
- Manager window: the list of sessions refreshes by itself every few seconds and when the window gets focus, so new sessions show up.
- Manager window: empty session chats and an empty session list now explain what you are looking at.

## 0.9.171 — 2026-11-21

- Tray popover: the Today block shows up to 5 entries with a "Go to routines" button. AI usage now lists Claude and Codex with their 5-hour and weekly windows, plan and reset times, and the popover is taller (it scrolls on small screens).
- Tray popover: "Switch to" and Stop keep the popover open so you see the timer change, and TMGR no longer jumps to the front when the popover closes. The popover's odd outer edge is gone (no system shadow or border around the window).
- Tray: the menu bar icon is now the TMGR logo.
- Toasts: every toast has a close button and disappears after 10 seconds with a visible countdown that pauses while the pointer is over it. Expired decisions stay in the tray popover. The idle-timer prompt stays until you answer it.

## 0.9.170 — 2026-11-21

- Tray: the popover now opens on the screen where you clicked the icon (it used to jump to the main screen on multi-monitor Macs), and it is wider (400 px).

## 0.9.169 — 2026-11-21

- Tray: clicking the menu bar (macOS) or tray (Windows) icon now opens a TMGR popover instead of the native menu: quick add, running timers with Stop, open Decisions you can answer in place, Switch to, Today, machines and sessions, Do Not Disturb, AI usage limits, plugin sections and Quit. Linux keeps the native menu.
- Notifications: decisions, a running timer left idle, finished agents and AI limits at 95% or more appear as TMGR's own toasts in the top-right corner (max 2 shown, "+N more"). They follow TMGR Do Not Disturb (decisions used to ignore it) and skip fullscreen apps. Missed ones stay in the tray popover. Linux keeps system notifications.

## 0.9.168 — 2026-11-21

- Manager chat: a runner (CLI 1.0.144, `tmgr chat join`) can join your chat. The join code this desktop shows now carries its device kind (v2), and a runner is admitted only after every desktop and phone in the chat has updated. A runner never vouches for other devices and cannot author owner messages.
- Chat trust: devices vouch for each other with signed introductions that name the device kind. When trusted devices disagree on a kind and one says runner, the device is treated as a runner; a desktop versus phone disagreement keeps the known kind and raises an alert. Removing a device only ever removes trust, it never adds any.
- Devices panel: a device whose kind is unknown stays trusted but cannot vouch or send owner messages until you confirm its kind (desktop or phone) here. Kind conflicts and unstable trust show as alerts.
- Update all your devices (desktop and mobile apps): devices on older app versions do not see newly added devices until they update. Needs the phone app update 1.21.0 (OTA 18).

## 0.9.167 — 2026-11-21

- Manager: new Manager window (tray menu or Cmd/Ctrl+Shift+M). A pinned Manager room and a chat per session with context size, markdown, attachments, reply and quote, a `/` command menu, on-device search and Decisions cards inline. Chats sync end-to-end encrypted through the relay between this desktop and your phone; adding or removing a device needs confirmation on an already trusted device. Needs backend 0.0.315 and CLI 1.0.141.
- Correction: 0.9.166 needs CLI 1.0.141, not 1.0.140.

## 0.9.166 — 2026-11-21

- Decisions: an agent can ask before it posts a comment, creates a task, opens a pull request or pushes a tag (`tmgr propose`, agent tool `propose_action`). The window shows exactly what will happen; you can edit the text, approve or reject with a reason. Only the approved content runs, from this desktop, and the agent gets the link or the reason back. Needs CLI 1.0.140. Phone approval of these cards comes later.

## 0.9.165 — 2026-11-21

- Plugins: cloud plugins now receive task events (`task.created`, `task.updated`, `task.deleted`) from changes made on other clients. A plugin never receives the events of its own writes, including writes it made on a colleague's client.

## 0.9.164 — 2026-11-21

- Decisions: `tmgr decisions answers` and the agent tool `find_answers` now return every chosen option with its label and note (`choices`), next to the first pick in `choice`. Needs CLI 1.0.139 to read them.

## 0.9.163 — 2026-11-21

- Decisions: answers from the phone can pick several options and add a note to each. The window shows every chosen option with its note.
- Decisions: cards can show code and a diff.
- Attach: the new session form can start a session or a template on a linked machine.

## 0.9.162 — 2026-11-21

- Cursor: a task can launch Cursor agents in several repositories, and the task shows each agent's status.
- Invitations: a guest can open an invite link and returns to it after sign-up. The pending invite is kept on transient errors.
- Fixes: routine quick-create sends the schedule correctly, deleting a category no longer fails on the empty response, the member activity page loads again, and the recent tasks list shows the time from the last update.

## 0.9.161 — 2026-11-17

- Plugins: while developer mode is on, the log lines of a folder plugin (its `tmgr.log` calls, thrown errors and refused calls) are also written to the app log as `[plugin] <id> [<level>] <message>`, so `tmgr-plugin dev` shows them in the terminal.

## 0.9.160 — 2026-11-16

- Switching an agent in the desktop now checks the target agent's login first. If Claude Code or Codex is not logged in for the runner, the switch is refused with the same message as `tmgr runner switch-agent`, before the confirmation and before the old session is stopped. With an older runner that cannot check, the switch behaves as before.

## 0.9.159 — 2026-11-16

- Decisions: a new Clear all button above the queue dismisses every open card at once, after a confirmation. Agents waiting on them get "dismissed", and cards you already answered are not touched.
- Decisions: when an agent replies in a card's chat it can update the card itself in the same call (question, context, options, recommended option, facts, checks, links). The card shows "updated" and a line in the chat says what changed. If the option you had selected no longer exists, the selection is cleared and you are told. Cards you already answered or dismissed are never changed.
- Decisions: a card with a huge diff (15,000 lines and more) no longer freezes the app. The diff pane draws only the lines on screen, and long code blocks in a card's text are collapsed behind a Show all button.

## 0.9.158 — 2026-11-16

- Agent runs: the sessions panel shows when Claude Code or Codex has hit its usage limit and has a Switch agent button. It stops the session and continues the same task in the other agent, in the same folder, with a short note of what was done. The new agent starts in the default permission mode and asks for approvals.
- Agent runs: a new opt-in setting switches automatically when an agent hits its limit. It is off by default, works only while the app is open, and switches a task at most twice.

## 0.9.157 — 2026-11-14

- Plugins: the Safe mode switch now also blocks agents from connecting to this computer, and keeps blocking after a restart. Starting the app with --safe-mode still does the same.
- Screenshot to task (the shortcut and the Capture screenshot button in quick add) is offered on macOS only. On Windows and Linux you can still choose an image.
- Capturing selected text no longer wipes an image or files from your clipboard. If the clipboard holds one, TMGR leaves it alone and tells you.
- AI usage: the note now says what is kept: 90 days of sessions and hourly detail, and daily totals for up to 730 days.
- Web: a shared plugin that cannot run in the web app now tells you why, and says so when remote pictures are the only reason.

## 0.9.156 — 2026-11-14

- The phone pairing code is now a link: point the iPhone Camera at it and tap the banner to open TMGR on the pairing confirmation. Scanning inside the TMGR app still works. Update the TMGR iPhone app first: older app versions do not read the new code.

## 0.9.155 — 2026-11-14

- Text you send from the iPhone app to a stopped Claude Code or Codex session is now typed with the prefix "Owner via phone: ", so it can never start a shell (`!`) or slash (`/`) command. Invisible and control characters, line breaks and trailing backslashes are removed first.
- A phone answer or message goes only to the agent session it was written for. If that session changed in the meantime, nothing is typed: the desktop shows "Not delivered" and the phone asks you to review the updated card.
- Unpairing or re-pairing the phone while an answer is arriving now reliably rejects that answer.

## 0.9.154 — 2026-11-14

- The sidebar Pages section now works like Notion: your pinned pages, then the 5 most recent, then a tree of all your pages. Open a branch with its arrow, the page you are on is highlighted and its parents open automatically, and a branch you open here stays open on All pages (and the other way round). Create sub-pages, rename, pin, archive, drag to reorder and drop Markdown files right in the tree. Large workspaces stay fast: the tree scrolls inside the sidebar and loads 100 top-level pages at a time.

## 0.9.153 — 2026-11-14

- Local workspaces get an AI assistant that uses your own OpenAI-compatible server (Ollama, LM Studio, vLLM, llama.cpp) set in Settings → Personas. Turn on the AI assistant module for the workspace. It can read and change tasks, comments, statuses, pages and timers; every change waits for you to confirm it. Your workspace data goes only to your server, and the panel warns you when that server is not on this computer or your local network.
- When your AI server can't be reached, the error now names the server address and asks you to check that it is running.

## 0.9.152 — 2026-11-14

- Fixed: All pages no longer shows Loading forever in a local workspace. If the page list cannot be loaded it now shows an error with Retry.

## 0.9.151 — 2026-11-14

- Local workspaces now keep a history of task status changes, made from the app, `tmgr` or MCP tools. The day summary uses it to say which tasks moved from one status to another today, and lists tasks that only changed status. Existing workspaces are upgraded on open without losing data; update `tmgr` to 1.0.119 as well.

## 0.9.150 — 2026-11-13

- Docs: the sidebar keeps its place when you move between pages, and on a direct link it scrolls to the page you are on.

## 0.9.149 — 2026-11-12

- Docs: new guides for the task list, categories, routines, search and shortcuts, the dashboard, the AI assistant, agent work, modules, integrations and your account; a new Desktop app section (quick add and shortcuts, local workspaces and backups, plugins); an MCP server reference; and CLI guides for the queue, AI usage and more commands. Several existing pages were corrected.

## 0.9.148 — 2026-11-10

- Activity hints: TMGR now checks for new time suggestions every 5 minutes and shows a notice with a Review button, so you no longer need to keep Settings open.
- Activity hints: a suggestion whose task key belongs to another workspace is no longer filed into the open one; it asks you to switch workspace first.
- Activity hints: the list of counted apps comes from the app itself and shows only apps for your system. The texts are translated into all supported languages.

## 0.9.147 — 2026-11-10

- Repeating routines in local workspaces: when you edit or delete one, choose Only this event, This and following events, or All events. Past occurrences keep their old title and time, one occurrence can get its own date, time, duration, title or description, and routines have comments shared by all occurrences. Moving the workspace to the cloud carries this history and the comments along. The local database moves to schema 14; `tmgr` 1.0.117 reads it.

## 0.9.146 — 2026-11-10

- Ask persona now stops after 120 seconds without data from the model (was 300).
- Code blocks in the editor highlight from a bundled copy of highlight.js; the app no longer allows scripts from telegram.org or cdn.jsdelivr.net.

## 0.9.145 — 2026-11-10

- Decisions answers and your messages on a card reach a running OpenCode session at once, like they do for Claude Code. Opt in with `TMGR_OPENCODE_URL` and the matching `tmgr` 1.0.116; the card shows "Sent", then "Delivered" once the agent reads it. Nothing changes without the opt-in.

## 0.9.144 — 2026-11-10

- Time hints from activity (macOS and Windows, off by default): Settings > Desktop can suggest time entries for hours you worked in an IDE or terminal without a timer. Only the task key, the minute and the seconds are kept on your device; window titles, paths, branch and app names are never stored. Nothing is sent until you press Add. Needs git auto-tracking with a watched folder on a TM-N branch and the session time module in the workspace. Requires the matching server update.

## 0.9.143 — 2026-11-10

- Day summary: an optional daily reminder (off by default, Local AI settings) at the time you pick; if the app was closed then, it offers yesterday's summary next time.
- Day summary now lists status moves of cloud tasks ("moved from X to Y") and warns when a busy workspace was read only partly.
- Routines show comment counts and take comments in the routine form; the assistant chat list has Load more.

## 0.9.142 — 2026-11-09

- Routines: Archive done archives completed one-off routines, the Archived chip shows the real count, the + button sits above the status bar, and clicking a day in Week or Month opens it in Day.
- Sign-out and account switches no longer leak the previous account's user or settings into the new session.

## 0.9.141 — 2026-11-09

- Security: the zip library is updated to 9.5 (fixes GHSA-m665-v7pm-7grj, GHSA-q7v9-x93c-xqv3, GHSA-8hxf-qr8p-62x4). The updater no longer carries its own zip extractor, and the Move to cloud archive check rejects symlink entries.

## 0.9.140 — 2026-11-09

- Updates: when an update is already downloaded and a newer one comes out, the app now downloads the newer one too, and "Update to vX" re-checks before installing — you no longer have to update twice.

## 0.9.139 — 2026-11-09

- Decisions: text you type in a card's chat, own-answer field or note is kept per card — it survives switching cards, closing the window and restarting the app. It is cleared only after a successful send, and dropped once the card is answered or gone.

## 0.9.138 — 2026-11-09

- Decisions: when you answer or write on a card created by `tmgr ask`, the desktop now types a prompt into the agent's runner session (as soon as it is idle) so the agent reads the card and replies in it.
- Decisions: a message waiting for a busy session now says "Queued: it will be typed into the agent's session when it is idle" instead of "No agent is listening".

## 0.9.137 — 2026-11-09

- Docs: the web app tutorials and guides now come before the command line sections in the docs sidebar.

## 0.9.136 — 2026-11-09

- Docs: four web-app video lessons with transcripts (first task, workspace modules, personas and skills, routines), new guides for the web app (tasks, statuses and the board, pages and the map, team, notifications and agent alerts, skills library) and CLI guides (runner, agent sessions, autopilot, troubleshooting).

## 0.9.135 — 2026-11-09

- Decisions: an answer saved to a task as a comment is no longer posted twice when the app could not record the first post and the task's comment list was slow to show it.

## 0.9.134 — 2026-11-08

- The tray menu, the File and View items TMGR adds to the app menu, and the titles of the Decisions, Paired phones, Quick add and Agent terminal windows now follow the language chosen in the main window (English, Russian, Spanish, Chinese, Portuguese, German, French, Japanese, Korean, Polish). The macOS system menus (Edit, Window, Help) keep the system language.

## 0.9.133 — 2026-11-08

- The Decisions window shows whether an agent is waiting for an answer on the selected card: "Agent is listening" or "Agent offline - reply will be saved to the task".
- From the TMGR iPhone app you can now send a message to the agent on a Decisions card without answering it; the card stays open. The agent gets the message the next time it checks the card. If no agent picks it up within 30 minutes, or the card closes first, the message is posted to the linked TMGR task as a comment.
- The phone now sees whether the agent is listening and whether each message was read by the agent, saved to the task or delivered later. Needs the TMGR iPhone app 1.21.0 with its latest update; older phone versions keep working as before.

## 0.9.132 — 2026-11-08

- The TMGR iPhone app can now show how many decisions are waiting: this app tells the phone the number of open cards along with each update, so the iPhone shows it on its Decisions tab and app icon. After this app restarts, the phone gets one "New decision waiting" notification if any cards are still open. Needs the TMGR iPhone app 1.20.1 with its latest update.

## 0.9.131 — 2026-11-08

- When you answer a Decisions card that links to a TMGR task, the answer is now also posted to that task as a comment (the question, your choice or text, and the card id), once per answer and retried if you were offline. The comment is written only when the task is in the workspace named in the card link; otherwise it is skipped and the answer stays in the Decisions inbox. Only answers from the last 7 days are posted after the update.
- A card whose answer no agent has picked up for 30 minutes now shows "Not picked up by any agent".

## 0.9.130 — 2026-11-08

- Phone pairing no longer stalls on "waiting" after the phone scans the QR code. The pairing steps are now also written to TMGR.log (no codes, keys or message contents).

## 0.9.129 — 2026-11-08

- You can answer Decisions cards from the TMGR iPhone app (coming in its next update). In Settings → Agent alerts → Phones, choose Pair an iPhone, scan the QR code with the iPhone app and type the 6-digit code it shows. The phone sees your open cards and can pick an option, defer, dismiss or send a short text reply, with Face ID. Everything between the phone and this computer is end-to-end encrypted and signed: the TMGR server only relays sealed messages and cannot read cards, change answers or send commands. Answers older than 24 hours, or for a card that changed after the phone saw it, are refused. You can see and revoke paired phones at any time. Needs the TMGR iPhone app with phone pairing.

## 0.9.128 — 2026-11-08

- Settings → About now has a "Command line (tmgr)" link that opens tmgr.dev/cli in your browser. The page explains what the tmgr command is for, with an example for each use and the install command.

## 0.9.126 — 2026-11-08

- When you answer a Decisions card or write in its chat, the agent that asked gets it right away, even if it is idle. A Claude Code session wakes up and picks up your answer. A session in the tmgr runner gets it typed in, but only at its prompt: while the agent is busy or a dialog is open, the message waits and is sent once the prompt is back. The card shows whether the answer was sent, delivered, is waiting for the agent's prompt, or could not be delivered because the session closed. You can now also answer an agent's "stopped" card when its session can receive it. Needs tmgr 1.0.109 for the agent side.

## 0.9.125 — 2026-11-08

- The Decisions inbox no longer lets an agent re-ask a question you already answered. When a new card on the same task has the same question as one you answered, dismissed, or still have open, the agent gets the earlier card back instead of a duplicate. Agents can also search your past answers by task, key or text with the new `find_answers` tool (the `tmgr decisions answers` command does the same). Needs tmgr 1.0.107 for the agent side.

## 0.9.124 — 2026-11-08

- Ask persona now caps the model reply at a token limit (default 4096) and stops a stalled or runaway request: after 300 seconds without data, or 15 minutes in total, it ends with a clear message.
- An answer longer than the platform limit (default 20000 characters), or one the model cut off at its length limit, is no longer posted automatically: you choose Publish anyway or Discard. Both limits are set in the platform admin panel.

## 0.9.123 — 2026-11-08

- Skills library: importing a skill from a local agent now also brings its companion files (scripts, references, templates) along with SKILL.md. Nothing is ever run. Files with secrets, files above the size limits and unsafe paths are skipped, and the result says how many files were not imported. Local skills keep their files, the MCP tool `get_persona_skill_file` returns one file, and Move to cloud uploads them too; a skill too big to upload is listed as "too large to move to cloud".

## 0.9.122 — 2026-11-08

- Local AI: Settings > Personas now has a Local AI section on the desktop. Press Detect to find Ollama or LM Studio on this computer, load the model list and test the connection. A server on your local network is used only after you confirm it for that address.
- Day summary: a new Day summary button above the task list writes a short summary of today from your local and cloud workspaces using your own local model. Without a model it shows a plain list instead. Nothing is sent anywhere else, and the summary is saved as a page only if you choose Save as page.

## 0.9.120 — 2026-11-07

- Git auto-tracking: TMGR can watch the git repositories you choose in Settings > Desktop. When a branch like `feat/TM-157-title` is checked out, it offers to start or switch your timer to that task. Choose Ask (default), Auto or Off. Only the branch name is read, and only tasks of the open workspace are matched.

## 0.9.119 — 2026-11-07

- AI provider keys are now tied to the account and the server they were entered for. Keys saved by earlier versions must be entered again once in Settings > Personas.
- Settings > Profile shows which account your local data is linked to and lets you unlink it, after a confirmation.
- Linking local data to an account is now checked with the server first.

## 0.9.118 — 2026-11-07

- Skills library: Import from local agents now also finds skills in Cursor (`~/.cursor/skills`), Gemini CLI (`~/.gemini/skills`) and opencode (`~/.config/opencode/skills`), and in the matching `.cursor`, `.gemini` and `.opencode` folders of a chosen project folder. A skill folder shared with another tool through a symlink is listed once.

## 0.9.117 — 2026-11-06

- Decisions: above 256 open connections the inbox now answers "busy" instead of closing new connections silently, so `tmgr mcp` keeps backing off quietly instead of treating the app as not running.
- Decisions: one wait can now cover a set of cards (`get_answer` with `card_ids` in `tmgr mcp` 1.0.104), so an agent watching several cards holds one connection instead of one per card.

## 0.9.116 — 2026-11-06

- New macOS widget: add "TMGR" from the widget gallery (right-click the desktop or open Notification Center, then Edit Widgets) to see the running timer with a live elapsed time, or "No timer running". It is read-only for now. The widget reads one small file with the running task titles and has no network access.

## 0.9.115 — 2026-11-06

- Decisions: the answer box grows with what you type (up to a limit, then it scrolls), and the card column is wider, with the description allowed to grow to half the window height instead of a small 240 px box.
- Plugins in shared workspaces: a response that carries a task or project category from another workspace is now rejected instead of being passed to the plugin.

## 0.9.114 — 2026-11-06

- Decisions is now "Decisions · Doom Solving": it is doom scrolling, only you solve things. The window gets a small "doom solving" subtitle, a fun empty-queue message, a card that flies out when you answer it, and a handful of quiet easter eggs (streaks, speedrun, night owl, inbox zero and a few more). Everything is local, never blocks the keyboard, and turns into text only with reduced motion.

## 0.9.113 — 2026-11-06

- Decisions: new "Search queue" box above the queue. It filters cards as you type by title, description and task key; Esc clears it, and "No matches" shows when nothing fits. Hotkeys stay off while you type, and the selection moves to the first match when the current card is filtered out.

## 0.9.112 — 2026-11-06

- Shift+Enter now adds a new line in every chat box: the AI assistant, the Decisions chat, the task chat and the agent follow-up box. Enter still sends, and the Enter that confirms an input-method composition no longer sends by mistake. The boxes grow with the text and scroll past a maximum height.
- 0.9.111 was tagged without release notes and never published.

## 0.9.110 — 2026-11-06

- New "Connect your agent" screen for local workspaces (Settings → Personas → Local agent access → Connect your agent). It finds Claude Code and Codex on your Mac and shows the exact commands before running them. Install adds the TMGR server to the agent with its own CLI, turns on local agent access and the Personas and Agent work modules. Remove takes it out again.
- Your token stays in the macOS Keychain and is never part of the command. Cursor gets a ready config to copy.
- Install is unavailable when TMGR runs from its download location instead of Applications, and in plugin safe mode.
- The "Connect a local agent" tour now opens this screen and is offered without enabling modules first.
- The Claude Code command in the agent connect dialog now uses `--scope user`, so it works from any folder.

## 0.9.109 — 2026-11-06

- New first launch: on a fresh install TMGR skips the Welcome screen and opens a demo workspace where a simulated agent works for about 20 seconds. Then it is your turn: move a card, start a timer or add a task, and press "Create my workspace" to get your own workspace with starter tasks. Sign in is one click away in the demo banner.
- The Getting started checklist now shows in local mode for fresh installs (never in the demo itself).
- Existing users and signed-out accounts still see the Welcome screen and are not moved into the demo.
- Demo fixes: quitting during the simulated run resets the card instead of leaving it half-moved, time you track on the demo card is no longer wiped on relaunch, and with reduced motion the demo shows the finished board immediately.

## 0.9.108 — 2026-11-06

- Move to cloud now carries your skills library: skills on this device that are attached to the moved workspace's personas go into your account's shared skills library and are attached to the cloud personas. A skill already in your library with the same content is reused; a different skill with the same name is added as `name-2`.
- After the move, one line reports what happened: added, already in your library, renamed. If copying skills fails, "Retry skills" tries again without repeating the move.
- Remove local copy waits until the skills are copied.

## 0.9.107 — 2026-11-06

- The demo plays itself: a simulated agent moves a card across the board, runs a timer and fills in an agent run in about 20 seconds. Esc skips to the end, Replay plays it again, and with reduced motion enabled it shows the finished board without playing. Nothing real runs and nothing counts toward your own progress.
- Help hub: "Watch an agent work" starts the demo from the Getting started page.
- Fixed: Watch the demo opened the demo workspace under the wrong address, so the sidebar and columns still showed your other workspace while the demo data was loaded. It now switches to the demo properly.
- Deleting the demo while it plays stops the simulated agent first.

## 0.9.106 — 2026-11-06

- Demo workspace: Help menu -> Watch the demo creates a separate workspace with a ready board and a sample agent run. It is marked DEMO, stays on this Mac, and can be deleted from its banner (it goes to the Trash).
- The demo never mixes with your data: it is excluded from Move to cloud, agent runs, agent tokens, routines and backups, and is never picked as your first workspace.
- Existing local users get a one-time offer to watch the demo; declining is remembered.

## 0.9.105 — 2026-11-06

- Skills library for local workspaces: local personas can use skills stored on this device. Create, edit and attach skills in Settings > Personas, and the local MCP `get_persona` and `get_persona_skill` return them with the same shape as the cloud.
- Import skills from local agents into the device library, see "Update available" when a source file changed, and export or import the library as a file to move it between machines.

## 0.9.104 — 2026-11-06

- Signing out now deletes that account's AI model key from the Keychain and its cached persona prompts, so the next account on this Mac starts clean. The key of the local profile (no account) is never touched.
- If that cleanup fails, the reason is written to the app log instead of being silently ignored.

## 0.9.103 — 2026-11-06

- Linux: the desktop app is now built for ARM64 (aarch64) as well: deb, rpm and AppImage, with in-app updates.
- Linux: Snap packages are built for amd64 and arm64; store publishing follows once the store listing is set up.
- Nix: the package supports aarch64-linux.

## 0.9.102 — 2026-11-05

- Decisions: long facts, questions and chips wrap inside the card instead of overflowing it.
- Decisions: a comment on an added line stays on that line instead of appearing under the deleted line with the same number.
- Decisions: Enter on a focused link or button follows it and never answers the card.
- Decisions: card links with schemes other than http and https are shown as plain text or dropped.
- Decisions: cards sent together keep their order; a closed client stops listening within seconds; tag chips show the tag name.

## 0.9.101 — 2026-11-05

- Decisions: agent replies in the card chat and in diff line comments now show as formatted text: headings, lists, code, tables and links. Your own messages stay exactly as you typed them.
- Decisions: the Changes view shows the total lines added and removed across the whole card in its header, marked partial when a file could not be counted.

## 0.9.100 — 2026-11-05

- Live updates: workspace activity, task changes and page edits now arrive through your own account channel. Nothing changes on screen.

## 0.9.99 — 2026-11-05

- Decisions: a card can show several repositories and ready patches, grouped in the diff view.
- Decisions: PRs, commits, tags, the task and other links sit next to the card and open in the browser.
- Decisions: a resent question updates the open card in place and keeps its thread.
- Decisions: close a card from the list with the cross, without opening it. A waiting sender sees it as dismissed.
- Decisions: an agent's plain reply to a line comment now lands in that line's thread.
- Decisions: the waiting note now says what is true: no agent listening, session ended, or the agent has the message and has not replied yet.

## 0.9.98 — 2026-11-04

- Decisions: a diff that times out now says macOS may be waiting for access to the disk, and to press Refresh after allowing it. Cards whose session ended no longer show "Agent is waiting", and answering one says it was saved but the session has ended. The window now shows "All clear" after the last pending card; finished cards stay in the queue.

## 0.9.97 — 2026-11-04

- New Decisions window (macOS and Linux). Questions, reviews, release gates and manual checks from your agent sessions pile up in one queue, and each answer goes back to the session that asked. Open it with CmdOrCtrl+Shift+D or from the tray item "Decisions (N)". Agents reach it through the `ask_owner` MCP tool, `tmgr ask` or the Claude Code hooks from `tmgr hook install decisions`, which need tmgr CLI 1.0.78 or later.

## 0.9.96 — 2026-11-04

- Skills library: new "Import from local agents" button. It scans your Claude Code, Claude Code plugins, Codex and shared agent skill folders (and any project folder you pick), shows them by source and package with a preview, and imports the ones you tick. Importing again updates the same library skill instead of duplicating it. Nothing is executed, supporting files and anything that looks like a secret are never sent, and skills over 16 KiB are listed but not imported.

## 0.9.95 — 2026-11-04

- Moving from local mode to a cloud account: if you switch accounts or sign out while your local data and AI provider key are being moved, the move now waits and continues on the next sign-in or app start. Before, it could stop for good or show the result to the wrong account.
- If this device can't be linked to your account, the warning now says so and offers Skip. Your data stays on this device, and the key keeps working in local mode.

## 0.9.94 — 2026-11-04

- Runner: the agent sessions panel shows a team run together, lead first, then its workers labelled w1, w2 and so on. Team runs are started with `tmgr queue add <task> --team N`, from tmgr CLI 1.0.66.

## 0.9.93 — 2026-11-04

- Plugins (API 1.13): plugins can open Telegram chat links (tg://) when they have the links permission and declare it, and show pictures: built-in ones, or ones from sites the plugin lists, after you allow the new "images:remote" permission.
- Plugins: a manifest for an older plugin API that already uses the new `images` field or link schemes is now refused at install.

## 0.9.92 — 2026-11-04

- Plugins (API 1.12): plugins can show bar and line charts with axis labels and a tooltip on hover or with the arrow keys.

## 0.9.91 — 2026-11-04

- Plugins (API 1.11): plugins can show a multi-line text area, sent with a button or Cmd+Enter, and a date picker.

## 0.9.90 — 2026-11-03

- Plugins: selecting text in a plugin table row or card no longer runs its action, and the text inside plugin buttons, tabs and cards is not selected when you click them.

## 0.9.89 — 2026-11-03

- Plugins: text on plugin pages and in plugin sections of a task can be selected and copied again.

## 0.9.88 — 2026-11-03

- Plugins: input fields, dropdowns and checkboxes drawn by a plugin now show "Plugin: <name>" under them, so you can tell them from TMGR's own fields. They are also kept out of browser and password manager autofill.
- Ask persona fixes (TM-801, TM-794).
- Asking a persona: closing or reloading a separate task window now stops a running question. Before, it kept running in the background and using AI tokens.
- Correction to 0.9.83: "closing the task window stops the question" held only for the task window inside the app, not for a separate task window or a reload.

## 0.9.87 — 2026-11-03

- Plugins (API 1.10): event timelines, chat-style message feeds, sparkline charts, empty-state placeholders and loading skeletons.
- Plugins: tables can align and size columns, sort by a column, color rows, run an action when a row is clicked and expand a row to show details.

## 0.9.86 — 2026-11-03

- Plugins (API 1.9): plugins can show a text or search field, a dropdown and a checkbox. A plugin receives only the value you enter into its own control, and only when you change it.

## 0.9.85 — 2026-11-03

- Plugins (API 1.8): collapsible sections (with a title, or showing the first few items and an "N more" toggle), tabs and a segmented switch.
- Plugins: buttons can be danger, success or outline, show an icon or only an icon, be disabled or show a loading spinner, and have a tooltip; buttons can be grouped.
- Plugins: badges can show an icon and a tooltip, and a standalone icon element with a fixed icon set.

## 0.9.84 — 2026-11-03

- Plugins (API 1.7): plugin pages and task sections can show formatted documents — headings, lists, task lists, tables, quotes and code blocks.
- Plugins: text can mix bold, italic, inline code and strikethrough, keeps its line breaks, and can be up to 20 000 characters long.
- Plugins: a code block with wrapping and a copy button.

## 0.9.83 — 2026-11-02

- Asking a persona: an answer that stops at the tool call limit, an empty answer, or one the server cut off now shows a message instead of ending silently, and the run is no longer recorded as a success.
- Asking a persona: cancelling is recorded as cancelled, and closing the task window stops the question.
- Asking a persona: errors from the AI server (including its own message) are shown, and non-streaming replies work.
- Local-only mode: the default local persona is created when you open a task, so Ask persona no longer waits for a visit to Settings.
- AI provider settings: base URLs with a query string, a fragment, spaces or a full chat-completions path work.

## 0.9.82 — 2026-11-02

- AI provider settings: when your account has not reached the desktop app yet, the message now says so and what to do, instead of blaming another account. The base URL and model can still be saved in that state; the API key is left alone.
- AI provider settings: the panel now picks up your account as soon as it is available and shows whether a key is saved, without reopening the page.
- A failed attempt to share your account with the desktop app is retried before AI settings and chat are used.

## 0.9.81 — 2026-11-02

- Asking a persona: the answer now appears as it is written, in a small scrolling area under Asking…. The finished answer is still posted as a comment.
- Asking a persona: Cancel now works at any point, including between the persona's steps, and shows no error.
- AI provider: a base URL that already ends in `/v1`, as LM Studio and vLLM document, now works. Before, it failed with a 404.
- AI provider: tool calls are no longer lost when a server sends several in one piece, or sends them together with text.
- Personas can now use the routes that edit their own comment and a page section, within the permissions you gave them.

## 0.9.80 — 2026-11-02

- AI provider settings: Settings now shows a message next to the save button when saving your provider settings or removing your key fails, instead of failing silently.
- AI provider settings: settings can be saved only for the account you are using now. If you save right after signing in and see a message about another account, try again in a moment.

## 0.9.79 — 2026-11-02

- AI provider key: a saved key now works only with the server recorded for it, tracked separately for each account on this computer. If it doesn't match, asking a persona shows a message that names the server and asks you to enter the key again in Settings. The key is not deleted. You will see this if your key was saved for a different server than the one now set, was saved with an invalid server URL, or an earlier version lost the record of its server.
- Using the desktop without an account: asking a persona from the task form now uses your saved provider key and your local profile. The first time, it creates the workspace's context page. That page is stored only in the local workspace.
- Cloud agent runs: the desktop now notifies you when a workspace's permission to run cloud agents on this computer expires within 3 days. It checks at startup and every 6 hours, and notifies at most once a day per workspace, so several workspaces mean several notifications.

## 0.9.78 — 2026-11-02

- Using the desktop without an account: you can now create an account or sign in from inside the app. Your local workspaces stay, and your cloud workspace appears next to them.
- After you sign in, your local AI provider key moves to that account. If the move fails, the key stays where it was, the app shows a warning with Retry, and it tries again at the next start.
- Local comments and personas you created now show as yours when you use the first account you signed in with on this computer.

## 0.9.77 — 2026-11-02

- The desktop shares your signed-in account id and name with the tmgr CLI through a small file, so CLI actions on local workspaces are attributed to you. The file is removed when you sign out.
- Local workspaces: the desktop picks up changes made by the tmgr CLI or other processes within about a second, without reloading.

## 0.9.76 — 2026-11-02

- Plugins: a plugin now needs the `pages:write` permission to save or delete its per-page data (`pageData.set`, `pageData.delete`). Reading it (`pageData.get`, `pageData.getMany`) still needs `pages:read`. Plugin authors: add `pages:write` to your manifest if your plugin writes per-page data. A plugin with only `pages:read` that writes now gets a permission refusal. Local workspaces only.

## 0.9.75 — 2026-11-01

- Plugins: a plugin now needs the `tasks:write` permission to save or delete its task data (`taskData.set`, `taskData.delete`). Reading it (`taskData.get`, `taskData.getMany`) still needs `tasks:read`. Plugin authors: add `tasks:write` to your manifest if your plugin writes task data.

## 0.9.74 — 2026-11-01

- AI Usage: the setting for reading AI tool logs now also covers the runner on this device (tmgr CLI 1.0.55 or newer). Until you turn it on for a tool, the runner doesn't read that tool's sessions: no titles, new questions, summaries, export or cost for them. Whether a session is working or waiting still shows. Questions saved earlier stay until you use Forget scanned data.
- Forget scanned data also deletes the questions the runner saved on this device.
- Personas: a new setting chooses when you are notified about a persona's activity: all, only when it asks for you, or never.
- Plugins: plugins can now work with routines in shared workspaces.

## 0.9.73 — 2026-11-01

- Routines: in a local workspace you can select routines and move them to a cloud workspace, as routines or as tasks. The dialog says what is sent to the server, what is lost and that the local copy is removed.
- Tasks: the task form can rewrite the description with AI. You see the result first and choose whether to accept it.

## 0.9.72 — 2026-11-01

- Local access: hardened token and permission checks.

## 0.9.71 — 2026-10-27

- Workspaces: the owner can rename a workspace and pick its colour in Settings → Workspace. The workspace icon in the sidebar and the switcher uses that colour.
- Tasks: descriptions no longer break words in the middle. Deleting a task from the task view asks first and shows an error if it fails. Below 1280 px wide, comments move under the task.
- Comments: the reaction picker opens above the button and closes with Esc or a click outside without closing the task. Board cards and list rows show how many comments a task has.
- Graph: the graph section in tasks and pages starts collapsed and loads only when you open it.
- Routines: a failed save keeps your edits and shows the error. Deleting a routine asks first.
- Board and list: "Archive all" asks first and reports errors. List titles use the full row width.
- Dialogs: keyboard focus stays inside an open dialog and returns where it was. Esc in Pomodoro settings closes only them, and Pomodoro follows the theme.
- Settings: saving and smart-device token actions show a confirmation or an error. The Pages list has a Retry button after a failed load.
- Accessibility: icon-only buttons have names for screen readers, and actions that appeared only on hover now show on keyboard focus and on touch.

## 0.9.70 — 2026-10-25

- Privacy: TMGR now asks before reading your Claude Code and Codex session logs on this device. Nothing is read until you choose Allow on the AI Usage page. You can change this any time in Settings → Privacy → AI usage, turn each tool on or off, or forget the data already scanned. Background scans and Autopilot follow the same choice.
- Autopilot: a run with an API key and a cost cap does not start while the logs for its tool are off or can't be read, because its cost can't be checked.

## 0.9.69 — 2026-10-25

- AI Usage: more stats — tokens and cost by type, a limit forecast at the current pace, a 30-day chart by tool and model, usage by project, and a comparison with last week.
- Onboarding: choosing "Connect my AI agent" in a new workspace now turns on Agent work and Personas.
- Fix: opening Routines or another module page directly no longer shows "Module is off" before the data loads.

## 0.9.68 — 2026-10-24

- System requirements: the desktop app now needs macOS 13.3 or later. On older macOS versions, keep using the web app at tmgr.dev.
- Styles: the app moved to Tailwind CSS 4. Screens look the same as before; translucent highlights may differ by a barely visible shade.

## 0.9.67 — 2026-10-24

- Themes: text on accent-coloured buttons, chips and timers is readable in every theme, including yellow accents in gruvbox, cobalt2 and ayu. Translucent accent highlights now show up where they were missing.
- Dialogs: dialogs open above the sidebar instead of under it.
- Workspace members: avatar initials are readable in every theme.

## 0.9.66 — 2026-10-24

- Pages archive: each archived page shows who wrote it, the delete button is now just "Delete", and Delete and Restore are disabled with a hint when only the author or the workspace owner can use them.

## 0.9.65 — 2026-10-23

- Design: the remaining screens follow the current design in every theme: tasks, comments and attachments, Pages, the dashboard and board, onboarding and tours, files, invitations, dialogs and empty states. Old blue and navy colours are gone, and links and main buttons use your theme's accent.
- Editors: in dark themes the task description editor's toolbars, popovers and blocks are dark too, and the Pages editor's links and chips use the theme accent.
- Dialogs: dialog panels, confirmations and empty states are readable in light, dark and coloured themes.

## 0.9.64 — 2026-10-23

- Timezone: Settings → Theme has a Timezone setting. On first sign-in the app saves your device timezone, and you can change it there. Daily routines fire and days start in this timezone.
- Routines: today's highlight and the now-line follow your timezone.
- Attachments: chat attachments show previews and open in a full-window viewer with zoom, PDF and markdown.
- Quick add: choose routine, task or task with a screenshot; the last category is remembered and an unfinished draft survives reopening.
- Task form: a title that is too long continues in the description.
- Tasks list: the task count is shown next to the hours total, and tasks without tracked time show 0 minutes instead of NaN.
- Dashboard: team activity has an all-time window.

## 0.9.63 — 2026-10-22

- Search: press Cmd+K (Ctrl+K on Windows and Linux) anywhere to find tasks, pages, screens and workspaces; the sidebar Search opens the same palette.
- Pages: Trash is now Archive. Restore a page, delete it permanently, or empty the whole archive; this works in local workspaces too.
- Tasks: set a priority (Urgent, High, Medium or Low) in the task form; board cards and list rows show a badge for Urgent, High and Low.
- Board and list: filter tasks by priority and sort them Urgent → High → Medium → Low; the choice survives a reload.
- Board: the first-visit tour no longer interrupts a card you are dragging; it shows after the drop.
- Notifications: the bell badge follows what you read or delete on the Notifications page, and the panel closes when you open a notification or View all.
- Selects show which option is highlighted and which one is selected; the dashboard heatmap shows empty days in dark mode and opens on the latest weeks on narrow screens.
- Comments: the list scrolls to the bottom after you ask AI.

## 0.9.62 — 2026-10-22

- Agent chat: every message shows the time it was sent, with day separators; each assistant reply shows how long it took and how many tokens it used.
- Agent chat: Copy a message as Markdown, Reply to any message, or select a fragment and Quote it; quotes and replies attach to your next message, and clicking one in a sent message jumps to and highlights the original.

## 0.9.61 — 2026-10-21

- Daily Routines: dragging one occurrence of a recurring routine to another day now moves only that occurrence; it shows on the new day and disappears from the original one.

## 0.9.60 — 2026-10-21

- Agent chat: with Write mode on, the assistant can also update a task (status, assignees, estimate, deadline), add a checkpoint, start or stop your own timer and link tasks. Every change waits on the "Confirm changes" card.
- Agent chat: a personal routine planner. Ask about your routines or agenda, or say "plan my day"; new or changed routines, moved occurrences and pause/resume all go through the card and apply together or not at all.
- Attach: a questions pocket collects questions your agents ask in their sessions, with ?N badges and a menu.
- Notifications: the dropdown and the page use the shared buttons and theme colors.
- Daily Routines: the last routines show instantly on return visits and refresh in the background.

## 0.9.59 — 2026-10-21

- Agent chat: the assistant can now propose changes instead of only reading. With the workspace setting AI assistant > Write mode set to "Write with confirmation" (the default is "Read only"), it shows a "Confirm changes" card listing the planned changes (for example creating tasks or adding comments); nothing changes until you confirm.
- Agent chat: pin facts (from a message or typed by hand) in the chat header. Pinned facts are sent to the assistant with every message and survive history compaction.
- Board: a corner spinner replaces the refresh line that pushed columns down; Dashboard and List show their last data instantly on return visits.
- Task form: auto-growing comment field, AI step chips on one row, no empty agent-status row above the title, Esc leaves a comment draft.
- Agent status chip: an idle agent that still ticks the CPU reads Waiting, not Working.
- Attach: resize split panes by dragging the split lines.
- Updates: one Check for Updates click emits one event and joins a check that is already running.

## 0.9.58 — 2026-10-21

- Sidebar: the Pages section shows your pinned pages first, then the ten most recently edited ones as a flat list. The full page tree with drag and drop is on the All pages page.
- Pages: Unpin works for every pinned page, including pinned subpages under a collapsed parent.
- New task is back in the top bar; the separate Pinned group at the top of the sidebar is gone.
- The "…" menu on page rows shows on hover instead of on every row.
- Agent chat: compact a long chat's history with one button.
- Workspaces: owners no longer see Leave, and a failed Leave shows the server's reason.

## 0.9.57 — 2026-10-21

- Settings: their own grouped navigation, so every settings section is one click away instead of living in the user menu.
- Sidebar: a shorter user menu, plus search, quick actions and Pinned and Tools sections.
- Dashboard: a 7 / 30-day period switch, KPI cards with trends, an activity chart, top categories by tracked time and an active members table.
- Ask AI and task comments: attach files to a message or comment.
- Pages no longer shift sideways when the scrollbar appears or disappears.
- Product tours no longer cover open dialogs.

## 0.9.56 — 2026-10-21

- Voice input: a mic button in the Ask AI chat and in the task comment box. Press it to record, press stop to turn your speech into text at the cursor, then edit and send it yourself. Recording stops at 2 minutes. macOS asks for microphone access the first time.
- Ask AI: a chat list, so you can switch between and open earlier chats, and a context meter that shows how full the chat's context window is.
- Ask AI: quick scenario chips under the input start common questions in one click.
- Tasks: terminal session time entries are listed on a task.

## 0.9.55 — 2026-10-21

- "Open in TMGR Desktop": when you use the desktop app, tmgr.dev in a Mac browser shows a thin bar that opens the same page here. Links from the browser only navigate to regular pages (tasks, board, list, pages); they never open settings or forms and never run an action. The bar hides until your next sign-in.
- Runner sessions understand the mouse mode of the latest CLI (needed for clickable sessions in `tmgr attach`).

## 0.9.54 — 2026-10-20

- After you install an update, TMGR reopens in front of other apps with its window focused, also when it was started at login. This takes effect from the next update after this one.
- Category page: "Create task" moved into the header next to "+ Subcategory"; the empty row above the task list and the broken status filter and select-all button are gone.

## 0.9.53 — 2026-10-20

- Categories: the categories tree now lives in the sidebar, with a filter and "+" to create one. Each category has one page with Tasks, Subcategories and Settings tabs; the separate categories page with the list and the settings pane is gone.
- Category settings are one flat page. The save bar appears only when you change something; Cursor, GitHub and agent repositories are one row each and open in place.
- Default estimate and Timer reminder take durations like 4h, 20m or 1h 30m instead of a clock time.

## 0.9.52 — 2026-10-20

- AI usage: an Autopilot panel (desktop only) shows the local runner's autopilot live: state, Pause / Resume / Stop, task counters, active runs with Open task / Open session / Open PR, usage limits with the stop marks, cost and an event feed. Open task and the needs feedback / blocked / queued lists light up with the next CLI release.
- Includes the 0.9.51 changes below (0.9.51 was not published).

## 0.9.51 — 2026-10-20

- Confirm for agent runs (single and bulk) shows the persona instructions and the workspace rules your approval covers, in full, with hidden characters flagged. Cloud agent runs receive exactly that signed text.
- Tasks show "Needs confirmation" when the persona instructions or the workspace rules changed after you confirmed.

## 0.9.50 — 2026-10-19

- Task form: the footer shows who created the task (hidden on phone widths).
- Dashboard: clicking a day on the activity heatmap filters the activity feed to that day.
- Pages: clicking a task mention opens the task in a modal over the page instead of the full task form; closing it keeps you on the same page.
- Telegram sign-in no longer accepts a login token passed in the page link.

## 0.9.49 — 2026-10-19

- Cloud runs in several repositories: Category settings has an "Agent run repositories" list (shown when "Let my agents run my tasks" is on). "Confirm for agent runs" shows the repositories the approval covers.
- Runner settings list the repositories bound on this computer under each allowed workspace (read-only).

## 0.9.48 — 2026-10-19

- Cloud runs: Runner settings list the cloud workspaces this computer allows your agents to work in, with the expiry date and a copyable `tmgr runner allow <code>` command (allowing happens only in a terminal). Three days before an allow expires the app reminds you once a day.
- Tasks of cloud workspaces where "Let my agents run my tasks" is on show whether they are approved for agent runs. "Confirm for agent runs" shows the exact text and category that will be signed, with hidden characters marked; several tasks can be confirmed at once from Batch Actions.
- Tasks you write here are approved automatically; an edit or comment by someone else or by an agent cancels the approval.

## 0.9.47 — 2026-10-18

- Task keys: a key like TM-242 on a page, in the graph or in a link now opens the task whose title starts with it, with or without a colon, instead of an unrelated task with the same number. A key that several tasks carry stays plain text.
- The key shown for a task (pages, files, graph, plugins) is now the one from its title, so copying it finds the same task again.

## 0.9.46 — 2026-10-17

- Wide windows: page content now sits in one centered column up to 1280px wide instead of hugging the left edge. The board and the workspace map still use the full width.

## 0.9.45 — 2026-10-17

- Block editor: lists and checklists can now be nested. Lists and checklists from older tasks open and save as before.
- Block editor: clicking Create right after typing keeps the description, Done on a description you didn't change no longer re-saves the task, and Enter right after picking a block type starts a new block.
- Descriptions written in the old HTML format show in the preview and open in the block editor whatever editor you prefer; a description with only empty lists shows "No description".
- Markdown editor updated. Embedded frames in Markdown descriptions are limited to YouTube, CodePen and Figma and run sandboxed.
- Dashboard: clicking a task in the team activity widget opens that task.

## 0.9.44 — 2026-10-16

- Pages: images work like in Outline. Drag the side handles to resize (corners keep the proportions), align left, center, right or full width from the image toolbar, add a caption under the image, and click a selected image to open it full screen.
- Pages: while an image uploads, a faded preview of it sits where it will land instead of the "Upload in progress" text over the line hint. Pasting or dropping an image works the same way, and retina screenshots keep their on-screen size.
- Agent usage sync checks totals against the server's rules on your machine before uploading.

## 0.9.43 — 2026-10-16

- Settings → Agent work (user menu): turn on Agent usage sync to upload per-task AI usage totals so web and mobile can show them, see what you uploaded, and delete it. Turning it off deletes everything already uploaded. Prompts, replies, file paths and command arguments are never uploaded.

## 0.9.42 — 2026-10-16

- Terminal commands in the app now have a copy button: Settings → Experimental (`tmgr config allow-bypass`), runner messages such as `tmgr runner start` or `tmgr agents login`, AI usage, CLI devices, MCP setup and onboarding. One click puts the command on the clipboard.
- Settings → Personas lists the newest personas first.

## 0.9.41 — 2026-10-16

- Agent work details and the AI usage task list now link usage to tasks that agents tracked through the TMGR MCP tools (start, update and finish agent work), not only to runs started with `tmgr agent start`. Before, those tasks showed no local usage.

## 0.9.40 — 2026-10-16

- Task page: a short Agent work line (your time, agent time, AI cost, pull request) that opens "Agent work — details": totals, tokens by type, the agent tree (Claude Code, its subagents and the Codex runs they started), tools, skills, MCP servers, hooks, permission modes and the commits and pull request of the agent runs. AI usage is read from the Claude Code and Codex logs on this computer and stays here; AI cost is API-equivalent.
- Runner: the agy profile and opencode permission modes.

## 0.9.39 — 2026-10-16

- AI usage: Claude limits now show the fullest reading of the current window instead of the newest copy sent by an idle session.

## 0.9.38 — 2026-10-15

- AI usage screen: tokens, API-equivalent cost and limits per day, tool, model and task, read from the Claude Code and Codex logs on this computer (user menu, AI usage). Cost is API-equivalent (list prices), not your subscription bill. Claude limits need the status line hook (`tmgr usage statusline install`); Codex limits come from its local sessions. Nothing leaves this computer.

## 0.9.37 — 2026-10-12

- Getting started tours on desktop: quick add, screenshot capture, the menu bar or system tray timer, plugin and
  task windows, your local workspace, backups, local agent access, plugins and Move to cloud. Start them from the
  Getting started hub; the first few run on their own in a new local workspace.
- New local workspaces come with three sample tasks you can remove in one click.
- What's new now has a button to take the tour for each new feature.

## 0.9.36 — 2026-10-12

- Move to cloud: copy a local workspace into a new workspace in your TMGR account (Settings → Data, or the workspace
  menu). A dry run lists what moves and what stays (persona tokens, plugin data, files the server can't take, such as
  SVG or files over 25 MB) and lets you choose what happens to each local persona. The workspace is read-only for a
  moment while a backup snapshot is taken, running timers are stopped first, and the move continues and resumes in the
  background if it stops. Your local copy is kept.
- Remove local copy: after a published and verified move you can remove the local workspace from this computer. It is
  only possible when nothing changed since the move, every file that wasn't moved is exported or accepted as lost, and
  a fresh archive of the workspace is written; you confirm by typing the workspace name. The archive and the move
  snapshot stay in the backups folder.
- Onboarding: a welcome screen asks how you plan to use TMGR, a Connect your agent screen shows live connection status
  while you set up MCP, and a Getting started checklist tracks your first steps (sample tasks can be removed in one
  click).

## 0.9.35 — 2026-10-12

- Getting started hub and guided tours (skip anytime, restart from the user menu).
- Usage data: the app now asks whether you want to share usage data. It is off unless you choose "Share usage data".
  Events are not linked to your account and never contain task, page or comment text, names or emails. Change it any
  time in Settings → Privacy, where you can also reset the install ID and delete data already sent.
- Privacy policy: linked from Settings → Privacy and from the usage-data question.
- The desktop app still never loads Google Analytics, Yandex Metrica or Plausible.

## 0.9.34 — 2026-10-12

- Task links: `tmgr://task/<workspace>/<id>` and `https://tmgr.dev/<workspace>/tasks/<id>` links open the task in the app,
  switching workspace if needed. A task that no longer exists or that you cannot access shows a message. Clicking such
  a link inside the app (comments, pages, the editor) opens it in the app instead of the browser.
- Share: a Share menu in the task window footer and the task context menu with Copy link, Copy app link and Copy as
  Markdown.
- Back and forward: Cmd+[ and Cmd+] (Alt+Left and Alt+Right on Windows and Linux), the mouse back and forward buttons,
  arrows in the window header and View → Back / Forward walk through the tasks and screens you opened. The shortcuts
  are ignored while you type in a field.
- Fixed: opening and closing a task leaked the description editor, so memory grew with every task you opened.
- Notifications: the ntfy topic now comes from the server, so notification pushes keep working after the server-side
  change.
- Includes web 3.4.147 (editor description format fix, local API clear flags, preset card names).

## 0.9.33 — 2026-10-11

- Simple mode: a new Workflow module (Settings → Modules → Planning). With Workflow on nothing changes. With it off, a
  Done checkbox replaces the status picker in the task window, the task form and list rows; lists filter by
  Open / Done / All; the Board is hidden. Archive becomes an action: "Archive" in the task menu and "Archive done" on
  the list, and archived tasks can be restored. Statuses and their tasks stay and come back when Workflow is turned on
  again. The Personal and Minimal presets use simple mode, and the preset preview shows it. It also works in local
  workspaces.
- Settings → About shows the app version and "More from the maker", other apps by the TMGR maker. It is hidden when
  there is nothing to show, and in a local-only workspace.
- What's new ends with a short "By the way, we made…" block with the same apps.
- Fixed: the sidebar Pages tree waits until the workspace's modules are known before it loads, instead of loading
  right at startup.

## 0.9.32 — 2026-10-11

- Start without an account: on first launch choose "Start without an account" or "Sign in". Without an account your
  workspace lives only on this computer and works offline; you can create an account later and keep the local
  workspace next to your cloud ones.
- Automatic local backups: TMGR backs up every local workspace once a day into its `backups` folder (the last 7
  days, 4 weeks and 3 months are kept) and checks each copy. Settings → Local data shows the last backup and has
  "Back up now". A banner reminds you there is no cloud copy.
- Features that need the TMGR cloud (Dashboard, Pomodoro, AI assistant, GitHub, Telegram, notifications and more)
  show "Requires an account" in a local-only workspace.
- Local agents without an account: Settings → Agents creates a "Local agent" and a token, so Claude Code or Codex can
  work in your local workspace over MCP. Fixed the `TMGR mcp` bridge getting no answer from the app.
- The desktop app no longer loads Google Analytics, Yandex Metrica or Plausible.

## 0.9.31 — 2026-10-11

- TMGR Desktop now runs on Windows and Linux, not only on Macs with Apple Silicon. Every release ships a Windows
  installer (`-setup.exe`, plus an `.msi`) and Linux `.AppImage`, `.deb`, `.rpm` and `.snap` packages, and there is
  a Nix flake for NixOS. The Windows installer is not code-signed yet, so Windows SmartScreen may warn the first
  time: choose "More info" → "Run anyway".
- The Windows installer, the AppImage, `.deb` and `.rpm` update themselves like the Mac app. The snap and the Nix
  package are updated by the Snap Store or by Nix instead.
- On Windows and Linux shortcuts use Ctrl instead of ⌘, the app lives in the system tray, and "Check for Updates…"
  is in the tray menu. `tmgr://` links reach the window that is already open instead of starting a second copy.
- Not available yet: on Linux, idle detection; on Windows, local agent access (MCP) and plugin windows; outside
  macOS, the "selected text to task" shortcut.

## 0.9.30 — 2026-10-11

- Settings → Modules replaces Feature Settings. Modules are grouped into packs (Time & focus, Planning, Knowledge, AI
  agents, Integrations). The workspace owner turns a module on or off for everyone; anyone can hide a module just for
  themselves ("Hidden for you"). Core sections (Projects, Board, Timer, Comments, Assignees) can only be hidden for
  yourself.
- A module that is off or hidden disappears from the sidebar, the task window, cards, the status bar and the tray, and
  the app stops calling it. Its data stays and comes back when it is turned on again.
- Apply a preset (owner): Personal, Team, Developer with AI agents, Everything or Minimal, with a list of what turns on
  and off and a live preview of the menu and task blocks. New workspaces open the same picker once.

## 0.9.29 — 2026-10-09

- Agent work is now a workspace feature, on by default: the workspace owner can turn it off in Settings → Features →
  Agent work. When it is off, tasks have no Agent work section, agent activity is hidden from the dashboard and AI
  agents are told to skip reporting their work. Existing runs are kept and come back when it is turned on again.
  Works in local workspaces too.

## 0.9.28 — 2026-10-09

- New workspace Map (sidebar → More → Map): the whole workspace as clusters, one per category, with the tasks and
  pages that tie the most together, the task that blocks the most open work, the links between areas and the items
  nothing links to. Search, pick a time range or replay how the map grew, click a cluster to zoom in and a dot to
  open its neighbourhood.
- Graph is now a workspace feature, off by default: the workspace owner turns it on in Settings → Features → Graph.
  It controls the Graph section on tasks and pages and the Map, in local workspaces too.

## 0.9.27 — 2026-10-09

- Tasks and pages have a Graph section: see what a task or page is connected to — related tasks, pages that mention
  it, people and personas, agent runs — as an interactive map. Expand it, pick a node to see why it's connected,
  open it or re-center the graph on it, and switch between 1 and 2 steps away.
- Works in local workspaces too; their graph is built on this computer and never leaves it.

## 0.9.26 — 2026-10-08

- Pages can be exported as Markdown: one page as a `.md` file (page "…" menu → Export as Markdown), a page with its
  subpages or all pages as a `.zip` with a folder tree, attachments in `assets/` and links between the pages kept
  as relative links. (#377)
- Markdown can be imported into Pages: `.md` files, images or a `.zip` (Obsidian vault, Notion export, a docs folder)
  through Pages → Import, "Import Markdown here…" on a page, or by dropping files onto the page tree. A preview shows
  the pages to create, warnings and what to do when a title already exists; links and images are reconnected. Works
  in local workspaces too, without sending anything to the server.

## 0.9.25 — 2026-10-08

- A timer you stop on another device (the phone, the watch, Siri, Control Center, a notification) now stops here
  too: the status bar, the tray, the open task and Active tasks update within seconds, including when a local
  workspace is open.
- After the laptop wakes up or the window comes back into focus, the app re-checks which timers are running instead
  of showing a timer that was stopped while it was asleep.

## 0.9.24 — 2026-10-04

- Plugins can add their own items to the task "…" menu: on board cards, in the task list, on the task page and in a
  task opened in its own window. Plugin items sit in their own group; with more than four they fold into one Plugins
  submenu. A plugin needs the new "add items to the task … menu" permission, shown when you install or update it.
- Plugin API 1.6 for plugin authors: `contributes.menus["task/card"]` with up to three items per plugin, each running
  one of the plugin's commands with the task id.

## 0.9.23 — 2026-10-04

- Settings → Agent notifications now walks you through connecting an agent: after Create token you get ready-to-paste
  setup for Claude Code, Codex, Cursor and hooks with the token filled in, plus a Send test notification button.
- A new "AI agents" card explains the two TMGR MCP servers: tmgr for tasks and time, tmgr-notify for notifications
  and alarms. The full setup guide is at tmgr.dev/docs/agents.

## 0.9.22 — 2026-10-04

- Alarm phone shows the number alarms call you from, with Copy and Add to contacts, plus tips to let it through
  Do Not Disturb and Sleep (Favorites and Repeated Calls).
- Alarm calls ring longer and repeat until you acknowledge them; a voicemail pickup no longer counts as answered.

## 0.9.21 — 2026-10-04

- Settings → Agent notifications has a new Alarm phone section for urgent alarms. Add your number, confirm it with
  the SMS code, and when an agent raises an alarm that nobody acknowledges in the app, TMGR calls you; press 1 to
  acknowledge. The number is stored encrypted and only its masked form is ever shown.

## 0.9.20 — 2026-10-01

- Pages now speak English like the rest of the app: sidebar, dialogs, properties, version history, trash, search and
  notifications. New person pages use Summary, Promises, Timeline, What I know and Insights; meeting pages use
  Agenda, Outcomes, Decisions and Action items; the workspace context page is called "Workspace context".
- Existing pages keep your text. Section headings managed by the app (Promises, Insights, Agent notes) and an
  unchanged context page title are renamed to English; older Russian headings you wrote keep working for appending
  and for "Make a task" on meeting action items.

## 0.9.19 — 2026-10-01

- Pages now work in local workspaces too: the page tree, editor, versions, links, search and person and meeting pages
  live in the workspace folder on this computer, work offline and never reach the server.
- Open a page in its own window from the page header or the sidebar menu. Links like `tmgr://page/<workspace>/<page>`
  open the page in the app.
- Quick Add has a new «В страницу» mode: pick a page and a section, then add text or a screenshot to it.
- Tools connected through local access can read and write pages (pages tools and the workspace context), and see
  page changes live.
- Plugins: Plugin API 1.5 lets plugins read pages, write to them and keep their own sections on a page, with new
  permissions you confirm at install. Existing plugins keep working unchanged.

## 0.9.18 — 2026-10-01

- Pages get types: «Человек» (person) and «Встреча» (meeting) pages with editable properties — aliases, company,
  role and last contact for people; date, participants and related tasks for meetings. A person page lists the open
  tasks that mention it under «Обещания», kept up to date automatically.
- Select text on a page and choose «Сделать задачей» to turn it into a task; the text becomes a link to the new task.
- Attach files to pages and paste or drop images straight into the page.
- Tasks show the pages that mention them and chips for the people mentioned.
- Follow a page to get notified about changes; new notification types for created, changed and mentioning pages.

## 0.9.17 — 2026-10-01

- New: assign tasks to personas. The assignee picker lists personas under the members — your own personas enabled in
  the workspace and the workspace's shared personas — and a task can have several. An assigned task waits in the
  persona's queue; an agent connected with the persona's token picks it up with the `list_my_queue` MCP tool. Cards,
  lists and the task window show the persona's avatar; click it to see whose persona it is. The board can be filtered
  by persona and by "My personas' queue".
- New: workspace personas. In Settings → Personas choose "This workspace" to create a persona every member of the
  workspace can assign tasks to; only you can edit it, and it is not visible in other workspaces.
- Local workspaces support persona assignment too, and local AI personas can list their queue over the local MCP.

## 0.9.16 — 2026-10-01

- New: Pages («Страницы») in cloud workspaces — markdown documents next to your tasks, with a page tree in the
  sidebar, version history with diff and restore, `@` and `[[` links to tasks, pages, categories and people, search
  across tasks and pages, and a shared context page that AI agents read and add notes to. New workspaces have Pages
  on; in existing workspaces the owner turns it on in workspace feature settings. Local workspaces get Pages in a
  later release.

## 0.9.15 — 2026-09-30

- Clicking a task in the tray menu or in the running timer at the bottom of the window now brings up the task's own
  window if it is open, instead of opening the task a second time in the main window. Without its own window the task
  opens in the main window as before.

## 0.9.14 — 2026-09-30

- The bottom of a task is more compact: open, created/edited time, Save and Delete now sit in one row under the
  comment box. Save lights up while there are unsaved changes; hover a time to see the exact date.
- The ✨ button in the comment box is now an "AI reply" switch. Turn it on and Enter or send asks the AI instead of
  posting a plain comment. The choice is remembered for your account in every task, window and device.

## 0.9.13 — 2026-09-30

- Fixed: a task opened in its own window was missing files, checkpoints, the timer, relations and assignees. The window
  now shows everything the task card shows.

## 0.9.12 — 2026-09-30

- A task can have its own window. In the task card, the open button in the bottom-left corner now opens the task in a
  separate window and closes the card. Everything from the card is there: description, status, timer, comments,
  files, checkpoints and agent work. The window stays open while you move around the app, can go to another screen,
  and is named after the task. You can open several tasks at once; opening the same task again brings its window to
  the front.
- Changes made in a task window show up in the main window and the other way round, in local workspaces too.
- Links in a task window to settings or other pages open in the main window; a linked task opens in its own window.

## 0.9.11 — 2026-09-30

- Plugins API 1.4: sidebar badges. A plugin can show a counter on its item in the sidebar, for example
  "Telegram 12" in red when something is overdue; in the collapsed sidebar it is a dot on the icon. It needs the new
  "show counters on its sidebar items" permission and disappears when the plugin is turned off.
- A clickable number tile on a plugin page no longer cuts off its value.
- Long plugin menu bar items with emoji are shortened with "…" instead of failing, and a menu bar error no longer
  breaks the plugin's page.

## 0.9.10 — 2026-09-30

- After an update, the app shows what changed: a "What's new" window lists the notes of every release since the version
  you last used, newest first. It appears once per update.
- To read the notes again, click the version number in the bottom-right corner of the status bar.

## 0.9.9 — 2026-09-30

- Password reset and "Change password" in Profile now ask whether to sign out of other devices (checked by default).
  On a reset, unchecking keeps your existing sessions; in Profile, checking signs out every other session while this
  one stays signed in.

## 0.9.8 — 2026-09-29

- In a local workspace, account settings reach the server again: creating agent-notification tokens, persona tokens,
  the smart-device token, Telegram linking and avatar upload no longer fail with "Could not create token".
- Changing the password in Profile now revokes the device, persona and agent-notification tokens (as a password reset
  already did) and says so; the current session stays signed in.

## 0.9.7 — 2026-09-29

- Clicking the running timer in the status bar or the running task in the tray menu opens the task again when it lives
  in another workspace (for example a cloud task while a local workspace is open): the window switches to the task's
  workspace and opens it.

## 0.9.6 — 2026-09-29

- Quick Add saves into the workspace picked in its header again. While a local workspace was open in the main window,
  adding to a cloud workspace failed with "Could not add the task"; Quick Add now also follows workspace switches made
  after it was first opened.
- When Quick Add cannot save, it shows the reason and writes it to the app log.

## 0.9.5 — 2026-09-29

- Each window keeps its own current workspace: switching in one window, tab or on your phone no longer moves the others,
  and a reload keeps the window where it was. New windows open on the workspace you used last.
- Settings → Workspaces has a "Default workspace" picker. It is used by Telegram, MCP, smart devices and when you sign
  in on a new device; switching workspaces no longer changes it.

## 0.9.4 — 2026-09-29

- The API token in Settings is shown only once, right after you generate it; afterwards it stays hidden (generate a
  new one if you lost it). Tokens are now stored hashed on the server; existing devices keep working.
- When a session ends because it could not be refreshed, the sign-in page says so instead of logging you out silently.

## 0.9.3 — 2026-09-29

- One page layout everywhere: content column aligned left with the same paddings, a page header (title, subtitle,
  actions) on every page; lists and dashboards are wide, settings and forms are narrow.
- Settings, Profile, Feature settings and Statistics moved to the current design: section cards, labelled switches with
  descriptions, design-system inputs, selects and buttons, dark mode throughout. `/settings` now opens Workspace
  settings; password fields hide what you type.
- Statistics: tiles and a table instead of raw text, no more NaN, "Last week" shows the week; a Statistics link in the
  account menu at the bottom of the sidebar.
- Fixes: no sideways scroll on the push notifications guide, Error404 readable in light theme, "Workspace Settings" typo.

## 0.9.2 — 2026-09-28

- Plugins API 1.3: new page building blocks for plugins — `card` (solid background, border, accent stripe, padding,
  optionally clickable with keyboard support), `grid` (1–6 equal columns, scrolls sideways when it doesn't fit),
  `menu` (a "⋯" menu with actions), `stack` alignment options, `button` variants and sizes, and clickable `stat`/`badge`.
  Older plugins render exactly as before.

## 0.9.1 — 2026-09-28

- Fixed global shortcuts (⌥Space quick add, ⌥⇧T timer, ⌥⇧S screenshot, ⌥⇧C selection) going dead after the app
  window reloaded (for example after signing out and back in): they showed as taken, did nothing, and a new
  shortcut could not be recorded in Settings → Shortcuts.

## 0.9.0 — 2026-09-28

- Plugins API 1.2: plugins can read and write routines and notes in local workspaces (`routines:read`,
  `routines:write`): list a period (recurring and one-off), create, rename, complete/skip, and convert a routine into a
  task with its category key in one call; `routine.created/updated/deleted` events, including routines added with
  Quick add (⌥Space). In shared (cloud) workspaces these calls answer `NOT_SUPPORTED` for now.
- Plugins can no longer read or edit routines through `tasks:*`; routines need the new permissions.

## 0.8.7 — 2026-09-28

- Local workspaces: a comment an agent or plugin deletes disappears from the open task panel right away; the task list
  page updates live too (covered by tests now).
- Personas "On this device": the local LLM API key is never sent to a different host after you change the endpoint,
  plain http to remote hosts is refused when a key is set (localhost/LAN still fine), and the key and persona cache
  are kept per account and cleared on logout.
- Personas: a hint in the Workspaces list shows where to connect a persona to a local workspace ("On this device").

## 0.8.6 — 2026-09-28

- Local workspaces update live when an agent or plugin writes through local access (REST or MCP): new comments and
  reactions, status changes (the board card moves), title/description edits (with the "updated elsewhere" banner),
  relations and agent work runs — no need to reopen the card.
- Local workspaces: a category created without a code gets one from its name, like in the cloud.
- Local access: editing someone else's comment returns `NOT_OWN`, deleting a missing comment returns 404;
  `GET /api/local/health` uses `app_version`; the local access API doc matches 0.8.3+.

## 0.8.5 — 2026-09-28

- File → "Check for Updates…" in the menu bar runs a manual update check with visible feedback
  (checking, up to date, update available with Install and restart, or an error), instead of waiting
  for the silent periodic check.

## 0.8.4 — 2026-09-28

- Fix: the Connect an agent dialog keeps the token, MCP config and buttons inside the dialog on wide windows
  (local and cloud personas); the dialog is wider once a token is issued.

## 0.8.3 — 2026-09-28

- MCP for local personas over the local access socket, plus the `TMGR mcp` stdio bridge for Claude Code and Codex
  ("Copy MCP config" in the Connect an agent dialog).
- Event stream for local agents: `GET /api/local/events` (SSE with a cursor, filtered by the persona's rights).
- Plugins can ask the owner to connect their companion (`tmgr.localAccess.requestConnection`, manifest `companion`
  section); a plugin's tokens are revoked when it is turned off or uninstalled.
- Fix: the Connect an agent dialog no longer closes right after a token is issued.

## 0.8.2 — 2026-09-28

- Local agent access: an external program (for example a plugin's companion) can work with a local workspace over a
  unix socket on this Mac, acting as one of your personas. Turn on "Local agent access" in the persona panel of a
  local workspace and issue a token with "Connect an agent"; the token lives in the Keychain.
- Local workspaces: action journal, editing your own comments, author on agent work runs, due dates stored in UTC.

## 0.8.1 — 2026-09-28

- Drop files anywhere on the task form; attachments can be queued before the task exists.
- Task settings from the three-dots menu in the list and on the board.
- Routines: offer to open the task a routine was converted into; converting a routine without an estimate works.
- Fix: text selection is visible in every theme.

## 0.8.0 — 2026-09-28

- Social login (Google, Apple, GitHub, Telegram) signs the desktop app in, not only the website.

## 0.7.0 — 2026-09-28

- Personas: identities you own that act in workspaces, with a system prompt, skills and per-workspace rights.
  Persona tokens for MCP ("Connect an agent"), every action signed "Name · persona of you".
- Local AI (preview): ask a persona about a task using your own local LLM.

## 0.6.0 — 2026-09-27

- Plugins API 1.1: comment authors, reactions, task relations, status and category writes, task filters, due time,
  per-task plugin data, agent work in local workspaces, alarms, notifications with an action, do not disturb, tray
  items, `tmgr://` deep links into plugins, more UI components, developer hot reload and live log.

## 0.5.3 — 2026-09-27

- Visual "How plugins work" help page.

## 0.5.2 — 2026-09-27

- Local routines: daily routines in local workspaces, clearly marked as stored only on this device.
