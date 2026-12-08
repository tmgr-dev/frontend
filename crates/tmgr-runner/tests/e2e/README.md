# Real-CLI Manager chat round trip in a tart VM

Manual check (not part of CI): a message sent from a test Manager client reaches a live runner session running the real
agent CLI, and the agent's reply comes back into the same chat room.

`chat-real-cli-vm.py --binary <tmgr> --label <name> [--kinds claude-code,codex,opencode,opencode-sandbox] [--timeout 300]`

What it does: creates a fresh runner HOME in the VM, enables log-reading consent there (never on the host), logs in and
pairs the VM runner with a host-side `tmgr-e2e-device`, starts `tmgr run --agent <kind> --no-sandbox`, sends a unique
token to `session:<machine>:<session>` and asserts (a) a delivery receipt and (b) an agent-authored `echo: <token>`
message in that room. It prints one JSON line per kind and exits non-zero if any kind failed; exit 77 means the stand is
unavailable (skipped). `agy` needs a Google login and is not covered.

`opencode-sandbox` covers the case typed at the machine itself: OpenCode starts in the sandbox (its own home and a git
worktree, with the mock provider in a copy of the built-in profile under `~/.config/tmgr/agents/`), the script types a
token into its terminal with `tmgr send` and asserts that both the typed text and the `echo: <token>` reply reach the
device in the session room. The runner directory is `$HOME/r` because the default one under a long test HOME is too long
for the session sockets.

Prerequisites: tart, the TM1103 stand (backend, logging proxy, dist server on the host bridge IP, VM with a guest agent),
`tmgr-e2e-device` built from this repo, `claude`, `codex` and `opencode` in the VM (`~/bin` or `~/e2e1261/bin`; pass
`E2E_CLI_<TOOL>=<host path>` to upload one), Python 3 in the VM for `fwd.py`. Intended for claude 2.1.331, codex 0.164 and
opencode 1.19.6. The mock model is `mockllm.py` (Anthropic messages, OpenAI responses and chat completions); the script
starts it on the host bridge IP.

Environment: `E2E_STATE` (stand state dir with `user.token` and `dist/`), `E2E_DEVICE_BIN`, `TART`, `TART_HOME`,
required `E2E_HOST_IP` (host address of the tart bridge); optional `E2E_VM`, `E2E_PROXY_PORT`, `E2E_DIST_PORT`, `E2E_MOCK_PORT`, `E2E_MOCKLLM`.

Run it twice to compare binaries, for example `--binary <installed tmgr> --label before` and
`--binary <fresh build> --label after`. Logs (`listen.jsonl`, runner `chat:` lines, screen dumps) go to
`$E2E_STATE/chat-real-cli-out/<label>/`.

Status: the `opencode-sandbox` kind passed end to end against tmgr 1.0.244 in a tart VM (real OpenCode 1.19.6, mock
model, Manager device on a local backend): the typed text and the reply both reached the session room. Other kinds
have only seam coverage in `tests/chat_capture_real_cli.rs`, which runs the real claude, codex and opencode against
the mock without a VM.

Notes: the test Manager device must be registered once by hand (the tool takes the token only as an argument). Each run
creates a new runner HOME `~/e2e1261/h-<label>-<time>` in the VM and leaves it in place; remove old ones by hand.

# Auto-restore after kill -9 or reboot (manual recipe)

Checks that `runner.auto_restore` brings sessions back. Use a throwaway HOME and runner dir, never the working runner.

1. `export HOME=$(mktemp -d) TMGR_RUNNER_DIR=$HOME/r TMGR_RUNNER_HOMES=$HOME/h`, sign in the agents you test, then `tmgr runner start`.
2. Start one session per case: `tmgr run --agent claude-code`, the same with `--mode bypass`, with `--no-sandbox`, and for `codex`, `agy`, `opencode`. Let each answer once so its conversation id is recorded (no-sandbox sessions record it while running).
3. Crash it: `pkill -9 -f 'runner serve'`, then `pkill -9` the shim and agent processes of those sessions (or reboot the VM).
4. `tmgr runner start`. Expect: `tmgr sessions` lists each session again with `resumed_from` set; `runner.log` has `session <old> restored as <new> after runner restart`; the screen and the chat room show `Restored after runner restart.`; flags (bypass, no-sandbox) match the originals.
5. Negative cases: a session ended with `tmgr halt`, a finished session, and a no-sandbox agy/opencode session without a recorded id stay exited (reason in `runner.log`); `tmgr config set runner.auto_restore false` before step 3 restores nothing.
6. Crash-loop guard: repeat steps 3 and 4 four times within 10 minutes; the fourth leaves the session exited with `Not restored` in its room.
7. Messages: before step 4, queue a Manager Chat message to the session room; after step 4 it appears in the restored session. Older than 30 minutes, it is not sent and the room shows a note.
8. Real crash shape: `tmgr runner stop` and `kill -9` of the runner alone leave the session shims and agents running, so the next start adopts them and restores nothing. To exercise a restore, also kill the shim and agent processes of the sessions (by exact pid, from `shim_pid`/`child_pid` in each `sessions/<id>/meta.json`, and their children), or reboot. A reboot with `tart stop --timeout 0` keeps `runner-up.json` as it was; `shutdown -r` lets sessions die from SIGTERM while the runner still rewrites it, so some are dropped from the list.
9. Mock stand: with no login the runner works offline (chat notes go to the local room store). For sandboxed sessions the mock model must reach the run home, so copy the built-in profile of each agent into `~/.config/tmgr/agents/` and add the mock base URL (claude: `ANTHROPIC_BASE_URL` in `[env]`; codex: `-c model_providers...` in `args`; opencode: a `provider` in `OPENCODE_CONFIG_CONTENT`). Codex needs a `last_refresh` in `~/.codex/auth.json`. Claude asks for folder trust again after a sandboxed restore.
10. Driving the TUIs through `tmgr send`: Codex needs the text and the Enter as two sends (`--no-enter`, then an empty send), otherwise the line stays in its draft. Claude's folder-trust and bypass dialogs take a Down key then Enter (`send <s> $'\033[B' --no-enter`, then `send <s> ''`; the bypass dialog needs it twice); they come back after every sandboxed restore. Turn on `tmgr usage consent allow` and `opencode-allow` in the throwaway HOME before starting no-sandbox sessions, or no conversation id is recorded and they are never restored.
11. Reboot check: note `stat -f %d <folder>` before and after; the device number changes between boots. Without a manual patch of `cwd_id` and `cwd_pin.dev` the restore must still run. Take a graceful `sudo /sbin/shutdown -r now` and a hard `tart stop --timeout 0` as separate cases, and start the runner once the VM is back.

`cargo test -p tmgr-runner --test autorestore` runs the same flows against fake agents; it needs a host where the sandbox can be applied (Linux Landlock or macOS outside another sandbox). The fixture-based tests in `daemon::autorestore` run anywhere.
