#!/usr/bin/env python3
"""Manager chat round trip with a REAL agent CLI inside a tart VM (manual, needs the TM1103 stand).
usage: chat-real-cli-vm.py --binary <tmgr> --label <name> [--kinds claude-code,codex,opencode,opencode-sandbox] [--timeout 300]
A fresh runner HOME is created in the VM, the binary under test runs the runner, a host-side tmgr-e2e-device (the test
Manager client) sends a unique token to the session room, and the script asserts a delivery receipt and an agent-authored
`echo: <token>` reply in the same room. opencode-sandbox starts OpenCode in the sandbox (own home, git worktree), types the token
in its terminal with `tmgr send` and asserts the typed text and the reply both reach the device. One JSON line per kind is printed; exit status is non-zero if any kind failed
(77 when the stand is not available).
Environment: E2E_STATE (stand state dir), E2E_DEVICE_BIN (tmgr-e2e-device), TART, TART_HOME, E2E_VM (default tm1103-a),
E2E_HOST_IP (required), E2E_PROXY_PORT, E2E_DIST_PORT, E2E_MOCK_PORT, E2E_MOCKLLM (path to mockllm.py), E2E_CLI_<TOOL> (host path of a
CLI to upload when the VM has none). Secrets are read from files and never printed."""
import argparse, json, os, re, shlex, shutil, subprocess, sys, time, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
SCOPES = ["workspaces:read", "tasks:read", "tasks:write", "tasks:create", "comments:create", "time:read", "time:write", "skills:read", "skills:write", "chat:devices"]
ENVF = os.environ.get
HOST = ENVF("E2E_HOST_IP", "")
PROXY = int(ENVF("E2E_PROXY_PORT", "8192"))
DIST = int(ENVF("E2E_DIST_PORT", "8195"))
MOCK = int(ENVF("E2E_MOCK_PORT", "8197"))
VM = ENVF("E2E_VM", "tm1103-a")
TART = ENVF("TART", "tart")
RUNNER_REL = "r"
PROFILE = os.path.join(HERE, "..", "..", "profiles", "opencode.toml")


def skip(msg):
    print(json.dumps({"skipped": msg}))
    sys.exit(77)


def need(name):
    v = ENVF(name)
    if not v:
        skip(f"{name} is not set (this check needs the TM1103 stand, see README.md)")
    return v


class Vm:
    def __init__(self, home, path_prefix):
        self.home = home
        self.env = (f"export HOME={shlex.quote(home)} TMGR_RUNNER_DIR={shlex.quote(home)}/{RUNNER_REL} TMGR_SERVER=http://127.0.0.1:{PROXY} TMGR_CREDENTIAL_STORE=file "
                    f"PATH={path_prefix}:/usr/bin:/bin:/usr/sbin:/sbin; cd $HOME 2>/dev/null; ")

    def raw(self, cmd, stdin=None, timeout=900):
        r = subprocess.run([TART, "exec", "-i", VM, "sh", "-c", cmd], input=stdin, capture_output=True, text=True, timeout=timeout)
        return r.returncode, r.stdout, r.stderr

    def sh(self, cmd, stdin=None, check=True, timeout=900):
        rc, out, err = self.raw(self.env + cmd, stdin, timeout)
        if check and rc:
            raise RuntimeError(f"vm: {cmd[:80]} rc={rc}: {(out + err)[-400:]}")
        return out


def ensure_tool(vm, state, name, host_src):
    rc, out, _ = vm.raw(f"test -x $HOME/e2e1261/bin/{name} -o -x $HOME/bin/{name} && echo ok")
    if out.strip() == "ok":
        return
    if not host_src:
        raise RuntimeError(f"{name} is missing in the VM; pass E2E_CLI_{name.upper()}=<host path>")
    shutil.copy(host_src, os.path.join(state, "dist", name))
    vm.raw(f"mkdir -p $HOME/e2e1261/bin && cd $HOME/e2e1261/bin && curl -fsS -o {name} http://{HOST}:{DIST}/{name} && chmod +x {name} && codesign -s - -f {name}")


