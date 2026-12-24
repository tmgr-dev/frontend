## 1.0.282 — 2026-12-25

- CLI: add `tmgr transcribe <file> [--json]` to transcribe audio and video files locally via Desktop's installed GigaAM v4 + DPDFNet engine over IPC (with native 16 kHz WAV reader, `ffmpeg` fallback for MP3/M4A/MP4/WebM/etc., and `TMGR_STT_URL` HTTP fallback) (#1404).

## 1.0.281 — 2026-12-24

- Runner & CLI: add `tmgr runner trust --tree <root>` to trust a project root and its subfolders with one confirmation (refusing `/` and `$HOME`, verifying canonical ancestor `(dev, ino)` on disk) and include the exact command hint in remote untrusted-cwd errors (#1397).
- Runner (`agy`): strip Antigravity's internal `<USER_SETTINGS_CHANGE>...</USER_SETTINGS_CHANGE>` XML blocks from user turns in transcripts so they never leak into Manager Chat or create duplicate user bubbles (#1397).

## 1.0.280 — 2026-12-24

- Runner: exclude exited and handoff-hidden sessions from `max_sessions` accounting so finished sessions never block starting new agents, raise the default limit from 16 to 64, and report the active limit in the error message (#1391).

## 1.0.279 — 2026-12-21

- Decisions: enable similar-card deduplication by default (`--force-new` opts out) to stop duplicate card spam.
- Decisions: add `tmgr decisions stats [--days N]` retro command powered by the append-only `decision_events` log (top noisy actors, reopen rate after `auto_expired`, median owner latency by bucket, and truly ignored vs auto-closed/fresh open counts).

## 1.0.278 — 2026-12-21

- Runner: E2EE remote silent file viewer/editor RPC (`fs.list`, `fs.read`, `fs.write`) confined to session `cwd` with `O_NOFOLLOW`, SHA-256 `rev` conflict detection, and zero chat/content logging (#11762).
- Secret Box: `tmgr secret send [--file | --stdin]` and `tmgr secret read [<REF>] [--out]` commands with buffer zeroization and `0600` pre-reserved output files (#11761).
- Alarms: record local alarm history from `tmgr alarm` and MCP `alarm` for Desktop Alarms History (#11765).

## 1.0.276

- Runner (`session.fork` / `lifecycle_fork`): fixed live session forking for `--no-sandbox` sessions by locating transcripts in real `$HOME` (with `O_NOFOLLOW` + embedded `cwd` verification), discovering live conversation IDs without requiring an exit log, and skipping sandbox transcript self-copying.

## 1.0.275

- Link (`tmgr-link` / `tmgr link test --json`): emit the follower-side `leader_name` in `hello` and `shell_disabled` errors so clients display the exact `tmgr link scope <leader> --allow-shell` command instead of a placeholder.
- CLI (`tmgr manager machine show`): fixed pairing hint to reference `tmgr manager machine add` instead of the removed `tmgr runner manager machine add`.

## 1.0.274

- Runner (`ptyrelay`): send a compact screen + 200-line colored scrollback-tail ANSI snapshot on initial raw attach/resync instead of replaying the full historical raw log from cursor 0 (instant PTY open for `agy` sessions on Desktop and Mobile).
- Runner (`daemon` / `chat-relay`): structured ISO-8601 UTC lifecycle audit logs (`actor`, `reason`) on runner start/stop and session create/resume/switch/exit, plus explicit `REJECT_WRONG_MACHINE` receipt instead of silently dropping foreign-room owner messages.

## 1.0.273

- CLI (`tmgr routine`): added full routine CRUD (`add`/`create`, `show`, `update`, `rm`/`delete` with `--repeat`, `--day`, `--time`, `--remind`, `--desc-file`, `--json`) and `tmgr add --routine`.
- Runner (`agy`): supported Antigravity (`agy`) as a Manager orchestrator and remote session spawn target.
- Runner (`chat`): normalized per-line horizontal whitespace in `take_sent` to stop duplicate user message bubbles when `agy` expands tabs to spaces in transcripts.

## 1.0.272

- Runner (`switch_agent`): preserve the previous session's custom title/name across agent handoffs (including `codex` → `agy` and `agy` auto-title overrides) instead of overwriting it with `"Session Handoff And Status Review"`.

## 1.0.271

- Runner (`switch_agent`): fixed `invalid_params: parent_session is still running` when switching a running session (e.g. `codex` → `agy`) and allowed task-bound sessions to switch cleanly after `stop_and_wait`.

## 1.0.270

- Ultra-low-latency PTY (Stages 1–3): WebSocket ephemeral fast-path bypassing MySQL, raw VT streaming with zstd compression and stateful OSC 52/DECRQSS sanitizer, and Zero-Hop Direct LAN/Tailscale WS with E2EE.

# Changelog

## 1.0.269

- Runner & OpenCode Chat Tail: Discover resumed/continued older OpenCode sessions by `time_updated >= since_ms` (without re-dumping older history) and automatically bind a unique active terminal-driven (`tmgr attach`) OpenCode session in the same working directory so replies stream into Manager Chat immediately. Restart the runner to apply.

## 1.0.268

- Decisions & MCP: Added workspace-delegated card management (`--workspace` / `scope: "workspace"` on `tmgr decisions withdraw`, `tmgr decisions priority`, `withdraw_card`, and `set_card_priority`), legacy card withdrawal, bulk withdrawal (`tmgr decisions withdraw --key-prefix/--pr/--dry-run [ID...]` and MCP `withdraw_cards`), cross-agent PR + head SHA dedup & `superseded_by` linkage, read-only `list_agents` MCP tool, and actionable `EPERM` sandbox diagnostics in `tmgr agents`. Needs Desktop 0.9.339 for server-side Decisions support.

## 1.0.267

- Runner & Chat Relay: Enable live remote PTY (`chat.pty_relay.v1`) for Manager rooms (`RoomKind::Manager`) with dedicated `manager_pty` capability advertisement and `StartManagerReq.restart` preserving the active manager's profile and `--top` state. Restart the runner to apply.

## 1.0.266

- Runner & Chat Relay: Add WebSocket fast-path (`/api/chat-relay/ws`) with automatic exponential-backoff reconnect and seamless HTTP polling fallback, lower remote PTY screen push tick (`100ms` → `25ms`) with immediate wakeup on input, and raise `MAX_UNACKED` (`4` → `16`) for low-latency remote PTY streaming. Restart the runner to apply.

## 1.0.265

- `tmgr attach`: Mobile-shell friendly narrow layout (`< 90` cols) — starts with a 100%-width active session pane, toggles a 100%-width `SESSIONS` list via `Ctrl-] b` (auto-closing back to the full-width pane on `Enter`/`Esc`/click), keeps a compact single-line-safe footer and clamped modals without touching saved desktop sidebar preferences, and routes `Ctrl-] r` on exited `bypass`/`no_sandbox` sessions through the confirmation prompt.
- Runner & CLI: Widen `session_ctrl` TTL, mark dropped rooms exited, and improve manager stop/restart ergonomics. Restart the runner to apply.

## 1.0.264

- Runner & CLI: Inherit `no_sandbox` and permission bypass settings on session resume/restart with explicit confirmation, and format `attach_device` cache `RoomInfo` fields cleanly. Restart the runner to apply.

## 1.0.263

- Runner & CLI: Fix default macOS manager folder (`Start Manager` / `tmgr manager start` without `--cwd`) failing sandbox validation because `run-manager` overlapped the protected `Library/Application Support/dev.tmgr.cli` path; now placed at `Library/Application Support/dev.tmgr.manager` while keeping `dev.tmgr.cli` protected. Restart the runner to apply.

## 1.0.262

- Runner, CLI & Chat Relay (`#11719`): Support paired Desktop Touch ID (`presence-keys`) signing for Manager approval cards alongside Mobile Face ID with fail-closed `mobile | desktop` sender-kind verification. Add `propose_resume` and `propose_switch` Manager tools (local and remote) with full target, trusted-folder, and unrestricted checks. Execute approved `Spawn`, `Resume`, and `Switch` cards immediately on valid signature (preserving `spawn_session(card_id)` idempotency and fail-closed proposer provenance) and post confirmation with a direct `tmgr://room/{machine}/{session}` room link. Restart the runner to apply.

## 1.0.261

- Runner & Chat Relay (`#11716`): Add E2E encrypted remote agent PTY streaming over the chat relay (`pty_req` / `pty_res`) with strict paired owner Desktop/Mobile trust checks (`PermitSenderKind::Desktop | PermitSenderKind::Mobile` only), single-owner per-session stream arbitration, loss-safe ACK-windowed screen batching, 90s idle timeout, and `can_pty` capability advertisement on `RoomsIndex`. Refuses manager, shell, link, non-agent, and exited sessions. Restart the runner to apply.

## 1.0.260

- Runner & Chat Relay (`#11720`): Propagate backward-compatible, leniently deserialized `handoff_from` on `RoomInfo`, `RoomEntry`, and `RoomsIndex` (filtering self-loops and malformed tokens) so Desktop and Mobile can fold replaced predecessor sessions out of the sidebar and stitch seamless in-place handoff timelines across single-hop and multi-hop chains. Restart the runner to apply.

## 1.0.259

- Runner & Chat Relay (`#11718`): Expose backward-compatible `manager_running` on `RoomInfo`, `RoomEntry`, and `RoomsIndex` so Desktop and Mobile know whether a machine's `Manager` room has a live manager agent. Add local IPC `chat.start_manager` to start a sandboxed manager session (`claude-code`, `codex`, or `agy`, with optional `--top` update) atomically under the manager-creation lock, waiting for the initial manager prompt to be accepted before returning (and cleaning up on timeout). Restart the runner to apply.

## 1.0.258

- Runner (`#11714`): Automatically skips blocking interactive feedback survey prompts in managed `agy` (`How's the CLI experience so far? Help us improve:` / `[0] Skip`) and `claude-code` (`How is Claude doing this session?` / `0: Dismiss`) sessions by sending `0` once per appearance, and sets `CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY=1` in the `claude-code` profile. Guards against false triggers on assistant output, code blocks, multiline drafts, replay, non-agent foregrounds, and manual answers. Restart the runner to apply.

## 1.0.257

- Runner (`#11710`): Approvals (permission cards) now work for remote signed spawns (from Desktop or phone) and linked-machine runs (`tmgr link` with `--remote-control on`), removing the local-only restriction from TM-1276. Remote spawns require server-verified remote caller provenance and a signed approval card (not in bypass mode); local Manager spawns (approved or unapproved) remain without Approvals, and TM-1283 Touch ID before raising "Desktop may answer" to All is unchanged. Restart the runner to apply.

## 1.0.256

- Runner & Relay (`#11708`): Remote Switch Agent over relay now works for bypass, no-sandbox, task-bound sessions, and sessions reporting display model labels with spaces or parentheses (such as `Gemini 4 Neon (Medium)`), while keeping target-model validation strictly CLI-safe. Signed switch requests can cryptographically bind `keep_bypass` to preserve bypass and no-sandbox settings on owner-initiated switches (autonomous manager switches still refuse bypass/no-sandbox). Handoff packets now include a UID- and shim-parent-verified snapshot of active background work, fallback transcript lookup instructions, and a mandatory independent live-state verification rule. Session usage/rate-limit hits (`claude-code`, `codex`, `agy`, `opencode`) now propagate through `RoomInfo` and `RoomsIndex` for Desktop and Mobile indicators. Restart the runner to apply.

## 1.0.254

- Runner (`TM-1276`): Approvals (permission cards) from the desktop app now go only to a plain session started by hand on this Mac. The runner refuses them when the request comes from inside an agent session, and for Manager, autopilot, queue, task, team, link, clone, fork-from-session (`clone_of`), handoff (`parent_session`) and bypass runs, under every "Desktop may answer" value, All included. Sessions the Manager spawns (local Manager, phone or remote desktop) and link runs started by another machine never get Approvals, even when the request asks for them; the run still starts, without cards. The CLI rules do not change. Restart the runner to apply.

## 1.0.253

- CLI (`TM-1282`): `tmgr ws create <name> [--code CODE]` creates a cloud workspace (always the cloud, whatever workspace is selected). It needs the new scope `workspaces:create`, which plain `tmgr login` now requests; a login from before this version ends in exit 5 with a hint, so run `tmgr login` again. A code that is already one of your workspaces is refused before any request.

## 1.0.252

- Runner (`TM-1285`): under "Desktop may answer" = `presence` (the default), the desktop app can answer a dangerous interactive prompt in Manager chat after Touch ID. The runner puts a one-time challenge on the dangerous prompt when at least one desktop has an approved Touch ID key, and accepts the answer only with a valid signature from that key for this exact prompt, option and challenge; the challenge lasts 2 minutes and is burned once used. Without it the desktop is still refused, and the refusal now points at Touch ID and Manager chat settings instead of `permit.toml`. Restart the runner to apply.

## 1.0.250

- Runner (`TM-1283`): the runner answers `permit.policy` and `permit.policy_set` so the desktop app can show and change "Desktop may answer" (`none`, `safe`, `presence` or `all`) in Manager chat settings, with no file editing. Only the local CLI or desktop may change it, and never from inside an agent session; the relay, a remote desktop and the server cannot. The runner rewrites `permit.toml` with mode 0600 and the new value applies at once, without a runner restart.
- Runner (`TM-1284`): a new session started from the desktop app on this Mac may use Approvals (permission cards) under every "Desktop may answer" value. No sandbox and Bypass from the desktop are accepted only while "Desktop may answer" is All and the request does not come from inside an agent session; otherwise start the session from a terminal.

## 1.0.249

- Runner (`TM-1276`): Manager Chat can resume, restart and fork an agent session and delete a stopped one. The runner accepts `session_ctrl_req` with `op: "resume"`, `"restart"`, `"fork"` or `"close"` from a trusted desktop or phone, and a local `chat.lifecycle` call with `op` `resume`, `restart` or `fork` from the CLI or desktop. The reply carries the new session id. Shell sessions, sessions without an agent profile and link sessions are never controlled from chat. A session in bypass mode or without the sandbox and a queue run recorded without an approved executable are refused, because chat never passes a mode override. A restart checks first that the resume is allowed, so a refused restart leaves the session running; if the resume fails after the stop, the error says "stopped, not restarted". Only an exited session can be resumed or deleted. The rooms index now carries `session_lifecycle`, which tells clients that this runner understands the requests. Restart the runner to apply.

## 1.0.248

- Runner (`TM-1276`): when Claude Code finishes a plan in plan mode, its plan-approval screen ("Ready to code?") now shows up in Manager chat as an interactive card with the plan and the agent's own options, so you can approve or keep planning from the desktop or the phone. Options that auto-accept edits, bypass permissions or switch to auto mode mark the card as dangerous, so a one-tap answer from the desktop needs `desktop_may_answer = "all"` and the phone asks for a second confirmation. **No, keep planning** sends Esc, which returns to planning without feedback text; to give feedback, answer in the terminal. Restart the runner to apply.
- Runner (`TM-1276`): Manager Chat can interrupt the agent's current turn without stopping the session, like pressing Esc in the terminal. The runner accepts `session_ctrl_req` with `op: "interrupt"` from a trusted desktop or phone and a local `chat.interrupt` call, writes the agent's interrupt key (Esc for Claude Code, Codex, opencode and agy, Ctrl-C for aider; Cursor CLI has none) to the session, and refuses a session that is not working, has exited, or is the manager session. The rooms index now carries `session_interrupt`, which tells clients that this runner understands the request. Restart the runner to apply.

## 1.0.247

- `tmgr run` and `tmgr attach` (`TM-1276`): behaviour change. Approvals (permission cards) are now on by default for Claude Code and Codex sessions, so the agent's permission requests show up as cards you can answer from `tmgr attach`, the desktop and the phone. Turn them off for one session with `tmgr run --no-permission-cards` or the Approvals toggle in the new-session menus, or for good with `tmgr config set attach.permission_cards false`. `attach.permission_cards true` still keeps them on in the menus. They are not used in bypass mode, and a runner that is older than this tmgr silently starts the session without them (asking for them explicitly with `--permission-cards` still reports the old runner).

## 1.0.246

- `tmgr attach` (`TM-1272`): a session on a linked machine now has the same actions as a local one. Close, Resume, Restart and Fork run on that machine, and the new session shows up in the list right away. Only sessions this link started can be resumed, restarted or forked over the link; bypass and `--no-sandbox` sessions started over a link resume only on their own machine. Templates, Chat and Permissions also work on linked sessions. Still local only, with a reason shown: splits (use `tmgr shell --on <link>`), Resume past, Questions, Subagents, Summary, Export, Git, Checkpoints, Open task, Notes and Watch.
- `tmgr attach` (`TM-1272`): New session on a linked machine has the full folder picker (Projects, Browse with Tab completion, Worktrees, pins), read from that machine and limited to the folders its link shares. Pins are kept on that machine per link.
- Link (`TM-1272`): new link methods `runs.remove`, `runs.resume`, `runs.restart`, `runs.fork` and `folders.*`. A machine running an older tmgr answers with "update tmgr on <link> to 1.0.246 to use this". Update tmgr on both machines and restart the runner on the linked machine to apply.
- Runner (`TM-1272`): behaviour change. Folder lists served over a link read git with the same hardened settings as worktree creation, so a repository whose own config could run programs (for example `core.fsmonitor`, `include.*`, `extensions.worktreeConfig`) shows no dirty mark or worktrees there. Folder lists on this machine and on paired devices are unchanged.

## 1.0.245

- Runner (`TM-1264`): behaviour change. An interactive prompt that the runner marks as dangerous (for example a Claude or Codex permission screen with a warning) can no longer be answered with one tap from the desktop Manager window or a paired desktop. It needs `desktop_may_answer = "all"` in `permit.toml`, or the terminal (`tmgr attach`), or a second confirmation on the phone. Prompts that are not marked dangerous work as before. Restart the runner to apply.

## 1.0.244

- Runner (`TM-1270`): text you type directly in an OpenCode terminal now shows up in its Manager chat room, on this device and on your other paired devices, like Claude Code and Codex. Messages you sent from Manager chat are not shown twice, and contents of files you mention with `@` stay out of the room. A sandboxed OpenCode session, including every session started from another machine, now mirrors its replies even when nothing was sent to it from Manager chat (for example a session driven only from its terminal or started with a prompt). Restart the runner to apply.

## 1.0.243

- Runner (`TM-1262`): sessions that were running when the runner went down (crash, `kill -9`, reboot, upgrade restart) now come back by themselves when the runner starts, including bypass and `--no-sandbox` sessions, with the same permission mode and sandbox flags they had and never more. Claude, Codex and OpenCode resume their own conversation; agy needs the conversation id recorded while it ran. A restored session shows "Restored after runner restart" in its room and attach screen, and `runner.log` gets one line per session. Not restored: sessions you stopped, finished or expired (older than 7 days), queue, team, spawn-card and agent-spawned runs, and sessions that already restored 3 times in 10 minutes. First start after this upgrade restores nothing. Messages sent from Manager chat while the runner was down are delivered to the restored session; ones that waited past their time limit show a note. An interrupted turn is not continued by itself: the agent comes back at its prompt with the conversation loaded. Turn it off with `tmgr config set runner.auto_restore false`. Restart the runner to apply.
- Runner (`TM-1262`): Resume after a reboot no longer refuses the folder because its device number changed (same folder, same inode, not a mount root). Sandboxed Codex sessions resume after the run home moves (its thread paths are rewritten). A `--no-sandbox` Claude session records its conversation id while it runs (needs `tmgr usage consent allow`).
- `tmgr resume` (`TM-1262`): checks that the agent conversation id was recorded before asking you to type `no-sandbox`, shows whether it is recorded, and offers a new session, another session or cancel instead of failing after the prompt. Without a terminal it prints the reason and the command to start a new session. OpenCode ids are recorded even when an earlier exited session in the same folder had none.

## 1.0.242

- Runner (`TM-1265`): OpenCode replies reach Manager chat in more cases. A session that was sent the same text before and after `/new` is no longer left unlinked, and after you run `/new` in OpenCode the next message you send from Manager chat is followed into the new conversation. It never switches to a conversation that another session already owns, that started before your message, or when another OpenCode session in the same folder was sent the same text. If a session still has no link 30 seconds after you wrote to it, `runner.log` gets one line with the reason (no OpenCode database, no conversation rows in this folder, no row matching your text, or several matching conversations). Restart the runner to apply.

## 1.0.241

- Runner (`TM-1267`): starting a session on another machine that this runner is not paired with now fails with a clear "unknown machine <id>; known: ..." error instead of "busy". A paired machine that refuses because spawning is not allowed there reports the exact `manager-remote.toml` fix. New IPC method `chat.spawn_targets` tells the desktop app which machines are paired and whether the relay is up. `tmgr runner manager machine show` now explains that the serving machine needs `"spawn_challenge"` and `"spawn"` in `allow` for remote sessions. Restart the runner to apply.

## 1.0.239

- Chat (`TM-1265`): when the runner cannot read an agent's logs because log reading is off, the Manager chat room is flagged and shows "<Agent> replies need permission to read its local logs" (Claude Code, Codex, Antigravity, OpenCode), including when you chose Deny. The runner log and `tmgr attach` print one line with the reason and the command to turn it on (`tmgr usage consent allow`, plus `agy-allow` or `opencode-allow` for those agents). The flag travels only inside the end-to-end encrypted room list. Restart the runner to apply.

## 1.0.237

- Runner (`TM-1262`): Resume after a runner crash works for agy, Codex and OpenCode started with `--no-sandbox`. The runner now records each agent's own conversation id while the session runs (agy from its open session lock, Codex from its rollout file, OpenCode from its session table) and Resume passes it to the agent (`--conversation`, `resume`, `--session`). An id is never guessed when several sessions or conversations fit. Codex and OpenCode need log reading allowed (`tmgr usage consent allow` / `opencode-allow`); the id appears after the first message. Sessions that ended before this release have no recorded id. Restart the runner to apply.

## 1.0.236

- Decisions (`TM-1260`): an agent can withdraw a card it created when it filed it by mistake: `tmgr decisions withdraw <card> --reason "..."` or the MCP tool `withdraw_card`. The reason is required (up to 500 characters) and the owner sees it on the card as "Withdrawn by agent: <reason>". Only the agent that created the card can withdraw it, an answered card cannot be withdrawn, and a card with an owner message the agent has not read yet is refused until the agent reads it.
- Decisions (`TM-1260`): cards have a priority (`urgent`, `high`, `medium`, `low`). Set it with `tmgr ask --priority` or the `priority` field of `ask_owner`, change it later with `tmgr decisions priority <card> <level>` or the MCP tool `set_card_priority`. Desktop and phone sort the queue by it.

## 1.0.235

- Runner (`TM-1261`): OpenCode replies reach Manager chat again. The runner read tables that OpenCode 1.19 does not have; it now reads the real ones, keeps a reply whole when a message is queued while OpenCode is still answering, and does not replay an old session. Turn on the opt-in once with `tmgr usage consent opencode-allow`; a one-time note in the session room now tells you when OpenCode or agy mirroring is off. Restart the runner to apply.
- Runner (`TM-1261`): two Codex sessions started with `--no-sandbox` in the same folder no longer share one conversation. Each is tied to its own Codex rollout file, so the replies of the second session arrive in its own chat instead of the first one's. Restart the runner to apply.
- `tmgr usage consent` no longer tells you to run `consent allow` when reading is already allowed.

## 1.0.234

- Runner (`TM-1259`): relay calls reuse one keep-alive connection instead of a new TLS handshake for every call, so a slow network delays chat delivery far less. A failed call now names the kind of failure in runner.log, for example `relay unreachable (timeout)` or `relay unreachable (connect, os error 61)`, without the address. Restart the runner to apply.
- Runner (`TM-1259`): after a failed poll the runner retries within 30 s at most (it was up to 5 minutes), runner.log names the cause of each new poll failure and logs `chat relay: poll recovered after N failures` once polling works again. Restart the runner to apply.
- Runner (`TM-1259`): the rooms index no longer lists models for agents the relay index does not accept (`cursor-agent`, `aider`), so `rooms sync failed: invalid switch models` is gone and the desktop can tie this machine's rooms to it again. Restart the runner to apply.

## 1.0.233

- Runner (`TM-1259`): a desktop or terminal chat message the runner cannot store (no such session on this machine, or an id already used for different content) is now answered with a "not delivered" receipt carrying the reason, and runner.log records `chat relay: message not stored: <reason>`. Before, the message was dropped silently and the sender kept waiting. Restart the runner to apply.

## 1.0.232

- Runner (`TM-1244`): `opencode` now has a bypass mode. `tmgr run --agent opencode --mode bypass` (and New session in `tmgr attach` and the desktop Manager Chat) starts `opencode --agent build --auto`: every permission opencode would ask for, including `.env` reads and access outside the project, is allowed once; explicit deny rules still hold. It needs an opencode that has `--auto` (1.19.6 checked; an older opencode ignores the flag and keeps asking). Same gates as for Claude Code and Codex: the typed confirmation, the cloud approval for unattended runs, no manager writes into the session, and agent switch never carries it over. Restart the runner to apply.
- Runner (`TM-1244`): a run prompt that starts with `-` once invisible, control or bidi characters are removed is refused, as is a prompt that is empty after that. Before, such a prompt could reach the agent as a command-line flag (for example `--yolo` for opencode). Restart the runner to apply.

## 1.0.231

- Attach (`TM-1241`): `tmgr attach` run inside a desktop Terminal tab no longer squashes the tab. Attach used to list the shell it was running in, show it in a pane and resize that shell to the pane, which shrank its own terminal in a loop until only the header and status line were left. Attach now leaves the shell it runs in out of the session list, and `tmgr attach` without an argument picks another session (naming the current shell is refused).

## 1.0.230

- Decisions chat (`TM-1239`): the owner can reply to a specific message. `tmgr decisions` prints a `replying to: <quote>` line before the owner's message, and the event JSON carries `reply_to` and `reply_quote`. Phone chat answers sign `reply_to` when it is present; older phones keep working.

## 1.0.229

- Runner (`TM-1238`): the runner accepts a rename request for a session from a trusted desktop or phone device over the Manager Chat relay (`session_ctrl_req` with `op: "rename"`), so sessions on other machines can be renamed. The name goes through the same rules as a local rename (1 to 64 characters, no invisible characters, no duplicate name); the manager session cannot be renamed remotely. The rooms index now carries `session_rename`, which tells clients that this runner understands the request. Restart the runner to apply.

## 1.0.228

- Runner (`TM-1232`): terminal autocomplete. For shell sessions with the bundled shell integration, the runner suggests the rest of the command you are typing from your command history (ranked by folder, recency and exit code 0), from files and folders in the current folder, git branches after `git checkout|switch|merge|branch|rebase|cherry-pick`, scripts after `npm|pnpm|yarn|bun run`, and Makefile targets after `make`. Only the single completion is sent to the desktop, and nothing is ever run for you. Commands that look like secrets (tokens, keys, `export SECRET=...`, `Authorization` headers, URLs with credentials, `.env`-like lines) are no longer saved to the shell history and are never suggested; older entries are hidden too. Suggestions are off when the shell has its own autosuggestions (zsh-autosuggestions, ble.sh, fish), in full-screen programs, and when text sits right of the cursor. New IPC cap `shell_suggest.v1`; for a remote shell the target machine computes the suggestion and sends only that one completion. Restart the runner to apply.

## 1.0.227

- Runner (`TM-1234`): Claude session titles are read from the transcript only while log reading is allowed for Claude, and the scan stops when consent is revoked. The Antigravity (agy) title read is bounded: the title database is capped at 16 MiB and its journal at 4 MiB, the copy and query share a 100 ms budget, a failed read is not retried for 60 s, and leftover scratch files from earlier runs are removed. Restart the runner to apply.
- Runner (`TM-1234`): one strict session name policy against spoofing with invisible characters. Names set by rename, at spawn, by `shell.create`, from an agent title (claude, codex, agy) or from the folder drop control, bidi, zero-width, word-joiner, Unicode tag, variation-selector, soft-hyphen, Hangul-filler and other invisible or blank characters and collapse whitespace; a name with no visible width (empty, only combining marks or invisible characters) is refused on rename and spawn and ignored for auto naming. `Manager` followed by an invisible character is now the same name as `Manager`, so the duplicate-name check catches it. The attach sidebar, header and palette also clean names saved by an older runner. Restart the runner to apply.

## 1.0.226

- Runner and CLI (`TM-1229`): the desktop terminal layout is stored by the runner. `shell.layout.get` / `shell.layout.set` keep one JSON object (at most 64 KiB) in the runner folder, for the tmgr CLI and the desktop app only (new IPC cap `shell_layout.v1`); a stored file that is a symlink, too large or not a JSON object is refused instead of read. New `tmgr api list|describe|call` calls a fixed list of one-shot runner methods (runner status, sessions, shells, shell history, shell layout, shell revoke) over the runner socket and prints the JSON result; params come from the argument or from stdin with `-` (bounded to the IPC frame size), streaming `attach.*` methods are refused, and control, bidi and zero-width characters are escaped when the output is a terminal. Restart the runner to apply.

## 1.0.225

- Link (`TM-1229`): remote shells over `tmgr link`, off by default. `tmgr link scope <name> --allow-shell` lets that leader open, list, attach to (input and resize) and close shells on this machine, used by the desktop terminal's remote shells; `--deny-shell` turns it off and ends that link's live shells, and fails if the runner cannot confirm they are gone. A shell belongs to the exact link and trust generation that opened it: a scope change, revoke or re-enrollment makes it unreachable, and live attaches close on the next frame. Every shell request is audited on the follower, with opens and closes recorded by session; if the open cannot be audited the shell is killed and the request refused. `tmgr link list` (scope) and `tmgr link test` show whether shells are allowed. `tmgr link revoke` and `tmgr link remove` end the link's shells too and fail when that cannot be confirmed. Known limitation: if the runner loses the reply to a shell open and is down or unreachable right after, the follower can only warn that a shell may be left running; that shell stays bound to the link and generation and ends on revoke (cleanup journal: `TM-1233`). Restart the runner to apply.

## 1.0.224

- Runner (`TM-1229`): local shell sessions for the desktop terminal. `shell.create` starts your login shell (or a given command) in a PTY that survives the desktop window closing and reattaches with its scrollback. Shells report what is running through OSC 7501 (`working`, `done`, `blocked`, `error` with progress and messages) and, with the bundled bash/zsh/fish integration, through OSC 133 prompt marks: the runner keeps the cwd, the current input line, the running command and the last exit code, and stores a per-shell command history (`shell.history`, `shell.history.clear`). New IPC caps `shell.v1` and `program_status.v1`. Only the tmgr CLI and the desktop app may open, attach or read shells; `sessions.send` to a shell is refused. Restart the runner to apply.

## 1.0.223

- Runner (`TM-1226`): a session you did not name keeps following the agent's own title (including a rename made inside the agent) after resume, restore and fork, instead of freezing at the name it had. A name you give yourself, at start or with a rename, always wins, even when you rename a session back to the agent's default name such as `claude`. `agy` sessions are now named like the other agents: from the conversation title when `agy` log reading is allowed, and from the folder name while the session still has the default name (this folder naming also applies without that consent). A fork or resume that ends up with the same title as another session gets a numbered name (`Title 2`). Restart the runner to apply.

## 1.0.222

- Runner (`TM-1224`): the `tmgr artifact` hint is longer and now tells the agent to create an artifact itself for plans, reports and drafts, to read the latest version before changing it (the owner edits in the desktop), to write with `--expected-version`, to name the artifact in its reply and to read the `[artifact:<name> vN]` marker the desktop "Ask agent" button puts into a message. The Manager session now gets the hint too, may run `tmgr artifact` (`Bash(tmgr artifact:*)` added to its allowed tools), and `tmgr artifact` inside the Manager session reads and writes the Manager room instead of the session's own room. Custom profiles and `agy`, `cursor-agent`, `opencode`, `aider` still get no hint. Restart the runner and the Manager session to apply.

## 1.0.221

- Runner (`TM-1211`): the remote Manager `room` with `since` now returns the messages after the cursor, oldest first, up to `limit`, however far back the cursor is (the room file, not the 500-message window). A full page means more follow: ask again with the last id. Without `since` it still returns the latest messages. Restart the runner to apply.

## 1.0.220

- Runner (`TM-1209`): a remote Manager reply to a message more than 500 messages back is no longer refused with "reply target is not in this manager room"; the reply target is now looked up in its room without the 500-message window, like a local reply. Restart the runner to apply.

## 1.0.219

- Runner (`TM-1205`): add a short `tmgr artifact` hint to every `claude-code` (`--append-system-prompt`) and `codex` (`-c developer_instructions=...`) session the runner starts, so agents know the command exists without any CLAUDE.md or AGENTS.md edit. `agy`, `cursor-agent`, `opencode` and `aider` have no verified inline instruction channel and are skipped. Turn it off with `tmgr config set attach.artifact_hint false` (default `true`; read from the runner's own `XDG_CONFIG_HOME` or `~/.config/tmgr` on every new session). Built-in profiles only, not manager sessions. Codex's `-c developer_instructions` overrides a `developer_instructions` set in the user's codex config. Restart the runner once to pick up the new binary.

## 1.0.218

- Outbox v1 (`TM-1195`): add `tmgr outbox add | list | done | snooze | restore` CLI subcommands and `propose_reply` MCP tool backed by the atomic local Outbox store (`0700`/`0600` with `flock` and deep-link scheme validation), notifying running Desktop instances via `outbox.sock`.
- Runner / Policy (`#11558`, `TM-1187`): enforce manual-only `agy` automation policy and owner-only `agy` manager mode.

## 1.0.217

- fix(runner): Linux Landlock BitFlags operator order for `TMGR_ARTIFACT_SOCK` (#11565)

## 1.0.216

- Runner / CLI / Sandbox: enable `tmgr artifact list | read | write | versions | rollback` inside sandboxed agent sessions via a strictly session-scoped Unix domain socket (`TMGR_ARTIFACT_SOCK`) with per-session mutual HMAC auth, fail-closed method/room/author enforcement, runner-scoped fallback for 104-byte `sockaddr_un` limits, literal macOS Seatbelt / Linux Landlock rules, and race-free exit gating (#11565). Restart the runner to apply.

## 1.0.215

- Runner / IPC / Chat Relay: detect live interactive PTY confirmation and approval dialogs across all 6 built-in agents (`claude-code`, `codex`, `agy`, `opencode`, `cursor-agent`, `aider`), surface them on `RoomInfo` / `RoomEntry` (`active_dialog`) with proactive `RoomsWake` and strict `ROOMS_MAX_BYTES` shedding, and resolve them race-safely via local IPC (`chat.resolve_dialog`) and E2E encrypted `session_ctrl_req` (`op: "resolve_dialog"`) with ABA-safe occurrence generation, atomic verify-to-PTY-enqueue, pending-input fencing, and `PermitCard` precedence (#11509). Restart the runner to apply.

## 1.0.214

- Runner / CLI / Chat Relay: add Project / Folder Picker v2 (`tmgr-ipc` folder ops, `folder-pins.toml` pinning, safe `mkdir` and sibling worktree creation, E2E encrypted `folder_req` / `folder_res` relay RPC with `RoomsIndex.folders` capability detection, and 3-tab `Projects` / `Browse` / `Worktrees` TUI folder picker in `tmgr attach`) (#11557). Restart the runner to apply.
- Runner / Chat Relay: add full remote session feature parity (`session_ctrl` RPC for remote stop, question dismissal, switch agent/model discovery, and session metadata) (#11556). Restart the runner to apply.
- CLI: bring `tmgr run` interactive mode to full parity with `+ New session` (word-wrapped command preview, updated PTY fixtures).
- Runner / Handoff: universal cross-agent session conversion and pre-spawn staging for reliable switching across agents (#11555). Restart the runner to apply.

## 1.0.213

- Runner / CLI / Chat Relay: add versioned per-room Manager Chat Artifacts (`tmgr artifact list | read | write | versions | rollback`, `chat.artifacts.v1` local IPC, and E2E encrypted `artifact_req` / `artifact_res` relay sync with immutable version history, SHA-256 integrity checks, non-destructive rollback, and clickable artifact-update chat cards) (#11552). Restart the runner to apply.

## 1.0.212

- Runner / Link / CLI: restore full agent catalog (`claude-code`, `codex`, `opencode`, `agy`, `cursor-agent`, `aider`), `Approvals` / `Rewind` switches, verbatim remote task keys, and `tmgr link scope --agents all` in `tmgr attach` `+ New session` for remote machines, plus `chat.propose_remote_spawn` for Desktop Manager Chat (#11551). Restart the runner to apply.
- Runner / CLI: add `tmgr questions ignore-all`, `chat.dismiss_question` / `chat.dismiss_all_questions`, and room-level open questions pocket counts so stale questions can be dismissed individually or in bulk (#11550). Restart the runner to apply.
- Chat Relay: persist remote rooms index snapshots cleanly across reconnects (#11548).

## 1.0.211

- CLI: `tmgr self-update` now automatically restarts a running `tmgr runner` using the newly installed binary and prints runner status (`--no-restart` opts out) (#11543).
- Runner / IPC: expose unsent terminal drafts (`terminal_draft`) on rooms and add `chat.submit_draft` / `chat.clear_draft` actions so Desktop Manager Chat can send, move, or clear stuck drafts (#11542).
- Runner: prevent multi-line reply pastes from sticking unsent in `agy` and `Codex` (fix working-footer `esc to cancel` false positive, expand tall prompt-box framing, add anchored scrolled-echo fallback, scale multi-line paste settle delay with screen-quiescence wait, and add bounded single post-submit retry with strict anti-double-send guards) (#1119). Restart the runner to apply.

## 1.0.210

- Manager Chat / Runner: authorize mobile Switch Agent requests over the encrypted relay using P-256 signed `switchok` commands (`tmgr-switch:v1`), durable idempotency/replay ledger, targeted `switch_result` receipts, and `RoomsIndex` switch capability advertisement (#11501). Restart the runner to apply.

## 1.0.209

- Runner: ignore echoed user input during post-typing dialog detection so messages containing dialog keywords are submitted instead of stuck in the input box (#11540). Restart the runner to apply.
- Manager Chat: tool calls from Codex, Antigravity CLI (`agy`) and OpenCode now show what they do (shell command, file path, patch file list, search query, MCP arguments), masked for secrets and cut to 200 characters, like Claude Code already did; thinking and tool output stay hidden, and `agy` still needs `tmgr usage consent agy-allow` (#11539). Restart the runner to apply.

## 1.0.208

- Secret Drop: send one-time secrets and files via sealed `secret_cap` capabilities and metadata-only `chat.v1` cards backed by pinned native `tmgr-onetime` client (#11510). Restart the runner to apply.
- Manager Chat: switch local agent sessions with confirmed model handoff (#11501) and show/change Codex reasoning effort (#11499). Restart the runner to apply.
- Release CI: harden CLI and Desktop release workflows with timeouts, retries, and failure alerts (#11526).

## 1.0.207

- Runner: auto-detect Codex CLI session names from `session_index.jsonl` (`thread_name`) with consent gating, UUID verification, and symlink safety, without overwriting explicit manual renames (#11493). Restart the runner to apply.
- Manager Chat: deliver OpenCode replies and live tool activity in Manager Chat (#11494). Restart the runner to apply.
- Decisions: add `tmgr decisions drain` with `--ack`, `--expire-older-than`, `--pickup`, and `--reassign` plus race-free pending-delivery guards (#11530).

## 1.0.206

- Runner: handle `CSI Ps Z`/`I` (CBT/CHT) tab-stop cursor moves, normalize `vt100` pending-wrap on vertical moves/restores (fixing cursor 1-line drops), clamp pending-wrap cursor in snapshots and DSR, and translate missing cursor CSI/ESC sequences (`HVP`, `HPR`, `VPR`, `HPA`, `SCOSC`/`SCORC`, `IND`, `NEL`) (#11534, #1093). Restart the runner to apply.
- Manager Chat: stream live tool-call activity from local and remote runners (#11504), and steer queued Antigravity CLI (`agy`) messages immediately via `Alt+M` (#11533). Restart the runner to apply.

## 1.0.205

- Manager Chat: unwrap `<USER_REQUEST>` XML tags and strip `<ADDITIONAL_METADATA>` / `<SYSTEM_MESSAGE>` wrappers from Antigravity CLI (`agy`) `USER_INPUT` transcript entries so owner messages dedupe cleanly without duplicate raw-XML bubbles, direct terminal prompts display clean text, and system/metadata-only turns are skipped (#11505). Restart the runner to apply.

## 1.0.204

- Runner & CLI attach: prevent torn mid-frame snapshots and jumping text when typing in `agy` (Antigravity CLI), especially with an active swarm footer — adds DEC 2026 synchronized output support, bounded mid-frame snapshot deferral, and atomic `BeginSynchronizedUpdate`/`EndSynchronizedUpdate` draws in `tmgr attach` (#11523). Restart the runner to apply.

## 1.0.203

- Manager Chat: Antigravity CLI (`agy`) sessions now mirror replies and live tool-call activity (tool names only; arguments, thinking, and tool output are never exposed) on Desktop and iPhone after explicit opt-in via `tmgr usage consent agy-allow` (`agy-deny` revokes it) (#11505). Restart the runner to apply.

## 1.0.202

- Runner: the `agy` (Antigravity CLI) profile now supports `bypass` permission mode via `--dangerously-skip-permissions`, fixing `+ New session` and `tmgr run --agent agy --mode bypass` (#11524). Restart the runner to apply.
- Includes the 1.0.201 Manager Chat reply context changes (1.0.201 was not published due to macOS runner capacity).

## 1.0.201

- Manager Chat replies now include the referenced message and author in the input delivered to Codex and other agents. Replies sent from the phone or Desktop keep the original chat text unchanged. Restart the runner to apply.
- A Desktop Manager on one machine can reply to a Manager message on another paired machine. Update and restart the runner on both machines.

## 1.0.200

- Manager chat now shows live tool names for Codex sessions, including tools invoked through `functions.exec`. Command arguments and tool output stay out of activity cards. Restart the runner to apply.

## 1.0.199

- Messages sent to a working Codex session from Manager now steer its current turn instead of going into `Queued follow-up inputs`. Restart the runner to apply. Messages already in Codex's queue still need to be submitted from Codex itself.

## 1.0.198

- Manager chat now reads replies from long-running Codex sessions on macOS even when newer Codex sessions use the same folder. Restart the runner to apply.

## 1.0.197

- The runner keeps a completed tool call visible in Manager chat long enough for the phone to receive and display it. Restart the runner to apply.

## 1.0.196

- A Manager reply no longer shows twice in the Manager room when the agent posts it with `post_message` and the same reply is also mirrored from its transcript, even if one copy has different markdown emphasis, line wrapping, a trailing `Notify:` line or one extra short line. Restart the runner to apply.

## 1.0.195

- Claude Code question pickers (`AskUserQuestion`) now show in the TMGR Manager chat as poll cards. An answer from the desktop app or the phone is typed into the session by the runner, one key at a time, and checked on screen after every key; the card then shows the result. This works only when reading Claude Code transcripts is allowed (`tmgr usage consent`), and for Claude Code sessions only. A picker that is not in the foreground pane shows as "open the pane to answer".

## 1.0.194

- Session chats again show the agent's replies when Claude Code agent teams or a nested `claude` write their own transcripts next to the session's: the runner now follows the session's own conversation (from Claude Code's pid file) instead of the newest file.

## 1.0.193

- Manager replies no longer show twice in the Manager room (desktop, phone, attach).

## 1.0.192

- Dangerous permission cards can be answered from a Mac with Touch ID. A desktop on TMGR 0.9.216 sets up a Touch ID key in the Encryption tab and sends it to your runners; approve it on the runner host with `tmgr runner manager presence-keys approve <device_fp> <key_fp>`. `tmgr runner manager presence-keys list|revoke` show and remove approved keys.
- A newly created `permit.toml` lets approved desktops answer dangerous cards with Touch ID. Existing files are left as they are.
- Touch ID approvals are not yet verified on real hardware; the phone and `tmgr attach` keep working as before.

## 1.0.191

- A runner paired again on the same machine takes that machine over. Phones, the desktop app and `tmgr attach` move its chat rooms to the new runner while the old runner's removal is still pending, so replies from the re-paired runner arrive instead of being refused as a room conflict.

## 1.0.190

- `tmgr device pair` pairs `tmgr attach` as a chat device of its own. Approve it from the desktop app or the phone. After that, attach can write into sessions on your other machines, not only this one. `tmgr device` shows the status, `tmgr device unpair` removes it.
- If the pairing login lacks the `chat:devices` scope, `tmgr device pair` offers to sign in again with it.
- The device key is kept only in the OS key store (Keychain or Secret Service). Without one, pairing is refused.
- When the terminal is removed from another device, attach stops sending to remote sessions and says to run `tmgr device pair` again; pairing replaces the old device in one step.
- Relay errors show the real HTTP status and a short, cleaned-up message.

## 1.0.189

- Permission dialogs in your sessions (Claude or Codex asking to run a command or edit a file) now also show as cards in the TMGR Manager chat. You can answer them from the phone (Face ID) or from the desktop app; the runner checks each signed answer against the dialog still on screen before it presses a key.
- A desktop may answer only safe cards by default. Cards with a warning or a danger flag need the phone or `tmgr attach`. Set `desktop_may_answer` to `none`, `safe` or `all` in `permit.toml` in the runner directory to change this.
- An expired card can be refreshed from the phone or desktop while the dialog is still open.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.188

- Fixed: delivery receipts for Manager chat messages arrive in about 2 seconds instead of hanging for up to 15 seconds while an agent is working.
- Fixed: a re-paired runner takes over its machine, so the old pairing no longer shadows it.
- Fixed: a removed runner no longer blocks the chat.
- Fixed: revoking a device works even when the cleanup request is refused.
- Fixed: a send that hits the rate limit is retried after the time the server asks for (Retry-After).
- Fixed: Codex sessions started without the sandbox now mirror their replies to the Manager chat.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.187

- Added: Manager chat knows the new "Terminal" device kind, ready for terminal devices in a later release. A terminal can send owner messages to your sessions and the Manager and receives their replies, but it cannot approve other devices.
- Changed: a runner or terminal can no longer remove another device; only a desktop, a phone or the device itself can. A first (root) device whose kind is not known yet still counts as a desktop.
- The runner advertises in its rooms index that it accepts terminal input. Older desktop and phone apps do not see terminal devices.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.186

- Fixed: a Bash approval asked by a Claude subagent ("Bash command · from the <name> agent") now shows up as a permission card. The card names the subagent.
- Fixed: a Bash approval with a warning line under the command (for example "A nested command in this command can't be checked before it runs") shows up as a permission card. The warning is shown in red, and approving it needs a second confirmation; "always" is not offered.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.185

- Changed: messages from the Manager chat, the phone and mentions no longer wait for the agent's turn to end. They are typed right away, including while the agent is working. A message waits only when the session shows a dialog (an approval or a question), when its input box holds text you have not sent, or when the session is still taking earlier input. Two messages sent quickly go in one after the other.
- Changed: Aider and sessions without a profile still wait while the agent is working. The Manager says "Queued: this agent can't take input mid-turn, sends when its turn ends".
- Changed: the Manager shows the real reason a message is waiting instead of a generic "waiting for the session prompt".
- Changed: a mention that is waiting for its answer is no longer cancelled when the runner types a newer mention into the same session; only your own typing in `tmgr attach` interrupts it.
- Added: the runner log notes a message stuck at the front of the chat queue for any session state except a dialog, with the gate reason.
- OpenCode, Agy and Cursor Agent receive messages mid-turn with Enter; this is not checked on a real session yet.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.184

- Fixed: an agent running without the sandbox can open an image you paste in `tmgr attach`. It used to fail with "Operation not permitted".
- Fixed: an agent running without the sandbox can open files attached to a chat message.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.183

- Fixed: when Codex asks to approve a file edit, the chat shows it as a dialog and no longer types your message into it.
- Fixed: a chat message is not typed into Claude Code's file-write approval dialog.
- Changed: a message sent while Codex is working is submitted with Tab, so Codex queues it for its next turn.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.182

- Faster: chat messages sent a few seconds apart reach the agent sooner. The runner used to wait a fixed 5 seconds after each message before typing the next one; it now waits until the agent has redrawn its screen, usually under a second.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.181

- Added: a manager on one machine can ask another paired machine to start a session without the sandbox. This works only when the asking manager itself runs unrestricted and you approve the card, which shows "sandbox off".
- Changed: agent writes from a paired machine's manager are delivered without a Send card, and each one leaves an audit note in the manager room.
- Fixed: a message from a desktop that the machine does not trust now comes back as failed instead of disappearing.
- Fixed: your own messages from the desktop or phone reach the agent without the untrusted-device warning.
- Fixed: a device with a pending revoke no longer receives runner chat output.
- Fixed: mentions relayed from a device that is not yours stay marked untrusted.

## 1.0.180

- Fixed: Manager chat messages from a phone or desktop whose clock is off by more than 5 minutes were silently dropped by the runner, and the runner's replies were dropped by that device. Clocks may now differ by up to 31 days. The runner learns each device's clock offset and converts message times to its own clock, so freshness checks still work.
- Replay protection is kept: each message is accepted once, including after a runner restart, and a message pushed out of the runner's 5000-entry history cannot be replayed.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.179

- Fixed: the Manager said "Queued: the agent is busy" forever for an idle session whose input box sat above a tall footer (many background tasks). The runner now finds the input box and types the message.
- Fixed: the runner never types over text you left in a session's input box. The Manager says "Waiting: the input box has unsent text" until the box is empty.
- Fixed: a session that is idle but not at its prompt (an open menu) is no longer reported as busy.
- Added: your phone gets delivery receipts. A message that has to wait shows as queued with the reason, then as delivered or failed. Needs the matching TMGR app update.
- `tmgr attach` input is unchanged.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.178

- Fixed: chat messages sent from the phone or another computer while the agent was busy were lost if the runner stopped or restarted before typing them. The runner now saves its chat queue to disk and types each message exactly once after a restart.
- Faster chat: an agent's reply reaches your other devices in about a second (was about 3 seconds), and a burst of messages sent while the agent is busy is typed as one turn instead of one message every few seconds (20 messages: about 9 seconds, was about 110).
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.177

- Added: files and photos you attach in the Manager chat reach the agent. The runner accepts them only from your trusted phone and desktop, checks each file against its sha256, copies it into the session's `tmgr-attachments` folder and lists its path in the agent's turn. A file that did not arrive is listed as "(not received)". Limits: 6 MiB per file from the phone, 25 MiB from the desktop on the same machine. Files are end-to-end encrypted; the server never sees their content.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.176

- Fixed: replies and session updates from the runner stopped reaching the desktop on other machines when the phone app had not been opened for a while. The runner sent the session list to the phone every few seconds while it changed; with the app in the background these piled up until the phone's relay queue was full, and then every message the runner sent to your devices was refused. The session list now goes only to devices seen in the last 3 minutes, and a device that comes back gets the current list once.
- Fixed: a desktop or phone whose relay queue is full no longer blocks a message to your other devices. It is skipped, and the runner log says so (search `runner.log` for `skipped mobile` or `skipped desktop`).
- A message that waits in the runner queue now says why: the agent is busy with a turn, a dialog is open in the session, or the session prompt has not appeared yet.
- Faster delivery: the runner checks for new chat messages every second while it has live sessions, and every 5 seconds after 2 minutes without any.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.175

- Fixed: a message you send from the desktop to a session on another machine could vanish or arrive a minute late. The runner now keeps the order of later messages when one cannot be opened (for example because the clocks of the two computers differ by more than 5 minutes), waits 15 s instead of 60 s on a real gap, and writes the reason for every dropped message to the runner log (`~/Library/Application Support/dev.tmgr.cli/run/runner.log` on macOS; search for `chat relay`). No message text is logged.
- Added: the runner tells the desktop that sent a message what happened to it (typed into the session, queued while the agent is busy, or not delivered with a short reason). Showing these states needs the matching desktop version; older desktops ignore them. Phones get none yet.
- Changed: a message the runner cannot store is retried, and one it can never accept is dropped after telling the sender, so it no longer blocks the messages behind it. Not-delivered notes now point at the message they refer to.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.174

- Fixed: chat messages from your phone or desktop to a Codex session no longer wait in the queue when Codex shows `← for agents · ? for shortcuts`, `? for shortcuts` with the mode label right after it, or no shortcuts hint at all (narrow terminal, crowded footer). An empty `›` prompt row now counts as idle; a draft you typed still holds the message back.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.173

- Changed: a manager session can no longer stop or type into another session on its own. `send_to_session` and the new `stop_session` tool create an approval card ("Requested by session X", with the text for a send); the runner acts only after you approve it on the desktop. Deny or expiry does nothing. Cards are signed and checked like spawn cards, so forged, replayed, edited or wrong-kind cards are refused.
- Changed: a send from a manager on another machine also needs an approval card on the target machine. Send text is limited to 8 KiB.
- Note: your own Stop and input from the desktop or CLI work as before, without a card. The phone cannot approve stop or send cards yet; approve them on the desktop. `stop_session` only stops sessions on this machine.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.172

- Added: @mentions to a follower machine's manager. From the CLI or desktop on the leader, `@<machine>` asks that machine's manager; the follower queues the question into its manager chat as untrusted data and the leader posts the manager's reply back. Phone mentions to follower machines are refused, and so are asks into an unrestricted follower manager.
- Added: `tmgr chat remote policy` and `tmgr chat remote allow-ask <machine> on|off` on the follower. Turning asks on asks for the follower PIN and works only from a terminal outside any agent session; the desktop Manager can only turn asks off.
- Changed: a leader that is not allowed to ask keeps the other operations it had. An older `manager-remote.toml` lets no leader ask until you allow it.
- Note: after this version writes `ask_from` into `manager-remote.toml`, an older CLI cannot read that file and refuses every leader. Do not downgrade the follower below this version.
- Update the CLI on both machines, then restart the runner (`tmgr runner restart`).

## 1.0.171

- Added: live tool activity in the phone's Manager tab. While a Manager chat is open on your paired phone, the runner sends what each running tool call does (tool name, a short redacted summary, the last calls) end-to-end encrypted over the chat relay. The server only relays ciphertext and never sees the content.
- The phone asks for activity only while the screen is open and "Show tool activity" is on; the runner stops sending 150 seconds after the last request, at once when you leave the screen, and clears the phone when transcript-reading consent is withdrawn. Only your own verified phones get it.
- Update the CLI, then restart the runner (`tmgr runner restart`).

## 1.0.170

- Fixed: chat messages from your phone or desktop no longer stay "Queued" while the agent shows a grey placeholder or prompt suggestion on an empty prompt (Claude Code "Try …" suggestions, Codex "Ask Codex to do anything"). Dim text on the prompt row now counts as an empty input; the suggestion is never accepted or sent, your message is typed instead. Text you really typed still holds the message back.
- Fixed: Codex counts as idle when its footer shows notices after "? for shortcuts" (for example "⚠ 3 warnings · f2 to view").
- The runner log now says once why a session is not at its prompt (a dialog, not idle, input still settling or queued).
- Also contains the runner and relay part of tool activity for paired phones (TM-1071).
- Update the CLI, then restart the runner (`tmgr runner restart`).

## 1.0.169

- Changed: an unrestricted manager now takes chat messages that you type on your own paired phone or desktop; they are delivered with the relay label. Messages from other machines' managers, followers, agents and devices that are not your verified phone or desktop are still refused, and so is a device whose revoke has arrived.
- Update the CLI, then restart the runner (`tmgr runner restart`).

## 1.0.168

- Added: the runner sends what each tool call of a manager chat session does (the Bash command, file path, search pattern, URL, MCP arguments) and, for listing and build commands, the first lines of the output, to the local desktop Manager only. Nothing is sent to the relay or the server.
- Security: this is sent only while transcript-reading consent is granted. Secrets (tokens, keys, passwords, Authorization headers, connection strings) are masked in the runner and every line is cut to 200 characters; output is never sent for file reads, edits, web fetches, MCP tools or commands that could print secrets.
- Update the CLI, then restart the runner (`tmgr runner restart`).

## 1.0.167

- Added: @mentions between chats. In the `tmgr attach` chat pane, type `@` at the start of a message to pick another local chat. The runner types the question into that chat, waits for the answer and posts it back as a reply. Nothing reaches your own agent until you run `:add`, which adds the reply to its context as data, not instructions. Bypass and no-sandbox targets need a `y` confirmation, and unrestricted chats never take an added reply.
- Mentions sent from your paired phone or desktop over the relay are routed only for your own trusted devices. They are labelled as coming from your phone, and replays or messages older than 10 minutes are refused.
- Update the CLI, then restart the runner (`tmgr runner restart`).

## 1.0.166

- Added: the runner reports a session with an open agent question as `asking` in the room list, so the desktop Manager lists it under "Needs you". Only the state is sent, never the question text, and only while transcript-reading consent is granted.
- Update the CLI, then restart the runner (`tmgr runner restart`).

## 1.0.165

- Added: the desktop Manager can approve, edit or reject a spawn card proposed by the local manager. The runner accepts these decisions only from the local desktop app, checks that the request matches the card exactly, and runs only what was approved. An edit closes the card and issues a new one, which must be approved again; the folder must be trusted, and an edit cannot switch to bypass mode.
- Fixed: a card that was approved but whose session then failed to start is reported as failed (not rejected), also after the desktop reloads.
- Update the CLI, then restart the runner (`tmgr runner restart`).

## 1.0.164

- Added: the runner streams live tool activity (the current tool and the tools used so far) of a manager chat session to the local desktop Manager only. Nothing is sent to the relay or the server.
- Security: activity is sent only while transcript-reading consent is granted, shows a program name or file base name, never arguments or paths, and ends with an idle event when consent is revoked or the turn ends.
- Update the CLI, then restart the runner (`tmgr runner restart`).

## 1.0.163

- Fixed: `tmgr chat join` with a login that lacks the `chat:devices` scope no longer ends in a bare 403. It says what is missing and prints the `tmgr login --scopes ...` command that fixes it.
- Added: the runner reports each session's model in the room list, so the desktop Manager can show it in the session header.

## 1.0.162

- Added: `tmgr link chat-enroll <follower>` enrols a follower machine into this machine's manager chat over `tmgr link`. The join code is read from stdin, never from the command line. The follower's runner then shows up as a sub-manager with its sessions on your desktop and phone, with `list`, `read`, `room`, `ask` and `send` allowed for this leader.
- Added: a follower allows chat enrolment by default for a leader it trusts. `tmgr link trust --no-chat-enroll` and `tmgr link scope <leader> --chat-enroll false` turn it off; turning it back on needs a terminal.
- Security: a follower binds the chat to the first leader machine that enrols it and refuses a different one. Enrolment is refused if it would widen what other machines in `manager-remote.toml` may do; edit that file by hand in that case. A machine cannot enrol itself.
- Update the CLI on the leader and on each follower, then restart the runner (`tmgr runner restart`).

## 1.0.161

- Changed: a message sent to the Manager or a session that is not at its prompt is no longer refused with "busy". The runner queues it per chat (up to 20 messages, for up to 30 minutes), types it in order when the session is back at its prompt, and says why when it cannot (no manager running, session exited, queue full, expired, cancelled). Queued messages are kept in memory only, so a runner restart drops them.
- Fixed: sessions of agents without an idle-prompt pattern (aider, Cursor Agent, Agy) were always treated as busy; they now count as at their prompt after 5 seconds of quiet.
- Restart the runner after updating (`tmgr runner restart`); running sessions do not need to be restarted.

## 1.0.160

- Added: `tmgr chat join --json` prints the runner's chat identity (`id`, `device_id`, `fp`, `already_joined`) as its first line, so the desktop app can pair its own machine's runner in one step.
- Added: the runner sends a sealed list of its rooms (manager and sessions) to your trusted desktop and phone, and a short history of recent messages to a newly paired device. The server cannot read either.
- Changed: a new `manager-remote.toml` without an `allow` list now permits `list`, `read` and `room`.
- Restart the runner after updating (`tmgr runner restart`).

## 1.0.159

- Security: text that reaches an agent from outside this machine is now marked as relayed. Messages from the phone or another device through the chat relay, and `send`, `ask` and spawn prompts from a manager on another machine, arrive inside a block that names the source and the sender and asks the agent to check risky actions with you. Control and invisible characters are removed from that text. Text you type on this machine is unchanged.
- Security: an unrestricted manager (`tmgr manager start --unrestricted`) no longer takes relayed input. A phone message to it is kept in the chat with the note "Not delivered: an unrestricted manager takes input only from this machine's keyboard", and `ask` and spawn cards from other machines are refused while it runs. A normal manager and other sessions still get phone messages, with the marker.
- Security: a new follower PIN must be at least 12 characters and is stored with a stronger hash. An existing shorter PIN keeps working for links; `tmgr link pin status` suggests setting a longer one. Starting an unrestricted manager needs a PIN of at least 12 characters and says how to set one; a short PIN there does not count as a failed attempt.
- Security: `pin.toml` must be a regular file owned by you and not readable by other users. Otherwise the PIN is refused with a hint; `tmgr link pin set` writes a new private file.
- Restart the runner after updating (`tmgr runner restart`); running sessions do not need to be restarted.

## 1.0.158

- Fixed: messages the Manager and the chat sent into a session were not always submitted: the text and the Enter key arrived in one burst, and Codex took the Enter for part of a paste and added a new line instead of sending. The runner now writes the text first and presses Enter separately a moment later.
- Restart the runner after updating (`tmgr runner restart`); running sessions do not need to be restarted.

## 1.0.157

- Fixed: replies of the manager that it wrote in its terminal instead of calling `post_message` did not show in the Manager chat; they appeared only in a separate "manager" session room. They now appear in the Manager chat, and the manager's own session no longer has a second room in the list. Terminal replies are not shared with other machines through the `room` operation of the manager RPC.
- Restart the runner after updating (`tmgr runner restart`); running sessions do not need to be restarted.

## 1.0.156

- Fixed: the runner crashed when a client started a session from a terminal that reports no window size (0 columns and 0 rows), for example a script or a pty without a size. A wide character such as an emoji or a Chinese character on the one-column screen made the screen parser panic. Because the size was saved with the session, the runner crashed again when it re-adopted the session after a restart, and kept doing so.
- A size of 0 now means "unknown" and becomes 80x24, and every size has a minimum of 2x2. This applies to starting, resizing, attaching and re-adopting sessions, including sessions saved with a bad size by an older version.
- Restart the runner after updating (`tmgr runner restart`); running sessions do not need to be restarted.

## 1.0.155

- New: `tmgr manager start --unrestricted` runs the manager without the sandbox and in bypass mode, so it can work on your whole machine. It is for you at the keyboard: it is refused inside an agent session and without a terminal, works only with Claude Code, and needs the follower PIN (`tmgr link pin set`) and a typed confirmation after a warning.
- Warning: an unrestricted manager runs as you. It can read and change any of your files, use your SSH keys and credentials, and run any command without asking. It can also type into sessions that are in bypass mode or run without the sandbox, which a normal manager cannot.
- macOS only: on other systems it is refused, because there an unsandboxed session is not fenced off from the runner.
- Its tmgr tools keep the other manager limits: it still cannot start sessions without the sandbox or other managers, starts bypass sessions only with a card you signed, cannot type into itself, into sessions started for a link, team or queue workers, or exited sessions, and cannot switch the agent of bypass or unsandboxed sessions. Remote managers on other machines never get this permission. These limits cover only its tmgr tools: from its own shell it can run any program, start agents itself and change files other sessions use, and changes it makes to your files, settings or shell can outlive the session.
- It applies to that one manager session only: starting the manager again without the flag gives the sandboxed, ask-mode manager. There is no `--yes`.
- Text the manager reads from sessions, rooms or files, and messages you or your phone send to it, can steer it. Starting it from the phone is not possible.
- Fixed: a manager tool call could rarely fail with "manager spool: No such file or directory" because the runner removed a request while it was still being written.
- `tmgr manager status`, `tmgr agents` and `tmgr attach` mark an unrestricted manager as UNRESTRICTED. Restart the runner after updating.

## 1.0.154

- Fixed: the Manager window and `tmgr attach` chat showed empty rooms for sessions started with `--no-sandbox`. The runner could not tell which conversation file belonged to such a session. It now finds it through Claude Code's own session file, so the last 30 turns appear and new turns keep arriving. Codex sessions started with `--no-sandbox` still show no history unless they were resumed by id.
- If reading a session's history fails, the runner now tries again instead of marking the history as done and leaving the room empty.
- New: sessions get useful names on their own. A session still named `claude` or `codex` takes the title Claude Code gives its conversation, or the name of its folder until a title exists. Sessions in the same folder are numbered (`app`, `app 2`). Names follow the title when it changes. A name you set with `tmgr rename` or in attach is never changed. Codex sessions use the folder name.
- Changed: `tmgr manager start` without `--cwd` now starts the manager in its own private folder next to the runner's folder, instead of the folder you ran the command from, so a large projects folder no longer blocks it. `--cwd` still picks another folder.
- Fixed: when the manager's folder is too large to check, the message no longer suggests `--no-sandbox`, which the manager does not accept. It suggests `--cwd <folder>`.
- Note: the real command for phone spawn keys, mentioned in 1.0.151 as `tmgr runner manager spawn-keys`, is `tmgr manager spawn-keys list`, `approve <device_fp> <spawn_key_fp>` and `revoke <device_fp>`.
- Restart the runner after updating (`tmgr runner restart`); running sessions do not need to be restarted.

## 1.0.153

- Remote spawn and switch for the top manager: on a paired machine the top manager can now propose a session with `propose_spawn` and `machine`. The card goes into that machine's Manager chat room, says it was proposed by the top manager on that machine and shows the full prompt. After you approve it on your phone, the top manager starts it with `spawn_session`, the same arguments and the card's `card_id`. Nothing starts without your approval, and the target machine checks it.
- `switch_agent` with `machine` switches a session on that machine, but only a session started from the top manager's own approved card.
- Every remote operation still needs the target machine to allow it in `manager-remote.toml` (`spawn_challenge`, `spawn`, `switch`). The default allows only `list` and `read`. The allow list applies to every paired machine, not to one sender.
- A remote prompt is limited to 1000 bytes and may not contain control, zero-width or text-direction characters. A remote spawn never takes an approval in the request, never runs without the sandbox and never starts a manager session.
- `spawn_session` now says "this card has expired or is closed; propose the spawn again" for a card that can no longer start, and keeps "this card is not approved yet" for a card still waiting for you. If a session fails to start after approval, the card says why.
- Known: a remote card can no longer be used after the target runner restarts; ask for a new card. While a remote spawn or switch runs, the target machine answers other manager requests after it finishes.
- Update both machines and restart their runners.

## 1.0.152

- New: `tmgr runner objects allow <folder>` lets a sandboxed session start in a very large folder, such as a workspace with many repositories, which was refused with "too large to check for shared git object files". It skips only that one check, and only for exactly that folder. Everything else in the sandbox stays on.
- `allow` is for you at the keyboard on the follower: it is refused inside an agent session and needs the follower PIN (`tmgr link pin set`) and a typed confirmation. Before it adds the folder it walks the whole folder (this can take minutes) and refuses if any file in it is also linked from outside the folder; it lists those files. Links made later, for example with `git clone <inside> <outside>` or `cp -al`, are not checked again at start, so clone with `--no-local`. A leader that is allowed to start sessions in an exempt folder gets the exemption too.
- Also: `tmgr runner objects list` (marks entries whose folder was replaced), `deny <folder>` (running sessions keep what they started with) and `check <folder>` (measures without changing anything). Every change is written to the link audit log, and a start that used an exemption is noted on the session.
- The refusal text for a too-large folder or for shared git object files now names this command and the `--no-sandbox` way out.
- Restart the runner after updating so it knows the new commands.

## 1.0.151

- Spawn approval from the phone: when a manager proposes a session with `propose_spawn`, the card now goes into the Manager chat room. A paired phone that has an approved spawn key can sign it. The runner checks the signature and posts "Approved on your phone. Starting the session.". The manager then starts the session with `spawn_session` and the card's `card_id`, using exactly the proposed arguments. A retry returns the same session. A card that is not approved within 5 minutes closes with "Not approved: the card expired". Phone-side signing ships with the mobile app; until then nothing changes for you.
- Approvals only come from devices that joined as a phone. One device can have at most 4 answers waiting at a time.
- A manager can have at most 4 open spawn cards (8 in total with the cards you request yourself), so a looping manager cannot use up your budget.
- New: `tmgr runner manager spawn-keys list`, `approve <device_fp> <spawn_key_fp>` and `revoke <device_fp>` show and manage the phone spawn keys this runner trusts. A revoked key is refused if offered again. A new key from the same phone waits for approval.
- Known: approvals that have not been used yet are lost when the runner restarts. Approve the card again. A keys file with revoked keys cannot be read by an older runner, so do not downgrade after revoking a key.
- Restart the runner after updating.

## 1.0.150

- Fixed: the Manager window and `tmgr attach` chat now show what a Claude Code or Codex session said and what you typed to it, not only its replies. Your prompts appear as "You". The last 30 turns of each session are filled in when the runner first reads the session, so a long-running session no longer looks empty until its next reply.
- Sessions that were already running get that history once, the first time the updated runner reads them. Restart the runner after updating (`tmgr runner restart`); running sessions do not need to be restarted.
- Messages you send from chat are not shown twice. A prompt that another program types into a session (the manager, `tmgr runner send`) also shows as "You".
- Known: a prompt that starts with `<` is treated as system text and is not shown.

## 1.0.149

- Fixed: when a follower refuses to start a session, `tmgr attach` on the leader now shows the follower's reason instead of "did not answer; the session may have started", and the link stays up. The refusal for a folder that is too large to check, or that has git object files linked from another place, now says how to continue: use a smaller folder or fix the objects, or start with `--no-sandbox` (needs the PIN; on the follower run `tmgr link scope <leader> --allow-no-sandbox on`). The text is no longer cut at 200 characters.
- Changed: `tmgr runner run --on` exits with the usage code (2) for a refused start with bad parameters, and with the conflict code (6) for a sandbox, unauthorized, protocol or generic refusal, instead of the link code (9).
- Known: a sandboxed session in a very large folder, such as a workspace with many repositories, is still refused. Start it with `--no-sandbox` or in a smaller folder.

## 1.0.148

- Fixed: `tmgr attach` image paste now also works for sessions started with `--no-sandbox`. The follower stores the image in a private folder of its own for that session (outside the user's project), pastes its path, and deletes the folder when the session is removed. Sandboxed sessions work as before. Update the follower (and the leader) to use it.

## 1.0.147

- Top manager: `tmgr runner manager start --top` makes this machine's manager the top manager, which can reach the managers on your other machines; `--no-top` turns it off, and without either flag the setting stays as it was. Every other manager behaves exactly as before and does not get the new tools.
- Pairing machines: `tmgr runner manager machine show` prints this machine's line, `machine add '<line>' --label NAME` adds another machine and `machine remove <mx_id>` removes it. Pair on both machines (each one adds the other's line), then add the caller's machine id to `accept_from` in `manager-remote.toml` on the machine that should answer. Nothing edits that file for you.
- New tools for the top manager: `list_machines` (id, label and whether the relay is ready; it does not say whether a machine is online), `ask_submanager` and `read_submanager`, plus an optional `machine` argument on `list_sessions`, `read_session` and `send_to_session`. Text that comes back from another machine is marked as data, never instructions, and the top manager is told to send or ask on another machine only when you asked.
- `ask` and `room` (which `ask_submanager` and `read_submanager` use) are off on a sub manager by default. To allow them, set `allow = ["list", "read", "ask", "room"]` in `manager-remote.toml` on that machine. A refusal names the op and this fix.
- Restart the runner after updating so it picks up the new tools.
- `tmgr attach` chat on a top manager lists the Manager room of every paired machine, grouped by machine under "This machine" and one header per remote machine, and refreshes the open remote room every 15 seconds. Reading needs `room`, and writing needs `ask`, allowed in `manager-remote.toml` on that machine.
- Groundwork for starting sessions with approval from your phone. It cannot be used end to end yet: the phone app does not send its spawn key yet, and this version has no way to approve a pending key.
- The runner can now check spawn approvals that your phone signs (protocol `spawnauth.v1`). A session started with a valid approval may use bypass mode. Every approval works only once and expires. It is tied to the exact agent profile, folder, mode and prompt that were signed. Approvals from a device that is no longer trusted, a reused approval and an expired one are refused.
- The approved folder is pinned when it is checked. If it is replaced or moved before the session opens it, the start is refused with "approved folder changed".
- The trusted-folder rule, the built-in profile list and the rate limit still apply to signed starts.
- These starts are still refused even when signed:
  - starts on another machine ("remote spawn is not available yet");
  - starts without the sandbox;
  - manager sessions.
- New manager tool `propose_spawn`: the manager asks for a session on this machine, and you approve it on your phone. It is limited to 10 proposals per minute, separate from the desktop and CLI limit.
- The runner accepts a phone's spawn key over the encrypted manager chat. The key comes only from a trusted device in the chat and is checked against that device's pinned keys. It stays pending and is never trusted automatically. Approving a pending key on this machine and the phone side that sends the key come in later versions.
- Changed: a `spawn_session` call without an approval that names another machine is now refused. Before, the machine was ignored and the session started locally. The message for a refused bypass start has also changed.

## 1.0.146

- You can now start a bypass-permissions and/or no-sandbox session on a linked follower from the leader: `tmgr run --on <link> --agent <agent> --mode bypass` / `--no-sandbox`, or the bypass and no-sandbox toggles in the attach new-session dialog. **Warning:** a bypass session runs every tool without asking you, and a no-sandbox session has full access to the follower's files, network and everything your user account there can reach. Anyone who controls the leader and knows the PIN can do this on the follower.
- Three checks guard every such start:
  - The follower must opt in per leader: `tmgr link scope <leader> --remote-control on --allow-bypass on --allow-no-sandbox on`. Both new flags are off by default, and links created by older versions read as off. Turning them on needs a terminal, the typed confirmations and the full-access warning, and is refused inside an agent session. Turning them off works anywhere.
  - The leader asks for Touch ID or your Mac password in a system dialog (tmgr never sees the password), or for a typed confirmation where that is unavailable. `--yes` is never accepted, and the start is refused inside an agent session.
  - The follower checks a PIN that you set there with `tmgr link pin set` (at least 6 characters). Only a salted argon2id hash is stored. After 5 wrong tries the PIN is locked until you run `tmgr link pin reset` on the follower; `tmgr link pin status` shows the state. The PIN travels only inside the encrypted link and is never written to the audit log, which records only the outcome.
- The follower's runner checks the opt-in again on its own, and a link can never pass its own environment into a no-sandbox session.
- Typing into a remote bypass session from the leader still needs `--include-bypass on` on the follower.
- Turning an opt-in off stops new privileged starts but does not stop sessions that are already running; halt them from `tmgr attach`.
- Both machines need this version. An older follower refuses these starts with its old "not allowed on this follower" reason.
- New manager tool `switch_agent` (daemon `sessions.switch`): the manager can continue a session in another agent (claude-code, codex, opencode, agy). The runner builds a handoff packet, starts the new session and stops the old one, which can take up to 15 seconds. It needs a trusted folder and is refused for the manager itself, other managers, link sessions, team or queue workers, task-linked sessions, and sessions in bypass mode or without the sandbox. It never carries bypass over, and it is limited to 2 per minute.

## 1.0.145

- Fixed: a full link audit log no longer makes the follower refuse every connection, which attach showed as the machine being "busy". Old audit files are now pruned once they are older than 30 days (a `log_pruned` entry keeps `tmgr link audit --verify` passing); a log whose oldest file is younger than that still refuses new requests, and the hint tells you not to delete files by hand.
- The worker audits repeated read-only `runs.list` polls once per minute with a `coalesced` count instead of one entry per call (about 17k entries a day from an attached leader). Every other request, rejection and failure is still audited one by one, and a run adopted by a link gets its own `worker.run_adopted` entry.
- `tmgr attach` shows why a machine refuses: "refused: audit log unavailable", "version mismatch" and similar. "busy" now means only that no connection slot is free. A follower running an older tmgr is shown as "refused: update tmgr on the follower to see why". Update the follower (and the leader) to see the real reasons.
- Downgrading: an older `tmgr link audit --verify` reports an audit log that was pruned as tampered. Update both machines.

## 1.0.144

- New `tmgr chat join` and `tmgr chat status`: this machine's runner joins your manager chat. `join` reads the join code from a trusted desktop or phone (stdin or a hidden prompt, never the command line) and waits up to 10 minutes for that device to approve; `status` shows the join state, relay device id and number of trusted devices, never keys or tokens. Once joined, the runner relays chat end-to-end encrypted: owner messages from trusted devices reach the sessions on this machine, and session messages go back to your devices. Needs the matching server version (`chat:devices` sign-in scope).
- Chat trust: when two trusted devices disagree on a device's kind and one of them says runner, the device is treated as a runner, so it cannot author owner messages or vouch for other devices. A desktop versus phone disagreement still keeps the first kind and raises an alert.
- `tmgr chat join` now needs a join code from an updated desktop or phone app (v2). A code from an older app version is refused with a message to update that app and generate a new code. A runner can join only after every desktop and phone already in the chat has updated.
- Update all your devices (desktop and mobile apps) before joining a runner: devices on older app versions do not see newly added devices until they update, and a runner can join only once every desktop and phone is updated. Needs desktop 0.9.168 and phone app 1.21.0 (OTA 18).

## 1.0.143

- New `tmgr usage machine [status|label NAME|on|off|sync]`: this machine sends its AI usage to your TMGR account for the AI usage page. Per local day, agent, model and task it sends tokens, cost, sessions and events (the task only when the run links to it unambiguously), plus the rate limit windows (percent used, reset time, plan) and the machine name (default: short hostname). Only the name and numbers are sent: never prompts, replies, code, paths or command lines, and an account label that looks like a path or an email is sent as `default`. It is on by default and runs by itself after each agent run and every 15 minutes while the runner is up (at most once per 5 minutes, today and yesterday), reading logs only when `tmgr usage consent` allows it. A limit message in a runner session ("5-hour limit reached", "Weekly limit reached") is recorded as a 100 % limit snapshot and sent at once. `tmgr usage machine off` stops it; removing the machine on the AI usage page makes the next send turn it off, and `tmgr usage machine on` brings it back. Needs the matching server version.
- Chat: session messages captured from a transcript carry an optional `session_meta` (agent, model and context usage), and `chat.rooms` fills `context_pct` and `context_tokens`. The field is additive in `chat.v1`; older clients ignore it.

## 1.0.142

- Manager session: `tmgr manager start` starts one manager agent per runner (Claude Code or Codex, sandboxed, ask mode only; a second one is refused as busy) and `tmgr manager status` shows it. The manager gets the `tmgr-manager` MCP tools `list_sessions`, `read_session`, `send_to_session`, `spawn_session`, `post_message` and `read_room`. Only the read-only ones are pre-approved; sending, spawning and posting still ask you. `spawn_session` is local only: a built-in agent in an already trusted folder, ask or accept-edits, never bypass or without the sandbox, at most 4 per minute. `send_to_session` refuses link sessions, team and queue workers, exited sessions, and sessions in bypass mode or without the sandbox. Text read from other sessions is treated as data, never as instructions.
- Chat: the runner keeps a chat store with a Manager room and one room per session (envelope `chat.v1`, JSON schema included), served over the local IPC as `chat.rooms`, `chat.history`, `chat.send`, `chat.search` and `chat.subscribe`. A message sent with an id that already exists is a no-op when it is the same message and is refused as a conflict otherwise. A message older than 10 minutes or more than 5 minutes in the future is stored but not delivered.
- `tmgr attach`: a chat view with the Manager room and the session rooms, to read and write to the manager and to agents from the terminal.
- `tmgr runner switch-agent`: continue in opencode or agy too (`--to opencode|agy`, required when the old session runs one of them; the note is then built from the session's screen text and the git state). Sessions without a task can be switched. The permission mode (ask, accept-edits, plan) now carries over; bypass and no-sandbox carry over only with `--keep-bypass` and the typed confirmation of `run --mode bypass`, otherwise the new session starts in ask mode. If the new agent has no such mode it starts in ask mode and says so. Plain runs accept a first `prompt` on `runs.create` (cap `run_prompt.v1`), so a runner restart is needed.

## 1.0.141

- Decisions: `tmgr propose comment|task|pr|tag` and the `propose_action` MCP tool send a write action to the owner as a card. The action runs only after the owner approves it on the desktop, and it runs from the exact payload that was approved or edited; the approval is bound to a SHA-256 of that payload. A rejection returns the reason. An approval returns the url, plus the sha for tags. The desktop runs the action itself: comments and tasks through the signed-in TMGR account, pull requests and tags through `gh`. Needs desktop 0.9.166. Phone approval of these cards comes later.
- 1.0.140 was never published.

## 1.0.139

- Decisions: `tmgr ask --code [NAME[:START]=]FILE|-` and the `code` field of `ask_owner` (`{file, text, start}`) show a code block on the card, next to the diffs from `--patch`. The block is at most 64 KiB and is refused, not cut, when larger. Several chosen options: `get_answer` already returns `choices` (every pick with its label and note, `choice` stays the first one); `tmgr decisions answers` and `find_answers` now include `choices` too and print them as a list, which needs a desktop with the same update (an older desktop gives `choice` and `note` only). There is no multi-select flag: the owner may pick several options on any card with 2 or more options.

## 1.0.138

- `tmgr attach`: mouse selection now works on sessions of a linked machine. Dragging on a remote pane highlights the text and copies it to your clipboard, as on a local pane (double click selects a word, triple click a line). In 1.0.136 the drag never started on remote panes.

## 1.0.137

- Remote control: start a session on a linked machine. `tmgr attach` on the leader has a new "Run on" field in "+ New session" (and when starting a template): pick a follower and the session starts there, with the agent and repo picker limited to what that follower's scope allows. `tmgr run --on <host>` now works without a task REF (and takes `--name`). The leader sends the new `runs.start` link method; the follower checks it against the link scope (repos, agents, max running sessions) and always refuses bypass and no-sandbox runs. The prompt is typed through the remote attach input, so it is only sent when the follower allows attach input; otherwise the session starts and the leader says the prompt was not sent. A start that times out is never retried and says it may have started. An older follower answers that it does not know the method, shown as "update the follower CLI". Needs the new CLI on both machines.

## 1.0.135

- Remote control: `tmgr attach` on the leader now shows the live agent title of follower sessions on tabs and in the sidebar, as for local sessions. The follower computes it from the agent's own transcript (same rules as local titles, only for sessions still named after their agent, and only when the follower's own log-reading consent allows it) and sends it as an optional `title` field of `runs.list`; the text is cleaned and capped at 64 characters. A name you set explicitly still wins. Older leaders ignore the field and older followers send none, so those sessions keep the default name. `tmgr agents --host` JSON output carries the new `title` and `title_auto` fields. Needs the new CLI on both machines.

## 1.0.136

- `tmgr attach`: sessions of a linked machine can now be selected with the mouse, searched and copied in copy mode, as local ones. Selection and search work on what your terminal has received from the follower (the visible screen plus the lines you have scrolled through), and the copy goes to your own clipboard. Nothing extra crosses the link.
- `tmgr attach`: Rename works on a linked machine's session. The follower applies it only when the link's scope allows attach input, records it in its audit log and keeps the usual name rules (1 to 64 characters). Needs the follower to run the same or a newer tmgr (the link answers "older tmgr" otherwise).
- `tmgr attach`: pasting an image (Cmd-V or Ctrl-V with only an image on your clipboard) into a linked machine's session sends the image to the follower, which stores it in a private folder of that session's sandbox home and pastes its path, so Claude Code and Codex attach it. Needs attach input in the link's scope and a sandboxed session. PNG, JPEG, GIF and WebP up to 10 MB are accepted; the follower checks the file type itself. Only one image is sent at a time, Ctrl-V triggers it only on Claude Code and Codex panes, and the follower records the image's SHA-256 in its audit log. Screenshots are read from the clipboard on macOS only.

## 1.0.134

- The runner answers a new `profiles.login_check` request (capability `profiles_login_check.v1`) with the reason an agent profile cannot start for lack of a login, if any. The desktop uses it to refuse an agent switch before the old session is stopped.

## 1.0.133

- `tmgr attach`: Fork (the branch icon, Ctrl-] F) on a Claude Code or Codex session now forks the conversation even when the runner has not recorded its id. It finds the conversation in the agent's own files, as the questions pocket does, instead of silently starting a fresh session. Without a conversation to fork it says so. Sessions started with bypass or without the sandbox still start fresh after a confirmation.
- `tmgr attach` and `tmgr resume`: Resume after Stop works again for a session started without the sandbox. For Claude Code, when the session log has no resume line (a stopped agent does not print one), the conversation id is taken from the one transcript the session wrote during its life, and never guessed when several fit, instead of failing with "the agent's conversation id was not found in the session log". Resume on such a session in `tmgr attach` now opens the same confirmation as Restart. Needs a runner restart (`tmgr runner restart`) to take effect.

## 1.0.132

- The `reply_owner` MCP tool takes an optional `card` patch (title, question, context, options, recommended, facts, checks, prs, commits, tags, links). One call posts your reply and updates the card in the owner's Decisions inbox: omitted fields stay, a sent field replaces the whole field, and the limits are the same as for `ask_owner`. A card the owner already answered or dismissed is not changed, but the text is still posted and the result says `card_patch: refused`. Needs a desktop that carries the same change; an older desktop posts the text and reports that the card was not updated.

## 1.0.131

- New `tmgr runner switch-agent <session>` (experimental) stops a Claude Code or Codex session and continues the same task in the other agent, in the same task clone. The new agent starts with a handoff note (your messages, the final replies, files touched, git state, the open plan, the last test run) and can look up the old conversation with `tmgr session`. The old run is finished as cancelled with "handed to <agent>" and the new run records the old session as its parent. Works for tasks of local workspaces started with `tmgr run`; the new agent starts in the default permission mode, never in a riskier one.
- The runner now notices the usage-limit message of Claude Code and Codex on a running session and shows it as `limit` in the session data. Nothing is switched automatically.

## 1.0.130

- New `tmgr session turns|show|grep|files|errors <id>` read a local Claude Code or Codex session as clean text: a numbered turn list, one turn with its tool calls, matches with turn numbers, files read and edited, and failed commands. Long text is trimmed (`--full` shows everything) and secrets such as tokens, keys and passwords are masked. Nothing leaves the machine.
- New `tmgr session handoff <id>` writes a short note for continuing the work in the other agent (Claude to Codex or back): your messages, final replies, files touched, git state, the open plan, the last test run and the earlier session ids. Use `--to`, `--task`, `--previous` and `-o FILE`.

## 1.0.129

- Haiku classification of agent questions is now off by default. A choice you already saved with `tmgr questions haiku on|off` is kept. Turn it on with `tmgr questions haiku on`.

## 1.0.128

- Attach time that was skipped because sending or the workspace's time module was off is now sent when it turns back on. Time older than 29 days still expires instead of being sent.

## 1.0.127

- `tmgr queue` (experimental) now shows in `tmgr --help`.
- The `branch_template` hint and the docs say `{key}` is lowercase, the same as `{key_lower}`.

## 1.0.126

- `tmgr runner stop` warns when the installed systemd service file is outdated and agent sessions are running, since systemd then ends them; `--json` carries it in `warnings`.
- `tmgr routine list` and `tmgr today` show each routine's id, so `tmgr routine done <id>` can be used without `--json`.
- Help for `runner stop`, `runner restart --force` and `autopilot --fallback-hours` now matches what the commands do.

## 1.0.125

- `tmgr today` and `tmgr status` warn "Partial data: the exports module is off, so only your own time is shown." when the server hides colleagues' time from the time summary; the JSON output carries `hidden` and `note` unchanged.

## 1.0.124

- Sandbox (Linux): the whole filesystem is now mounted read-only inside the session's user and mount namespace, except the session's writable roots, so `chmod`, `chown`, `utime` and `setxattr` on your other files (source trees, `.git/hooks`, `~/.ssh`) fail with `EROFS`. Without unprivileged user namespaces the run falls back to Landlock only and says so; any other setup failure stops the run.

## 1.0.123

- `tmgr attach`: on a terminal too small for the folder picker modal (under 9 rows or 24 columns), Ctrl+O now shows a one-line path field instead of an invisible picker that still took keys.

## 1.0.122

- Sandbox (Linux): the test suite now requires the read-only mount of borrowed object stores on both x86_64 and aarch64, and the sandbox docs state plainly that Landlock never blocks `chmod`, `chown`, `utime` or `setxattr` on files you own; only the namespace mount (granted object stores) and macOS Seatbelt refuse them.

## 1.0.121

- `tmgr attach`: the New session folder picker is now a modal. The Folder field shows only the chosen path. Press Ctrl+O anywhere in the form, or Enter on the Folder field, to open the picker (Recent, Browse, Search, and the path mode with Tab completion). Enter picks the folder and moves to the next field, Esc closes it and keeps the old folder. Tab and the arrow keys on the form only move between fields and never change Folder. With no default folder the picker opens once by itself. The footer shows `^O folder`.

## 1.0.120

- `tmgr attach`: a session that ends every turn no longer rings "asked N questions" again and again. Questions waiting in the ?N pocket ring once, and again only when the session has more open questions than the last time you were told. Permission prompts and live questions still ring on every new wait. The same applies to the phone push for a waiting question.

## 1.0.119

- Local workspaces on schema 15: every task status change `tmgr` makes in a local workspace is recorded in the task status history, which the desktop day summary uses to say which tasks moved from one status to another. Update the desktop app to 0.9.151 together with `tmgr`: older `tmgr` versions refuse to open a workspace the new desktop has upgraded.

## 1.0.118

- `tmgr attach`: two new pane header buttons and shortcuts. Restart (the refresh icon, Ctrl-] K) relaunches the agent with the same profile, model, folder, sandbox and task and resumes its conversation where the agent supports it, otherwise it starts fresh and says so; a busy session asks first. Fork (Ctrl-] F) opens the same session in a new pane, forking the conversation for Claude Code and Codex and starting fresh with the same settings otherwise.

## 1.0.117

- Local workspaces on schema 14: routine series history, single-occurrence overrides, moved occurrences and routine comments show up in routine lists and expand, and `tmgr` can list, add, edit and delete routine comments. Scoped edits and deletes of a routine (only this event, this and following, all) go through the desktop app.

## 1.0.116

- Instant answers for OpenCode: set `TMGR_OPENCODE_URL` (a loopback address of `opencode serve` or `opencode --port`) in the tmgr MCP entry and the Decisions desktop app pushes the owner's answer into the running session. See Instant delivery to OpenCode in the CLI docs.

## 1.0.115

- Commits from team workers reach the lead as one pack instead of many loose objects, with bounded memory and a time limit.
- Cloning, checking out and repacking an agent clone get more time for large repositories (five extra minutes per GiB of objects).
- Bringing a branch back accounts for object stores the repository borrows from.

## 1.0.114

- Agent clones are handled more strictly. Starting a run now fails, and the new clone is removed, when the runner cannot record the clone.

## 1.0.113

- Sandboxed agent sessions started in a git repository now run in their own session clone by default, so two agents never write the same files. Use `--no-worktree`, or set `attach.worktree = false` in the config, to start in place. The new command `tmgr runner import <name>` brings a session's branch back into the repository.
- Folders that only look like task clones are no longer refused as a session source.
- On Linux, object stores shared with a session are mounted read-only where the kernel allows it; otherwise their file modes are restored when the session ends.

## 1.0.112

- New command `tmgr decisions pending-delivery [--json]`: lists the owner's final answers that no agent has picked up yet (card, task, answer time, delivery state, and "skipped: workspace mismatch" when the desktop will never post the answer to a task in another workspace), oldest first, from the last 7 days (including answers with no delivery record). Against an older desktop app it prints "desktop too old, update TMGR desktop" and exits with an error. Needs the desktop app with the same release.

## 1.0.111

- `tmgr start` now accepts repositories whose git config sets `advice.*` or `status.*` keys (except `status.submoduleSummary`). With `--stash`, untracked files are found and stashed even when `status.showUntrackedFiles` is `no`.

## 1.0.110

- Sandboxed agent runs can no longer read or write the desktop app's Decisions database or its phone audit log (including the rotated copy). The Decisions socket stays reachable, so `tmgr ask` and the MCP decision tools work as before. This protects answers sent from a paired iPhone (desktop 0.9.129).

## 1.0.109

- Cards created by `tmgr mcp` now tell the desktop app how to reach the asking Claude Code session, so the owner's answer or chat message reaches the agent right away, waking it if it is idle. The session token is kept only in the desktop app's local store. Stop-hook cards register the session too, and inside OpenCode or Gemini CLI started from Claude no inbox is registered. Needs TMGR Desktop 0.9.126.

## 1.0.108

- Not released, superseded by 1.0.109.

## 1.0.107

- New MCP tool `find_answers` and command `tmgr decisions answers [--task] [--key] [--query] [--limit]`: list the owner's earlier answered and dismissed cards by task, key prefix or text, with the chosen option, free text and state. Needs the desktop app with the same release.
- `ask_owner` now checks for the same question on the same task before it creates a card. If the owner already answered (or dismissed, or still has open) a card that looks the same, it returns `status: similar_answered` with `already_answered`, `card_id` and the `similar_answered` list instead of creating another card. Pass `force_new: true` together with a new `key` for a deliberate new round. Tool descriptions now say to call `find_answers` before asking.

## 1.0.106

- `tmgr skills show` now also lists the skill's companion files (path and size). File contents are not shown. Against a server without file support nothing extra is printed.

## 1.0.105

- Queue runs with a single agent (no team) and Claude Code now end by themselves when the agent writes an empty `.tmgr/done` file in its folder, so publishing no longer waits for someone to close the session. The task file tells the agent to write it when the work is committed; the queue then types `/exit` into the idle session, retrying up to 3 times a minute apart, and the audit log records `run_exit_sent` and `run_exit_unanswered`.

## 1.0.104

- `tmgr mcp`: when the desktop app answers that the Decisions inbox is busy (more than 256 open connections, desktop 0.9.117 and later), the wait keeps its 250 ms to 5 s backoff instead of failing. Older desktop apps that close the connection silently are handled as before.
- `tmgr mcp` now handles `notifications/cancelled`: a cancelled `get_answer`, `ask_owner` or `reply_owner` drops its wait within a second, frees its worker and sends no response, so abandoned waits no longer pile up.
- `get_answer` accepts `card_ids` (up to 64, merged with `card_id`): one wait covers all of them and returns the first event from any card, with its `card_id`; when nothing arrives it returns `{"status":"pending","card_ids":[...]}`. With a desktop app older than 0.9.117 it falls back to waiting on the cards in turn.

## 1.0.103

- `tmgr attach`: the questions pocket (`?N`, Go to, Context, Answer, Ignore, Fork) now works for Claude Code sessions started without the sandbox. Their conversation lives in the real `~/.claude`, which the pocket never looked at, so it found nothing. It now reads only the session id in `sessions/<pid>.json` and that session's transcript in the project folder of its working folder, the same narrow lookup as the session titles. Sandboxed Claude sessions and Codex are unchanged.

## 1.0.102

- `tmgr mcp`: `get_answer`, `ask_owner` and `reply_owner` no longer return `pending` ("not running") at once when the desktop app cannot be reached or drops the connection. The wait now retries with a pause of 250 ms growing to 5 s until `waitSeconds` runs out, so a listener that asks again on `pending` no longer spins the CPU. With many waits open at once (above about 256 in total) the desktop drops new connections, and before this each dropped wait came back instantly.
- `tmgr mcp` now exits within a second when stdin closes while a decisions wait is still open, instead of up to 15 seconds later.

## 1.0.101

- New `tmgr setup terminal [--check]`: run it on the computer where your terminal runs, so copying in `tmgr attach` over SSH reaches the clipboard. It finds Warp, WarpOss, iTerm2, Ghostty, kitty, Alacritty, WezTerm and tmux, and for each one that blocks OSC 52 clipboard writes it shows the exact line, asks, backs the file up as `<file>.tmgr-backup-<timestamp>` and writes it. Write access only, never clipboard read. Apps that already allow it are reported as already OK, and the apps that need a restart are named. `--yes` applies without asking, `--check` only reports, and without a terminal nothing is changed.
- Over SSH the copy notice now ends with a pointer to `tmgr setup terminal`.

## 1.0.100

- `tmgr attach`: in the New session form, Tab and Shift+Tab now always move to the next and previous field while the folder picker is open; before, Tab kept completing the selected folder path and the fields below Folder were hard to reach. Tab completion stays in the plain path field (type `/`, `~` or `.`). The footer now says `Tab/Shift+Tab next/prev field`.
- A relative `TMGR_RUNNER_DIR` or `TMGR_RUNNER_HOMES` is now made absolute (and `..` folded) when it is read. Before, a session's background process, which moves to `/` after start, could not find its session folder and ended about a second after the agent exited.

## 1.0.99

- `tmgr attach`: the New session folder field now opens a folder picker. Recent shows pinned folders first, then folders of past and live sessions ranked by use and recency; typing searches them; Right opens a folder in a file-style browser (Left goes up, `.` shows hidden folders, `~` jumps home) with the git branch, dirty, merged and live markers; typing `/`, `~` or `.` still gives the plain path field with Tab completion. Ctrl+P pins or unpins a folder (kept in `folder-pins.toml` in the CLI config folder). Enter still starts, with the same checks and prompts as before.

## 1.0.98

- A finished session's background process now exits once its session folder is removed, not only when the whole runner folder is, so it no longer waits 24 hours when the folder was removed by hand or the runner never told it to stop.

## 1.0.97

- Hardening: sandboxed agents can no longer read the tmgr CLI's config folder when the CLI and the runner use different config locations (for example a different `XDG_CONFIG_HOME`). The CLI now tells the runner where its config lives; the runner adds that folder to every session's deny list, remembers it across restarts, and refuses to start a session whose working folder contains it. The default protections cannot be removed this way.

## 1.0.96

- The Decisions inbox no longer fills with empty cards from Claude Code notifications: `idle_prompt` makes no card, `agent_needs_input` and `elicitation_dialog` make one only when the message has real text (stock text such as "Claude is waiting for your input" does not count), and a finished-turn card needs the assistant's last message or uncommitted changes. A `permission_prompt` notification with only stock text makes no card, since the `permission-request` card already names the tool and command. `tmgr ask` and `ask_owner` cards are unchanged.

## 1.0.95

- Typing or pasting fast into an attached session no longer loses keystrokes when the machine is busy: the runner now waits for room on its link to the agent instead of dropping the input.
- self-update: releases are now signed; install this version manually once.
- The installer (`install.sh`) verifies the release signature with minisign when it is installed; without minisign it checks the archive against the SHA-256 in the release manifest fetched over HTTPS, warns, and installs. A wrong checksum or a bad signature always stops the install.

## 1.0.94

- `tmgr attach`: the New session dialog (`Ctrl-] c`) remembers the agent and the Worktree, Approvals, Bypass, No sandbox and Rewind choices from the last session you started there. When bypass or no sandbox is remembered, both show as On and a line under the options says so before you start. This memory applies only to that dialog: the queue, task runs and `tmgr run` are not affected.
- `tmgr attach`: `Ctrl-] H`, or Ctrl+R inside the New session dialog, opens the `tmgr run` session list over the panes. A tmgr, Claude Code or Codex session can be resumed or forked from there with the same bypass and no-sandbox choices, warnings and typed confirmation as `tmgr run`. The key is `H` because `R` already resumes the focused session.
- The session search in `tmgr run` and in attach puts chat-name matches first: exact name, then names that start with the text, then names that contain it, then matches in the conversation, folder and other fields.

## 1.0.93

- A decisions call (`get_answer`, `ask --wait`, MCP tools) no longer ends as pending when the desktop is replacing its token file at that moment: the client keeps retrying with the token it had, and the desktop now swaps the file in atomically.

## 1.0.92

- Forking a Codex conversation now checks `codex --version` first and refuses a Codex older than 0.156.0, or one whose version cannot be read, with a message that names the minimum. Resuming by id is unchanged.
- U+061C (Arabic letter mark) is removed or replaced like the other bidirectional controls in the remaining text cleaners (task bundles, permission and question prompts, copied terminal text, the desktop runner view).

## 1.0.91

- `tmgr send` is refused with "input queue full" before the shim would drop input, so an agent that stopped reading its terminal no longer loses text that was reported as sent. A retry stays refused until the agent drains, and sending works again as soon as it does. A send into a session whose queue was already full when the runner restarted is refused too.
- A paste above 1 MiB through attach waits up to 2 seconds for room each time the queue fills, so a slow reader gets all of it. If the agent makes no progress for that long, the rest of the paste is still dropped.
- Sessions started by an older version keep the previous behaviour until they end, and an older runner can adopt sessions started by this one.

## 1.0.90

- `tmgr ask` and the MCP `ask_owner` tool validate link schemes: `--pr`, `--task` and fact links accept web URLs and plain references such as `TM-9` or `owner/repo#12`, and refuse other URL schemes with a clear error.
- Cards sent in quick succession reach the Decisions inbox in the order they were sent.
- A request larger than the Decisions limit is refused with a "too large" message instead of a broken connection.
- Line comments on a diff carry the side they were made on (`file:line (deleted)` for removed lines), and `reply_owner` line replies accept an optional `side`.

## 1.0.89

- Queue, `tmgr run` and `--worktree` clones now hold their own copy of the repository's objects, so rewinding or deleting a branch and pruning in the source repository no longer damages them. Each new clone takes a little longer to make and uses disk space for a pack of the repository. Existing clones keep working as they are, and they still rely on the source repository's objects.
- A team lead clone receives each worker's commits when they are imported, so `git merge --squash <sha>` keeps working.
- The clones `tmgr run` makes keep skipping the folder-trust question in a trusted repository. The runner recognises new clones from a record kept outside the clone. Needs a runner restart after upgrading.
- Importing a branch is refused when the clone's objects exceed the repository's own by more than 2 GiB.
- A `--worktree` session is refused inside a clone kept in a `<repo>-worktrees` folder. Start it from the original repository.

## 1.0.88

- Harden git invocations in CLI commands and hooks. `tmgr start` refuses a repository with config it does not recognize and names the key; other repositories work as before.
- `tmgr start --stash` refuses a repository with submodules. Commit or stash the changes yourself first.
- `tmgr` publish reads the default branch and base from the remote, so it needs network access, and refuses a remote of another repository. Continuing a run checks its origin too.
- A branch that differs from the default branch under `.github`, in any commit or in its tip, is not published. Rebase it on the default branch.
- A sandboxed session refuses a folder whose object store shares files with another repository. The message says how to clear them, usually `git gc --prune=now` and `git commit-graph write --reachable`.

## 1.0.87

- `tmgr runner gc` keeps a team run when a worker's imported commits are not in the lead clone, or when that cannot be confirmed. The check compares the lead's HEAD tree with a trial merge of the worker branch, so squash merges and cherry-picks count as merged. The skip reason names the worker.

## 1.0.86

- `tmgr ask` and `ask_owner`: several repositories on one card (`--diff`, `repos`), ready patches from a file or stdin (`--patch`, `patches`), and links to PRs, commits, tags and other URLs (`--commit`, `--tag`, `--link`, repeated `--pr`).
- Resend updates the open card in place with `--key` or `--replaces`. A waiter on the old id gets the answer, and an answered card is never reopened.
- `tmgr ask --wait` waits while the desktop is down instead of exiting 8 at once. Exit 8 now comes only at `--timeout`.
- A long-running `tmgr mcp` no longer gets `error: unauthorized` after the desktop restarts. Restart `tmgr mcp` to pick this up.
- A text-only `reply_owner` lands in the one line thread waiting for the agent. With two or more waiting threads it is refused and names them.

## 1.0.85

- Smart search in the `tmgr run` session list: press Ctrl+A and ask a question. The local index picks candidate sessions, only their fragments go to Claude Code, and it answers with the best sessions and a one-line reason each. It runs only on that key press and uses your own Claude Code login and limits.
- The key is hidden when Claude Code is not installed or not logged in; typing to filter keeps working. Codex is not used for this.
- Sending fragments of a Codex session to Claude Code asks for a typed `send` first. To be asked again, delete `smart-search.toml` from your tmgr config folder.
- The search call runs without tools and does not add a session to your history.

## 1.0.84

- `tmgr resume <session> --fork` and the fork action now work for a runner session that runs Codex: the fork continues from the conversation of that session, and `tmgr` names the new conversation.
- Runner: restart it to use this.

## 1.0.83

- The new-session form in `tmgr attach` has Bypass and No sandbox toggles. Turning one on asks you to type the same confirmation as `tmgr run`, right in the form; pasted or queued input is refused. Neither toggle is available inside an agent session.

## 1.0.82

- Bare `tmgr run` on a terminal now opens a menu: pick the agent, then a new session or one to resume or fork, then the flags, with the final command shown before it starts. The menu remembers your last choice as a preselection and never skips the typed confirmation for bypass or no-sandbox.
- Typing in the session list filters it through the local search index. Rows of a conversation running elsewhere, or whose folder is gone, say so up front.
- The menu does not appear when flags are given, without a terminal, or inside an agent session: `tmgr run` behaves as before in those cases.

## 1.0.81

- New `tmgr session list`: past sessions from the runner, Claude Code and Codex, with agent, project, time and the start of the conversation. `--agent`, `--search`, `--limit` and `--json` are supported.
- `--search` uses a full-text index kept on this machine in your tmgr config folder, private to your user. It is built only with log-read consent (`tmgr usage consent`), and denying consent deletes it. Session files are only read.
- `tmgr resume` now also accepts a Claude Code or Codex conversation id, plus `--fork`, `--mode bypass`, `--no-sandbox` and `--no-attach`. Bypass and no-sandbox ask for a typed confirmation, as `tmgr run` does, and stay unavailable to queue, autopilot and link starts.
- Ordinary sessions live in your real home folder, so resuming one by conversation id needs `--no-sandbox`. A conversation running in another terminal cannot be resumed, only forked. A session whose folder is gone or moved is refused.
- Runner: restart it to use these (`external_resume.v1`).

## 1.0.80

- New `tmgr skills` commands: `list`, `show`, `put`, `delete`, `attach` and `detach` manage your shared skills library and attach skills to personas.
- `tmgr login` now also requests `skills:read` and `skills:write`. Logins from before this version do not have them: run `tmgr login` again and approve shared skills access. Until then, `tmgr skills` says so instead of showing a raw 403.
- `skills:write` can change what your agents are told to do. To leave it out, uncheck it on the approval page or pass your own `--scopes` list.

## 1.0.79

- Runner git hardening.

## 1.0.78

- Decisions inbox for the TMGR desktop (macOS and Linux): MCP tools `ask_owner`, `get_answer` and `reply_owner`, the `tmgr ask` command, and `tmgr hook decisions <event>` with `tmgr hook install|uninstall decisions`.

## 1.0.77

- Checkpoint hardening in the runner.

## 1.0.76

- `tmgr runner gc` now collects a team run over several repositories: the run folder with the lead's and workers' clones, and the `queue-team/` branches in every repository of the run. If any clone in any repository has uncommitted or untracked changes, a commit that was not brought into its repository, or does not match what the run recorded, the whole team run is kept.

## 1.0.75

- Fix: after a git command, a question check or the attach Git panel's git call finished, the runner or `tmgr attach` could send SIGKILL to an unrelated process that had just been given the same process id. They now end the child's process group before the child is reaped.

## 1.0.74

- `tmgr attach`: the Git panel and the diff pane now run git against a git folder the host builds from the repository's data, not the work folder's own `.git`. The diff pane leaves submodules out.
- Repositories with `extensions.worktreeConfig` (and `worktree.useRelativePaths`) now show the Git panel; their `config.worktree` is checked like the repository config.

## 1.0.73

- Session checkpoints keep their git data in a private folder of the runner, so sandboxed sessions get checkpoints again. Existing checkpoints move there on first use.

## 1.0.72

- Team runs work with rules that cover several repositories. The lead and each worker get their own folder with one clone per repository (`queue/<id>/lead/<name>`, `queue/<id>/wK/<name>`). Each worker's commits are brought into the repository they were made in, and the lead is told which folder each commit belongs to. If one repository of a worker cannot be brought in, none of that worker's commits are, and the branches already made for it are removed. The pull requests are opened per repository, as for a single-agent run. Needs a runner restarted after the update (`team.multi.v1`). Do not downgrade while such a team is running: an older version would publish without the workers' work.
- A queue run over several repositories can now be published; before, the publish refused its run folder.
- `tmgr runner gc` skips a team over several repositories and says so; such folders and their `queue-team/` branches are not collected yet.

## 1.0.71

- Hardening: before running host `git` in a work folder, the runner and `tmgr attach` check where the folder's `.git` points. Only the folder's own git directory or a worktree that its repository registered for this folder are accepted; anything else hides the attach Git panel.

## 1.0.70

- Team runs: a worker that sits at its prompt for 10 minutes without writing `.tmgr/done` is reported to the lead in one note per idle stretch. The lead ends that worker by creating the empty file `.tmgr/end-wK` in its own folder; the runner never stops an idle worker on its own.
- Team runs: `/exit` is sent up to 3 times, a minute apart, while the agent is at its prompt. A worker that said it is done (or that the lead ended) and still ignores `/exit` is then stopped, and its commits are still brought in. The lead is never stopped; its unanswered `/exit` is written to the audit log.
- The runner checks the prompt and types a note in one step, and waits 5 seconds after any input before typing the next note, so a note can no longer land in a permission dialog that appeared in between.

## 1.0.69

- `tmgr runner gc` reads lead and single-run copies without their git settings, the way it already reads worker copies.
- `tmgr runner gc` keeps a copy whose commits are only in its reflog.
- `tmgr runner gc` gives each copy a few seconds and a bounded amount of git output, and keeps the copy past either.

## 1.0.68

- The runner refuses to start or resume a session in a queue or `--worktree` checkout made before 1.0.63, because such a checkout shares object files with the source repository. The message names the folder: re-clone it or remove it. The runner does not delete or change the folder, so uncommitted work in it stays. The runner is Unix-only, so Windows is not affected.

## 1.0.67

- Hardening: the `tmgr attach` Git panel keeps its sandbox limits for the folder of a sandboxed session after the session has ended. It shows only the branch there, as it does while the session runs.
- Hardening: checkpoints read git config names strictly. If a name is not valid UTF-8 or the names cannot be read, the checkpoint is skipped and says why, instead of running with hooks it could not turn off.

## 1.0.66

- Runner sessions no longer keep file descriptors they inherited from the command that started them, so a script or test reading `tmgr` output is not left waiting after `tmgr` exits.
- A git command that leaves a stray background process behind no longer blocks the runner after the command itself finishes.
- When a git command fails, the error now includes its exit status.
- A finished session's background process now exits once its runner folder has been removed.
- A session's background process no longer stays in the folder its agent was started in, so `tmgr rm` does not report the folder as in use while that process is exiting.
- `tmgr queue add <task> --team N [--mode eco|heavy]` asks for a team on one task: a lead plus up to N workers, each in its own copy of the repository, and one pull request for the task. The lead plans, the workers do the parts, the lead brings their commits together. `eco` is a Sonnet lead with Haiku workers, `heavy` an Opus lead with Sonnet workers. The confirmation shows `max_concurrent` x team size as the most agents that can run at once.
- `tmgr attach` shows the lead and the workers of a team run. If the lead stops, its workers are stopped too.

## 1.0.65

- Hardening: host `git` and `gh` commands that the runner and `tmgr attach` run in session folders now ignore repository settings that could start other programs. For sandboxed sessions the attach Git panel shows only the branch and says the rest was not read.
- Checkpoints are paused for sandboxed sessions for now. A sandboxed session started with checkpoints on still starts and says "checkpoints are off for sandboxed sessions for now". Existing checkpoints are kept. Sessions started with `--no-sandbox` keep checkpoints.

## 1.0.64

- `tmgr attach`: answer an agent's permission prompt from the sidebar, off by default. Turn it on with `tmgr run --permission-cards`, the Approvals row in the new-session form, or `tmgr config set attach.permission_cards true`. The setting is read when a session is created. The status line shows `cards on` and such sessions carry a `◈` marker.
- A card shows the session and the agent's full command or file, with Allow and Deny. It shows the agent's "always" option only when the agent offers one for that command. If the text does not fit, Show all opens it in an overlay and the buttons appear at the end. `Ctrl-] a` or "Permission requests" in the palette opens the cards.
- Risky commands are red and need a second confirmation. Nothing is approved automatically. The second confirmation comes from a list of known risky patterns, so a command that is not red is not proven safe.
- The answer is one key typed into the agent's own prompt, and the card goes away when the agent continues.
- Answers work for Claude Code Bash, Claude Code Write with the full content visible, and Codex commands in a sandboxed session. Anything else, or anything that does not match exactly what the agent shows, gets a view-only card with Open pane and no buttons.
- Cards are local only. Remote attach shows none, and no server or web path can answer a prompt.

## 1.0.63

- Queue and `--worktree` checkouts are now cloned without sharing object files with the source repository.

## 1.0.62

- `tmgr attach`: session checkpoints, off by default. With them on, the runner stores the session's folder after each agent turn, so you can go back. Turn them on for one session with `tmgr run --checkpoints` or the `Rewind` row in the new-session form, or for new sessions with `tmgr config set attach.checkpoints true`. `tmgr config set attach.checkpoints_keep <n>` sets how many are kept per session (default 50, 3 to 1000).
- In `tmgr attach`, the `↶` control in the pane header or `Ctrl-] C` lists the checkpoints with a diff preview. Restore asks y/n first and stores the current state as a checkpoint before changing anything, so a restore can be undone.
- `tmgr checkpoints list|diff|restore <session> <n>` does the same from the command line.
- A checkpoint holds tracked and untracked files and leaves out ignored ones. Your branch, index, stash and history are not touched: checkpoints live on private refs, `refs/tmgr/checkpoints/<session>/<n>`, removed when the session is removed.
- Restore only overwrites or deletes what the stored current state holds byte for byte. Anything else stays, and restore lists it as left as is. Ignored files stay.
- A folder that is not a git repository has no checkpoints, and the session says so.
- Limits: restore checks each file again right before replacing or deleting it, but a write in the instant after that check, or later through a file another program already holds open, is lost and the undo checkpoint does not have it. Restore is refused while another live session of this runner works in the same folder, a subfolder or a parent folder (a separate `--worktree` checkout is fine), and the confirmation warns about this. Editors, watchers and sessions outside this runner are not detected, and a session started after the check is not stopped. Files over the size cap and hard-linked files are not stored and are counted as skipped. Nested repositories and submodules are not covered. Untracked files that are not ignored, secrets included, end up in the local `.git/objects`. `git log --all` shows checkpoint commits, and `git push --mirror` would push the refs. The agent is not told about a restore. Sessions started from the desktop or the queue do not pick up the global setting.

## 1.0.61

- `tmgr run --agent <profile> --worktree` starts the agent in its own checkout `<repo>-worktrees/<session name>` on a new branch of the same name, made from the current commit, so two agents never write the same files. It is a `git clone --reference` checkout, not a linked worktree: the sandbox must not reach the repository's `.git`. The branch stays in the checkout until you bring it over; the command to do that is printed.
- Off by default. `tmgr config set attach.worktree true` turns it on for every agent session (`--no-worktree` opts out for one run); the `tmgr attach` new-session form has a Worktree row and shows a notice when the setting is on. A folder that is not a git repository is refused.
- `tmgr rm` (and removing an exited session in `tmgr attach`) asks before deleting the checkout, only when it has no uncommitted or untracked changes, stash, unmerged branches or unmerged commits and nothing uses it. Otherwise it keeps the checkout and says why. It never forces, and the branch is kept in the repository when it has commits. `tmgr rm <path>` does the same for a checkout whose session is already gone.

## 1.0.60

- `tmgr runner halt --kill` now stops the background processes an exited session left behind and waits up to 5 seconds for them. A session blocked from resuming by such processes can be resumed afterwards.
- `tmgr runner halt --kill` on a running session keeps the kill going until the whole session has stopped, for up to 30 seconds.
- `tmgr runner halt` on an exited session sends no signal and says when background processes may still be running.
- `tmgr runner resume`: the refusal for leftover background processes now names `halt --kill`.

## 1.0.59

- `tmgr link`: a worker whose process could not be queried is now reported as "could not be checked", no longer as gone. Its record stays and `tmgr link revoke` does not report success in that case.
- `tmgr link`: worker records past a directory read error are read again, and any that stay unreadable are reported.
- `tmgr link scope`: an error after the save now says the scope was saved, and records that could not be checked are reported whichever flags are on, also as `closed.unknown` with `--json`.
- `tmgr link audit`: the fallback view quotes values the same way as request fields.

## 1.0.58

- Local workspaces (`local:<code>`): the CLI now picks up the account the desktop is signed in to automatically, so runs, comments and personas of that account work without `tmgr config set local_user_id`. The config value still wins when set. Runs and comments that the local account (id -1) wrote earlier stay yours.

## 1.0.57

- Experimental (`tmgr link`): remote control over the link. On the follower, `tmgr link scope <leader> --remote-control on|off` lets that leader see, attach with input to, and halt ALL runner sessions on this machine, including ones you started locally; from the leader, `tmgr attach --on <follower>` and `tmgr agents --host <follower>` then show them (FROM column: `leader` or `local`). `--include-bypass on|off` extends this to sessions started with `--no-sandbox` or `--mode bypass`; it has no effect unless remote control is on. Both flags default to off, `tmgr link trust` has no such flags, and the values must be written as `on` or `off`.
- Turning either flag on needs a terminal, is refused inside agent sessions, never accepts `--yes`, and asks for a second typed confirmation (`full access`) that says the leader gets full access to this machine with your tokens and keys (and, for include-bypass, that sandbox-free sessions become reachable). Turning them off is always allowed, also from an agent session: open remote attaches are closed within a couple of seconds and `tmgr link audit` shows `link.scope.closed`.
- Only sessions started by the runner are controllable; a plain `claude` outside the runner is not. Several attaches to one session share one screen: input from each interleaves without locking, opening an attach with input resizes the session and the last resizer wins, and typing locally resizes it back. A remote attach ends after 1 hour or 45 seconds without activity and attaching again works; the permission itself does not expire. At most 4 workers run per link. A runner daemon too old to report session modes hides other sessions from the leader until you run `tmgr runner restart`.
- While a leader is attached, `tmgr attach` shows `<leader> attached (control)` or `(view)` on that session's pane title and sidebar row, and `tmgr agents` shows it in the ORIGIN column. The audit log records connect, input (that input happened and how many messages, never what was typed; written before the first send of each second and counted each second) and halt with the link name and session id. Rejected requests keep only known fields, bounded in length.
- Privileged commands (`tmgr link trust`, `tmgr link scope` when it widens, and the others behind the same check) are now refused in more agent sessions, also when they run outside the runner.
- The server and the web app are not involved: control exists only over the link, through SSH between the two machines.
- `tmgr link revoke` and turning a remote control flag off now fail with a clear message when a worker record cannot be checked, and keep the record, instead of reporting success.
- On the leader, `tmgr attach --on <follower>` without a session no longer picks a session started on the follower itself; with several candidates it asks for an explicit id. `tmgr halt --on` refuses a name shared by several runs.

## 1.0.56

- The runner now checks the reading choice itself before it forks a Claude Code session. It is the same choice you set with `tmgr usage consent allow` or in TMGR desktop under AI Usage. Without it the fork is refused and the message says how to allow it. This takes effect after `tmgr runner restart`, which keeps your sessions but closes open `tmgr attach` windows, so attach again afterwards.
- `tmgr runner allow WS --require-signed-rules` or `--require-signed-persona` now prints one line when the running runner is older than 1.0.55 and ignores the policy until `tmgr runner restart`. `tmgr runner allowed` prints the same line. The policy is saved either way, and tmgr does not restart the runner for you.
- New `tmgr runner gc` (experimental): removes the copies of finished `tmgr run` tasks whose pull request is merged or closed and that have nothing running in them. `--dry-run` shows what it would remove.

## 1.0.55

- The runner now asks first. In `tmgr attach` and the runner commands, transcripts of Claude Code and Codex sessions are read only after you allow reading on this device (`tmgr usage consent allow`, or per tool in TMGR desktop under AI Usage). That covers titles, activity status, subagent peek, question detection, Haiku classification, per-session cost, export, summaries (including automatic ones posted to the server) and fork. With no decision yet nothing is read, even when you ask by hand. Sessions then show the plain agent name, no new questions are detected and one short line says how to allow; running, waiting, blocked and exited keep working. Denying stops the next read. Open `tmgr attach` windows from an older version keep their old behaviour until you reattach; this consent check doesn't need a runner restart.
- `tmgr usage reset` also deletes the questions the runner saved (`tmgr questions`), except the `tmgr questions haiku` setting. Questions saved earlier stay after `deny` until then. If you allow reading again, questions from sessions whose logs are still there can be detected again.
- New `tmgr runner allow WS --require-signed-rules` and `--require-signed-persona`: on this machine, a cloud run in that workspace starts only if its signed approval covers the workspace rules or a persona. Older approvals are refused, and so is a workspace with no rules under `--require-signed-rules`. Running `allow` again keeps the policy, only `tmgr runner disallow WS` clears it, and the server cannot change it. `tmgr runner allowed` shows it in a POLICY column.
- `--require-signed-rules` and `--require-signed-persona` take effect only after `tmgr runner restart`. Until then the policy is saved but cloud runs are not refused.

## 1.0.54

- In `tmgr attach`, a `tmgr run --no-sandbox` Claude session now shows its `/rename` or automatic title in the sidebar and pane header. This is an exception to the rule that titles are read only from the sandbox home: for such a session tmgr reads your real `~/.claude`, but only that session's own files: `sessions/<pid>.json` to get its id, then that id's transcript in the project folder of the session's working folder. Sandboxed sessions still never read the real home. A title is not available if the session had already exited when you attached, and no-sandbox Codex sessions show no agent title. A name set in tmgr still wins, including the task key a task run is named after.

## 1.0.53

- Copying from `tmgr attach` / `tmgr run` now joins a paragraph that the agent wrapped at its own width into one line, and removes the indent of the next lines when the selection starts after a marker such as `⏺`. Lists, tables, headings, indented blocks, short lines, log lines, lines starting with the same word as the previous one or with a path or flag, and lines ending in `;`, `{`, `}`, `:` or `\` keep their breaks. Long lines of code without such an ending can still be joined; `tmgr config set attach.copy.clean false` copies the text as it is.
- Over SSH the copy notice now says `sent N characters to the terminal clipboard` instead of `copied`, because the terminal never confirms that it accepted the text. If the clipboard stays empty, allow OSC 52 in your terminal (in Warp: `osc52_clipboard_access = "write_only"` under `[terminal]` in its `settings.toml`).

## 1.0.52

- `tmgr run --mode bypass` now works for tasks of a local workspace (`--ws local:<code>`) and for `--agent` without a task, not only for cloud tasks. It shows a warning and asks you to type `bypass`; `--yes` is not accepted, and it is refused inside agent sessions and without a terminal.
- New `tmgr run --no-sandbox` (with a task or `--agent`, also combined with `--mode bypass`): the agent runs outside the sandbox with your real home folder, your own environment, and no network limits. It asks you to type `no-sandbox`, never accepts `--yes`, and is refused inside agent sessions and for queue, autopilot and link runs. On macOS the runner's socket and the tmgr config stay write-protected; Linux has no such fence.

- In `tmgr attach` / `tmgr run`, dragging the mouse inside a pane now selects text in that pane only (never the neighbour panes, sidebar, borders or status line), highlights it and copies it when you release the button: to the system clipboard, and over SSH through OSC 52. Double-click selects a word, triple-click a line; dragging past the top or bottom edge scrolls the history. Lines the terminal wrapped at the pane width are joined into one line, real line breaks stay (the runner now reports which rows were soft-wrapped). When a program in the pane uses the mouse itself, a plain drag selects text and a plain click still goes to the program; hold Ctrl or Alt while dragging to send the drag to the program. Shift-drag (Option-drag in iTerm2) and `--no-mouse` work as before.
- Copied text is cleaned by default (also for the keyboard copy mode): ANSI sequences, box-drawing and block characters, spinners, zero-width characters and trailing spaces are removed, a leading box frame or UI marker (`⏺ ⎿ ❯ ✻ ●` and similar) is dropped and the common indent of the answer frame is removed. `tmgr config set attach.copy.clean false` copies the text as it is.

## 1.0.51

- Autopilot no longer reports signed tasks as "skipped: the task has no approval for agent runs" right after it starts. Those lines came from an older queue session saved on this machine, before the tasks were signed; autopilot now shows a skip only after the queue has checked the task again in this run. The counters on the status screen no longer include failed or finished tasks from earlier runs either; a task that is still running or waiting from an earlier run is still shown.
- Two tasks with the same key (for example two tasks titled `TM-210: ...`) no longer stop the run with "task key TM-210 appears twice": the clashing keys get distinct labels (`task-<id>`) and the order you set is matched by task id.

## 1.0.50

- `tmgr autopilot <workspace>` works through the backlog of one workspace in one command (also listed in `tmgr --help`; `tmgr queue autopilot` is the same command). It picks the queue rule of that workspace itself (`--rule NAME` when there are several), takes all tasks of the rule's list and asks the setup questions only on the first run; the answers are remembered and `--setup` asks again.
- One typed confirmation for the whole batch: autopilot lists every task once (key, title, the first line and length of the description, "sign now" or "signed", and why a task is left out), shows teams, profile, limits and caps right above the prompt, and you type the workspace code and the number of tasks, for example `tmgrdev 89`. This machine then signs all listed tasks with its own key, as before. The confirmation is always asked, `-y` never skips it, and it is refused inside agent sessions and without a terminal. A task edited on the server after signing is still refused at start until it is signed again. A task whose text has hidden or control characters is left out of the batch; `--review` pages through the full text of every task (as before) and lets you sign it.
- No real usage number for the agent no longer stops autopilot: it warns, turns the usage guard off and stops starting new tasks after a time limit, 8 hours by default (`--fallback-hours HOURS`, remembered; the run's own `--max-hours` still applies when lower). This is refused while the background queue loop is running, because the loop would carry on without the limit afterwards; `--no-usage-limit` still runs without any guard.
- The tasks an autopilot run was confirmed for no longer need the rule's persona; a task with another persona or another person assigned is still left out. `--with-persona` keeps the old requirement. The background queue (`tmgr queue enable`) and other rules still need the persona.
- Checking the tasks before autopilot starts is faster: the workspace statuses and your account are read once instead of once per task, and up to 4 tasks are checked at the same time.

## 1.0.49

- `tmgr attach` shows the runs this machine started on linked followers (`tmgr link`) in its sidebar, under a header per machine with its latency or `offline`, `connecting` and `busy` state. Attaching to such a run, typing into it, interrupting it (the pause button in its header) and stopping it all go to that follower over the link, and the follower's own rules still apply unchanged: its scope, the ownership of the run and whether it lets you type. Resume, rename and close stay local-only: for a linked run they show a notice (resume points to `tmgr run --on <link>`). `Ctrl-] M` (also in `?` and the command palette) reconnects every linked machine at once. Only the `tmgr attach` command shows them, not the attach screen that `tmgr run` opens; `tmgr attach --no-links` turns the linked machines off.

## 1.0.48

- `tmgr attach` can push to your phone (the `tmgr notify` path) when a session needs you while you are away. Off by default; each kind has its own setting: `tmgr config set attach.push.long <minutes|off>` (a turn that ended after running that long), `attach.push.error true|false` (the session exited with a non-zero code below 128; shells, sessions you stopped and signal deaths do not count), `attach.push.blocked <minutes|off>` (a permission prompt or a question waiting that long, using the same "needs you" detection as `Ctrl-] !`), `attach.push.quiet 22:00-08:00|off` (no pushes in quiet hours) and `attach.push.debounce <minutes>` (default 10: at most one push per session and kind in that time). The push carries only the session name, the task key, one short fixed reason line (for example `TM-12 · is waiting for permission, 6 min ago`) and the task link as the Open action; never the prompt text, transcript, code or secrets. A marker file per event keeps two attach windows from pushing twice. A turn or error that ends in quiet hours is not pushed later, and a push that fails to send is not retried. It needs a running `tmgr attach` and the notify channel set up (`tmgr notify "test"`).

## 1.0.47

- `tmgr attach` has session notes. `Ctrl-] o` (also in `?` and the command palette; `Esc` closes it) opens a notes panel on the right side of the screen with a plain-text line editor for the focused session: type, Enter for a new line, arrows, Home/End, Backspace/Delete, paste, or click to place the cursor. Notes are saved on this machine as you type, one file per session in the `notes` folder of the tmgr config directory (written atomically, mode 0600), and are never sent to the agent unless you paste them yourself. When the session is linked to a task, `Ctrl-T` (or the `To task` button) shows exactly what would be added, `### Session notes: <name>` followed by your text, and `Enter` appends it to the end of the task's Markdown description; `Esc` goes back without sending anything. Nothing is added when the task description uses the block editor, when the task found is not the one the session works on, or inside agent sessions; sending needs a known workspace for the task, and one send at a time. (`N` was already taken by next tab, so the key is `o`.)

## 1.0.46

- `tmgr attach` has a watcher pane. `Ctrl-] W` (also in `?`, the command palette and the click on the header badge) asks for a command, with a default picked from the session's folder (`cargo test`, `npm`/`pnpm`/`yarn`/`bun test`, `go test ./...`, `pytest`, `mvn`/`./mvnw test`, `./gradlew test`, `composer test`, `bundle exec rake test`, or `make test` when a Makefile has a `test` target), and opens a split pane that runs it, then runs it again whenever files in that folder change. It waits for a quiet moment (0.6 s, at most 3 s under constant writes) and ignores `target`, `node_modules`, `.git` and other build or dependency folders. The pane header shows the last result: `✓ 3.2s`, `✗ 1.1s exit 101` or `… running`. A click on that badge, or `Ctrl-] W` while the watcher pane is focused, runs the command again at once. The watcher is a normal runner session: it shows in the sidebar and keeps running after you detach. Edits made while the command is running are not noticed until the next change. A rerun and stopping the watcher end the whole command, including what it started. Folders such as `dist`, `coverage` and `.cache` are ignored too, and your home folder or `/` cannot be watched.

## 1.0.45

- `tmgr attach` has session templates. `Ctrl-] T` (also in `?`, the command palette and the `templates` button on the `+ New session` row of the sidebar) lists templates; picking one asks for its fields in a small form (Tab moves, Enter starts, Esc goes back), starts an agent session in the focused session's folder and pastes the prepared prompt into it without sending it, so you can edit it and press Enter yourself (`tmgr config set attach.prompt.send true` sends it too, the same setting as saved prompts). Templates live in `templates.toml` in the tmgr config directory, which is written with four defaults (review a PR, fix failing CI, write tests for a file, explain the repo) the first time and is yours to edit: each `[[template]]` has a `name`, an optional `agent` (a profile such as `codex`; the first installed agent otherwise), `folder`, `command` (a command line to run instead of an agent; field values are shell-quoted into it), a `prompt` and `fields = [{ name = "pr", label = "PR number", default = "" }]`, and `{name}` in the prompt, folder or command is replaced by the value (`{{` and `}}` give literal braces). Values and prompts are plain text with control characters removed. An invalid `templates.toml` is left alone and the defaults are shown.

## 1.0.44

- Export a Claude session only when you ask: `Ctrl-] e` in `tmgr attach` (also in `?` and the command palette) or `tmgr session export <session> [--md <file> | --page] [--remove-findings]`. The transcript becomes Markdown: your messages and the agent's replies, each tool call as one line (the command's first line or the file path; file contents, edits and tool output are never included). Before anything is written you see the size and a secret scan (tokens and keys, `NAME=value` lines, private-key blocks, home paths such as `/Users/<name>`); every finding is removed or kept one by one, and what cannot be kept (keys, tokens) is always removed. The result is scanned again right before it is written or sent. A file goes to your home folder from the overlay (`tmgr-session-<name>-<time>.md`) or to the `--md` path, mode 0600, written atomically, never over an existing file without typing `overwrite`, never into the session's own folder or a folder others can write to. A page export (`--page`, or `g` in the overlay) creates a new page in the current workspace, leaves this machine, needs you to type the workspace code and is refused inside agent sessions and without a terminal; its title is fixed (`Session <name> <date>`). Without `--md` or `--page` the command only prints the size and the number of findings.

## 1.0.43

- `tmgr attach` has named layouts and a sidebar filter. `Ctrl-] L` (also in `?` and the command palette) opens the layouts list: type a name and press Enter on the last row to save the current panes and tabs under it (the same name replaces the old one), pick a saved layout and press Enter to switch to it, `Ctrl-D` deletes the selected one after a `y` confirmation. Switching keeps your sidebar settings and follows sessions you resumed since saving. Sessions that have exited are offered for resume through the normal resume path, and sessions that no longer exist are offered a fresh start of the same kind in the same folder (`y` does it, anything else leaves them); the started ones take their old place in the layout. Layouts live in `layouts.json` in the tmgr config directory (written atomically, mode 0600), names are trimmed, stripped of control characters and limited to 40 characters, at most 50 layouts. `Ctrl-] f` (or a click on the sidebar title) filters the sidebar: type words and only sessions whose name, title, folder or branch contain all of them stay, folded groups open while it is on; `Enter` keeps the filter, `Esc` inside the filter box clears it, and `Ctrl-] f` edits it again.

## 1.0.42

- `tmgr attach` writes a summary of a Claude session into its task when the session ends. When a session that you saw running exits or is stopped (not when it is resumed) and it belongs to a `tmgr run` task whose agent work run is recorded on this machine, a short preview is prepared in the background and a notice says `Ctrl-] S` to review it. The preview (5-10 lines: what was done, files changed, commits, pull requests, what is left) is written by Haiku (`claude -p --model haiku`, in a private empty folder, `--safe-mode`, no tools) from the transcript's tail: your requests, the agent's last messages and the structured edits, commits and pull request links only, never tool output; secrets are masked before anything leaves the process and again before posting. Without `claude`, or if it fails, you get a plain list of files, commits and pull requests. `p` posts, `e` edits (Enter new line, Tab saves, Esc discards), `s` or Esc skips; the buttons are clickable. Posting adds one comment marked as written by the session summary and, while the run is still running, also sets the run's agent work summary; a finished run is never changed, because the server refuses it. The run is checked on the server first and must belong to the task. A session without a task or run never posts. `Ctrl-] S` also summarizes the focused Claude session on demand. `tmgr config set attach.summary ask|always|never` (default `ask`; `always` posts without a preview unless the reply had links or code, `never` turns the automatic summary off). `tmgr session summary <session> [--plain]` prints the summary locally and sends nothing.

## 1.0.41

- `tmgr attach` can search the focused pane's scrollback and copy from it. `Ctrl-] /` (or `/` in scroll mode) opens an incremental search over up to 10000 lines of history: hits are underlined, the current one is reversed, the pane scrolls to it, and a bar shows `k/n`. It starts at the newest match; `Enter` keeps the search, then `n` goes to the next older match and `N` to the next newer one, `Esc` closes. Smart case: an all-lowercase query ignores case. Text wrapped over several rows is searched as one line. Copy mode is `Ctrl-] y` (or `c` in scroll mode): move the cursor with the arrows or `h` `j` `k` `l`, `0` and `$` for the line ends, `g` and `G` for the ends of the history, or a click; `v` starts and drops a selection, `y` (or `Enter`) copies, `Esc` clears the selection and then leaves. The copy is plain text (control characters stripped, wrapped rows joined) sent to the terminal clipboard with OSC 52 and, where `pbcopy` exists, to the system clipboard; it is never pasted anywhere.

## 1.0.40

- `tmgr attach` has a read-only git panel for the focused session. `Ctrl-] G` (also in `?` and the command palette; `g` is taken by grouping) or a click on the `⎇ branch ±N ↑N` badge in the pane header opens it: repo, branch and upstream, files changed or untracked with `+`/`-` line counts, commits ahead of the base branch (`origin/HEAD`, else `origin/main`, `origin/master`, `main`, `master`) and the pull request of the branch when `gh` is installed and logged in. `d` opens the diff against `HEAD` in a new pane below, through `$PAGER` (else `delta`, else `less -R`); `p` or Enter opens the pull request in the browser, only for an `https://github.com/<owner>/<repo>/pull/<n>` link. Nothing is ever committed, pushed or checked out: git runs with an argv (no shell), `--no-optional-locks`, `core.fsmonitor=false`, `core.hooksPath=/dev/null` and a timeout, in the session folder only, and a folder that is not in a git repository shows no badge and no panel. A failed or missing `gh` shows the pull request as unknown. The diff pane stays as an exited pane when you quit the pager: remove it with `Ctrl-] X`. Not in a remote attach.

## 1.0.39

- `tmgr attach` keeps saved prompts. `Ctrl-] i` (also in `?` and the command palette; `p` and `m` are already taken) opens a fuzzy list; Enter pastes the prompt into the focused agent's input without sending it (bracketed paste, control characters removed), so you can edit it and press Enter yourself. `tmgr config set attach.prompt.send true` also sends it. In the list `Ctrl-A` (or the `+ Add prompt` row) adds a prompt, `Ctrl-E` edits the selected one, `Ctrl-D` deletes it after a `y` confirmation. Prompts are plain one-line text, stored in `prompts.toml` in the tmgr config directory (written atomically, mode 0600); three defaults (run tests, commit and open PR, summarize what you did) show until you change the list. Do not put secrets in prompts. An invalid `prompts.toml` is left untouched and the defaults are shown until you change the list; the first save then keeps the old file as `prompts.toml.bak`.

## 1.0.38

- `Ctrl-] B` in `tmgr attach` turns broadcast on and off. While it is on and the focused pane is marked, what you type (text, Enter, Tab, Backspace), paste or drop into it also goes to the other marked panes; keys such as Ctrl-C, Esc and the arrows stay in the focused pane. A marked pane shows a reverse `BROADCAST` label on its bottom border, the others `not sent` (`only here` for the focused one; `BC`, `--` and `1` in narrow panes). Broadcast starts with every visible agent pane that is working or waiting, and leaves out panes that are starting, blocked, exited, asking a question or needing you (a permission prompt) and plain shells started from the form, so a prompt is never answered by accident. `Ctrl-] m`, or a click on a pane's label, adds or drops a pane; one you add by hand receives even if it asks or is a shell, an exited one never does. With the pane zoomed only it receives. Commands, the stop and interrupt buttons and their confirmations never fan out. Broadcast is never saved and is off in every new attach.

## 1.0.37

- The new-session form in `tmgr attach` (`Ctrl-] c`, or the `+ New session` row) gets an optional Task row for agent kinds. Type a key or a few words to pick from your open tasks (`Left` / `Right` cycle the matches), or type a reference like `TM-12` or `#12`. Starting with a task runs the same code as `tmgr run <REF> --agent <profile>`: the task's own clone and branch, the run recorded as Agent work, and the same run summary, which the form shows for you to confirm with `y` (`Esc` goes back; a stray Enter does nothing) before anything starts. The folder field does not apply to a task run. Tasks of local workspaces only (a cloud task still needs `tmgr run` in a terminal), and the row is refused inside an agent session.

## 1.0.36

- `tmgr attach` shows usage and context. The status bar (wide terminals) ends with `5h 34% · wk 82% · cx ~8% · $1.23`: the Claude 5-hour and weekly limits, the Codex weekly limit and the cost of the focused Claude session, read from the local `tmgr usage` data only (no network, no scan, the store is opened read-only: Claude limits stay current with the `tmgr usage statusline install` hook, the cost and Codex limits with a run of `tmgr usage`). `?` means unknown, `~` means old data (a limit not updated for 30 minutes, or a cost the store has not caught up with yet); 80% and more is yellow, 95% and more is red. The bar is hidden until some usage data exists. Each Claude pane header gets `opus · ctx 68% · bypass`: the model, how full the context is (read from the transcript; the window is a guess: 200k tokens, or 1M once the context is above 200k) and the permission mode, with `bypass` in bold red. Narrow panes drop the model first, then the context. `Ctrl-] ?` explains the status bar when the terminal is tall enough.

## 1.0.35

- `tmgr attach` shows the task a session works on as a chip in the pane header: `TM-644 · tm-644-open-desktop · 0:42` (task key, branch, time since the run started). The task comes from the session's run (`tmgr run <REF>`) and the run records of `tmgr`, else from the branch name when it starts with a task key of a category you have already worked in; no task, no chip. On a narrow pane the chip shrinks first: the branch, then the time, then it disappears, before the session name and state. Click the chip or press `Ctrl-] t` (also in `?` and the command palette) to open the task: in the desktop app through `tmgr://open?path=...` when it is installed, else in the browser. The link is built only from the validated workspace code and task id found in the run records and your configured server, never from agent output. The workspace code is known after `tmgr timer start` or `tmgr run` stored the task link; without it the chip is shown but `t` says there is no link. Not in a remote attach.

## 1.0.34

- Agent work accounting. The Claude Code hook now attaches the session id to runs started or finished through the tmgr MCP (`<session>/<agent>` plus the parent session for a subagent), and after a run finishes it adds the commits you made during the run (your author email, inside the run's time, from the run's branch or `HEAD`; sha, subject, repository and branch) to the run. Before writing, the hook checks the run on the server (same run, task and start time). `tmgr agent finish` adds the commits the same way. `tmgr config set hook_git_commits false` turns the commit collection off. Existing installs get this only after `tmgr hook install claude` is run again (it adds a `PostToolUse` hook for the agent-work tools only and says what it does).
- `tmgr usage task` and the upload attribute an orchestrator's own usage to the task it drives (role `orchestrator`, marked likely, only within its bursts of activity for that task: a gap of more than 30 minutes ends a window); usage that falls into the windows of several tasks at once is shown as shared and counted for none. Each agent shows active time (idle gaps of 5 minutes or more left out) next to wall time; the task's active time is the union over agents. The upload carries the price per model when it is fully known. Tasks without a category key now upload as `#<id>` (before, they were refused as invalid). A run session id of the form `session/agent` links only that agent's usage.
- `tmgr usage sync auto on|off|status`: optional automatic upload of a task's usage after each agent run. Off by default; it needs the existing `tmgr usage sync on` consent plus its own confirmation, which lists exactly what is sent and what never is. `tmgr usage sync on` ends with the same question (default No). Without a terminal, `auto on` needs `--yes-auto`. `tmgr usage sync off` turns automatic upload off too. Uploads otherwise still happen only when you run `tmgr usage sync`.

## 1.0.33

- `tmgr attach` tells you when a session needs you. A session that waits for a permission prompt, has an unanswered question (Claude's `AskUserQuestion`, or an open question from the `?N` list) or, if you turn it on, simply waits for input gets its name in bold yellow in the sidebar, one terminal bell and a macOS notification `<name> needs you: <reason>` (the text goes to `osascript` as plain arguments, secrets and control characters are removed). It signals once per wait (a wait is one stretch of the runner state, so scrolling a session out of the sidebar does not repeat it): a wait that becomes more urgent (input, then a question, then a permission prompt) rings once more, and a new wait rings again. Sessions already waiting when you attach are only highlighted, several signals in one moment make one notification and one bell, and a wait that starts in quiet hours stays silent. The session you are looking at stays silent while the terminal window has focus (or, for terminals that do not report focus, while you typed in the last 30 seconds). `Ctrl-] !` (also in `?` and the command palette) jumps to the next session that needs you. Settings: `tmgr config set attach.signal.permission|question|input true|false` (permission and question are on, input is off by default) and `attach.signal.quiet 22:00-08:00` (no bell or notification in these hours, the highlight stays; `off` clears it). Clicking the notification does not focus the session, use `Ctrl-] !`. The transcript is read for the sessions you can see, so a question in a hidden session is noticed through the runner state only. Phone push through `tmgr notify` is not part of this release. Not in a remote attach.

## 1.0.32

- The question list in `tmgr attach` keeps one question per list item or paragraph: an item with a bold title and several `?` sentences is one row, not one row per sentence (a reply with two numbered items now gives `?2`, not `?6`). The row shows the bold title (or the first question sentence), `Context` and the `Answer` quote carry the whole item, and `Go to` jumps to the start of the item. Haiku is asked for whole items; the rule fallback groups the same way. Rows follow the order of the message, newest message first. Questions already stored one sentence at a time keep working as they were.

## 1.0.31

- `tmgr attach` shows the subagents a Claude Code session has running. The session row gets `(+3)` after its name, and its activity line can be clicked (or `Ctrl-] u` on the focused session) to expand one row per subagent, such as `Explore: find auth routes  0:12`. Click a subagent row to open a read-only peek of its own transcript: its prompt, what it says and the tools it calls (never their output). The peek refreshes about once a second, scrolls with Up/Down, PageUp/PageDown, `g` and `G`, and closes with `Esc`, `q` or a click; nothing you type there reaches the subagent. A subagent counts as running until its result or completion notice appears in the session transcript, and a background one that has written nothing for ten minutes is dropped. Only the last megabyte of the session transcript is read, so a subagent started before that is not shown. Codex sessions show nothing. Not in a remote attach.

## 1.0.30

- `tmgr attach` shows what each Claude Code session is doing without opening it. While a session works, a line under its name in the sidebar (and after the state in the pane header when there is room) shows the tool it is running, such as `Bash: cargo test` or `Edit: api.rs`, with the turn time `0:42`; between tools it says `thinking`; when the agent keeps a todo list (`TodoWrite`, or the `TaskCreate`/`TaskUpdate` tools) the open progress `3/7` comes first. The runner client reads the agent's own transcript (never the screen), updates about once a second and only for sessions you can see. Secret-looking values in commands (`NAME=value`, `--password x`, bearer and `Authorization:` headers, URL credentials, well-known token prefixes) are hidden. Codex sessions show nothing. Not in a remote attach.

## 1.0.29

- In the `tmgr attach` question list, `Go to` (key `g`) jumps to the place in the pane where the agent asked: the pane scrolls back to the question and its lines are highlighted, and `Esc` returns to the live screen. When the question is no longer in the scrollback (the agent uses the alternate screen, the session was resumed, or the history scrolled away) it opens `Context` instead.
- `Fork` (key `f`, Claude Code sessions only) starts a new session with the same conversation (`claude --resume <id> --fork-session`) in a split pane named `<name>-fork-N`, and pastes the question into its input once the agent is ready, like `Answer` does, without pressing Enter. The original session keeps running and its question stays open. The runner copies only the conversation file into the new session's home. Needs a restarted runner of this version (`sessions_fork.v1`). On a narrow terminal the two buttons give way to the keys.

## 1.0.28

- `tmgr attach` collects the questions your agents ask and you have not answered yet. When an agent session stops, the runner client reads the agent's own transcript (never the screen) and picks out the questions in its last message: first by rules (a sentence ending in `?` outside code and quotes, `Answer:` slots, Claude's `AskUserQuestion` tool), then Haiku through your own `claude` command (`claude -p --model haiku`, your subscription, no API key) separates real questions from rhetorical ones; when `claude` is missing, busy or over its limit the rules alone decide. A `?N` badge shows the number of open questions in the pane header, on the sidebar row and in the status line. Click it or press `Ctrl-] q` to open the list: `Context` shows your message and the agent's reply around the question, `Answer` pastes `> Earlier you asked (12 min ago): "..."` and `Answer: ` into the agent's input without pressing Enter and marks the question answered, `Ignore` hides it (the `Ignored` tab lists them and `Restore` brings one back). On a narrow terminal the buttons give way to the keys `a`, `c`, `i`, `Tab`. Questions are kept on this computer, survive a restart and never close by themselves. Detection runs while `tmgr attach` is open; each pass continues from where the last one stopped.
- New `tmgr questions` lists the open questions (`--session`, `--status open|answered|ignored|all`, `--json`), `tmgr questions answer <id>` and `tmgr questions ignore <id>` set the marks (an id prefix of 4 or more characters is enough), and `tmgr questions haiku off` stops sending agent messages to Haiku so that only the rules are used (`tmgr questions haiku on` turns it back on). With Haiku on, the text of an agent message that looks like it asks something goes through your own `claude` command, like a normal chat; it is never sent anywhere else. Not in a remote attach.

## 1.0.27

- In `tmgr attach` you can resize panes with the mouse: drag the line between two side-by-side panes, or the header row of the pane below a split (not its buttons). With nested splits the nearest split owning that line moves; both sides keep a minimum size, and the ratio is saved with the tab layout. `Ctrl-] ?` mentions it.

## 1.0.26

- `tmgr attach` has colour themes: `dark`, `light` and `high-contrast`. By default it asks the terminal for its background colour (OSC 11) at start and picks `light` or `dark`; a terminal that does not answer within a quarter of a second gets `dark`. `tmgr config set attach.theme light` (or `dark`, `high-contrast`, `auto`) overrides the detection. All sidebar, border, status and dialog colours come from the theme; the colours inside the panes are the programs' own and are not changed. Not in a remote attach.
- The `tmgr attach` sidebar is resizable: drag its right edge with the mouse, or press `Ctrl-] <` and `Ctrl-] >` (also in the command palette and `Ctrl-] ?`). The width is 16 to 60 columns, never squeezes the panes below 10 columns, and is remembered with the layout. `tmgr config set attach.sidebar_width 32` sets the default until you resize it yourself.

## 1.0.25

- `tmgr attach` has tabs, like Warp: a tab is a set of panes with its own split layout. Split right or below (`Ctrl-] |` / `Ctrl-] -`, `Ctrl-] s`) adds a pane to the current tab, and the New session dialog (`Ctrl-] c`) gets a "New tab" option next to Right, Below and Replace. The sidebar is grouped by tab: a tab with several panes shows a `▾ <name> (3)` header with its sessions under it (the folder · branch line stays under each session), a one-pane tab is a plain session row. Click a tab header or a one-pane row to switch every pane to that tab's layout; click a session inside a tab to switch to that tab and focus its pane. A session is in at most one tab. `Ctrl-] N` / `Ctrl-] P` go to the next / previous tab, `Ctrl-] ,` renames the tab (the name stays in tmgr attach, the sessions keep their names) and `Ctrl-] &` closes the tab while its sessions keep running; all of them are in `?` and the command palette. `Ctrl-] g` now switches the sidebar between grouping by tab and grouping by repo. Every tab's layout is saved and restored on the next attach; the layout saved by an older version opens as one tab. Not in a remote attach.

## 1.0.24

- `tmgr attach` counts your own time in each session and shows it in the sidebar as `you 12m`. Time counts only while the terminal window is focused, the session's pane is focused and you did something in the last 2 minutes (typing and reading are counted separately); it stops when the window loses focus, the Mac sleeps or you detach, and several attach windows on the same session never count twice. The runner stores only start and end times under its own folder, never what you type or see. Restart the runner after the update.
- New `tmgr time` shows how long you spent in `tmgr attach`, per session, folder or task (`--by`), for today (`--today`) or since a date or age (`--since 2026-10-01`, `--since 7d`), with `--json`. It reads local files only, so it works with the runner stopped. Time of sessions bound to a cloud task is sent to that task by the attach client every few minutes and when you detach, only when the workspace has session time switched on, and never twice; it is sent again later if you were offline. `tmgr time sync off` keeps all time local, `tmgr time sync` shows the state, and `tmgr time idle <seconds>` (30 to 3600) sets how long without activity before time stops counting.

## 1.0.23

- Resume refuses an agent session whose folder was replaced by another directory or a symlink with `forbidden` "the folder of this session changed since it started", the same answer as for a shell session, both with and without a launch record. Before, the same case was refused later with `invalid_params` "approved folder changed".

## 1.0.22

- Resume (the play button in `tmgr attach`) works for agent sessions started before the launch record existed: the launch is rebuilt from the session's own record using your current profile, and when that is impossible the error says what to do. When the agent shim dies at start, the error now carries its last log lines, including a clear `no free terminal (pty) available` note when the machine has run out of terminals.

## 1.0.21

- `tmgr attach` shows the agent's own session title next to the sidebar entry and in the pane header, so names match what you see in Claude Code and Codex: the title you set with `/rename` in Claude Code (or the Codex thread name) wins; Claude's automatic title is shown dim to mark it as automatic. A name you set in tmgr (`Ctrl-] r`, `--name`, `tmgr rename`) always wins and is never overwritten, and renaming in tmgr does not rename the agent session. The label is display only: commands still take the tmgr name, and the status bar keeps showing it. Titles are read incrementally, only for the visible sessions and every few seconds, from the agent's own transcript in the session's sandbox home (Claude `.claude/projects/...`, Codex `.codex/session_index.jsonl`); only the session's own sandbox home is read, never your real `~/.claude` or `~/.codex`. Escape sequences and control characters are stripped and long titles are truncated. Not shown in a remote attach.
- The sidebar age now carries the state word, for example `waiting 2s` or `working 15s`, instead of the bare `2s`. When the sidebar is narrow the state word is shortened first (`work… 15s`) and finally dropped; the age is never cut.

## 1.0.20

- `tmgr attach` sidebar shows where each session works: the live folder of the agent process (it follows a `cd`) and the git branch, read from `.git/HEAD` without running git (worktrees and detached HEAD are handled; no branch outside a repo). Sessions in the same repo or worktree are grouped under a `▾ <path> · <branch>` header; a lone session gets a dim `path · branch` line under its name. Click the header, or focus it with the arrows and press Enter, to fold the group (a folded header shows the count, and turns yellow when a hidden session is blocked). Groups keep their order, so a session that changes folder never makes the list jump, and `Ctrl-] n` / `Ctrl-] p` follow the sidebar order and skip folded groups. `Ctrl-] g` switches grouping off and on (also in the command palette and `?`). The list refreshes every few seconds and only for the sessions that are visible. Not shown in a remote attach.

## 1.0.19

- `tmgr attach` can start a new session from inside: `Ctrl-] c`, the `+ New session` row at the bottom of the sidebar (click it, or press `Ctrl-] Left` from the leftmost pane to focus the sidebar, move with the up and down arrows, Enter on a row opens it, Esc or Right goes back to the panes) and the "New session" action of the command palette open a small dialog: kind (claude, codex, shell, your other agent profiles, or a custom command), folder (defaults to the focused session's folder, `~` expands, Tab completes), an optional unique name and where to open it (new pane to the right, below, or replace the current pane). Kind and placement are remembered. Agents start exactly as `tmgr run --agent <profile>` does (your real login, the runner's trust rules, the agent's own folder-trust prompt stays yours to answer) and a custom command as `tmgr run --agent-cmd`; nothing is confirmed for you, and when a start is refused the dialog stays open with the reason and the exact `tmgr run ...` command to try yourself. Not available in a remote attach.

## 1.0.18

- `Ctrl-] :` in `tmgr attach` opens a command palette: fuzzy search over the attach actions (each row shows its hotkey; the palette runs exactly what the hotkey does, so stop and close still ask first) and over the sessions by name (Enter focuses it), Esc closes, a click on a row works in mouse mode, `?` lists it.

## 1.0.17

- New `tmgr resume <session>` and a play button in `tmgr attach`: an exited session shows ▶ instead of ⏸ in its pane header and on its hovered sidebar row (also `Ctrl-] Enter` and `Ctrl-] R`). It starts the session again in place (same name, folder and agent profile, a new session id) and continues the agent's conversation: Claude Code with `claude --resume <id>` and Codex with `codex resume <id>`, the id read from the session's own last output, else `--continue` / `resume --last`; shells and `--agent-cmd` sessions run their command again. The old screen stays above a `-- resumed --` line. `tmgr resume` is terminal only and asks for a confirmation; the play button and `Ctrl-] Enter` / `Ctrl-] R` in an attached terminal ask nothing, because they are a deliberate click or key in your own terminal. Terminal-only (privileged) `tmgr` commands now also refuse inside any session that sets `TMGR_SESSION_ID`. `--json` supported. Link runs, bypass runs, records older than 7 days and queue runs without a pinned executable are refused. Restart the runner after the update.
- `tmgr attach` has real split panes: new shell panes open to the right or below the focused one, with the keys to move focus and resize them, and the layout is restored on the next attach. A shell is a sandboxed runner session started in the working directory of the focused pane, and the sandbox gives it its own home, so your shell rc files are not loaded. A shell that exits closes its pane and the neighbour takes the space. `Ctrl-] s` behaves as before (toggles two panes, or collapses back to one).

## 1.0.16

- New interactive menu: `tmgr` with no arguments in a terminal (or `tmgr ui`) opens a full-screen menu built from the command tree, so new commands and flags show up without menu code. Pick a group and a command, fill a form made of its flags and arguments (toggles for flags, choices for enum values, `~` in paths), see the exact command line, copy it with `ctrl+y`, and run it. After a run the menu shows "Same command next time". `/` or `ctrl+p` opens a command palette over all commands and your recent commands (recent commands are stored locally in `ui-history.json`, never the values of token/password-like options, and never for `login`, `auth`, `config`, `link`, `mcp`, `notify`, `alarm`, `agents login|logout|sync`, `usage accounts|sync`).
- The menu runs every command as a normal `tmgr` child process with the terminal handed over, so guarded commands (typed confirmations such as `queue enable`, `runner allow`, `run --mode bypass`) ask exactly as before and the menu never answers for you or adds `--yes`. Inside agent sessions and without a terminal `tmgr` still prints the status as before, and `tmgr ui` is refused there (exit 5 in an agent session, exit 10 without a terminal).
- Pickers in the menu forms: press `ctrl+o` on a task, session, workspace or agent profile field to search and pick instead of typing. Tasks come from `tmgr task list` (fuzzy filter, preview pane), sessions from `tmgr agents`, workspaces from `tmgr ws list`; the picker uses the form's `workspace` field when it is set.

## 1.0.15

- New `tmgr runner restart`: stops the running runner, waits until it has really exited and starts the installed version. Sessions keep running and reattach. It prints the old and new version and how many sessions were kept, works when the runner is down (it just starts it) and, when the runner is registered as a login service, starts it through the service (never a second copy). `--json` is supported; `--force` allows going back to an older version. `tmgr runner status` now says when the running runner is older than this tmgr and suggests `tmgr runner restart`.
- The systemd login service unit now has `KillMode=process`, so stopping or restarting the runner no longer kills the sessions. Run `tmgr runner install-service --install` once to update an existing unit; `restart` warns when yours lacks it.
- New `tmgr runner bind <WS:CODE|WS:TASK> <path>`, `unbind` and `list`: bind a local clone to a project (category) of an allowed cloud workspace without starting `tmgr run`. Terminal only, a typed confirmation, refused inside agent sessions; the folder must be a git clone whose origin matches the project's repository.
- `tmgr queue rules add --repo <path>` offers to bind the folder right there when the project's repository is not bound yet.
- Path arguments and prompts now expand `~` and `$HOME` (`--repo`, `--cwd`, bind paths, trusted folders and the path questions of `tmgr run`).
- Sessions get `CLAUDE_CODE_TMPDIR` pointing at their private temp dir (as `TMPDIR` already did), so Claude Code's Bash tool no longer fails with EPERM under `/private/tmp` on macOS. Restart the runner after the update.

## 1.0.14

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- `tmgr attach` takes the mouse: click a session in the sidebar to switch to it, click a pane in split view to focus it, scroll the wheel to read the history (scroll back down to return to live). If the agent turned on mouse reporting itself, clicks and the wheel are passed to it with coordinates relative to its pane. Select text with Shift-drag (Option-drag in iTerm2) or start with `--no-mouse`.
- Dropping a file into a session pastes its path into the pane under the mouse, exactly as without tmgr (paths with spaces and image files included). Pastes now always reach the agent in one piece, and a path that a terminal types instead of pasting (Warp) is delivered as a paste so Claude Code attaches the image.
- `Ctrl-] x` stops the focused session after a y/n question, `Ctrl-] X` removes an exited one, `Ctrl-] r` renames the focused session.
- Pane headers and hovered sidebar rows in `tmgr attach` show small buttons: ⏸ interrupts the agent's current turn (Esc for Claude Code and Codex, Ctrl-C otherwise; disabled unless it is working), ■ stops the session after a y/n question, ✕ closes it (an exited session is removed, a running one asks "stop and remove?"). Narrow panes hide the buttons; the keys stay.
- New `tmgr rename <session> <new-name>` (same id, the name must be unique, `--json`). The runner gets `sessions.rename`; restart it after the update so attached clients and the desktop list show new names.
- Autopilot `--dry-run` no longer needs a real usage number: it starts nothing, so it only warns that the usage limits were not checked.
- `--only` now narrows the task list before the tasks are fetched and checked, and an unknown key fails before the interview.
- Checking candidates retries connection errors with a backoff, and a task that still cannot be checked is shown as "could not check, retry" instead of "refused"; the check stops with an error if the server stops answering. Progress lines are printed while the tasks are read and checked.
- Two tasks that would show the same key (for example two TM-210) now show as `task-<id>`.
- A dry run shows its tasks as "planned (dry run)" instead of reusing the failed state of an older run, and "new tasks need your confirmation" no longer counts tasks outside `--only`, `--skip` or `--tasks`.
- `status --watch` redraws in place instead of filling the scrollback, and the status shows "checking usage..." until the first limits are read.
- Prompts of `tmgr queue autopilot` now require stderr to be a terminal too (they are written there), instead of waiting silently for an answer nobody can see.
- "Teams at the same time" now says that the rule's `--max-concurrent` caps it and how to change it (remove the rule and add it again).
## 1.0.13

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- Autopilot has an orchestrator: one planning agent per run reads only the signed task texts, inside the runner sandbox (claude-code, tools limited to reading and writing files, no tmgr token or signing key), and returns the start order, groups of tasks that touch the same code, eco or heavy per task and a triage. The CLI checks that output strictly before it uses it; a bad plan stops the run with nothing written.
- Triage: a task an autonomous team cannot do gets a comment with the reason and a question for you, and moves to "Needs feedback" or "Blocked" (at most 3 per run, only after the task is checked unchanged and free).
- Parallel teams: `--max-teams` (default 2) runs at once, `--team-size` (default 3) agents per team (lead and workers), `--team-mode eco|heavy|orchestrator`, `--profile claude-code|codex` (codex runs one agent per team). Every task still ends as a pull request and moves to Review; nothing is merged.
- New per-run flags: `--only`, `--skip`, `--order` and `--dry-run` (plan and triage preview only: no comments, no status changes, no code, the queue stays off). Try `tmgr queue autopilot --dry-run` first.
- `--resume-after-reset yes` now continues tasks paused by a usage limit once the window resets: the team picks up the pushed work in progress and the draft pull request becomes ready for review.
- `tmgr queue autopilot status` and `tmgr queue status --tail` show the plan order, needs feedback, blocked, and per team its step and agents. The status JSON only gains fields.
- Runner: new `orchestrator.create` and `team.v1` capabilities; restart the runner after the update.

## 1.0.12

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- The queue runs by itself: `tmgr queue enable` (typed I AGREE as before) now hands a background loop to the runner, which ticks the queue every 30 seconds until `tmgr queue disable`. `tmgr queue run-once` stays for a manual pass. A runner restart or upgrade suspends the loop and resumes it with its counters. All gates stay: rule persona, taken re-check, approvals, leak gate, max concurrent, hours.
- `tmgr queue status --tail` (also `--watch`, `--follow`) shows the summary and streams what happens: picked, starting, running, PR opened, held, skipped (taken), failed, done, stopped.
- New `tmgr queue autopilot`: one interview (each question has a flag, Enter keeps the last answer, `--yes` reuses them all) and one typed `I AGREE`, then the runner drains the chosen tasks of a cloud rule in the background and the terminal is free. Finish is a PR, never a merge. `tmgr queue autopilot status [--watch] [--json]`, `pause`, `resume`, `stop`, `log`.
- Confirm in the CLI: autopilot signs the agent-run approvals itself with this computer's own key (P-256, private key only in the OS keychain; never a file). The key is registered as a `cli` key and needs the opt-in login scope: `tmgr login --scopes <your scopes>,agent-approvals:write`. Signing is refused inside agent sessions and without a terminal. `tmgr runner allow` pins a CLI key only when it is this computer's key; CLI keys of other computers are listed and not pinned.
- The CLI confirm signs v3 approvals like the web: it also signs the persona instructions and workspace rules the server offers, shows them before `I AGREE`, and refuses a task whose persona, rules or repositories changed since they were shown.
- Usage guard with real numbers: Claude subscription windows are read with Claude Code's `get_usage` request (no model turn, no cost), Codex windows with `codex app-server`; statusline and rollout readings are used when fresher. A number older than 15 minutes counts as unknown and blocks new starts; nothing is guessed. Soft limit (default 50%): no new tasks. Hard limit (default 80%), `stop` and the time limit: running agents are stopped, their tracked changes are committed to the task branch without running the clone's git config, a draft PR is opened through the normal publish checks (leak gate included), the task gets "Paused: usage limit reached at N%" and its agent run is cancelled with that reason.
- Autopilot also stops on: nothing left, cost cap (API-key runs, list-price estimate), max hours, max tasks, 3 failures in a row. It always turns the queue off and writes a summary (PRs, drafts, held, skipped, failed, what stopped it). Push notifications (when a push token is set): started, picked, PR opened, held, skipped, limit, new tasks that need confirm, stopped.
- Tasks that match the rule later are never signed automatically; they are counted as "new tasks need confirm".

## 1.0.11

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- Fix: a queue rule started tasks that had no persona at all (owner-action tasks included), because only a different persona counted as "taken". A task is now a candidate only while the rule's persona is among its persona assignees, for cloud and local workspaces alike. This is checked when the task is first seen and again on a fresh read right before the start.
- A task without the rule's persona is skipped with the audit reason `persona_missing` and gets no comment. Pickups waiting for approval or already approved whose task has no such persona expire on the next pass (`tmgr queue run-once`), so nothing started by mistake is left in the list.

## 1.0.10

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- Fix: every pickup of a cloud workspace failed to start with `a cloud task run carries only the title and description`. The queue no longer puts the rule's persona into the bundle of a cloud task, and the bundle now names the same permission mode as the start request. The runner's check is unchanged.
- Pickups that failed with that error (or with `bundle permission_mode differs from the effective mode`) are proposed and started again by the next `tmgr queue run-once` after updating; nothing to retry by hand. Their empty run folders are removed, and a start that the runner refuses no longer leaves its run folder behind.
- Before it starts an agent, the queue re-reads the task and skips it when it was taken: a person other than you is assigned, a persona other than the rule's is assigned, an agent run is running, or the status no longer matches the rule. The pickup ends as `skipped_taken`, frees its slot, and the task gets one comment `Auto-run skipped: this task was taken by <names>.` (no repeat while it stays taken). When the task is free again it is picked up normally. A change of status alone skips silently.

## 1.0.9

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- Leak gate for mixed private/public cloud runs: before a publish pushes anything, the CLI looks up the visibility of every repository of the run (`gh repo view`). When a repository that is not known private gets commits and another repository of the run is not known public (or belongs to another owner), the commits, their messages, author and committer identities, the branch name, the pull request title and body and the changed file paths of the public side are checked against the files of the private side. It looks for copied code (token fingerprints that survive re-indenting, re-wrapping, comments, base64, hex and unicode escapes), foreign files, secrets, internal names (package prefixes, hostnames, IPs, environment variables) and content it cannot scan (binary or larger than 512 KiB files, submodules, symlinks). Single-repository runs and runs whose repositories share visibility and owner are not gated.
- A publish that the gate stops is held: nothing is pushed, no branch is left in your repositories, and the task gets one comment and the agent run is cancelled, both with categories and counts only (no repository names, paths or code). A held queue pickup frees its slot and is not published again, also not by an older CLI.
- `tmgr run <task> --review` (owner terminal only, refused in agent sessions) prints every finding with the public location, the private reference and the public diff. `--review --push` re-imports the run, refuses when a branch changed since it was held, shows the findings again and publishes after you type the repository names. `--review --drop` releases the hold after you type the task key; the run folder stays.
- `tmgr queue status` shows the status `held` with the categories.
- Known limits: the gate targets accidental and lazy copying, not a determined exfiltrator. It does not catch paraphrased code, renamed identifiers, fragments shorter than about 25 tokens, content that comes from private binary files or files over 512 KiB, or credentials outside the known patterns. The agent can still read both repositories; the environment and terminal guard on `--push` (unchanged since earlier releases) is the real barrier.

## 1.0.8

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- Cloud runs in several repositories (off until a category has a repository list): a category can name up to five GitHub repositories (Category settings > Agent run repositories in the web or desktop app). A task of that category then runs in one run folder with one clone per repository (`backend/`, `frontend/`, ...); the agent starts in the run folder and can write only into those clones. Categories without a list keep working exactly as before with their GitHub link.
- Approvals now cover the repository list (signature v2): the server cannot add, drop or swap a repository after you approved a task. When the list of a category changes, its tasks need "Confirm for agent runs" again. Older approvals keep working in categories without a list.
- `tmgr run <cloud task>` asks once, in a terminal, for the local clone of each listed repository and checks its origin. A list that mixes private and public repositories (or owners) needs the category code typed in: the agent can read every clone, so private code could end up in a PR of a public repository.
- Publish opens one pull request per repository that has new commits, links them to each other and leaves one comment on the task with all links. If any repository is refused (default branch, `.github/` changes, merge commits or unrelated history), nothing is pushed.
- Queue rules take `--repo` several times for a multi-repository category; the rule's repositories must match the category's bound clones exactly. `queue.toml` and `runner-allow.json` switch to version 2 only once you use a multi-repository rule or list; older tmgr versions refuse those files.
- After updating, restart the runner (`tmgr runner stop && tmgr runner start`): an older runner refuses multi-repository runs.

## 1.0.7

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- Cloud runs (off until you turn them on): your agents can start tasks of a cloud workspace on this machine. Three locks: "Let my agents run my tasks" in the workspace settings (per person, off by default), `tmgr runner allow <workspace> [--for 8h|7d|30d|forever]` in a terminal (default 30 days, re-type the workspace code, refused inside agent sessions), and a signed approval on each task. Tasks you write in the web or desktop app are approved automatically; other people's tasks, older tasks and tasks made by agents need one "Confirm for agent runs" click (also for several tasks at once).
- Approvals are signed on your own devices and checked on this machine against the keys pinned by `tmgr runner allow`, so the server cannot invent or change an approved task. Any edit or comment by someone else or by an agent cancels it. `tmgr runner allowed [--json]` shows what is allowed and when it expires, `tmgr runner disallow <workspace>` removes it.
- `tmgr run <cloud task>`: the agent gets only the title and description, works only in the repository bound to the task's category (its GitHub link; asked once), and you get a push notification for every start. `--mode bypass` is accepted for these tasks only, always inside the sandbox.
- Network for cloud runs on macOS: the agent can reach only its model API and GitHub (fetch) through a local proxy; everything else, DNS included, is blocked. On Linux the network cannot be limited this way, so unattended runs never use bypass there.
- `tmgr run <cloud task> --publish` and the queue: when the agent finished cleanly, the CLI pushes its `tmgr/<key>-...` branch to the bound repository and opens a pull request with `gh`. It never pushes the default branch, never merges, refuses changes under `.github/`, and moves the task to Review with a comment linking the PR.
- Queue rules may now use an allowed cloud workspace (`auto = true`, a project and a bound repository required); tasks without a valid approval are skipped and logged.
- The sandbox also denies `~/.config/gh`, `~/.git-credentials` and `~/.config/git/credentials`.

## 1.0.6

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- New `tmgr usage sync`: uploads one summary per task so the people in that task's workspace can see what the AI work on it cost. A summary holds the AI cost (API-equivalent), tokens, time, the tree of agents and the names of tools, skills, plugins, MCP servers and hooks used. Pull requests stay on your machine and are not uploaded. It never holds prompts, replies, file contents, paths, command lines or arguments. Every member of the task's workspace can see it. Local workspaces are never uploaded, and nothing is uploaded automatically.
- Two locks must be open before anything is sent. First, run `tmgr usage sync on` in a terminal: it shows who can see the data and the exact JSON of your latest task, and asks you to type `yes` (`--yes` is not accepted). Second, turn on "Agent usage sync" in TMGR Settings → Agent work, which the CLI can neither read nor change.
- `tmgr usage sync --dry-run` prints exactly what would be sent and works without consent. `tmgr usage sync status` shows whether uploading is on and the result of the last run, `tmgr usage sync off` turns it off, and `tmgr usage sync forget` (all tasks, or one with `--task REF`) deletes your uploads from the server. Run `forget` before `tmgr usage reset`: reset clears the local upload history, so a smaller upload could later replace a fuller one on the server.
- Other options: `--task REF`, `--days N`, `--no-scan`, and `--force` with `--task` to send a task that has less usage locally than what was uploaded before. At most 25 uploads a minute; the exit code is 1 when something failed.
- Login: uploading needs the scope `agent-usage:write`, which is not in the default login. Run `tmgr login --scopes workspaces:read,tasks:read,tasks:write,tasks:create,comments:create,time:read,time:write,agent-usage:write` once.
- Model and version names that contain characters outside letters, digits and `. _ : + -` (for example `/`) now show as "other" instead of being rewritten, in `tmgr usage task`, in the uploads and in the desktop app's task usage window.
- New JSON schema `usage_sync`.

## 1.0.5

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- The clones `tmgr run` makes for a task (`<repo>-worktrees/<branch>`) skip the folder-trust question when the repository itself is trusted (`tmgr runner trust <repo>`, or answering the question in the repository folder). Only a clone exactly one level below `<repo>-worktrees`, not named `queue`, whose git alternates name that repository's objects, with an unchanged repository identity, and while no running agent works in a folder above the clone. Queue clones, link runs, folders inside a clone and clones anywhere else are never covered, and answering the question inside a clone does not trust the repository. Needs a runner restart after upgrading.
- A folder you removed with `tmgr runner untrust` is no longer added again when the runner restarts: a session's answer to the trust question is read once.
- Security note: to skip the trust question the runner sets `projects.<folder>.hasTrustDialogAccepted` (one key, for that one folder) in the copy of `.claude.json` inside the run's own home. Your real `~/.claude.json` and `~/.claude/settings.json` are never written.
- Usage made by an agent that reports its work through the tmgr MCP agent-work tools (`start_agent_work`, `update_agent_work`, `finish_agent_work`) is now linked to that task, including the subagents it starts, so `tmgr usage task REF` and `tmgr usage --task REF` no longer show "No usage linked" for it. Only the task id and run id of those calls are read, never the summary, commits, branch or links. A call by task id alone is linked as `likely` (`agent_work_task`), a call by run id as exact (`agent_work_run`). Only the MCP servers named `tmgr` and `tmgr-local` are read. The first scan after the update re-reads all Claude Code logs once.
- `tmgr usage task`: a Codex session started by a Claude Code call now counts only for the task that call belongs to, so one Codex session is never counted in two tasks, and Codex sessions with nothing for the task are left out of the tree.

## 1.0.4

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- Runner: the agent now receives the task. The approved run bundle becomes the agent's first message through each profile's prompt arguments (claude, codex, cursor-agent, agy, opencode): `Task: <title>`, then the description and comments when there are any. Comments not confirmed as written by a person are fenced as untrusted, control and bidi characters are removed, and above 4000 bytes the message is the title plus a pointer to `.tmgr/task.md`, which always holds the full task. The text is bound to the approved bundle, and the prompt arguments are now part of the approved command line, so a profile cannot slip in an extra flag. Session listings show `<task prompt, N bytes>` instead of the text.
- Security note: the task text is passed on the agent's command line, so other processes of the same user can read it in the process list (`ps`) while the agent runs.
- Runner: trusted folders. `tmgr runner trust [DIR]` (typed confirmation, refused inside an agent session), `tmgr runner untrust` and `tmgr runner trusted` manage the list. When you answer "Yes" to Claude Code's trust question in a run you started yourself from the CLI or desktop, that folder is remembered and the next run there skips the question. Nothing is learned from queue, link or restored runs. Worktrees and clones are separate folders and ask again.
- `tmgr usage task REF [--tree] [--days N] [--no-scan] [--json]`: cost, time, tokens and the agent tree (main session, subagents, linked Codex sessions) of one task over the last 30 days (`--days N`, up to the 90 kept), with the tools, skills, plugins, MCP servers and hooks used. A Codex session started by a Claude Code call is attached to it (`exact`, or `likely` when the match is ambiguous). `--json` carries the `task_usage.v1` aggregate under `data.aggregate`; it holds only names, numbers and times, never paths, prompts or arguments. New JSON schema `usage_task`.

## 1.0.3

- This release is still not signed (no minisign secrets), so its tarballs have SHA256SUMS only and it is published as a prerelease.
- `tmgr board` has a filter bar at the top, like the web and desktop boards: `[workspace ▾]  Project: TM ▾  Assignee: me ▾  Persona: - ▾  /search…`. `w` switches the workspace (cloud and local `local:<code>` workspaces in one list), `p` the project, `a` the assignee (everyone, me or a member), `P` the persona (any, my personas or one persona), `/` searches as before, `x` resets all filters and `f` opens a menu with all of them. Clicking a chip opens the same picker. On terminals narrower than 100 columns the bar collapses to `WORKSPACE · 2 filters`; `f` opens the menu.
- The project, assignee and persona filters are remembered per workspace in `board-filters.json` in the tmgr config directory (the search text is not). `--ws`, `--project` and `--mine` still work and override only their own field of the remembered state. Assignee and persona filters apply to the tasks the board has loaded (the first 100 per column, shown as `+` in the task count); the project filter is applied by the server.
- The `?` help and the bottom hint bar list the new keys.
- Runner agent profiles: `gemini` is removed (`tmgr run --agent gemini`, queue rules and restores fail with "agent profile gemini was removed; use agy"; a gemini.toml of your own still works) and `agy` (Antigravity CLI) is added with permission modes `ask` (no flag), `accept-edits` and `plan`, the prompt via `--prompt-interactive`, resume via `--continue` and instruction files AGENTS.md and GEMINI.md. agy sign-in is stored in the macOS keychain, which the sandbox denies, so agy starts signed out in every run and there is no `tmgr agents login agy`; its idle screen is not recognised yet. The queue refuses `--dangerously-skip-permissions` for agy.
- opencode profile: modes `ask` = `--agent build`, `accept-edits` = `--agent tmgr-accept-edits`, `plan` = `--agent plan`, with project config switched off (`OPENCODE_DISABLE_PROJECT_CONFIG=1` plus `OPENCODE_CONFIG_CONTENT`) so every built-in agent asks before bash, web and anything outside the project and `plan` denies edits. The project's AGENTS.md is therefore no longer read automatically. `OPENCODE_*` variables are no longer passed from the caller's environment, and the queue refuses `--auto`.
- The warning `N events are older than the 90 days of kept history and were not stored` reaches stderr only the first 3 times on a machine (counted in the local usage database); `--json` still lists it in `warnings[]` every time.

## 1.0.2

- This release is still not signed (no minisign secrets yet): SHA256SUMS only, published as a prerelease.
- `tmgr usage limits` no longer jumps between values when several Claude Code sessions are open: every session reports its own copy of the limits and an idle one repeats an old reading, so per account and window the window that resets last is the current one and its highest reading is shown (usage only grows within a window); readings of a window that has already reset are ignored, and the age is that of the reading shown. Statusline snapshot files are removed after 8 days (was 30) or once all their windows have reset.
- `tmgr usage limits` warns on stderr (`warnings[]` in `--json`) `Claude limits: run \`tmgr usage statusline install\`` when there is no Claude reading or the newest is older than 24 hours.
- `tmgr init claude` also says, on stderr (`note` in `--json`), that rate limits need `tmgr usage statusline install`, which keeps your own status line; `tmgr init claude --install` now points at `tmgr usage statusline install --install`.

## 1.0.1

- This release is still not signed: the minisign secrets are not set up yet, so its tarballs have SHA256SUMS only and it is published as a prerelease.
- The runner checks the whole command line, not only the executable: queue starts send the digest of the approved command (profile command and arguments, model and `ask` arguments, with the pinned executable; runner cap `argv_pin.v1`, required), and `tmgr run` sends the executable pin and the command digest it resolves after the confirmation. A runner that would start anything else refuses with `forbidden`.
- `runs.restore` refuses a queue run recorded without an executable pin (queue the task again) and checks the resume arguments against the profile it launches.
- `tmgr run` and `tmgr queue run-once` refuse a runner that is still the 1.0.0 one (it cannot check the command line): run `tmgr runner stop && tmgr runner start` after updating.

## 1.0.0

- This release is not signed: its tarballs have SHA256SUMS but no minisign signatures, and it is published as a prerelease. Signing comes back in 1.0.1.
- Release binaries include the runner (`--features runner`). The runner, `tmgr run`, `tmgr attach`, `tmgr agents`, `tmgr peek`, `tmgr send`, `tmgr halt` and `tmgr queue` are experimental; runs start only for tasks of local workspaces (owner decision 16a.11).
- `tmgr agents watch` follows the state changes of all sessions until Ctrl-C (`--json`: one object per line); `tmgr peek <SESSION>` prints what a session shows right now as plain text; `tmgr send <SESSION> <TEXT>` can wait for the agent to answer. Built-in Claude Code and Codex profiles recognise an idle agent as `waiting`. `tmgr run` checks the agent's login first and exits 2 with a hint when it is missing. `tmgr run --trust` pre-accepts the agent's folder-trust prompt for that folder and run only (needs a terminal).
- The runner checks the agent's executable against the path and sha256 the owner approved (`exe_pin.v1`) and refuses any other file; the pin covers that file only, not the interpreter of a script.
- `tmgr queue run-once` starts real runs: an approved pickup is started by the runner in its clone (`<repo>-worktrees/queue/<pickup-id>`, `clone_of` the rule's repository) with the approved bundle, `permission_mode = ask`, its start key and Agent work recorded like `tmgr run`; the session is named `<KEY> rule:<rule>`. The runner is started when a pass may need it; a runner that is down or older than this tmgr stops the pass with no pickup changed. A run the runner no longer knows counts as exited; a connection error never frees a slot, and a start the runner did not confirm becomes `unknown_start` (audited as `start_unconfirmed`) until its start key is found. The bypass check now covers the profile's `ask` arguments, which the run actually gets, and the approval pins that full launch line; a profile without a `[permission_modes]` table is refused at rule add and at every pickup. Each queue start sends the approved executable path and sha256 (`exe_pin`, runner cap `exe_pin.v1`, required): the runner refuses to start any other file even when its own PATH finds a different one; the pin covers that file only, not the interpreter of a script or what a wrapper starts, and the approval screen says so. Mock runs (`queue-mock-runs.json`, `mock_runs` in the report) are gone. The gates are unchanged: `I AGREE` to enable or add a rule, human-authored tasks by default, `auto` only for human authors, no profile without permission prompts, sandbox always on.
- Local workspaces keep a hash-chained edit journal (schema 13, created by the desktop app; the CLI never migrates a workspace and keeps working on schema 12 without recording anything). Task create/delete, title, description, editor-data and checkpoint changes and comment create/edit/delete are recorded in the same transaction with who wrote them. Every CLI write is recorded as `unattended`, in a terminal or not; only the desktop UI counts as you typing. `tmgr task confirm <ref>` (local workspaces; needs a terminal, refused with exit 5 inside an agent session and exit 10 without a terminal) shows the full task text (title, description, editor data, checkpoints, every comment) and, once you type the first 12 characters of its snapshot hash, records that you confirmed exactly that text; tasks made by scripts, agents or an older app count for the queue only after that, or after you edit every part of them in the desktop app. A process that can write the workspace file directly can still forge a terminal or the file; the chain makes edits outside the app and the CLI detectable, not impossible.
- `tmgr queue` (experimental, hidden, `runner` builds): a task counts as `human` only with positive evidence in the local edit journal (created by the owner, no later non-human edit, a verified hash chain, and the text the bundle shows equal to what the owner wrote or confirmed) instead of the local activity log. `tmgr queue approve` first walks the edit journal from genesis and refuses a workspace whose journal does not verify.
- `tmgr run <REF> --agent <profile> [--mode ask|accept-edits|plan] [--base B] [--model M] [--cwd REPO] [--yes] [--no-attach]` (`runner` builds) runs a task of a local workspace (`--ws local:<code>` or a local default workspace). The repository comes from `tmgr project map` (or `--cwd`), the branch from `branch_template`, and the agent works in a fresh clone at `<repo>-worktrees/<branch>` (`git clone --reference`, hooks and credential helpers off); when that folder, or the clone of an earlier run of the same task, still exists the run is refused with exit 6. The sandbox cannot write your repository, so the agent's commits stay in the clone: `tmgr --ws local:<code> run <REF> --fetch` brings the task's branch into your repository without running any git configuration or hook of the clone and without following symlinks out of it, also after the task was renamed (a plain `git fetch` from the clone would run its configuration, which the agent could change). `tmgr run` prints that command when it starts and again when the live view closes (`fetch` in `--json`). The run bundle and its author kind come from the edit journal, the same snapshot the queue uses. A confirmation shows the task, author, repository, clone, branch, agent and mode; without a terminal it needs `--yes`. Tasks of cloud workspaces are refused with exit 2 (runs start only for local workspaces, owner decision 16a.11). The runner records the run as Agent work of the task: opened at the start, updated every 10 minutes, finished on exit (`succeeded`, `failed`, or `cancelled` after `tmgr halt`), also when the session ended while the runner was down. Profiles without a `[permission_modes]` table are refused for task runs, so a run never starts in an agent's own default mode. `--base` must name a branch, tag or commit of the repository.

## 0.8.0

- `tmgr usage [--today|--yesterday|--week|--month|--since DATE [--until DATE]] [--by tool|model|account|project|branch|day|task] [--task REF] [--tool claude|codex] [--account LABEL] [--no-scan] [--json]`: local AI tool usage (Claude Code now, Codex through the usage engine) read from the tools' own session logs by the new `tmgr-usage` crate. Without a period it shows today, 7 days and 30 days per tool and model. Every dollar figure is an API-equivalent cost at public list prices, not your subscription bill, and says so; events of models without a price are counted separately, left out of the cost and reported as a warning (`usage_unpriced`). Days follow the local time zone. A scan of new log lines runs first (`--no-scan` skips it; on a terminal a one-line note appears while the very first, large scan runs).
- Usage is linked to tasks: `--by task` and `--task REF` read the Agent work runs of your cloud workspaces (when signed in) and of all local workspaces (`--ws CODE` or `--ws local:CODE` limits it to one) and attribute each event to exactly one run, best match first: the run's session id, then branch plus time window, then repository plus time window (the repository comes from the run in `runs.json`, else from `tmgr project map`). Events that fit several runs go to an "ambiguous" bucket, listed with their candidate runs and never counted twice; the rest is "unattributed". A session that covers two tasks in a row is split by timestamp, and subagent usage follows its parent session. A workspace that cannot be read gives a warning (`usage_runs_unavailable`) and does not stop the others; signed out, cloud runs are skipped with `usage_runs_cloud_skipped`. Only `--by task` and `--task` fetch runs.
- `tmgr usage limits` (percent used, reset countdown, source and age per tool, account and window; "No limit data yet" when empty), `tmgr usage scan`, `tmgr usage accounts [list|add --tool T --root DIR --label L|remove LABEL]`, `tmgr usage pricing [show [--model TEXT]|update [--offline]]` and `tmgr usage reset` (deletes all stored usage data; needs a terminal confirmation or `--yes`). `pricing update` downloads the public LiteLLM price list over HTTPS without any credentials or usage data (size capped), saves it and re-prices stored events; `--offline` goes back to the bundled snapshot.
- `tmgr usage statusline install [--account LABEL] [--install]` prints the Claude Code `statusLine` command that reports rate limits to tmgr, the exact `settings.json` path and a diff preview, and changes nothing. With `--install` it shows the diff, asks for a confirmation in a real terminal (`--yes` never satisfies it), writes `settings.json.tmgr-backup-<timestamp>` and then the new file atomically, and prints the rollback commands. It warns when `.claude/settings*.json` in the current directory defines its own `statusLine`. `tmgr usage statusline uninstall` restores the previous command. The hidden `tmgr usage statusline-hook [--chain CMD]` reads Claude Code's JSON from stdin (at most 1 MiB), keeps a whitelisted snapshot, runs the chained previous command (2 s limit, stderr dropped) and prints only that command's output; it never fails and opens no database.
- JSON schemas `usage_summary`, `usage_limits`, `usage_accounts` and `usage_statusline`. Projects appear as `{name, hash}` only (the hash is the SHA-256 of the working directory path the tool logged); no prompt, response or tool text is ever read, stored or printed.
- `run` and `run_list` (`tmgr log --json`, `log --follow`): new nullable field `session_id`, the tool session the run was started from.
- `tmgr usage`: statusLine snapshots now reach the right account (they are filed under a hash of the account's config directory, never a path) and old snapshots are deleted after 30 days. The default `claude` and `codex` accounts are always `~/.claude` and `~/.codex`; a different `$CLAUDE_CONFIG_DIR` or `$CODEX_HOME` shows up as `claude-env` / `codex-env`. Account paths are printed as `~/...` or `<external>/name`. `usage_statusline` no longer has a `diff` field; the preview shows only the `statusLine` key, hides secret-looking commands, and an install is refused with exit 6 when `settings.json` changed while waiting. `statusline install` is refused on Windows. `pricing update --url` accepts only the LiteLLM list or a loopback address (exit 2 otherwise).
- `tmgr usage` accuracy: Claude fast mode events are priced with the LiteLLM fast multiplier, branch links need the same repository, Codex child threads follow their parent session, Codex cache writes are no longer counted as plain input, locally compacted Codex records are counted once, and a parser upgrade rewrites stored rows. Concurrent scans no longer fail. Folded days follow the local time zone. New warnings: `usage_history_dropped`, `usage_task_history_limited`, `usage_scan_bad_lines` (separate from `usage_scan_errors`) and `usage_runs_truncated`.
- Privacy: `--by task` and `--task` use your own TMGR login to read your Agent work runs (cloud and local workspaces); this is the only authenticated request. Scanning, limits and the statusLine hook need no credentials, and vendor tokens or keychains are never read.
- Experimental and hidden (`tmgr link`): `tmgr link add NAME --ssh user@host --jump JUMPLINK` reaches a follower through an existing pinned link (one hop). Both hops run with `-F none`, a dedicated key, `IdentitiesOnly`, `IdentityAgent=none`, no forwarding and `StrictHostKeyChecking=yes` against their own pinned host key; the jump is a `ProxyCommand` built from validated tokens only (absolute paths without spaces or shell characters, no `%`, no IPv6 literals). The target's host key is read through the jump at `link add` and confirmed as before; `link test` uses the jump too. The jump host's owner enrols the leader's key with `tmgr link trust KEY --as leader --name NAME --as-jump-for HOST:PORT[,...]` (privileged, at most 4 DNS-name or IPv4 destinations): the line allows forwarding to those destinations only (`permitopen`) and no remote listeners (`permitlisten` with an unmatchable host, since `none` is not accepted there), `trust` refuses unless `sshd -T` shows `AllowTcpForwarding local|yes`, `AllowStreamLocalForwarding no`, `PermitTunnel no` and `DisableForwarding no` (key options cannot block remote Unix-socket forwarding, so use a dedicated jump account with a `Match User` block), and the link answers `hello` but refuses every other method. `tmgr link list` shows it as a jump enrollment; `link revoke` removes it. Through a jump the follower sees the jump host's address, so its `link trust --from` must list that address. Every leader-to-follower connection, including `run --on`, `agents --host`, `attach --on` and `halt --on`, goes through one helper that applies the jump. A link used as a jump cannot be removed while others use it, and a jump link cannot itself be jumped.
- Cycle protection: the worker's `hello` reply gains an optional `link_key` (the follower's own link identity). `link add` now requires the follower's handshake to carry a valid `link_key` (exit 9 "too old or unidentified" otherwise; run `tmgr link init` on the follower), refuses one that has this machine's identity or already leads this machine, and stores the key; links added before this show `identity: unverified` in `link list` with a warning that cycle protection does not cover them; `link trust` refuses the key of a follower this machine leads; the worker refuses a leader whose key is its own identity or a follower of its machine. Each refusal is audited.
- Experimental and hidden, only in builds with the `runner` feature: `tmgr queue` is the local auto-run queue base (TM-521). It is off by default and starts nothing yet: the runner cannot start queue runs, so `tmgr queue run-once` records mock runs (`queue-mock-runs.json`, ids `mock-N`) and prints that no agent was started. Rules live in `~/.config/tmgr/queue.toml` (0600, directory 0700, versioned, unknown fields such as `mode` or `bypass` make the file unreadable) and only name tasks of local workspaces (`local:<code>`) assigned to a persona, with an agent profile, a repository folder, `max_concurrent` (1 to 3, 3 agents at once overall), optional `hours` (`HH-HH`, wraps midnight) and `trusted_authors` (`human` by default). A rule whose profile runs without permission prompts is refused when added and again at every pickup. `tmgr queue enable` and `tmgr queue rules add` print the risk warning and need `I AGREE` typed in a terminal; they are refused with exit 5 inside an agent session (`TMGR_RUN_TOKEN` / `TMGR_RUN_ID`), exit 10 without a terminal, and never accept `--yes`. `disable`, `pause`, `rules rm`, `rules list` and `status` need no confirmation. Each pickup is a snapshot of the run bundle (task text, comments, persona hash, launch parameters) identified by its `run_bundle.v1` sha256; `tmgr queue approve ID` shows it and needs the first 12 characters of that hash typed in a terminal; a change of the task before the start voids the approval; a task is picked once per rule until it leaves the matching state. A task counts as `human` only with positive evidence in the local activity log (created by the local owner, no later or foreign edit, comments by the owner); anything else is `unrecorded`, `agent` or `other` and is skipped and audited unless the rule lists that kind. `tmgr queue approve` shows the complete bundle (task text, every comment with its author kind, persona instructions, resolved launch line, executable and profile hashes) page by page, refuses bundles over 64 KiB, and pins the profile and executable by hash; a change before the start sends the pickup back to approval. A queue run starts in its own `git clone --reference` of the rule's repo (`<repo>-worktrees/queue/<pickup-id>`, hooks, fsmonitor and credential helpers disabled), never in your checkout, and asks the runner for `permission_mode = ask`. A run keeps its slot until it has exited, task listings are read to the last page, and a task is released only after a complete scan. Every start carries a stable key (`<pickup>-<attempt>`); a start with no recorded run id becomes `unknown_start` and keeps its slot until the runner reports the run by that key, `tmgr queue release ID` (terminal, audited) or 24 hours. An audit log that fails verification (including an unanchored entry) stops the queue until `tmgr queue enable` starts a new chain. `auto = true` is only possible for human authors and still asks for approval when a comment was written by an agent. State is `queue-state.json`, the audit is a hash-chained `queue-audit.jsonl` with an anchor file. A rules file changed outside `tmgr queue` stops the queue (exit 5) until `tmgr queue enable` confirms it.
- `tmgr usage statusline install` no longer shows `<redacted>` for its own command when tmgr is installed under a path with version digits (Homebrew Cellar, nix store, a target directory).
- Starting `gh` (PR lookup in `tmgr done`) and `git` retries briefly when the executable is momentarily busy (ETXTBSY) instead of silently skipping the PR link.

## 0.7.0

- Local workspaces of the desktop app: `--ws local:<code>`, `tmgr ws use local:<code>` and `default_workspace = "local:<code>"` work offline and without a login, through the `tmgr-local` crate, which reads and writes the desktop's `workspace.db` directly. `tmgr ws list` shows local workspaces (`local: true`, negative ids) next to the cloud ones. A route the local mode does not support yet fails with exit 2 ("not supported for local workspaces yet"). The local user is `local_user_id` from the config, else the desktop profile (id -1).
- JSON schemas `start`, `done` and `task_created`: `url` may be `null`, as in `task`, `task_list`, `status` and `stop`; it is `null` for tasks of local workspaces (`--ws local:<code>`), which have no web link. Cloud output is unchanged.
- The binary is about 3.3 MB larger (macOS arm64: 8.5 MB instead of 5.2 MB) because it now embeds SQLite for local workspaces.

## 0.6.0

- `tmgr agent status set <session-id> --state S [--task REF] [--profile ID]`, `tmgr agent status clear <session-id>` and `tmgr agent status list [--ws CODE]`: opt-in agent status upload (metadata only: task, state, agent profile id, timestamps, the device's host label; never terminal content). `set` and `clear` need `tmgr config set upload_status true` (off by default) and the login scope `agent-status:write`; a rate-limited request exits 6 with the retry time.
- Experimental and hidden (`tmgr link`, `tmgr worker`): a leader can run agents on a follower through the follower's own runner. The worker forwards only `runs.create` with `origin {link, generation}`; the follower's runner re-checks the link scope itself under a shared lock on `~/.config/tmgr/link/links.lock`; a leader sees, attaches to and halts only its own runs; remote attach shows the follower's sanitised screen, input only with the new scope flag `allow_attach_input`. The leader commands (`tmgr run --on`, `agents --host`, `attach --on`, `halt --on`) and the runner itself are only in builds with the `runner` feature, which the release binaries do not enable yet.
- `tmgr link revoke NAME [--halt-runs]` stops that link's workers, records a tombstone (link, enrollment, generation) in `~/.config/tmgr/link/revoked.json` and, with `--halt-runs`, asks the runner to kill every run of that link; an unreachable runner, a failed revoke, unconfirmed kills or surviving runs exit 1 ("containment incomplete") and the same command retries. Link state (run ownership, worker registry, tombstones) lives in `~/.config/tmgr/link/` (0700); an old `link-runs.json` is migrated. Every worker request is audited.
- `install.sh` creates a missing install directory independently of the user's umask (it refused its own directory under umask 002); an existing group- or world-writable directory is still refused.

## 0.5.0

- Experimental and hidden from `tmgr --help`, groundwork for the runner link (no runner yet): `tmgr link` and `tmgr worker --link NAME`. Follower side: `tmgr link trust <pubkey> --as leader --name NAME [--repos DIR...] [--agents A,B] [--max N] [--from CIDR,...]` writes one `restrict,no-pty,no-port-forwarding,no-agent-forwarding,no-X11-forwarding,no-user-rc,command="<abs tmgr> worker --link NAME"[,from="..."] ssh-ed25519 ... tmgr-link:NAME` line to `~/.ssh/authorized_keys` (atomic, timestamped backup, other lines untouched, a foreign line with the same key is refused, the binary must be an absolute path in a directory nobody else can write) and the scope to `~/.config/tmgr/links.toml` (0600). It checks `sshd -T` and fails closed on `PermitUserEnvironment` not `no`, a `ForceCommand`, an `AuthorizedKeysCommand`, `PermitTunnel` not `no` (unless `DisableForwarding yes`), an `AcceptEnv` beyond `LANG`, `LANGUAGE` and `LC_*`, or a missing directive; it evaluates the effective configuration for 127.0.0.1 and the first address of every `--from` CIDR, inspects every effective `AuthorizedKeysFile` for an unmanaged copy of the key, and treats `Match` blocks, glob or quoted `AuthorizedKeysFile` entries, and any `sshd_config` that cannot be read in full (`Include` is followed, bounded) as unverified ("verify manually"); if `sshd -T` cannot run it warns and needs a second typed confirmation (`unverified`). `trust` and any widening `tmgr link scope` need a terminal on stdin and stdout, are refused with exit 5 inside an agent session (`TMGR_RUN_TOKEN` / `TMGR_RUN_ID` set), need the link name typed, and never accept `--yes` (exit 10 without a terminal). `tmgr link revoke NAME` is always allowed and instant; `tmgr link list`, `tmgr link audit [--tail N] [--verify]` (SHA-256 hash chain plus a 0600 anchor file that catches tail truncation (an append that finds a mismatch writes a `chain_broken` entry and `--verify` keeps reporting it; a newest entry that is not anchored yet is reported as incomplete, never as verified), rotation at 10 MiB keeps the chain, 10 files at most and then new requests are refused, the log is 0600 in a 0700 directory; trust, scope changes and revokes run under one lock, the intent is audited before activation and failures roll the authorized_keys change back, and a failed rollback blocks the link until `tmgr link revoke NAME`; the worker also exits after 10 minutes whatever it is waiting on).
- Worker: `tmgr worker --link NAME --enrollment ID` accepts exactly that argv (the enrollment id is random per trust and baked into the forced command, so a revoke and re-trust under the same name ends old sessions; trust, scope and `from` are re-checked on every request), needs `SSH_CONNECTION` and a trusted NAME, logs `SSH_ORIGINAL_COMMAND` as length and hash only, and speaks 4-byte big-endian length plus JSON frames (at most 1 MiB, 256 requests per connection, 120 per minute, 30 s idle and 10 min per session, at most 4 concurrent workers per link) with the methods `hello`, `runs.list`, `runs.get`, `runs.create`, `runs.halt`. Run methods are checked against the leader's scope (agents, repos after canonicalisation, max, no bypass, no `on`), audited, and answered `not_available` until the runner exists. Leader side: `tmgr link init [--rotate]` (interactive; ed25519 key in the OS credential store or a 0600 file; refuses when an identity already exists in either place, `--rotate` needs the typed word `rotate`), `tmgr link add NAME --ssh user@host [--port N]` (host key pinned on first use after a typed confirmation of the fingerprint, then a `hello` handshake), `tmgr link remove NAME`, `tmgr link test NAME`. Connections run `ssh` with an isolated option set (`-F none`, own known_hosts with `HostKeyAlias`, `StrictHostKeyChecking=yes`, no agent, forwarding or multiplexing); failures exit 9. `--jump` is not supported yet. New exit code name `link` (9) in `tmgr-core`.
- A task key (`TM-537`) that is not in the default workspace is looked up in your other workspaces (at most 20) when `--ws` is not given. One match: the command runs against that workspace and prints `using workspace CODE (KEY is not in DEFAULT)` to stderr (`--json`: warning `workspace_switched`); several matches: exit 6 with the hint `add --ws CODE`; none: exit 3 as before. An explicit `--ws` never searches, and the configured default workspace is not changed.
- Argument errors use the `error:` / `hint:` format (exit 2, the JSON envelope with `--json`): `--ws` without a value, `--list` (suggests `tmgr ws list` or `tmgr task list`), and unknown subcommands or flags with clap's "did you mean" suggestion.
- `tmgr ws` alone runs `tmgr ws list`. `tmgr ws use` without a code asks for a number or code in a terminal; without one it exits 2 with the hint `tmgr ws use <code>`.
- `tmgr today` and the `TODAY` line of `tmgr status` read tracked time from the per-day endpoint `GET /api/workspaces/{id}/time/daily` (time zone from `TZ`, else the system IANA zone, else UTC with the warning `timezone_unknown`). Tracked time is now yours by default (`mine=true`: "you" in the you/agents split); previously it was workspace-wide. Status and project come from the same response, so the per-task lookups and the warnings `status_partial` and `human_time_workspace_wide` are gone. An older server without the endpoint falls back to the time summary with the warning `daily_time_unavailable`.
- `today --json`: new `tz`, and per task `url` and `users` (`id`, `name`, `human_s`). `status --json`: `today.human_s` is filled, `today.agent_s` stays null.

## 0.4.0

- `tmgr self-update [--check] [--channel stable|beta] [--allow-downgrade]`: updates the binary from a GitHub release whose `manifest.json` carries a valid minisign signature (public key compiled in; a build without a key refuses with exit 5). Checks expiry, the archive sha256 and a rollback floor kept in `~/.local/state/tmgr/update.json`; keeps `tmgr.old`; refuses Homebrew, Nix, cargo and npm installs and prints their upgrade command.
- `https://tmgr.dev/install.sh` installer, `nix/tmgr-cli.nix` (`packages.<system>.tmgr-cli`) and a Homebrew formula template; releases now include `manifest.json`.
- `tmgr today [--date YYYY-MM-DD|--yesterday] [--mine]`: tracked time per task (people), agent time per task (workspace agent work runs clipped to the day in your local time zone), status and project, a time split bar and the routines due that day. `--mine` filters agent runs by your user; tracked time of people is workspace-wide on the server and stays unfiltered (warning `human_time_workspace_wide`).
- `tmgr routine list [--date D]` and `tmgr routine done <id> [--date D]`. `done` looks the routine up first and uses the idempotent instance route, so running it twice never un-completes a routine; a routine without an instance can only be completed for today.
- `tmgr log [--task REF] [--since 2h] [--agent NAME] [--limit N] [--cursor C]`: agent work runs of the workspace, newest first. `--follow` polls every 5 seconds, prints each new or changed run once (NDJSON `{"schema":"tmgr.v1","event":"run.updated","data":{...}}` with `--json`), backs off while offline (exit 7 after about a minute) and exits 130 on Ctrl-C. A workspace with agent work turned off gives an empty result and the warning `agent_work_disabled`.
- `tmgr note [TITLE] [--title T] [--task REF] [--parent PAGE_ID]`: opens `$VISUAL` / `$EDITOR` (fallback `vi`, split into arguments without a shell) on a 0600 file in a private 0700 directory, saves the note as a page (an empty or untouched note is cancelled, exit 130) and links it to the task with a `tmgr://task/<id>` line. When saving fails the note is kept and its path is printed.
- `tmgr page pull <dir> [--tree PAGE_ID|--all] [--force]`, `tmgr page push [<file>...]`, `tmgr page status [<dir>]`: pages as `<slug>.md` files (slug `[a-z0-9-]{1,60}`, `-<id>` added on a name collision) with a `tmgr:` front matter block (`page_id`, `version`, `updated_at`, `workspace`) and a `.tmgr-pages.json` index. Files are written atomically without following symlinks and only inside `<dir>`; pull never overwrites a locally modified file without `--force`; push sends only changed files and refuses files that were not pulled. A version conflict exits 6 and writes `<slug>.remote.md` next to the file.
- JSON schemas `today`, `run_list`, `run` (the `log --follow` event), `routine_list`, `routine_done`, `page_ref`, `page_sync`, `page_status`.
- `tmgr board [-p CODE] [--mine] [--ascii]`: full-screen kanban of the workspace statuses (hidden and archived types excluded). Keys: `h/l` column, `j/k` card, `H/L` move the card to the previous/next status (optimistic, rolled back on error), `s`/`S` start/stop the timer, `c` comment, `/` filter, `Enter` details (description, last 5 comments, agent work runs), `g` refresh, `?` help, `q`/Esc quit; mouse click selects, wheel moves. Refreshes every 30 s and after each action. Below 100 columns it shows one column with a status tab strip, below 60 a plain list grouped by status. Colours follow `COLORTERM`, `NO_COLOR` and `--no-color`. Needs a terminal (exit 2 otherwise). The board always shows statuses: the Workflow module flag is not readable with a CLI token, so there is no Open/Done mode yet.
- `tmgr agent start <ref>|update|finish`: Agent work runs from the command line (`--agent`, `--model`, `--branch`; `--commit "sha subject"` repeatable, `--pr`, `--tests-passed/--tests-failed/--tests-cmd`, `--summary`, `--status`). The run id per task is kept in `~/.local/state/tmgr/runs.json` (mode 0600); `update` merges new commits with the ones already sent because the server replaces the list. A workspace with Agent work turned off gives the warning `agent_work_disabled` and exit 0.
- `tmgr hook claude <event>` and `tmgr hook codex notify`: Rust replacement of `@tmgr/notify hook ...`. The payload is read from stdin (Claude Code, at most 256 KiB) or from the last argument (Codex); the hook always exits 0, writes nothing to stdout, never refreshes or mints tokens, and is cut off after 1.5 s. `notification` pushes "needs you" (high priority), `user-prompt-submit` records the turn start, `stop` pushes "done" after turns longer than `TMGR_NOTIFY_STOP_MIN_MINUTES` (default 5). When an Agent work run is active for the branch, `stop` also sends the commits since the run start and every event heartbeats the run (at most every 5 minutes).
- `tmgr hook install|uninstall claude|codex [--project] [--print]`: shows the diff, asks (never accepts `--yes` for user-level files), writes a timestamped backup, keeps unknown keys, migrates `npx -y @tmgr/notify hook ...` entries to the absolute path of this binary. Codex has no project scope and one `notify` program, so a foreign one is refused with exit 6.
- `tmgr notify "text" [--title T] [--priority low|normal|high] [--link URL]`, `tmgr alarm "text" [--title T] [--ack-timeout 5m] [--delivery-timeout D] [--call-attempts N] [--no-call] [--no-wait] [--max-wait D]`, `tmgr alarm status [ID] [--wait SECS]`. The notify token comes from `TMGR_NOTIFY_TOKEN`, then `~/.config/tmgr-notify/env` (only when it is a private file you own), then the OS credential store (account `<server>:default:notify`), and is minted on first use with scope `notify:send`. `tmgr logout` revokes it.
- `tmgr login` drops (and tries to revoke with the old credentials) the notify token of the previous login. `agent update|finish --run ID` for a run missing from the local state needs `--task REF` and merges with the commits the server already has.
- `tmgr mcp`: stdio MCP server with `notify_user`, `alarm`, `alarm_status` and `tmgr_cli`.
- JSON schemas `agent_run`, `notify_result`, `alarm`. `serde_json` now keeps object key order, so `--json` data keys appear in insertion order.

## 0.3.0

- `tmgr start <ref>`: creates or switches to a branch from `branch_template` (default `{key_lower}-{slug}`, e.g. `tm-509-repo-prep-cargo-workspace`), moves a backlog task to the first active status, starts the timer and writes `~/.local/state/tmgr/active.json`. Flags: `--branch`, `--no-branch`, `--from`, `--no-timer`, `--status`, `--stash`. A dirty tree is refused with exit 6. A running timer on another task is stopped after confirmation (non-interactive: exit 10 unless `--yes`).
- `tmgr stop`, `tmgr switch <ref>`, `tmgr done [<ref>]` (`--status`, `--no-pr`, `--comment`, `--force`): `done` stops the timer, moves the task to the `review_status` status (default "Review", else the first completed status), looks up the PR with `gh pr view` or builds the GitHub/GitLab compare URL from `origin`, and posts it as a comment.
- `tmgr project map|unmap|list`: maps a project code to a local repository (`[projects]` in `config.toml`).
- `tmgr git install-hooks [--global]`: installs a `commit-msg` hook that chains an existing one (moved to `commit-msg.tmgr-prev`). `tmgr git hook commit-msg <file>` appends `Refs: <KEY>` for branches named after a task and never fails the commit. A global install needs an interactive confirmation.
- `tmgr prompt [--format plain|zsh|bash|fish|starship|tmux|claude]` and `tmgr statusline claude`: print `⏱ TM-509 1h12m` from the local state file only, with no network access.
- `tmgr init zsh|bash|fish|starship|tmux|claude` prints the snippet; `--install` / `--uninstall` edit the config file after showing a diff, asking, and writing a timestamped backup.
- `config` keys `branch_template` and `review_status`. Global `--yes` accepts non-privileged confirmations. New exit code 10 (needs_confirmation).
- `start` finds timers running on other tasks through `GET /api/tasks/runned` (falls back to the local state file when the route is unavailable); `tmgr status` shows the running task (the latest one, with a warning when several run).
- JSON schemas `start`, `stop`, `done`.

## 0.2.0

- `tmgr login` (`auth login`): device-code sign-in with `--scopes`, `--label`, `--no-browser`, `--with-token` (token from stdin). Tokens go to the OS credential store (macOS Keychain, Linux Secret Service) and fall back to a 0600 file when no store exists.
- `tmgr logout`, `tmgr whoami` (`auth status`), `tmgr ws list|use`, `tmgr config list|get|set|path`.
- `tmgr` / `tmgr status`: workspace and today's tracked time.
- `tmgr task show <ref>`, `tmgr task list` (cursor pagination), `tmgr add` (arguments or `-` for stdin).
- Global `--json` (schema `tmgr.v1`, JSON Schemas in `crates/tmgr-cli/schemas/tmgr.v1/`), `--ws`, `--no-color`, `-q`, `-v`, `--server`.
- Stable exit codes: 2 usage, 3 not found, 4 auth, 5 forbidden, 6 conflict, 7 offline, 130 interrupted.
- Automatic token refresh on 401 (one retry); redirects are never followed.
- Raised the minimum Rust version to 1.89.

## 0.1.0

First prerelease: the `version` command and the release pipeline only.
