---
title: AI usage across all machines
section: Web app
order: 37
description: See what your AI coding tools cost and how close you are to their limits, on every computer you use, in one page of the web app.
---

The **AI usage** page of the web app adds up what Claude Code and Codex use on all your computers: the cost, the tokens, the limits and a daily chart. Open it with **AI usage** in the **Tools** group of the sidebar, or go to [/ai-usage/machines](/ai-usage/machines). The desktop app has the same view under **All machines**, next to **This device**.

Cost is API-equivalent: what the same tokens would cost at list prices, not your subscription bill. Only numbers are synced, never prompts or replies.

## Connect a computer {#connect}

A new account shows **No machines yet**. On each computer where you use Claude Code or Codex, run:

```sh
tmgr usage machine sync
```

The computer appears on the page under its name, by default the short hostname. The next sends happen by themselves: after each agent run and every 15 minutes while the tmgr runner is up. The computer sends the tokens, the cost, the model names, the task ids and the limit percentages. It never sends prompts, replies, code, file paths or command lines.

Related commands:

```sh
tmgr usage machine status
tmgr usage machine label "Work laptop"
tmgr usage machine off
tmgr usage machine on
```

`label` renames the computer, `off` stops the sending and `on` starts it again. The `tmgr` command reads the logs only if you allowed it with `tmgr usage consent`. See [AI usage in detail](/docs/cli/usage).

## Limits {#limits}

One card per computer shows its **Limits**: the **5-hour** window, the **Weekly** window and, for some models, a weekly window of that model. Each shows how much is used and when it resets, for example "resets in 2 h 10 m". The card says how fresh the numbers are, such as "updated 5 m ago · status line", and where they came from: **status line**, **session log**, **probe** or **limit hit**.

Limits appear after an interactive Claude Code or Codex session. Until then the card says "No limit data yet". Claude Code limits need its status line hook. See [What AI costs you](/docs/cli/what-ai-costs-you).

If a runner session hits a limit ("5-hour limit reached" or "Weekly limit reached"), it is recorded as a full limit and sent at once.

## Daily usage and filters {#daily}

Under the cards:

- **Period**: **Today**, **7 days**, **30 days** or **90 days**.
- **Machine**, **Agent**, **Model** and **Task** filters. **Unassigned** in **Task** shows usage that was not matched to a task.

Three tiles show **Cost (API-equivalent)**, **Tokens** and **Sessions** for the chosen period and filters. Sessions are counted per day, model and task, so a session that spans several of them can be counted more than once.

The **Daily usage** chart shows one column per day. **Stack by** switches between **By machine** and **By agent**. **Metric** switches between **Cost** and **Tokens**. The table **By model and task** lists the same numbers per model and task.

If there are too many rows, the page shows the first 20,000 and says so. Narrow the period or the filters.

## Remove a computer {#remove}

Open **Machine actions** on a card and choose **Remove machine**. The computer stops syncing, and its limits and daily totals are deleted from your account. To start again, run `tmgr usage machine sync` on it.

## Where tasks come from {#tasks}

A task id is sent only when the agent run is linked to the task clearly. Usage with no clear link stays **Unassigned**. To see the cost on a task, see [Agent work in the web app](/docs/app/agent-work).
