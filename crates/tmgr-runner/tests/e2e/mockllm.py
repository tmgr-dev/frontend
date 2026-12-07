#!/usr/bin/env python3
"""Mock model API for real-CLI capture tests. usage: mockllm.py (env MOCKLLM_BIND, MOCKLLM_PORT)
Binds 127.0.0.1 on a free port by default, prints "PORT <n>" on stdout, answers every model call with "echo: <last user text>".
Serves Anthropic /v1/messages (+count_tokens), OpenAI /v1/responses and /v1/chat/completions. Request headers are never logged."""
import json
import os
import re
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

REMINDER = re.compile(r"<system-reminder>.*?</system-reminder>", re.S)


def clean(text):
    return REMINDER.sub("", text).strip()


def blocks_of(content, kinds):
    if isinstance(content, str):
        return [content]
    return [b.get("text", "") for b in content or [] if b.get("type") in kinds]


def last_user_text(body):
    for key, kinds in (("messages", ("text", "input_text")), ("input", ("input_text", "text"))):
        found = None
        for m in body.get(key) or []:
            if m.get("role") != "user":
                continue
            parts = [clean(t) for t in blocks_of(m.get("content"), kinds)]
            parts = [t for t in parts if t and not t.startswith("<environment_context>") and not t.startswith("# AGENTS.md")]
            if parts:
                found = "\n".join(parts)
        if found:
            return found
    return "(empty)"


def sse(w, event, data):
    w.write(f"event: {event}\ndata: {json.dumps(data)}\n\n".encode())
    w.flush()


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def body(self):
        n = int(self.headers.get("Content-Length") or 0)
        try:
            return json.loads(self.rfile.read(n) or b"{}") if n else {}
        except ValueError:
            return {}

    def json(self, code, obj):
        data = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def stream_start(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Connection", "close")
        self.end_headers()
        self.close_connection = True

    def do_GET(self):
        p = self.path.split("?")[0]
        if p.rstrip("/").endswith("/models"):
            return self.json(200, {"data": [], "models": [], "has_more": False})
        self.json(404, {"error": {"type": "not_found", "message": p}})

    def do_HEAD(self):
        self.send_response(200)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_POST(self):
        p = self.path.split("?")[0]
        b = self.body()
        if p.endswith("/messages/count_tokens"):
            return self.json(200, {"input_tokens": 100})
        side = not (b.get("tools") or [])
        text = "Mock" if side and p.endswith("/messages") else "echo: " + last_user_text(b)
        if p.endswith("/messages"):
            return self.anthropic(b, text)
        if p.endswith("/responses"):
            return self.openai_responses(b, text)
        if p.endswith("/chat/completions"):
            return self.chat(b, text)
        self.json(404, {"error": {"type": "not_found", "message": p}})

    def anthropic(self, b, text):
        mid = "msg_mock%d" % int(time.time() * 1000)
        model = b.get("model") or "mock"
        usage = {"input_tokens": 100, "output_tokens": 1, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}
        if not b.get("stream"):
            return self.json(200, {"id": mid, "type": "message", "role": "assistant", "model": model,
                                   "content": [{"type": "text", "text": text}], "stop_reason": "end_turn",
                                   "stop_sequence": None, "usage": dict(usage, output_tokens=10)})
        try:
            self.stream_start()
            w = self.wfile
            sse(w, "message_start", {"type": "message_start", "message": {"id": mid, "type": "message", "role": "assistant",
                "model": model, "content": [], "stop_reason": None, "stop_sequence": None, "usage": usage}})
            sse(w, "content_block_start", {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})
            sse(w, "content_block_delta", {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}})
            sse(w, "content_block_stop", {"type": "content_block_stop", "index": 0})
            sse(w, "message_delta", {"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None}, "usage": {"output_tokens": 10}})
            sse(w, "message_stop", {"type": "message_stop"})
        except (BrokenPipeError, ConnectionResetError):
            pass

    def openai_responses(self, b, text):
        rid = "resp_mock%d" % int(time.time() * 1000)
        item = {"type": "message", "role": "assistant", "id": "msg_mock1", "status": "completed",
                "content": [{"type": "output_text", "text": text, "annotations": []}]}
        usage = {"input_tokens": 100, "input_tokens_details": {"cached_tokens": 0}, "output_tokens": 10,
                 "output_tokens_details": {"reasoning_tokens": 0}, "total_tokens": 110}
        done = {"id": rid, "object": "response", "status": "completed", "model": b.get("model") or "mock",
                "output": [item], "usage": usage}
        if not b.get("stream"):
            return self.json(200, done)
        try:
            self.stream_start()
            w = self.wfile
            sse(w, "response.created", {"type": "response.created", "response": {"id": rid, "status": "in_progress", "output": []}})
            sse(w, "response.output_item.added", {"type": "response.output_item.added", "output_index": 0, "item": dict(item, content=[])})
            sse(w, "response.output_text.delta", {"type": "response.output_text.delta", "item_id": "msg_mock1",
                "output_index": 0, "content_index": 0, "delta": text})
            sse(w, "response.output_item.done", {"type": "response.output_item.done", "output_index": 0, "item": item})
            sse(w, "response.completed", {"type": "response.completed", "response": done})
        except (BrokenPipeError, ConnectionResetError):
            pass

    def chat(self, b, text):
        cid = "chatcmpl-mock"
        model = b.get("model") or "mock"
        if not b.get("stream"):
            return self.json(200, {"id": cid, "object": "chat.completion", "model": model,
                                   "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}],
                                   "usage": {"prompt_tokens": 100, "completion_tokens": 10, "total_tokens": 110}})
        try:
            self.stream_start()
            w = self.wfile
            for delta, fin in (({"role": "assistant", "content": text}, None), ({}, "stop")):
                w.write(("data: " + json.dumps({"id": cid, "object": "chat.completion.chunk", "model": model,
                         "choices": [{"index": 0, "delta": delta, "finish_reason": fin}]}) + "\n\n").encode())
                w.flush()
            w.write(b"data: [DONE]\n\n")
            w.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass


def main():
    server = ThreadingHTTPServer((os.environ.get("MOCKLLM_BIND", "127.0.0.1"), int(os.environ.get("MOCKLLM_PORT", "0"))), H)
    print("PORT %d" % server.server_address[1], flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
