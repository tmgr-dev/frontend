# Real-CLI Manager chat round trip in a tart VM

Manual check (not part of CI): a message sent from a test Manager client reaches a live runner session running the real
agent CLI, and the agent's reply comes back into the same chat room.

`chat-real-cli-vm.py --binary <tmgr> --label <name> [--kinds claude-code,codex,opencode] [--timeout 300]`

What it does: creates a fresh runner HOME in the VM, enables log-reading consent there (never on the host), logs in and
pairs the VM runner with a host-side `tmgr-e2e-device`, starts `tmgr run --agent <kind> --no-sandbox`, sends a unique
token to `session:<machine>:<session>` and asserts (a) a delivery receipt and (b) an agent-authored `echo: <token>`
message in that room. It prints one JSON line per kind and exits non-zero if any kind failed; exit 77 means the stand is
unavailable (skipped). `agy` needs a Google login and is not covered.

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

Status: the full VM run has not been completed yet because the stand (Docker, MySQL, backend) was unavailable, so the
script itself is untested end to end. The CLIs exercised so far were only at the seam level (see
`tests/chat_capture_real_cli.rs`, which runs the real claude and codex against the mock without a VM).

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

`cargo test -p tmgr-runner --test autorestore` runs the same flows against fake agents; it needs a host where the sandbox can be applied (Linux Landlock or macOS outside another sandbox). The fixture-based tests in `daemon::autorestore` run anywhere.
