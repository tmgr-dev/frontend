---
title: AI agents in Manager Chat
section: Desktop app
order: 30
description: Set up the tmgr runner on your computer, start AI agent sessions from the desktop Manager Chat, and answer their permission prompts, questions and cards in one window.
---

Manager Chat is a window of TMGR Desktop where you start AI agents, talk to them and answer what they ask. The agents run on your computer, in the tmgr runner: the background process of the `tmgr` command line tool. This guide sets everything up on one computer and then walks through everyday use.

The runner works on macOS and Linux. It is not available on Windows yet.

## Install the command line tool {#install}

Install `tmgr` and sign in:

```sh
curl -fsSL https://tmgr.dev/install.sh | sh
tmgr login
```

The script puts `tmgr` in `~/.local/bin`, without sudo. Details, other ways to install, and how sign-in works: [Install and sign in](/docs/cli/install-and-sign-in).

## Start the runner {#runner}

Let the runner start at login, then start it now and check it:

```sh
tmgr runner install-service --install
tmgr runner start
tmgr runner status
```

`install-service --install` asks you to type a phrase to confirm. Without `--install` it only shows what it would install. `runner status` shows the version, the uptime and the number of sessions. More in [Runner maintenance](/docs/cli/runner).

## Trust your project folder {#trust}

Agents ask whether they may work in a folder. To skip that question for a project you know:

```sh
tmgr runner trust ~/acme-site
```

