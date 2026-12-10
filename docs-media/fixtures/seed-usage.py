#!/usr/bin/env python3
"""Generate deterministic synthetic Claude Code and Codex logs in $HOME for cli-07-usage."""
import json
import os
from datetime import datetime, timedelta, timezone
from pathlib import Path

home = Path(os.environ["HOME"])
now = datetime.now(timezone.utc).replace(minute=0, second=0, microsecond=0)


def iso(dt):
    return dt.strftime("%Y-%m-%dT%H:%M:%SZ")


def write_jsonl(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(json.dumps(r, separators=(",", ":")) for r in rows) + "\n")


claude_entries = [
    ("sess-1", -3, 10, "feat/voice-mode", "claude-opus-4-6", 18500, 4200, 142000, 24000),
    ("sess-1", -3, 11, "feat/voice-mode", "claude-opus-4-6", 21000, 5100, 198000, 16000),
    ("sess-2", -2, 14, "feat/ai-usage", "claude-sonnet-4-6", 14000, 3600, 96000, 18000),
    ("sess-2", -2, 15, "feat/ai-usage", "claude-sonnet-4-6", 16200, 4100, 112000, 12000),
    ("sess-3", -1, 9, "fix/board-drag", "claude-sonnet-4-6", 9800, 2400, 64000, 9500),
    ("sess-4", 0, 1, "feat/voice-mode", "claude-opus-4-6", 15400, 3800, 156000, 19000),
]

by_session = {}
for idx, (sid, day_off, hr_off, branch, model, inp, out, cread, ccreate) in enumerate(claude_entries, 1):
    ts = now + timedelta(days=day_off, hours=-hr_off)
    by_session.setdefault(sid, []).append({
        "type": "assistant",
        "sessionId": sid,
        "timestamp": iso(ts),
        "cwd": "/work/acme-app",
        "gitBranch": branch,
        "isSidechain": False,
        "requestId": f"req-{idx}",
        "message": {
            "id": f"msg-{idx}",
            "model": model,
            "content": [{"type": "text", "text": "ok"}],
            "usage": {
                "input_tokens": inp,
                "output_tokens": out,
                "cache_read_input_tokens": cread,
                "cache_creation_input_tokens": ccreate,
            },
        },
    })

for sid, rows in by_session.items():
    write_jsonl(home / ".claude" / "projects" / "-work-acme-app" / f"{sid}.jsonl", rows)

reset_5h = int((now + timedelta(hours=2, minutes=40)).timestamp())
reset_7d = int((now + timedelta(days=4, hours=6)).timestamp())
codex_ts = now - timedelta(hours=1)
codex_rows = [
    {
        "timestamp": iso(codex_ts - timedelta(minutes=5)),
        "type": "session_meta",
        "payload": {
            "id": "cx-demo-1",
            "session_id": "cx-demo-1",
            "cwd": "/work/acme-app",
            "cli_version": "0.150.0",
            "git": {"branch": "feat/ai-usage"},
        },
    },
    {
        "timestamp": iso(codex_ts - timedelta(minutes=4)),
        "type": "turn_context",
        "payload": {"model": "gpt-5.3-codex", "cwd": "/work/acme-app"},
    },
    {
        "timestamp": iso(codex_ts),
        "type": "event_msg",
        "payload": {
            "type": "token_count",
            "info": {
                "total_token_usage": {
                    "input_tokens": 48000,
                    "cached_input_tokens": 22000,
                    "output_tokens": 6400,
                    "reasoning_output_tokens": 1800,
                    "total_tokens": 54400,
                },
                "last_token_usage": {
                    "input_tokens": 48000,
                    "cached_input_tokens": 22000,
                    "output_tokens": 6400,
                    "reasoning_output_tokens": 1800,
                    "total_tokens": 54400,
                },
            },
            "rate_limits": {
                "plan_type": "pro",
                "primary": {"used_percent": 38.0, "window_minutes": 300, "resets_at": reset_5h},
                "secondary": {"used_percent": 24.0, "window_minutes": 10080, "resets_at": reset_7d},
            },
        },
    },
]
write_jsonl(home / ".codex" / "sessions" / now.strftime("%Y/%m/%d") / "rollout-cx-demo-1.jsonl", codex_rows)
