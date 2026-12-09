# crates

## Why tmgr

`tmgr` is a command-line program for [TMGR](https://tmgr.dev). It lets you work with your tasks without opening the browser, and run AI coding agents (Claude Code, Codex) where you can watch them, stop them and undo what they did. The same text, with more detail, is on https://tmgr.dev/cli.

```bash
curl -fsSL https://tmgr.dev/install.sh | sh
```

**Work on tasks without leaving the terminal.** One command creates the git branch, moves the task to In progress and starts the timer; `tmgr done` stops the timer, moves the task to review and adds the pull request link.

```bash
tmgr start TM-123
```

**Run AI agents under supervision.** Agents run inside a sandbox. In a git repository an agent works in its own copy of your project on its own branch (a session clone; `--no-worktree`, or `attach.worktree = false` in the config, starts in place), so two agents never write the same files, and `tmgr runner import` with the session name brings the branch back; with `--checkpoints` its work is saved after every turn (git folders). You can look at it at any moment (`tmgr attach`, `tmgr peek`) and roll its changes back (`tmgr checkpoints restore`).

```bash
tmgr run --agent claude-code --checkpoints
```

**Answer every agent question in one inbox.** An agent sends a card with the question, options, its recommendation and the changes to review; you answer once in the desktop app (macOS and Linux) and the agent gets the answer. Earlier answers can be looked up with `tmgr decisions answers`.

```bash
tmgr ask --title "Which database?" --option SQLite --option Postgres --recommended 1 --wait
```

**Get a message on your phone when an agent needs you.** A push when an agent waits for input or finishes a long job; for something urgent, an alarm that rings in the iOS app and then calls you if you do not answer. Needs the TMGR iOS app and `tmgr login`. `tmgr hook install claude` and `tmgr hook install codex` set the hooks up. The same tools ship as [`@tmgr/notify`](https://www.npmjs.com/package/@tmgr/notify).

```bash
tmgr alarm "Production is down"
```

**Let agents work through your backlog.** Autopilot starts agent teams on your tasks within limits you set (teams, hours, spend) and, once usage reading is allowed (`tmgr usage consent allow`), stops before you hit your plan limit.

```bash
tmgr autopilot start --max-teams 2 --max-hours 4 --dry-run
```

**See what your AI tools cost.** Cost per day, task and account, and how much limit is left. Usage is read from the logs of Claude Code and Codex on your computer (`tmgr usage consent deny` stops it); the usage database never stores prompt text.

```bash
tmgr usage --week --by task
```

**Pair it with the desktop app.** Decisions show up in the app. Local workspaces that never touch the cloud work from the command line too, and shared skills attach to personas.

```bash
tmgr --ws local:my-notes status
```

**Give your agents the same tools.** `tmgr mcp` is an MCP server: agents can ask you questions, find your earlier answers and notify you. To let them work with your tasks, connect the TMGR task server too. Setup for each agent: https://tmgr.dev/docs/agents.

```bash
tmgr mcp
```

Safe by default: the sign-in token is kept in the system keychain (or a private file when there is none), `tmgr self-update` installs only signed releases, agents run in a sandbox, and the TMGR server never sends commands to your agents.

## For developers

Rust workspace of the `tmgr` command line tool. It is a separate Cargo workspace from `src-tauri` (the desktop app): both ship an executable named `tmgr`, so they cannot share one workspace. `src-tauri` keeps its own `Cargo.lock` and target directory.

- `tmgr-core` - shared library (envelope `tmgr.v1`, errors and exit codes, config, credential store, API client, task reference grammar).
- `tmgr-cli` - the `tmgr` binary (clap).
- `tmgr-usage` - local AI tool usage engine (library, no network): versioned SQLite store, incremental log scanner, Claude Code and Codex collectors, rate limit snapshots, price book (bundled filtered LiteLLM snapshot, MIT, see `pricing/NOTICE`), aggregation and the pure run-linking ladder (`link::attribute`). Parsers declare only whitelisted keys, so prompt, response and tool text is never deserialised or stored. Data dir `$TMGR_USAGE_DIR`, else `$XDG_DATA_HOME/tmgr/usage`, else `~/.local/share/tmgr/usage` (0700); it holds `usage.db`, `snapshots/` (Claude statusLine snapshots) and `accounts.json`. Whether the logs may be read on this device is the `read_logs` key of the `settings` table in `usage.db` (`consent` module), shared by the CLI and the desktop app.
- `tmgr-queue` - the local auto-run queue of the runner (rules, pickups, approvals, audit); used by the hidden `tmgr queue` commands behind the `runner` feature.
- `tmgr-local` - local (desktop) workspaces: reads `~/.tmgr.dev/workspaces/<code>/workspace.db` (`TMGR_LOCAL_ROOT` overrides the root) and answers the REST-shaped local API with the same JSON as the desktop's TS local API. `tests/parity` holds scenarios and goldens shared with `src/local/__tests__/parity.test.ts`. Writes open the database with the desktop's pragmas and run each request in one `BEGIN IMMEDIATE` transaction. Deliberate differences from the TS handlers, which are only statement-atomic: a request that fails after some writes leaves nothing (a refusal keeps only its `activity_log` row); a persona write whose audit row cannot be written answers 500 with nothing stored; `daily-routines/tasks/:id/complete-on` answers 422 unless the date is a real `YYYY-MM-DD` day. A write also re-checks the schema after taking the lock. Writes from tmgr fire no desktop page or task events, so an open desktop window shows them after a reload (TM-539). The schema is never migrated: anything but schema 12 is refused.

## Install

```bash
curl -fsSL https://tmgr.dev/install.sh | sh                 # Linux and macOS, into ~/.local/bin, no sudo
curl -fsSL https://tmgr.dev/install.sh | TMGR_CHANNEL=beta sh   # also prereleases
nix profile install github:tmgr-dev/frontend#tmgr-cli        # Nix (built from source)
cargo install --locked --features runner --git https://github.com/tmgr-dev/frontend tmgr-cli
brew install tmgr-dev/tap/tmgr                               # once the tap exists, see below
```

Windows: use WSL2 and the Linux installer inside it. The installer needs `curl`, downloads the signed `manifest.json` and verifies it with `minisign` when that is installed (without `minisign` it warns and relies on the archive sha256 from the manifest fetched over HTTPS), then checks channel, expiry, that the installed tmgr is not newer (`TMGR_ALLOW_DOWNGRADE=1` overrides) and the archive sha256 from the manifest. It refuses an install directory you do not own or that is group- or world-writable. A bad signature or a wrong checksum always stops it. A release without a signature, or an installer without the signing key, is refused unless `TMGR_ALLOW_UNSIGNED=1` (loud warning).

The desktop app also installs a `tmgr` executable, so `tmgr-cli` and the desktop Nix package conflict in one profile.

`tmgr self-update [--check] [--channel stable|beta] [--allow-downgrade]` replaces the binary with the newest release that has a valid minisign signature on `manifest.json` (public key compiled in from `tmgr-core/src/update_key.pub`; without a real key it refuses with exit 5). It checks the manifest expiry and the archive sha256, refuses versions older than the highest one already trusted on this machine (`~/.local/state/tmgr/update.json`, never lowered, updates serialised by `update.lock`; `--allow-downgrade` needs a terminal), searches up to 10 pages of releases and reports an incomplete search instead of guessing, keeps the previous binary as `tmgr.old` and refuses when Homebrew, Nix, cargo or npm manages the binary (it prints their upgrade command instead).

`tmgr setup terminal [--check]` makes copying in `tmgr attach` over SSH work. Copy goes through the terminal clipboard escape sequence (OSC 52), which several terminals block by default, so a copy silently does nothing. Run it on the computer where your terminal runs, not on the SSH host. It finds Warp, WarpOss, iTerm2, Ghostty, kitty, Alacritty, WezTerm and tmux, and for each one that needs it shows the exact line, asks, backs the file up as `<file>.tmgr-backup-<timestamp>` and writes it; write access only, never clipboard read. Apps that already allow it are reported as already OK. `--yes` applies without asking, `--check` only reports, and without a terminal nothing is changed. Apps that need a restart are named at the end.

Owner steps before signed releases and Homebrew work: generate a key with `minisign -G`, put the public key into `crates/tmgr-core/src/update_key.pub` and the base64 line into `MINISIGN_PUBKEY` in `public/install.sh`, add the secrets `CLI_MINISIGN_SECRET_KEY` (and `CLI_MINISIGN_PASSWORD` for an encrypted key). For Homebrew create the repository `tmgr-dev/homebrew-tap`, add `Formula/tmgr.rb` from the `homebrew-formula` artifact of a release run (rendered from `packaging/homebrew/tmgr.rb.tmpl`), and later a `HOMEBREW_TAP_TOKEN` secret (contents write on the tap only) so the workflow can push it.

## Build and test

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p tmgr-cli -- version --json
```

## Releases

Tag `cli-vX.Y.Z` (must equal the `tmgr-cli` version and have a `## X.Y.Z` section in `tmgr-cli/CHANGELOG.md`) runs `.github/workflows/cli-release.yml`: musl Linux and macOS archives, `SHA256SUMS`, `manifest.json` (product, version, channel, key epoch, expiry, per-target sha256 and size), minisign signatures of all three, build provenance attestation, macOS codesign and notarization. When a signing secret is missing the release is published as a prerelease and says what was skipped. `workflow_dispatch` is a dry run that publishes nothing.

## Verify a download

Release assets of the CLI (`cli-v*`) and the desktop app (`desktop-v*`) carry a GitHub build provenance attestation. With the GitHub CLI:

```bash
gh attestation verify <downloaded-file> -R tmgr-dev/frontend
```

It checks that the file was built by this repository's release workflow and prints the workflow and the commit.

## Configuration and credentials

- Config: `$XDG_CONFIG_HOME/tmgr/config.toml` (`~/.config/tmgr` when unset, also on macOS). Keys: `server` (default `https://api.tmgr.dev`), `default_workspace`, `web_url` (derived from `server` when unset), `branch_template` (default `{key_lower}-{slug}`; placeholders `key` (lowercase, same as `key_lower`), `key_lower`, `code_lower`, `seq`, `slug`), `review_status` (default `Review`). `tmgr config list|get|set|path` edits only these keys; `[projects]` (project code to repository path) is written by `tmgr project map`.
- Tokens are stored in the OS credential store under service `dev.tmgr.cli`, account `<server host>:default` (macOS Keychain; Linux Secret Service through a pure Rust client, no libdbus). Without a store they go to `$XDG_CONFIG_HOME/tmgr/credentials.json` (file mode 0600, directory 0700) and a warning is printed. A file readable by other users is refused. `TMGR_CREDENTIAL_STORE=file` forces the file store (used by the tests, so they never touch a real keychain).
- Tokens are never printed, logged or put into `--json` output or error messages. Redirects are not followed, so the bearer token cannot be forwarded to another host. Plain `http` is accepted only for localhost.

## Local workspaces

`--ws local:<code>` (or `tmgr ws use local:<code>`) works on a workspace of the desktop app in `~/.tmgr.dev/workspaces/<code>` (`TMGR_LOCAL_ROOT` overrides the folder) through `tmgr-local`: no login and no network. `tmgr ws list` shows local workspaces next to the cloud ones, also when you are logged out. Login, logout, whoami, notify and alarms always use the cloud. Local tasks have no web link (`url` is null). A local workspace keeps only each task's total time, not when it was tracked, so `today` and `status` report tracked time as unavailable there (`null`, warning `local_time_unavailable`); the local `time-summary` route keeps the cloud's semantics (the whole tracked time of the tasks updated in the range). `stop`, an implicit `done`, `agent update|finish` and the hooks act in the workspace where the timer or run was started, whatever workspace is selected; `page push` only writes to the workspace a directory was pulled from.

Identity: when the desktop is signed in to an account, it writes that account's id and name to `cloud-identity.json` next to the workspaces folder (`~/.tmgr.dev/cloud-identity.json`) and the CLI acts as that user; `tmgr config set local_user_id <id>` overrides it. Without a signed-in desktop the CLI acts as the local account, id -1 with the name from `profile.json` in the same folder. Runs and comments the local account (id -1) wrote earlier still count as yours after the desktop signs in.

Reads open the database read-only; a write takes the desktop's write lock for one request and fails with a conflict (exit 6) when the desktop holds it for more than 5 seconds. A workspace with another schema than 12 is refused (open it in the desktop to upgrade it). A request the local API does not answer fails with "... is not supported for local workspaces yet" (exit 2).

## Timer, git and prompt

- `tmgr start|stop|switch|done` drive the timer, the task status, a branch named from `branch_template` and the PR comment. They call only `GET` task/status routes, `PUT /api/tasks/{id}/{statusId}`, `GET /api/tasks/runned`, `POST|DELETE /api/tasks/{id}/countdown` and `POST /api/tasks/{id}/comments`. The branch key is the key in the task title (`TM-509: ...`), never `category_tasks_sequence_id`.
- Local state: `$XDG_STATE_HOME/tmgr/active.json` (`~/.local/state/tmgr`, mode 0600, written atomically; schema `tmgr.active.v1`). `tmgr prompt` and `tmgr statusline claude` read only this file: no network, no config. Garbage, oversized or control-character content prints nothing.
- Git arguments are data: branch names follow `[A-Za-z0-9._/-]` with no leading `-` or `..`, slugs are `[a-z0-9-]{1,40}`, git is always called with argv (never a shell) and `--` before positional arguments.
- `tmgr git install-hooks` writes a `commit-msg` hook that calls the binary by absolute path; an existing hook is moved to `commit-msg.tmgr-prev` and still runs first. The hook never fails a commit. Installs that affect every repository (`--global`, or a `core.hooksPath` from the global config or pointing outside the repository) need an interactive confirmation that `--yes` does not satisfy.
- `tmgr init <shell> --install|--uninstall` edits the rc file between `# >>> tmgr init >>>` markers after printing a diff and asking; it writes `<file>.tmgr-backup-<timestamp>` first and follows symlinks. Without `--install` nothing is written.
- Exit code 10 (needs_confirmation): a confirmation was required but there is no terminal.

## Shared skills

`tmgr ws create <name> [--code CODE]` creates a cloud workspace (scope `workspaces:create`, part of plain `tmgr login`; an older login ends in exit 5 with a hint to log in again). It always uses the cloud, refuses a code that is already one of your workspaces before any request, and prints the new code and id.

`tmgr skills list|show <slug>|put <slug> --file <FILE|->|delete <slug>|attach <persona> <slug>|detach <persona> <slug>` manage the skill library of your account (`/api/shared-skills`) and which personas use each skill (`/api/personas/{uuid}/shared-skills`). The routes need the scopes `skills:read` (list, show) and `skills:write` (put, delete, attach, detach), which plain `tmgr login` requests (with a custom `--scopes` list add `skills:read,skills:write`). A login from before this version lacks them and ends in exit 5 with a hint to run `tmgr login` again. Plain `tmgr login` now needs a backend that knows these scopes; an older server answers `invalid_scope`. These commands always use the cloud, whatever workspace is selected. A skill is a Markdown file with front matter (`slug`, `title`, `when`); `put` reads the file or stdin (`--file -`, up to 64 KiB, the server allows 16 KiB), creates or updates the skill, and shows the server's validation errors on exit 2. The server bumps the version only when the text changed. `delete` asks first (`--yes` skips it) and detaches the skill from every persona. Personas are given by UUID; slugs are 1 to 60 lowercase letters, digits or `-`; both are checked before any request. A persona's own skill with the same slug wins over the attached one (`overridden`). Importing skills from local files is not part of the CLI yet.

## Today, log, notes and pages

- `tmgr today` combines `GET /api/workspaces/{id}/time-summary`, the workspace agent work list (`GET /api/workspaces/{id}/agent-work`, runs clipped to the local day) and `GET /api/daily-routines/expand`. `tmgr routine done` never calls the toggling `POST /api/daily-routines/tasks/{id}/complete` for a routine that is already done.
- `tmgr log --follow` polls every 5 s; `TMGR_FOLLOW_INTERVAL_MS` and `TMGR_FOLLOW_OFFLINE_MS` shorten the interval and the offline give-up time (used by the tests).
- `tmgr note` runs `$VISUAL`, then `$EDITOR`, then `vi`. The value is split with shell quoting rules (single and double quotes, backslash) and never expanded or passed to a shell; the temporary file path is its own argument.
- Pages are read and written with `X-Workspace-Id` set to the workspace stored in the directory index. Page file names come from a strict slug grammar, never from server slugs; everything is opened relative to `<dir>` with `O_NOFOLLOW` (`<dir>` itself may be a symlink you typed). `.tmgr-pages.json` records the version, update time and body hash of each pulled file, so push can tell which files changed and refuses files it did not pull. The `version:` line in the front matter is the base version of a push. To resolve a conflict merge `<slug>.remote.md` into `<slug>.md`, set `version:` to the value in the remote copy, delete the remote copy and push again.
- `tmgr time` (`runner` feature) is a read-only view over `<runner dir>/time/`: the runner records the chunks of human time in `tmgr attach` (`intervals.jsonl`), the CLI sends the ones bound to a cloud task (`POST /api/tasks/{id}/time-entries`, scope `time:write`) from a background thread of the attach client and records the outcome in `sent.jsonl`. `tmgr time sync on|off` and `tmgr time idle <seconds>` write `settings.json`.

- `tmgr questions` (`runner` feature) reads `<runner dir>/questions/`. A background thread of the attach client tails each agent session's transcript in its sandbox home (Claude `.claude/projects/*.jsonl`, Codex `.codex/sessions/**/rollout-*.jsonl`) and, once the agent has stopped talking, looks for questions: rules first (`?` sentences outside code and quotes, `Answer:` slots, `AskUserQuestion` calls), then, only when the user turned on `tmgr questions haiku on` (off by default) and something looks like a question, Haiku through the user's own `claude -p --model haiku` (text on stdin, no tools, no session saved, 60 s timeout, one call at a time, rules as the fallback). One `<session>.json` per session holds the questions and the transcript byte offset; `marks.jsonl` holds answered / ignored marks (append-only, last wins); `settings.json` holds `tmgr questions haiku on|off` (absent file or field means off; a saved value is kept); `scan.lock` keeps two attach windows from scanning at once. The scan runs only while reading consent is granted (see Reading consent under AI usage); `tmgr usage reset` and Forget scanned data delete every session file and `marks.jsonl` here under `scan.lock` (`tmgr_ipc::dirs::clear_questions`) and keep `settings.json`, `scan.lock` and `haiku-cwd`.
- Go to and Fork in the question list: Go to asks the runner for the session text (`sessions.text`), finds the question in it and scrolls there with the existing scroll mode plus a render-time highlight (`GotoMark`). Fork calls `sessions.fork` (cap `sessions_fork.v1`, CLI client only, Claude Code only): the runner rebuilds the launch like a resume, starts a new run with a new home, copies only the conversation file (no symlinks, 512 MiB cap) and adds `--fork-session` to the by-id resume argv.

## AI usage

`tmgr usage` is a read-only view over the local `tmgr-usage` database (see the crate paragraph above); the CLI owns the network (price update) and the run lookup, the engine never calls a server.

- Sources: the accounts `claude` (`~/.claude`) and `codex` (`~/.codex`), an extra `claude-env` / `codex-env` account when `$CLAUDE_CONFIG_DIR` / `$CODEX_HOME` point somewhere else, plus accounts added with `tmgr usage accounts add`. Account roots are shown as `~/...` or `<external>/name`. Logs are only read, new lines are picked up incrementally on every `tmgr usage`, and the log contents never leave the machine. History older than 90 days is folded into per-day totals; the days are fixed at fold time in the local time zone of that run; rollups folded before this version keep UTC day boundaries and add up with newer rows under the same day label.
- Network and credentials: scanning, the totals, limits and the statusLine hook need no credentials and make no request. The one authenticated request is the task view: `--by task` and `--task` use your own TMGR login to read your Agent work runs (cloud workspaces) and your local workspaces; they read only run metadata (task, session id, branch, times). `usage pricing update` fetches the public LiteLLM list without credentials (only the LiteLLM list on `raw.githubusercontent.com` over https, no credentials, port or odd path, or a loopback address; redirects are re-checked on every hop, at most 3). Vendor tokens, API keys and keychains of Claude Code or Codex are never read.
- Machine usage: `tmgr usage machine sync` (also spawned by `runfinish`, the hook and the runner's 15-minute tick as `sync --auto -q`) builds the pure `tmgr_usage::machine` report (`machine_usage.v1`: days by agent, model and task, newest limit per agent, account and window) and PUTs it to `/api/ai-usage/machines/<id>`. The id, name, on/off switch and last run are `machine_*` settings in `usage.db`. Task ids come from the per-task link ladder and are null when unlinked, ambiguous or in a local workspace; an account label that looks like a path or an email is sent as `default`. A runner limit hit is handed over as a small JSON file (`--limit-hit-file`), parsed by `limit_from_hit` and stored as a `limit_hit` snapshot. The Claude/Codex probes are not run by this sync.
- Reading consent: `tmgr usage consent [status|allow|deny]` (also AI Usage and Settings -> Privacy in TMGR desktop) stores unset, granted (with a Claude Code and a Codex switch) or denied per device; a value that cannot be read counts as denied. TMGR desktop and background scans (autopilot serve, `tmgr usage sync --auto` after an agent run) read the logs only when granted; autopilot then says once that limits come only from the probe, and with a cost cap that applies (not subscription billing) it starts no new task until reading is allowed. Commands you type (`tmgr usage`, `limits`, `task`, `scan`, `sync`) also read them while unset; when denied they skip the scan and show stored data with the warning `usage_reading_off`. Claude statusLine snapshots are read under the Claude rule only; the statusLine hook itself keeps writing new ones (it runs whenever Claude Code updates its status line), so Forget does not keep that folder empty. Without Claude reading granted, the Claude Code Stop hook does not read the session transcript (a turn without the prompt hook start time is then notified without a duration check). The setting also covers the runner: while reading is granted, for sessions it launched the runner reads their transcripts for titles, questions and status, saves detected questions (the user's prompt and the reply text) in `<runner dir>/questions/` (see `tmgr questions` below), and may send reply text to Claude (Haiku) to classify questions. Without granted the runner reads none of it, even for commands run by hand (export, summary, fork, `tmgr runner session summary`); this is an exception to the rule above that hand-run commands read while unset. Sessions then show the plain agent name and no questions are detected; running, waiting and exited keep working. Turning reading off stops the next read; saved questions stay until Forget scanned data or `tmgr usage reset`, which delete them too (the `tmgr questions haiku` setting stays) after taking the `scan.lock` of the questions folder with the same wait; if reading is granted again, questions from sessions whose logs are still there can be detected again. Scans hold a shared lock on `scan.lock` in the data dir, re-check the choice before each account and report a tool as read only when the choice after the last account still allows it; unreadable log folders or entries count as scan errors (a missing root, a tool that is not installed, does not). Saving the choice never waits behind log parsing: a scan reads new lines in chunks of about 8 MiB and stores each chunk in its own short transaction that first re-checks the choice (turned off: nothing more is stored for that tool) and the file position (stored by another scan meanwhile: skipped); before and after reading a chunk the file must still be the same (inode, not shorter, same first bytes), otherwise nothing more is stored and the next scan reads it as a new file; an interrupted scan resumes from the last stored chunk. The all-or-nothing check of a Codex reparse also reads chunk by chunk and stops when reading is turned off. Forget scanned data in the desktop first sets denied, waits up to 10 s for running scans, then deletes what `tmgr usage reset` deletes; `reset` takes the same lock and keeps the choice.
- Privacy: kept are token counts, cost, model names, timestamps, session ids, the working directory (as a name and a SHA-256 hash in all output) and branch, names of the tools, skills and commands used, edited file types and pull requests. Prompt, response and tool text is not parsed or stored. Nothing leaves the device unless you upload it with `tmgr usage sync`. `tmgr usage reset` deletes everything stored, and the saved runner questions (`<runner dir>/questions/`).
- Cost wording: every dollar figure is API-equivalent (tokens times public list prices from the bundled or downloaded LiteLLM list), not what a subscription costs. Models without a price are counted, flagged and left out of the sums.
- Task linking (`--by task`, `--task REF`): runs of your cloud workspaces and of all local workspaces become time windows; each event goes to one run by session id, then branch and window, then repository and window. The repository of a cloud run comes from the local `runs.json` state or the `[projects]` mapping of `tmgr project map` (matched by the exact path the tool logged as its working directory). A branch match without a known repository on both sides is ambiguous when several repositories use that branch name in the run window. Unlinked usage stays visible as "unattributed", usage that fits several runs as "ambiguous". Runs that started more than 3 days before the period are not fetched.
- Rate limits come from Codex session logs and, for Claude Code, from the statusLine snapshot. The statusLine integration is opt-in: `tmgr usage statusline install` only prints the change (the `statusLine` key only, secret-looking commands show as `<redacted>`); `--install` needs a real terminal confirmation (never `--yes`), refuses to write when `settings.json` changed meanwhile (exit 6, re-checked right before the rename) or is a dangling symlink or a symlink to a directory, keeps a uniquely named timestamped backup and chains the command you had before. Snapshots are filed under a hash of the account's config directory and deleted after 30 days. `tmgr usage statusline uninstall` undoes it. The hook stores a whitelisted snapshot (session id, model, rate limits, cost) and never the prompt, transcript path or working directory.
- Tests set `HOME`, `XDG_*`, `TMGR_USAGE_DIR`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `TMGR_LOCAL_ROOT` to temporary directories and use synthetic logs.

## Board

`tmgr board [-p CODE] [--mine] [--ascii]` is a ratatui kanban (code in `tmgr-cli/src/cmd/board/`: `app.rs` state and update logic, `view.rs` rendering, `data.rs` API calls, `theme.rs` colours and glyphs). It calls only the wave-1 routes plus `GET /api/tasks/{id}/agent-work`; network calls run on a worker thread, the UI never blocks. Snapshot tests render frames with ratatui's `TestBackend` into `src/cmd/board/snapshots/` (`TMGR_UPDATE_SNAPSHOTS=1 cargo test` rewrites them). Timer keys do not touch `active.json`, so `tmgr prompt` reflects only timers started with `tmgr start`.

## JSON schemas

`crates/tmgr-cli/schemas/tmgr.v1/*.json` (JSON Schema 2020-12) describe the whole envelope of `error`, `status`, `task`, `task_list`, `task_created`, `whoami` (also the result of `login`), `start` (also `switch`), `stop`, `done`, `today`, `run_list`, `run` (one NDJSON line of `log --follow --json`), `usage_summary`, `usage_task`, `usage_sync`, `usage_limits`, `usage_accounts`, `usage_statusline`, `routine_list`, `routine_done`, `page_ref` (`note`), `page_sync` (`page pull|push`) and `page_status`. The integration tests validate real command output against them. They live inside the crate so the CI path filter (`crates/**`) covers them.
## Agent mode, hooks and notifications

- `tmgr agent start|update|finish` drive an Agent work run (`POST /api/tasks/{id}/agent-work`, `PATCH /api/agent-work/{run}`, `POST /api/agent-work/{run}/finish`, scope `agent-work:write`). Runs are remembered in `$XDG_STATE_HOME/tmgr/runs.json` (`~/.local/state/tmgr`, mode 0600, schema `tmgr.runs.v1`) keyed by task, branch and repository.
- `tmgr agent status set <session-id> --state S [--task REF] [--profile ID] [--since T]`, `tmgr agent status clear <session-id>` and `tmgr agent status list` are the hooks the runner calls to publish session state (`PUT` / `DELETE /api/agent-status/{session}`, scope `agent-status:write`, not in the default login; `GET /api/workspaces/{id}/agent-status`, scope `tasks:read`). `set` and `clear` are refused with exit 5 until `tmgr config set upload_status true` (default off); the upload carries only the task, state, agent profile id, timestamps and the device's host label, never terminal content. A 429 exits 6 and names the `Retry-After` wait; a workspace with Agent work off gives the warning `agent_work_disabled` and exit 0. JSON schemas: `agent_status_session` (set, clear) and `agent_status_list`.
- `tmgr hook claude <event>` / `tmgr hook codex notify` never fail the agent: exit 0 always, no stdout, no shell, payload size bounded, 1.5 s watchdog. They use an existing notify token and login only; they never mint a token or refresh a session (a kill in the middle would lose a rotated refresh token), so an expired login silently skips the run update until the next `tmgr` command refreshes it.
- `tmgr hook install claude|codex` edits `~/.claude/settings.json` (`CLAUDE_CONFIG_DIR` is honoured), `.claude/settings.json` with `--project`, or `~/.codex/config.toml` (`CODEX_HOME` is honoured). Hook commands call this binary by absolute path; `--project` writes that path into a file you may commit, so it warns.
- Decisions inbox (macOS and Linux, needs TMGR desktop): `tmgr mcp` also serves `ask_owner`, `get_answer` and `reply_owner`; `tmgr ask --title T [--option L]... [--recommended N] [--kind K] [--blocking] [--repo DIR --base REF [--head REF]] [--diff DIR[=BASE[..HEAD]]]... [--patch [LABEL=]FILE|-]... [--code [NAME[:START]=]FILE|-] [--fact ok|bad|wait:TEXT]... [--check ok|bad|todo:TEXT]... [--task REF] [--pr URL|OWNER/REPO#N]... [--commit URL|OWNER/REPO@SHA]... [--tag URL|OWNER/REPO@TAG]... [--link [LABEL=]URL]... [--key KEY] [--replaces ID] [--priority urgent|high|medium|low] [--wait [--timeout SECS]]` prints the card id, or with `--wait` the final answer (interim owner messages go to stderr; with the desktop down it waits for it, exit 8 only at `--timeout`). A card takes up to 8 diff groups, up to 8 patches and 1 MiB of patch text, and up to 50 links; a larger card is refused. A resend with the same `--key` from the same agent and directory, or with `--replaces ID`, updates the open card in place; an answered or dismissed card is never reopened and returns its answer. `--code` shows one code block (64 KiB; NAME is the file name above it, START its first line). `get_answer`, `find_answers` and `tmgr decisions answers` return `choices` (every pick with label and note) next to `choice`, which stays the first pick; `find_answers` and `answers` need a desktop with the same update. `ask_owner` takes the same as `repos`, `patches`, `code` (`{file, text, start}`), `prs`, `commits`, `tags`, `links`, `key` and `replaces`. A text-only `reply_owner` goes to the chat, or to the one line thread waiting for the agent; with two or more waiting threads it is refused and needs `line_replies`. They talk to the desktop over a local socket in `$TMGR_DECISIONS_DIR` (default: the desktop's data folder); with the desktop not running a card is queued in `inbox/` (mode 0600) and the desktop takes it in on its next start. `tmgr hook decisions stop|notification|permission-request|user-prompt-submit` (installed with `tmgr hook install decisions [--project] [--print]`, removed with `uninstall decisions`; the Claude Code hooks of `install claude` stay as they are) show finished turns, permission prompts and questions as cards; they exit 0 always, print nothing, and do nothing when the desktop is not running. The text of the assistant's last message goes into a Stop card only when reading consent (`tmgr usage consent`) is granted, cut to 16 KiB. The session that created a card can close it with the `withdraw_card` tool or `tmgr decisions withdraw CARD_ID --reason TEXT` (the reason is required, 1 to 500 characters, and the owner sees it; an answered card cannot be withdrawn) and change its priority with `set_card_priority` or `tmgr decisions priority CARD_ID LEVEL`; both need a desktop with the same update. Codex cuts MCP tool calls off after 60 s by default: set `tool_timeout_sec = 900` under `[mcp_servers.tmgr]` or pass `waitSeconds` of 50 or less and call `get_answer` again.
- `tmgr notify`, `tmgr alarm`, `tmgr mcp` use a notify token (`tmgrn_...`), never the login token. Order: `TMGR_NOTIFY_TOKEN` (server `TMGR_URL`, else the configured one), the legacy `~/.config/tmgr-notify/env` (ignored unless mode 0600 and owned by you), the credential store entry `<server>:default:notify`, else mint through `POST /api/notify-tokens` (scope `notify:send`) and store it. `tmgr logout` calls `DELETE /api/notify-tokens/{id}`.
- Alarms exit 0 only when acknowledged, 1 for any other final status (the status is still printed).

## JSON schemas

`crates/tmgr-cli/schemas/tmgr.v1/*.json` (JSON Schema 2020-12) describe the whole envelope of `error`, `status`, `task`, `task_list`, `task_created`, `whoami` (also the result of `login`), `start` (also `switch`), `stop`, `done`, `agent_run`, `agent_status_session`, `agent_status_list`, `notify_result` and `alarm`. The integration tests validate real command output against them. They live inside the crate so the CI path filter (`crates/**`) covers them.

## Exit codes

0 ok, 1 error, 2 usage, 3 not found, 4 auth, 5 forbidden (including `insufficient_scope`, with a `tmgr login --scopes` hint), 6 conflict (including a dirty working tree), 7 offline, 10 needs confirmation, 130 interrupted (also a declined confirmation).

## Task references

`TM-512` (key as shown in the title), `#8974` or `8974` (global task id). `tmgr help refs` prints the grammar.

## Signed persona and rules policy (`tmgr runner allow`, `runner` feature)

`tmgr runner allow WS [--require-signed-rules] [--require-signed-persona]` sets a local policy on the allow entry in `runner-allow.json`: a cloud run starts only if its signed approval covers the workspace rules (`context_sha256`) and/or a persona (`persona_sha256`). An approval made before persona and rules were signed covers neither, so it is refused under any policy, and so is a workspace with no rules under `--require-signed-rules`. The policy only narrows: running `allow` again without the flags keeps it, and only `tmgr runner disallow WS` followed by `allow` clears it. The server cannot set, read or change it. It is checked in `tmgr_approval::check_claim`, after the signature, by `tmgr run`, the queue, autopilot and the runner daemon alike; `tmgr runner allowed` shows it in a POLICY column and in `--json`.

## Task copies (`tmgr runner gc`, `runner` feature)

`tmgr runner gc [--dry-run]` removes the copy a `tmgr run` task keeps in `<repo>-worktrees/` (the clone and its build output) once its pull request is merged or closed and nothing runs in it. It only looks at copies named by local records (`task-runs/*.json` in the state folder and the pickups of the queue state), never at folders it finds, and it runs only when you call it. Every doubt is a skip with a printed reason; `--dry-run` prints the same decisions and changes nothing.

A copy is removed only when all of these hold:

- Its path is the one `tmgr run` or the queue would compute from the record, a real folder (no symlink) inside `<repo>-worktrees`, with a real `.git` folder and the recorded device and inode of each clone of a multi-repository run.
- The run is not held, paused or still running, the runner has no live session in it and no process has its working folder inside it or runs a program from it. gc asks the running runner and refuses (exit 7, nothing removed) when it cannot; it never starts the runner.
- gc reads every copy (lead, single-run and worker) as data through a fresh git folder of its own, never with the copy's git settings; `.git/info/exclude` is honoured as patterns. Each copy gets about 10 seconds and a capped output; past either, the copy is kept. `git status` shows no tracked change and no untracked file. Ignored files are allowed only below known build output folders (`target`, `node_modules`, `dist`, `build` and the like); an ignored `.env` keeps the copy. A stash, a merge, rebase or cherry-pick in progress, assume-unchanged or skip-worktree entries, a split index, submodules, a branch not merged into HEAD, a tag or other ref whose commits are not in the local repository, or a HEAD off the recorded branch keep it too. The remote-tracking refs of the copy are not trusted, only the refs of the local repository. Commits kept only in the reflog keep the copy, so a copy whose agent amended or rebased stays until removed by hand. Named build folders count as build output, so ignored files inside them are removed with the copy. gc does not look at dangling commits that are in no reflog, and does not protect against a change made in the milliseconds between the checks and the removal.
- `gh pr list --head <branch>` for the repository of the origin shows no open pull request and one merged or closed pull request whose head commit is exactly the copy's HEAD. No pull request, `gh` failing, an unparsable or cut answer (100 entries), or a different head (unpushed commits) is a skip.

A multi-repository run is removed all or nothing. The copy is renamed to a hidden sibling and deleted, then the record is deleted (a queue pickup is marked released). `--json` prints one entry per copy with `path`, `decision` (`removed`, `would_remove`, `skipped`, `gone`, `failed`), `pr`, `reason` and `bytes`, plus `reclaimed_bytes`. Exit 0 also when copies were skipped; non-zero only for a refusal or a failed removal.

## Queue (`tmgr queue`, hidden, `runner` feature)

`tmgr-queue` is the local auto-run queue. It is off by default. `run-once` starts approved pickups through the runner (`runs.create` with the bundle, `permission_mode = ask`, the start key, `clone_of` and `agent_work`); the CLI implements `RunsClient` over the runner client.

Known limits:

- Authorship comes from the edit journal (schema 13, created by the desktop app). Only the owner's edits in the desktop UI count as `human`; every CLI write is recorded as `unattended`, and a workspace still on schema 12 records nothing, so its tasks are `unrecorded`. Such tasks are skipped unless a rule lists `unrecorded` (manual approval only) or the owner confirms the exact text with `tmgr task confirm`.
- The per-run clone holds its own objects and only protects the owner's checkout from incidental git writes. Filesystem isolation of queue runs is the runner sandbox's job (always on).

A pass that may start or check a run (an approved or live pickup, or an `auto` rule) starts the runner when it is down and needs its caps `run_bundle.v1`, `permission_mode.v1`, `start_key.v1`, `run_status.v1`, `clone_dir.v1`, `agent_work.v1` and `exe_pin.v1` (`runs::REQUIRED_CAPS`); every start carries the approved executable pin; otherwise the pass stops before any pickup changes. Only a `not_found` answer from the runner frees a slot: a run the runner no longer knows counts as exited, a start key it does not know as never created, and any transport error leaves the pickup as it is.