The command asks you to confirm. Without a path it trusts the current folder. If you skip this step, the question comes to the chat as a card, and you answer it there (see [Cards in the chat](#cards)).

## Sign in the agents {#agent-login}

Sessions run in a sandbox with their own home folder, so an agent does not see your usual login there.

For Claude Code, create a long-lived token in a normal terminal, then store it for the `claude-code` profile:

```sh
claude setup-token
tmgr agents login claude-code
```

Paste the token at the hidden prompt. `tmgr` keeps it in a private file and never prints it. `--replace` overwrites a stored token, and `tmgr agents logout claude-code` deletes it.

For Codex, sign in to Codex on this computer as usual. Sessions start with a copy of your Codex login. When Codex refreshes its login inside a session, `tmgr agents` and `tmgr run` tell you, and you apply it with:

```sh
tmgr agents sync codex
```

More in [Sign in agents of sandboxed sessions](/docs/cli/runner#agent-login).

## Open Manager Chat {#open}

There is nothing to turn on. Open the window in one of these ways:

- the **Manager** button in the header of the main window;
- **Manager** in the tray or menu bar menu;
- the **Open Manager** shortcut, ⌥⇧M on macOS or Alt+Shift+M on Linux. To change it, see [Global shortcuts](/docs/desktop/capture-and-time#shortcuts).

One computer needs no pairing and no join code. When the window opens, the app finds the running runner and connects it by itself. You may see **Runner on {machine} was added to chat**, with **Revoke** and **Dismiss**. In the session dialog your computer is called **This Mac**, on Linux too.

With no sessions yet, the window shows **Start with a session** and a **New session** button. Sessions you start with `tmgr run` in a terminal appear in the sidebar too.

## Start a session {#new-session}

Press **New session**. The dialog has these fields:

- **Machine**: pick **This Mac**.
- **Agent**: Claude Code, Codex, opencode, Antigravity CLI, Cursor CLI or Aider.
- **Model (optional)**: leave **Default**, or pick a model of the agent.
- **Session options**: **Rewind** saves the folder after each turn, so you can undo the agent's changes later; it works in git repositories (see [Undo changes with checkpoints](#checkpoints)). **Approvals** is on by default for Claude Code and Codex sessions started by hand on **This Mac** or on remote and linked machines (not in bypass mode); switch it off here if you do not want approval cards.
- **Safety**: **No sandbox** and **Bypass permissions** on **This Mac** are greyed out until you set **Desktop may answer** to **All** in the Manager chat settings; **Copy command** gives the matching `tmgr run` command for a terminal. Linked machines are not affected.
- **Folder on the machine**: the project the agent works in. The picker has the tabs **Projects**, **Browse** and **Worktrees**. Type a path that starts with `/` or `~` to go straight to it. **+ Folder** creates a folder, and **+ Worktree** creates a git worktree of the selected repository.
- **Task (optional)** and **Name**.
- **Template**: **Blank**, **Fix a bug**, **Feature from task**, **Review a PR** or **Release notes**. A template fills the first prompt.
- **First prompt**: what the agent does first.

Press **Start session**. The session opens in the chat.

If **Machine** lists a computer that is not paired with this one yet, the dialog shows a pairing panel. On that computer, run `tmgr manager machine show`, paste its line into the panel and press **Pair**.

The **Desktop may answer** setting in the Manager chat settings decides which permission prompts this Mac answers: **None**, **Safe only**, **Safe + Touch ID for dangerous** (the default) or **All**. The change applies at once, with no file editing, and needs tmgr 1.0.250 or newer: an older runner shows "Update the tmgr runner to change this here." Approvals in **New session** work under every value. Choose **All** and confirm with Touch ID on macOS to allow new sessions on this Mac to use **No sandbox** and **Bypass permissions**. Otherwise, to start a session without the sandbox or in bypass mode, use the terminal. The session appears in Manager Chat like any other:

```sh
tmgr run --agent claude-code --cwd ~/acme-site --no-sandbox
```

`--no-sandbox` and `--mode bypass` ask you to type a confirmation. Approvals (permission cards) are on by default for Claude Code and Codex sessions started with `tmgr run` or `tmgr attach`, except in bypass mode. From the desktop app (tmgr 1.0.257+, restart the runner to apply), Approvals work for plain hand-started sessions on **This Mac** as well as remote signed spawns and linked-machine runs (`tmgr link` with `--remote-control on`); local Manager spawns and bypass, autopilot, queue, task, team, clone, fork or handoff runs start without approval cards. Add `--no-permission-cards` to start a CLI session without them, or run `tmgr config set attach.permission_cards false` to turn them off by default. `--permission-cards` asks for them explicitly. See [Agent sessions](/docs/cli/sessions).

## Talk to an agent {#chat}

Pick a session in the sidebar. Its state shows next to it: **Working**, **Waiting for you**, **Needs permission**, **Asked a question**, **Failed**, **Idle** or **Done**. When an agent hits its provider quota, the sidebar shows a **Rate limit** badge and the chat displays a **Usage limit reached** banner with a quick **Switch agent** button. Sessions that need permission, asked a question or failed are grouped under **Needs you**, and a collapsed **Closed (N)** section shows an unread badge if any closed session has unread messages; you can delete individual closed sessions (including ghost remote sessions) or click **Clear all** with confirmation to remove every deletable closed session in that section. **Group by machine** in the sidebar puts sessions under the computer they run on. Scrolling through earlier days in a chat shows a floating date pill near the top that fades out when scrolling stops.

In the chat header, **Rename** in **More actions** changes the chat name, **Voice Briefing** plays or starts a call with a morning/evening summary of open Decisions, today's routines and unread agent replies (see [Voice Call and Voice Briefing](/docs/desktop/manager-voice#voice-call)), and a **Chat | PTY** toggle (`Cmd+Shift+T` / `Ctrl+Alt+Shift+T`) switches directly between structured Manager Chat and the live interactive terminal view — for local sessions and for remote agent sessions over the E2E encrypted relay on paired Desktop and Mobile devices (with an iOS special-keys keyboard bar on mobile; remote PTY needs tmgr 1.0.261+). The agent settings in the header have **Reasoning effort**, which you can change while the session waits or is idle.

When you open a **Manager** room whose manager agent is stopped, an inline `"Manager isn't running on <machine>"` banner lets you pick an installed agent (`Claude Code`, `Codex`, or `Antigravity`), optionally turn on **Top manager**, and click **Start Manager** on this Mac (or copy `tmgr manager start` on a remote machine); if a message fails because no manager is running, the failed message offers **Start Manager & resend** (needs tmgr 1.0.259+).

Type in the box at the bottom and press **Send**. The agent acts on what you write. Type `/` to see the agent's commands. **Attach a file** sends a file with the message; drafts and attached files are isolated per room and stay preserved when you switch between chats. Each message has **Reply**, **Copy** and **Copy link**; select text in a message or artifact to open the `Reply ↩` popover and quote it, with up to 5 customizable **Quick replies** chips (empty by default, managed via **Customize quick replies**, and synced across Macs).

If a session's replies are not captured because reading its local logs is off, the chat shows a banner: "<Agent> replies need permission to read its local logs". **Allow** turns on log reading for that agent on this computer; the first time, the app asks you to confirm, because reply text may be sent to Claude (Haiku) to detect questions. **Not now** hides the banner until the app restarts. For a session on another computer, the banner shows the `tmgr usage consent` command to run there.

## Cards in the chat {#cards}

When an agent needs you, a card appears in the chat:

- **Interactive agent prompt**: the agent shows a question in its own screen, for example to trust a folder or to run a command. The card has the agent's own options and **Esc · Cancel**. A risky one is marked **Dangerous action**. With **Desktop may answer** on **Safe + Touch ID for dangerous**, you can answer a dangerous prompt from this Mac after Touch ID, for a local or a remote runner: the card says so, one Touch ID window covers the next answers, and **Esc · Cancel** never asks. The desktop asks for Touch ID only for a prompt that comes from the runner of that chat; a prompt from another runner is refused with an error and no Touch ID window. It needs tmgr 1.0.252 and Touch ID approvals set up in the **Encryption** tab; restart the runner after updating. When the desktop cannot answer it, the card has **Open Manager chat settings**. When Claude Code finishes a plan, its plan-approval screen comes the same way, with the plan and the options to approve or keep planning. Blocking interactive feedback surveys in managed `agy` (`[0] Skip`) and `claude-code` (`0: Dismiss`) sessions are skipped automatically by the runner (tmgr 1.0.258+).
- **{agent} asks permission: {tool}**: in a session started with approvals, choose **Allow once** or **Deny**, and **Always allow** when the agent offers it. A card the desktop may not answer shows **Answer on your phone or in tmgr attach**: on one computer, answer it in `tmgr attach`.
- A question with options: pick one, or **Other…**, then **Send answer**. Some questions show **Answer in the terminal**.
- **Manager approval card (`Spawn` / `Resume` / `Switch`)**: when the Manager proposes starting, resuming or switching a session (`propose_spawn`, `propose_resume`, `propose_switch`), the card shows a structured config preview (**Agent**, **Model**, **Folder**, **Mode**, **Prompt**, **Keep Bypass**) above **Approve** / **Decline**. Paired Desktop apps sign with macOS Touch ID just like Mobile Face ID; on a valid signature the runner executes the action immediately and posts a confirmation with a clickable link to open the session room (needs tmgr 1.0.262+).
- A decision card: pick a choice or **Or write an answer**, then **Send**. **Open in Decisions** shows the card in the Decisions window. See [The decisions inbox](/docs/cli/the-decisions-inbox).

## Questions agents asked {#questions}

Open questions of agents collect in a badge in the chat header. Click it to see **Open questions**. For each one press **Answer** or **Dismiss**, or **Drop all** to clear the list. In the terminal the same list is `tmgr questions`; see [Questions agents asked you](/docs/cli/sessions#questions).

## Artifacts {#artifacts}

Plans, reports and other documents of a session live in the **Artifacts** tab of the right panel. **New artifact** creates one. Open an artifact to **View**, **Edit** it or see the **Diff**. Every save is a new version. Pick an older version in the version list, and **Rollback to v{version}** makes it the latest again; nothing is lost.

From the terminal:

```sh
tmgr artifact list --session <session-id>
tmgr artifact versions plan.md --session <session-id>
tmgr artifact rollback plan.md 2 --session <session-id>
```

`--session` takes the session id that `tmgr agents` shows.

## Switch the agent {#switch-agent}

**Switch agent** in the chat header continues the work in another agent or model, on this Mac or over relay on a remote machine (needs tmgr 1.0.256+). Handoff happens seamlessly in place (needs tmgr 1.0.260+): prior messages stay stitched in one continuous timeline above a `"Handed off from <old> → <new>"` divider while preserving your draft and scroll position, replaced predecessor sessions fold out of the sidebar across single-hop and multi-hop chains, the new agent gets a handoff note with the goal, active background work and a summary of the last messages, and the previous session stops. Switching a bypass or unrestricted session shows a warning with an optional checkbox to keep bypass mode. Press **Switch to {agent} · {model}** to confirm.

In built-in terminal tabs, **Blocks Mode (Blocks & Editor)** is on by default (switch to Classic xterm anytime with `Cmd+Shift+I` / `Ctrl+Shift+I` or in **Settings → Desktop → Terminal → Blocks Mode (Blocks & Editor)**). Command blocks (tracked via OSC 133) stay expanded by default with full ANSI color output, exit status and duration, hover actions to copy the command or output, re-run or collapse, automatic secret redaction, a left multi-select checkbox with a docked **N blocks selected** bar (**Send to Manager Chat**, **Copy outputs**, **Clear**), and an inline **Ask agent what's wrong** pill on failed blocks; running `clear` or `reset`, or pressing `Cmd+K` or `Ctrl+L`, cleanly clears the blocks. Terminal tabs also include offline command autocomplete popups, fuzzy `Ctrl+R` history search, a bottom input dock (CodeMirror 6) with a **$ Shell | # AI** toggle (`#` / `Cmd+K` AI command generation via your local/OpenAI-compatible LLM or optional `claude -p --model haiku` / `codex exec` fallback), and automatic 100% raw interactive xterm fallback for fullscreen TUIs (`tmgr attach`, `top`, `vim`).

When the context of a session gets large, the **Session** tab suggests **Hand off to a fresh session**.

In the terminal:

```sh
tmgr switch-agent <session> --to codex
```

## Undo changes with checkpoints {#checkpoints}

With **Rewind** on, the runner saves the folder after each turn of the agent. This works when the folder is in a git repository. Restoring is done in the terminal:

```sh
tmgr checkpoints list <session>
tmgr checkpoints diff <session> 3
tmgr checkpoints restore <session> 3
```

`restore` saves the current state first, so you can go back.

## Stop and resume {#stop}

While a session runs, the chat header has **Stop**, and **Force stop** is in **More actions**. After it exits, the header has **Delete**. **Interrupt**, **Stop**, **Restart**, **Resume**, **Fork**, **Force stop** and **Delete** ask you to confirm first; for sessions that ran with **No sandbox** or **Bypass permissions**, the **Resume** and **Restart** confirmation dialogs pre-check those options so you can keep or drop them (locally and over E2E relay). While the agent is working, **Interrupt** cancels its current turn like pressing Esc in the terminal, and the session keeps running; it shows for Claude Code, Codex, opencode, agy and aider.

**Restart** starts a new agent process with the same settings. The conversation is kept, but the current turn is lost. **Fork** starts a second session that continues from this conversation, and this one keeps running. Fork is offered for agents that support it.

To start an exited session again, press **Resume** in the header. In the terminal, use:

```sh
tmgr resume <session>
```

## Search messages {#search}

**Search in chat** in the header opens the search. Type in **Search messages**. The chips narrow the search, for example **All chats** or the current chat. **Close search** closes it.

## The right panel {#panel}

- **Session**: the agent, the machine, the state, the context size and the task of the session.
- **Artifacts**: the documents of the chat and their versions.
- **Hierarchy**: which Manager controls which machine.
- **Audit log**: what the Manager did on this computer.
- **Encryption**: how the chat is encrypted and what the server and the AI provider can see.
- **Voice**: text-to-speech and speech-to-text settings for **Talk** and hands-free mode. See [Talk to the Manager by voice](/docs/desktop/manager-voice).

## The Manager {#manager}

The pinned chat at the top of the sidebar, under **Pinned**, is the Manager. It talks to the manager agent: an agent that oversees your other sessions and can propose to start or stop them. Start it, and again after a reboot:

```sh
tmgr manager start
tmgr manager stop
tmgr manager restart --agent codex
```

It runs Claude Code by default; `--agent codex` runs Codex. `stop` and `restart` also accept `--kill` to force-stop the manager, and `restart` accepts `--top` or `--no-top` (needs tmgr 1.0.265+). Without it, your messages to the Manager show **Not delivered**. Sessions you start with **New session** do not need the Manager.

## The terminal view {#attach}

`tmgr attach` opens the same sessions in a full-screen terminal view. It is an alternative to Manager Chat, not a requirement. See [Agent sessions](/docs/cli/sessions#list).

## System voice (macOS) {#system-voice}

System voice lets you dictate into any macOS app (including inside TMGR Desktop when in-app voice is idle), rewrite selected text, switch apps by voice, and capture tasks or notes from anywhere with global hotkeys. It is a macOS desktop feature: it needs the TMGR desktop app and does nothing on other systems. It is off by default.

It works only while TMGR runs. Start TMGR at login (TMGR autostart, or macOS Login Items) if you want it always available.

**Turn it on**

Open the Manager's **Voice** tab and click **Setup guide** (or the *"Set up voice dictation in 1 minute →"* banner) to run the 4-step interactive wizard:

1. **Permissions**: grant **Microphone** and **Accessibility** (in **Privacy & Security > Accessibility**; if TMGR is missing, click **+** and add `/Applications/TMGR.app`, then restart TMGR if it still shows **Not granted**).
2. **Speech model**: install offline **GigaAM v4 (RU+EN, offline)** (~236 MB, with punctuation) and the automatic **DPDFNet denoiser** (~2.8 MB) — or use an installed local **Whisper** model.
3. **Enable & hotkey**: enable **Enable system voice** and choose your hotkey (default **Control+Shift+Space**; must include a modifier key).
4. **Live test**: test dictation right inside the wizard sandbox.

**Trigger modes & controls**

- **Hold to talk** (default) or **Tap to toggle** under **Trigger mode**.
- **Hands-free lock**: while holding the hotkey, tap **Space** to lock recording hands-free; tap the hotkey again to finish.
- **Safe cancel**: press **Esc** at any time to abort without pasting.
- **Retry last**: re-run or re-paste the last dictation from the System voice card.
- **Floating Manul pill**: shows live recording/transcribing status (with optional **Live preview words in pill while speaking**), optionally pauses music/media while dictating (**Pause music and media while dictating**), pins the target app when dictation starts (**Pin target app when dictation starts**), and can follow your active keyboard layout language (**Follow keyboard layout language (RU/EN)**).

**Voice commands & Smart dictation**

- **Dictation.** Speak while active; text is pasted into the focused field.
- **Switch apps.** Say "switch to Telegram" (or any name from **App aliases**) to bring that app to the front. On by default.
- **Send (optional).** With **Press Enter by voice** on, saying "send", "enter" or "отправить" alone presses Enter. Off by default.
- **Personal dictionary & Smart replacements**: add custom IT terms, names, and case-insensitive whole-word replacements.
- **Voice snippets**: say a short trigger phrase to paste multiline text, URLs, emails, or templates verbatim (bypasses LLM rewrite).
- **Cleanup & translation**: deterministic RU/EN **Remove filler words** (`uh`, `um`, `эээ`, `нуу`), Voice LLM **Self-correction** (keeps only the final phrasing when you correct yourself mid-sentence), and on-the-fly **Translate output to** (English, Russian, Polish, German, Spanish).
- **Context-aware app & browser URL modes**: automatically adapts Voice LLM cleanup style to the active app or browser tab URL (**Chat**, **Code**, **Formal**, **Default**), with optional custom prompt overrides per mode.
- **Rewrite selected text by voice**: select text in any app, hold the hotkey, and say an instruction such as *"translate"*, *"shorten"*, or *"make formal"* to rewrite it in place via Voice LLM.
- **Dictation stats & history**: local-only dashboard (up to 2,000 entries, never uploaded) with time saved, word count, average WPM, streak, top apps, and recent dictations with 1-click **Copy** and **+ Dictionary**.
- **Cross-Mac sync & backup**: syncs dictionary, replacements, snippets, writing modes, and translation preferences across Macs via your TMGR account (**Sync now**; mic and hotkey stay local), plus **Export JSON** / **Import JSON**.

**Global Voice Inbox (`Control+Shift+A`)**

Enable **Enable Voice Inbox hotkey** in the System voice card to capture directly into TMGR from any app without focusing a text field:

- Say `"Task: …"` to create a task, `"Remind me …"` to create a routine, `"Add to page <Name>: …"` to append to a page, or `"Remember: …"` (anything else appends to your **Default notes page**, default `Quick Notes`).

**Safety**

- Enter is pressed only for the exact standalone words above, and only when that option is on.
- Dictated text never contains a command. It is pasted as plain text without a trailing newline.
- Password fields receive nothing. The paste is refused when the focused field is secure.
- TMGR restores your clipboard after pasting, unless you copied something else in the meantime.
- Apps listed under **Blocked apps** (bundle ids, one per line) never receive dictation or Enter.
- Audio stays on this Mac. Local recognition runs on-device with GigaAM v4 or Whisper; system voice does not send audio to a server.

**Limitations**

- macOS only, and only while the TMGR desktop app is running. Quitting TMGR stops the feature.
- Commands and dictation work in the app that is focused when you speak. Some apps block pasting or key events; there the text does not appear.
- Microphone and Accessibility are required for dictation (Global Voice Inbox requires Microphone).

## Troubleshooting {#troubleshooting}

| Problem | What to do |
| --- | --- |
| **This Mac** is missing in **New session**, or a chat says the runner is not running | Run `tmgr runner status`, then `tmgr runner start`. To start it at login, run `tmgr runner install-service --install`. |
| The agent says it is not logged in | For Claude Code, run `claude setup-token`, then `tmgr agents login claude-code`. For Codex, sign in to Codex, and apply a waiting login with `tmgr agents sync codex`. |
| A card asks whether to trust the folder | Answer it in the chat, or trust the folder once with `tmgr runner trust <folder>`. |
| **Automatic setup of the local runner failed** | Sessions on this computer still work. Check that `tmgr` is installed and the runner is running, then open the window again. |
| A message to the Manager shows **Not delivered** | Start the manager agent: `tmgr manager start`. |
| **No sandbox** or **Bypass permissions** are greyed out on **This Mac** | Set **Desktop may answer** to **All** in the Manager chat settings, or start that session with `tmgr run` in a terminal; **Copy command** builds it (see [Start a session](#new-session)). |
| "This prompt did not come from the runner of this chat, so it was not confirmed with Touch ID." | The dangerous prompt was sent by a different runner than the one this chat belongs to. Answer it on your phone or in `tmgr attach` on the computer that runs it. |
| "Could not verify the runner of this chat, so the prompt was not confirmed with Touch ID. Check that the runner is connected to the chat relay." | Check that the runner of this chat is running and connected, then try again. |