def opencode_profile(mock):
    text = open(PROFILE).read()
    line = re.search(r"^OPENCODE_CONFIG_CONTENT = '(.*)'$", text, re.M)
    cfg = json.loads(line.group(1))
    cfg.update(model="mock/mock", provider={"mock": {"npm": "@ai-sdk/openai-compatible", "name": "mock",
               "options": {"baseURL": f"{mock}/v1", "apiKey": "mock"}, "models": {"mock": {"name": "mock", "limit": {"context": 100000, "output": 4000}}}}})
    return text.replace(line.group(0), "OPENCODE_CONFIG_CONTENT = '" + json.dumps(cfg, separators=(",", ":")) + "'")


def provision(vm, state, token, desk, dev, label, binary):
    vm.raw(f"mkdir -p $HOME/e2e1261/bin-{label}")
    shutil.copy(binary, os.path.join(state, "dist", f"tmgr-{label}"))
    rc, out, err = vm.raw(f"cd $HOME/e2e1261/bin-{label} && curl -fsS -o tmgr http://{HOST}:{DIST}/tmgr-{label} && chmod +x tmgr && codesign -s - -f tmgr >/dev/null 2>&1; ./tmgr --version")
    version = out.strip().splitlines()[-1] if out.strip() else "?"
    vm.sh("tmgr runner stop >/dev/null 2>&1; true", check=False)
    vm.raw(f"mkdir -p {shlex.quote(vm.home)}/work")
    for port in (PROXY, MOCK):
        vm.raw(f"(nohup python3 $HOME/bin/fwd.py {port} {HOST} {port} >/dev/null 2>&1 &); sleep 1")
    home = vm.home
    mock = f"http://127.0.0.1:{MOCK}"
    vm.sh("mkdir -p .claude .codex .config/opencode .config/tmgr/agents work && cd work && git init -q 2>/dev/null && "
          "git -c user.name=e2e -c user.email=e2e@example.com commit -q --allow-empty -m init; true")
    vm.sh("cat > .config/tmgr/agents/opencode.toml", stdin=opencode_profile(mock))
    vm.sh("cat > .claude/settings.json", stdin=json.dumps({"env": {"ANTHROPIC_BASE_URL": mock, "ANTHROPIC_AUTH_TOKEN": "mock",
          "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "DISABLE_AUTOUPDATER": "1"}, "skipDangerousModePermissionPrompt": True}))
    vm.sh("cat > .claude.json", stdin=json.dumps({"hasCompletedOnboarding": True, "theme": "dark", "bypassPermissionsModeAccepted": True,
          "projects": {f"{home}/work": {"hasTrustDialogAccepted": True}}}))
    vm.sh("cat > .codex/config.toml", stdin=f'model = "mock"\nmodel_provider = "mock"\ncheck_for_update_on_startup = false\n\n'
          f'[model_providers.mock]\nname = "mock"\nbase_url = "{mock}/v1"\nwire_api = "responses"\n\n[projects."{home}/work"]\ntrust_level = "trusted"\n')
    vm.sh("cat > .config/opencode/opencode.json", stdin=json.dumps({"$schema": "https://opencode.ai/config.json", "model": "mock/mock",
          "autoupdate": False, "share": "disabled", "provider": {"mock": {"npm": "@ai-sdk/openai-compatible", "name": "mock",
          "options": {"baseURL": f"{mock}/v1", "apiKey": "mock"}, "models": {"mock": {"name": "mock", "limit": {"context": 100000, "output": 4000}}}}}}))

    vm.sh("nohup tmgr login --scopes " + ",".join(SCOPES) + " > $HOME/login.out 2>&1 & sleep 3")
    code = vm.sh("grep -o 'code=[A-Z0-9-]*' $HOME/login.out | head -1").strip().split("=")[1]
    req = urllib.request.Request(f"http://127.0.0.1:{PROXY}/api/auth/device/requests/{code}/approve", data=json.dumps({"scopes": SCOPES}).encode(),
        headers={"Authorization": "Bearer " + token, "content-type": "application/json", "accept": "application/json"}, method="POST")
    urllib.request.urlopen(req, timeout=30).read()
    for _ in range(60):
        if "Logged in" in vm.sh("cat $HOME/login.out", check=False):
            break
        time.sleep(1)
    else:
        raise RuntimeError("runner login was not completed")

    if not os.path.exists(os.path.join(desk, "config.json")):
        raise RuntimeError(f"the test Manager device is not registered: run once, with the stand user token from a mode-600 file, "
                           f"{dev} --state-dir {desk} register --api http://127.0.0.1:{PROXY} --token <token> --kind desktop --name chat-real-cli "
                           "(the tool only takes the token as an argument, so do it in a private shell)")
    pair = subprocess.Popen([dev, "--state-dir", desk, "pair-runner", "--expect", "never", "--poll-ms", "1000", "--timeout-s", "300"],
                            stdout=subprocess.PIPE, text=True)
    join = None
    for line in pair.stdout:
        try:
            d = json.loads(line)
        except ValueError:
            continue
        if d.get("event") == "join_code":
            join = d.get("code") or d.get("join_code")
            break
        if d.get("event") == "error":
            break
    if not join or not re.fullmatch(r"[A-Za-z0-9:_-]+", join):
        pair.terminate()
        raise RuntimeError("pair-runner did not print a join code (is the test device registered and the backend up?)")
    vm.sh("tmgr chat join", stdin=join + "\n")
    approved = any("join_approved" in line for line in pair.stdout)
    pair.terminate()
    if not approved:
        raise RuntimeError("the test device did not approve the runner join")

    vm.sh("echo " + "-".join(["sk", "ant", "oat01", "stubtokennotreal"]) + " | tmgr agents login claude-code --replace", check=False)
    vm.sh("tmgr usage consent allow >/dev/null 2>&1; tmgr usage consent opencode-allow >/dev/null 2>&1; tmgr usage consent agy-allow >/dev/null 2>&1; true", check=False)
    vm.sh("tmgr runner start >/dev/null 2>&1; sleep 4; true", check=False)
    machine = vm.sh(f'cat "$HOME/{RUNNER_REL}/machine.id"').strip()
    return machine, version


class Listener:
    def __init__(self, dev, desk, path):
        self.path = path
        self.f = open(path, "w")
        self.p = subprocess.Popen([dev, "--state-dir", desk, "listen", "--poll-ms", "500"], stdout=self.f, stderr=subprocess.STDOUT)

    def events(self):
        out = []
        for line in open(self.path):
            try:
                out.append(json.loads(line))
            except ValueError:
                pass
        return out

    def stop(self):
        self.p.terminate()


def wait_ready(vm, sid, timeout):
    end = time.time() + timeout
    seen = ""
    while time.time() < end:
        out = vm.sh(f"tmgr peek {sid} 2>&1 | tail -40", check=False)
        if out.strip() and out == seen and len(out.strip()) > 20:
            return True
        seen = out
        time.sleep(8)
    return False


def run_kind(vm, dev, desk, listener, machine, kind, timeout, outdir):
    res = {"kind": kind, "sent": False, "receipt": False, "reply": False, "latency_ms": None, "reason": None}
    name = f"e2e-{kind}"
    out = vm.sh(f"(sleep 2; printf 'no-sandbox\\n') | script -q /dev/null tmgr run --agent {kind} --no-sandbox --cwd $HOME/work --name {name} --no-attach --no-worktree 2>&1", check=False, timeout=600)
    m = re.search(r"\b(s_[a-z0-9]+)", out)
    if not m:
        res["reason"] = "session did not start: " + out.strip()[-200:]
        return res
    sid = m.group(1).rstrip(";)")
    res["session"] = sid
    if not wait_ready(vm, sid, 600):
        res["reason"] = "agent TUI never became ready"
    token = f"tm1261-{kind}-{int(time.time())}"
    room = f"session:{machine}:{sid}"
    r = subprocess.run([dev, "--state-dir", desk, "send", "--room", room, "--text", token], capture_output=True, text=True, timeout=300)
    evs = [json.loads(x) for x in r.stdout.splitlines() if x.startswith("{")]
    start = next((e for e in evs if e.get("event") == "post_start"), None)
    done = next((e for e in evs if e.get("event") == "post_done"), None)
    if not done:
        res["reason"] = "send failed: " + r.stdout.strip()[-200:]
        return res
    res["sent"] = True
    msg_id = start["msg_id"]
    post_ms = start["post_start_ms"]
    end = time.time() + timeout
    while time.time() < end:
        for e in listener.events():
            if e.get("event") == "receipt" and e.get("msg_id") == msg_id and not res["receipt"]:
                res["receipt"] = True
                res["receipt_state"] = e.get("state")
                res["receipt_ms"] = e["t_ms"] - post_ms
            if e.get("event") == "message" and f"echo: {token}" in (e.get("text") or "") and (e.get("author") or {}).get("kind") != "owner":
                res["reply"] = True
                res["latency_ms"] = e["t_ms"] - post_ms
                res["author_kind"] = (e.get("author") or {}).get("kind")
        if res["reply"]:
            break
        time.sleep(2)
    reason = res["reason"] or ""
    if not res["receipt"]:
        reason += " no delivery receipt"
    if not res["reply"]:
        reason += " no agent reply with echo: <token>"
    res["reason"] = reason.strip() or None
    lg = vm.sh(f'grep -h "chat:" "$HOME/{RUNNER_REL}/runner.log" 2>/dev/null | tail -40', check=False)
    open(os.path.join(outdir, f"{kind}.runner-chat.log"), "w").write(lg)
    peek = vm.sh(f"tmgr peek {sid} 2>&1 | tail -30; tmgr kill {sid} >/dev/null 2>&1; true", check=False)
    open(os.path.join(outdir, f"{kind}.peek.txt"), "w").write(peek)
    return res


def run_typed(vm, listener, timeout, outdir):
    kind = "opencode-sandbox"
    res = {"kind": kind, "sent": False, "typed": False, "reply": False, "latency_ms": None, "reason": None}
    out = vm.sh(f"tmgr run --agent opencode --cwd $HOME/work --name e2e-{kind} --no-attach 2>&1", check=False, timeout=600)
    m = re.search(r"\b(s_[a-z0-9]+)", out)
    if not m:
        res["reason"] = "session did not start: " + out.strip()[-200:]
        return res
    sid = m.group(1)
    res["session"] = sid
    if not wait_ready(vm, sid, 600):
        res["reason"] = "agent TUI never became ready"
    token = f"tm1270-typed-{int(time.time())}"
    post_ms = int(time.time() * 1000)
    vm.sh(f"tmgr send {sid} {token} && sleep 1 && tmgr send {sid} ''")
    res["sent"] = True
    end = time.time() + timeout
    while time.time() < end and not (res["typed"] and res["reply"]):
        for e in listener.events():
            if e.get("event") != "message" or (e.get("room") or {}).get("session") != sid:
                continue
            text = e.get("text") or ""
            if text == token:
                res["typed"] = True
            if f"echo: {token}" in text:
                res["reply"] = True
                res["latency_ms"] = e["t_ms"] - post_ms
        time.sleep(2)
    reason = res["reason"] or ""
    if not res["typed"]:
        reason += " typed text did not reach the device"
    if not res["reply"]:
        reason += " no agent reply with echo: <token>"
    res["reason"] = reason.strip() or None
    lg = vm.sh(f'grep -h "chat:" "$HOME/{RUNNER_REL}/runner.log" 2>/dev/null | tail -40', check=False)
    open(os.path.join(outdir, f"{kind}.runner-chat.log"), "w").write(lg)
    peek = vm.sh(f"tmgr peek {sid} 2>&1 | tail -30; tmgr kill {sid} >/dev/null 2>&1; true", check=False)
    open(os.path.join(outdir, f"{kind}.peek.txt"), "w").write(peek)
    return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True)
    ap.add_argument("--label", required=True)
    ap.add_argument("--kinds", default="claude-code,codex,opencode,opencode-sandbox")
    ap.add_argument("--timeout", type=int, default=300)
    a = ap.parse_args()
    if not re.fullmatch(r"[A-Za-z0-9_-]+", a.label):
        ap.error("--label must match [A-Za-z0-9_-]+")
    allowed = ("claude-code", "codex", "opencode", "opencode-sandbox")
    if not a.kinds or any(k not in allowed for k in a.kinds.split(",")):
        ap.error("--kinds must be a comma list of " + ", ".join(allowed))
    state, dev = need("E2E_STATE"), need("E2E_DEVICE_BIN")
    need("E2E_HOST_IP")
    if shutil.which(TART) is None and not os.path.exists(TART):
        skip("tart is not installed")
    if not os.path.exists(a.binary):
        skip(f"binary {a.binary} not found")
    try:
        token = open(os.path.join(state, "user.token")).read().strip()
        subprocess.run([TART, "exec", VM, "true"], check=True, capture_output=True, timeout=300)
    except (OSError, subprocess.SubprocessError):
        skip("stand state or the VM guest agent is not available")
    outdir = os.path.join(state, "chat-real-cli-out", a.label)
    os.makedirs(outdir, exist_ok=True)
    mockpy = ENVF("E2E_MOCKLLM", os.path.join(HERE, "mockllm.py"))
    mock = subprocess.Popen([sys.executable, mockpy], env=dict(os.environ, MOCKLLM_BIND=HOST, MOCKLLM_PORT=str(MOCK)), stdout=subprocess.DEVNULL)
    time.sleep(1)
    user_home = subprocess.run([TART, "exec", VM, "sh", "-c", "echo $HOME"], capture_output=True, text=True).stdout.strip()
    vm = Vm(f"{user_home}/e2e1261/h-{a.label}-{int(time.time())}", f"{user_home}/e2e1261/bin-{a.label}:{user_home}/e2e1261/bin:{user_home}/bin")
    kinds = a.kinds.split(",")
    for k, tool in (("claude-code", "claude"), ("codex", "codex"), ("opencode", "opencode"), ("opencode-sandbox", "opencode")):
        if k in kinds:
            ensure_tool(vm, state, tool, ENVF("E2E_CLI_" + tool.upper()))
    desk = os.path.join(state, "chat-real-cli-desk")
    fail = 0
    try:
        machine, version = provision(vm, state, token, desk, dev, a.label, a.binary)
        listener = Listener(dev, desk, os.path.join(outdir, "listen.jsonl"))
        try:
            for k in kinds:
                if k == "opencode-sandbox":
                    r = run_typed(vm, listener, a.timeout, outdir)
                    ok = r["typed"] and r["reply"]
                else:
                    r = run_kind(vm, dev, desk, listener, machine, k, a.timeout, outdir)
                    ok = r["receipt"] and r["reply"]
                r.update(label=a.label, tmgr=version)
                print(json.dumps(r), flush=True)
                fail += 0 if ok else 1
        finally:
            listener.stop()
    finally:
        vm.sh("tmgr runner stop >/dev/null 2>&1; true", check=False)
        mock.terminate()
    sys.exit(1 if fail else 0)


if __name__ == "__main__":
    main()
