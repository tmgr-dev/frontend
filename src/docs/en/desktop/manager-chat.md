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
- **Session options**: **Rewind** saves the folder after each turn, so you can undo the agent's changes later; it works in git repositories (see [Undo changes with checkpoints](#checkpoints)). **Approvals** is greyed out for this computer, with the note **Requires tmgr CLI on this machine**.
- **Safety**: **No sandbox** and **Bypass permissions** are greyed out for this computer in the same way.
- **Folder on the machine**: the project the agent works in. The picker has the tabs **Projects**, **Browse** and **Worktrees**. Type a path that starts with `/` or `~` to go straight to it. **+ Folder** creates a folder, and **+ Worktree** creates a git worktree of the selected repository.
- **Task (optional)** and **Name**.
- **Template**: **Blank**, **Fix a bug**, **Feature from task**, **Review a PR** or **Release notes**. A template fills the first prompt.
- **First prompt**: what the agent does first.

Press **Start session**. The session opens in the chat.

To start a session with approvals, without the sandbox or in bypass mode, use the terminal. The session appears in Manager Chat like any other:

```sh
tmgr run --agent claude-code --cwd ~/acme-site --permission-cards
```

`--permission-cards` works for Claude Code and Codex. `--no-sandbox` and `--mode bypass` work the same way and ask you to type a confirmation. See [Agent sessions](/docs/cli/sessions).

## Talk to an agent {#chat}

Pick a session in the sidebar. Its state shows next to it: **Working**, **Waiting for you**, **Needs permission**, **Asked a question**, **Failed**, **Idle** or **Done**. Sessions that need permission, asked a question or failed are grouped under **Needs you**.

Type in the box at the bottom and press **Send**. The agent acts on what you write. Type `/` to see the agent's commands. **Attach a file** sends a file with the message. Each message has **Reply**, **Copy** and **Copy link**; select text in a message to quote it.

## Cards in the chat {#cards}

When an agent needs you, a card appears in the chat:

- **Interactive agent prompt**: the agent shows a question in its own screen, for example to trust a folder or to run a command. The card has the agent's own options and **Esc · Cancel**. A risky one is marked **Dangerous action**.
- **{agent} asks permission: {tool}**: in a session started with approvals, choose **Allow once** or **Deny**, and **Always allow** when the agent offers it. A card the desktop may not answer shows **Answer on your phone or in tmgr attach**: on one computer, answer it in `tmgr attach`.
- A question with options: pick one, or **Other…**, then **Send answer**. Some questions show **Answer in the terminal**.
- A decision card: pick a choice or **Or write an answer**, then **Send**. See [The decisions inbox](/docs/cli/the-decisions-inbox).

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

**Switch agent** in the chat header continues the work in another agent or model. The chat history stays, the new agent gets a handoff note with the goal and a summary of the last messages, and the current session stops. Press **Switch to {agent} · {model}** to confirm.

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

While a session runs, the chat header has **Stop** and **Force stop**. After it exits, the header has **Delete**. **Force stop** and **Delete** ask you to confirm.

To start an exited session again, use the terminal:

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
- **Voice**: text-to-speech and speech-to-text settings for **Talk** and hands-free mode.

## The Manager {#manager}

The pinned chat at the top of the sidebar, under **Pinned**, is the Manager. It talks to the manager agent: an agent that oversees your other sessions and can propose to start or stop them. Start it, and again after a reboot:

```sh
tmgr manager start
```

It runs Claude Code by default; `--agent codex` runs Codex. Without it, your messages to the Manager show **Not delivered**. Sessions you start with **New session** do not need the Manager.

## The terminal view {#attach}

`tmgr attach` opens the same sessions in a full-screen terminal view. It is an alternative to Manager Chat, not a requirement. See [Agent sessions](/docs/cli/sessions#list).

## System voice (macOS) {#system-voice}

System voice lets you dictate into any app and switch apps by voice, with a global hotkey. It is a macOS desktop feature: it needs the TMGR desktop app and does nothing on other systems. It is off by default.

It works only while TMGR runs. Start TMGR at login (TMGR autostart, or macOS Login Items) if you want it always available.

**Turn it on**

1. Open the Manager's **Voice** tab and find the **System voice (macOS)** card, below the speech settings.
2. Click **Grant** next to **Microphone** and allow TMGR in the macOS prompt.
3. Click **Grant** next to **Accessibility**. macOS opens **Privacy & Security > Accessibility**; turn TMGR on there. TMGR needs this to paste text and press keys.
4. If the Accessibility row still says **Not granted** after you turned it on, quit and reopen TMGR. macOS applies the change after a restart.
5. Tick **Enable system voice**. The toggle stays locked until both permissions are granted.

The default hotkey is **Control+Shift+Space**. Hold it, speak, and release. You can change it in the card: click the hotkey field and press the new combination. Hotkeys without a modifier key are refused.

**Voice commands**

- **Dictation.** Speak while the hotkey is held. The text is pasted into the focused field of the app you are in.
- **Switch apps.** Say "switch to Telegram" (or any name from **App aliases**) to bring that app to the front. Turn this off in the card if you do not want it. It is on by default.
- **Send (optional).** With **Press Enter by voice** on, saying "send", "enter" or "отправить" alone presses Enter. It is off by default, so dictated text is never submitted by accident.

**Safety**

- Enter is pressed only for the exact standalone words above, and only when that option is on.
- Dictated text never contains a command. It is pasted as plain text without a trailing newline.
- Password fields receive nothing. The paste is refused when the focused field is secure.
- TMGR restores your clipboard after pasting, unless you copied something else in the meantime.
- Apps listed under **Blocked apps** (bundle ids, one per line) never receive dictation or Enter.
- Audio stays on this Mac. Recognition runs on this Mac with the local speech engine; system voice does not send audio to a server.

**Limitations**

- macOS only, and only while the TMGR desktop app is running. Quitting TMGR stops the feature.
- Commands and dictation work in the app that is focused when you speak. Some apps block pasting or key events; there the text does not appear.
- Microphone and Accessibility are required. Without them the card cannot enable the feature.

## Troubleshooting {#troubleshooting}

| Problem | What to do |
| --- | --- |
| **This Mac** is missing in **New session**, or a chat says the runner is not running | Run `tmgr runner status`, then `tmgr runner start`. To start it at login, run `tmgr runner install-service --install`. |
| The agent says it is not logged in | For Claude Code, run `claude setup-token`, then `tmgr agents login claude-code`. For Codex, sign in to Codex, and apply a waiting login with `tmgr agents sync codex`. |
| A card asks whether to trust the folder | Answer it in the chat, or trust the folder once with `tmgr runner trust <folder>`. |
| **Automatic setup of the local runner failed** | Sessions on this computer still work. Check that `tmgr` is installed and the runner is running, then open the window again. |
| A message to the Manager shows **Not delivered** | Start the manager agent: `tmgr manager start`. |
| **Approvals**, **No sandbox** or **Bypass permissions** are greyed out | Start that session with `tmgr run` in a terminal (see [Start a session](#new-session)). |
