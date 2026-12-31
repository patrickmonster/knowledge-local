#!/usr/bin/env python3
"""macOS 번들에서 실제 MCP 클라이언트의 로컬 검색과 작업 인계를 확인한다."""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import select
import shutil
import socket
import sqlite3
import subprocess
import tempfile
import time


BUNDLE = Path(__file__).resolve().parents[1] / "target/release/bundle/macos/Knowledge Local.app"
PROJECT = "client-smoke-project"
WORK = "합성 작업 인계"
OBJECTIVE = "합성 프로젝트에서 MCP 작업 맥락을 다른 연결로 전달한다."
MEMORY = "이 문장은 다른 연결에서 복구할 합성 작업 맥락이다."
OUTCOME = "stdio에서 시작한 합성 작업을 HTTP 연결에서 종료했다."
URL = "http://127.0.0.1:8765/mcp"
SERVER = "knowledge_local"
SANDBOX = """
(version 1)
(allow default)
(deny file-write* (subpath (param "REAL_USER_DIRECTORY")))
(deny network*)
(allow network* (local ip "localhost:*"))
(allow network* (remote ip "localhost:*"))
(allow network* (local unix-socket))
(allow network* (remote unix-socket))
"""


def isolated(command):
    return [
        "/usr/bin/sandbox-exec", "-D", f"REAL_USER_DIRECTORY={Path.home()}",
        "-p", SANDBOX, *command,
    ]


def clean_environment(directory):
    # 현재 계정의 자격 증명과 설정은 자식 프로세스에 전달하지 않는다.
    environment = {name: os.environ[name] for name in ("PATH", "LANG", "LC_ALL") if name in os.environ}
    temporary = directory / "tmp"
    temporary.mkdir()
    environment.update(
        HOME=str(directory), CFFIXED_USER_HOME=str(directory), TMPDIR=str(temporary),
        CLAUDE_CONFIG_DIR=str(directory / ".claude"),
        CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1", DISABLE_AUTOUPDATER="1",
    )
    return environment


@contextmanager
def process(command, environment, project, **options):
    child = subprocess.Popen(isolated(command), cwd=project, env=environment, **options)
    try:
        yield child
    finally:
        if child.stdin:
            child.stdin.close()
        if child.poll() is None:
            child.terminate()
        try:
            child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait(timeout=5)


def local_cli(command, environment, project):
    run = subprocess.run(
        isolated(command), cwd=project, env=environment, text=True,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=18,
    )
    if run.returncode != 0:
        raise RuntimeError(f"{Path(command[0]).name}의 로컬 명령 실패 ({run.returncode})")
    return run.stdout.strip()


class Rpc:
    def __init__(self, child):
        self.child = child
        self.sequence = 0
        self.pending = bytearray()
        self.output = child.stdout.fileno()

    def read(self, deadline):
        while True:
            index = self.pending.find(b"\n")
            if index >= 0:
                line = self.pending[:index]
                del self.pending[:index + 1]
                return json.loads(line)
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not select.select([self.output], [], [], remaining)[0]:
                raise TimeoutError("Codex app-server 응답 시간 초과")
            chunk = os.read(self.output, 65536)
            if not chunk:
                raise RuntimeError("Codex app-server가 응답 전에 종료됐다.")
            self.pending.extend(chunk)

    def send(self, method, params, notification=False):
        request = {"jsonrpc": "2.0", "method": method, "params": params}
        if not notification:
            self.sequence += 1
            request["id"] = self.sequence
        self.child.stdin.write((json.dumps(request) + "\n").encode())
        self.child.stdin.flush()
        if notification:
            return
        deadline = time.monotonic() + 20
        while True:
            message = self.read(deadline)
            if message.get("id") != self.sequence:
                continue
            if "error" in message:
                raise RuntimeError(f"Codex {method}: {message['error'].get('message', '호출 실패')}")
            return message["result"]


def ensure(condition, label):
    if not condition:
        raise RuntimeError(label)


@contextmanager
def codex_client(executable, environment, project, profile, config):
    profile.mkdir(exist_ok=True)
    (profile / "config.toml").write_text(config, encoding="utf-8")
    with process(
        [executable, "app-server"], {**environment, "CODEX_HOME": str(profile)}, project,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
    ) as child:
        rpc = Rpc(child)
        rpc.send("initialize", {
            "clientInfo": {"name": "knowledge_local_smoke", "version": "1.0"},
            "capabilities": {"experimentalApi": True},
        })
        rpc.send("initialized", {}, notification=True)
        reply = rpc.send("thread/start", {
            "cwd": str(project), "ephemeral": True, "approvalPolicy": "never", "sandbox": "read-only",
        })
        thread = reply["thread"]["id"]
        servers = rpc.send("mcpServerStatus/list", {"threadId": thread})["data"]
        listed = next((item["tools"] for item in servers if item["name"] == SERVER), {})
        required = {"list_projects", "save_memory", "start_task", "get_task_context", "get_task_run", "resume_task", "finish_task"}
        ensure(required <= set(listed), "Codex에서 MCP 작업 도구를 검색하지 못했다.")
        yield rpc, thread, len(listed)


def call(client, name, **arguments):
    rpc, thread, _ = client
    reply = rpc.send("mcpServer/tool/call", {
        "threadId": thread, "server": SERVER, "tool": name, "arguments": arguments,
    })
    ensure(not reply.get("isError"), f"{name} 도구가 실패했다.")
    return reply["structuredContent"]


def claude_discovery(executable, environment, project, token):
    config = Path(environment["CLAUDE_CONFIG_DIR"])
    config.mkdir()
    (config / ".claude.json").write_text(json.dumps({"mcpServers": {
        SERVER: {"type": "http", "url": URL, "headers": {"Authorization": "Bearer " + token}},
    }}), encoding="utf-8")
    version = local_cli([executable, "--version"], environment, project)
    servers = local_cli([executable, "mcp", "list"], environment, project)
    line = next((item for item in servers.splitlines() if item.strip().startswith(SERVER + ":")), "")
    status = line.rsplit(" - ", 1)[-1].strip("✓✔ ")
    ensure(status == "Connected", "Claude Code에서 로컬 HTTP 서버 연결을 확인하지 못했다.")
    print(f"Claude Code {version}: Streamable HTTP 연결 확인", flush=True)


def cursor_discovery(executable, environment, project, token, bridge):
    config = Path(environment["HOME"]) / ".cursor"
    config.mkdir()
    env = {**environment, "CURSOR_CONFIG_DIR": str(config), "NO_COLOR": "1",
           "XDG_CONFIG_HOME": str(config.parent / ".config")}
    version = local_cli([executable, "--version"], env, project)
    for transport, options in [
        ("stdio", {"command": "/usr/bin/env", "args": [str(bridge)]}),
        ("HTTP", {"url": URL, "headers": {"Authorization": "Bearer " + token}}),
    ]:
        (config / "mcp.json").write_text(json.dumps({"mcpServers": {SERVER: options}}), encoding="utf-8")
        listing = local_cli([executable, "mcp", "list-tools", SERVER], env, project)
        tools = {line[2:].split(" ", 1)[0] for line in listing.splitlines() if line.startswith("- ")}
        ensure({"list_projects", "get_task_run", "start_task", "finish_task"} <= tools,
               f"Cursor {transport} 도구 목록이 일치하지 않는다.")
        print(f"Cursor CLI {version} {transport} 도구 {len(tools)}개 검색", flush=True)


def prepare_fixture(app, project, data):
    for _ in range(100):
        if app.poll() is not None:
            raise RuntimeError("macOS 앱이 시작 중 종료됐다.")
        if (data / "mcp.sock").exists() and (data / "mcp.key").exists():
            try:
                with socket.create_connection(("127.0.0.1", 8765), timeout=0.3):
                    break
            except OSError:
                pass
        time.sleep(0.1)
    else:
        raise TimeoutError("macOS 앱의 로컬 MCP 소켓이 준비되지 않았다.")

    # 사용자 프로젝트 선택창과 무관한 테스트 자료만 임시 SQLite에 준비한다.
    with sqlite3.connect(data / "knowledge.db") as database:
        database.execute("INSERT INTO projects(id, name, path) VALUES (?, ?, ?)", (PROJECT, "합성 프로젝트", str(project)))
        database.execute("INSERT INTO project_paths(project_id, path) VALUES (?, ?)", (PROJECT, str(project)))
    return (data / "mcp.key").read_text(encoding="utf-8").strip()


def claude_resume(executable, environment, project, record):
    """모델의 도구 선택만 고정한다. HTTP 연결과 도구 실행은 실제 Claude Code가 수행한다."""
    from http.server import BaseHTTPRequestHandler, HTTPServer
    from threading import Thread

    tool = f"mcp__{SERVER}__resume_task"
    calls = []

    class Fixture(BaseHTTPRequestHandler):
        timeout = 5

        def log_message(self, *args):
            pass

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            if self.headers.get("x-api-key") != "local-test-only" or not self.path.startswith("/v1/messages") or tool not in {t.get("name") for t in body.get("tools", [])}:
                self.send_error(400)
                return
            results = [item for msg in body["messages"] if isinstance(msg["content"], list)
                       for item in msg["content"] if item.get("tool_use_id") == "toolu_handoff"]
            if results:
                calls.append(not results[0].get("is_error", False))
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()

            def event(name, **payload):
                data = json.dumps({"type": name, **payload})
                self.wfile.write(f"event: {name}\ndata: {data}\n\n".encode())

            message = dict(id="msg_done" if results else "msg_call", type="message", role="assistant",
                           content=[], model=body["model"], stop_reason=None, stop_sequence=None,
                           usage={"input_tokens": 1, "output_tokens": 1})
            event("message_start", message=message)
            if results:
                event("content_block_start", index=0, content_block=dict(type="text", text=""))
                event("content_block_delta", index=0, delta=dict(type="text_delta", text="done"))
            else:
                event("content_block_start", index=0, content_block=dict(type="tool_use", id="toolu_handoff", name=tool, input={}))
                event("content_block_delta", index=0, delta=dict(type="input_json_delta", partial_json=json.dumps(record)))
            event("content_block_stop", index=0)
            event("message_delta", delta=dict(stop_reason="end_turn" if results else "tool_use", stop_sequence=None),
                  usage={"output_tokens": 2})
            event("message_stop")

    with HTTPServer(("127.0.0.1", 0), Fixture) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            env = {**environment, "ANTHROPIC_BASE_URL": f"http://127.0.0.1:{server.server_port}",
                   "ANTHROPIC_API_KEY": "local-test-only", "ENABLE_TOOL_SEARCH": "false"}
            config = Path(environment["CLAUDE_CONFIG_DIR"]) / ".claude.json"
            command = [executable, "-p", "Resume the synthetic local task.", "--no-session-persistence",
                       "--strict-mcp-config", "--mcp-config", str(config), "--tools", "", "--allowedTools", tool,
                       "--permission-mode", "dontAsk", "--max-turns", "3"]
            local_cli(command, env, project)
            ensure(calls == [True], "Claude Code의 HTTP 작업 재개 실패")
        finally:
            server.shutdown()
            thread.join()
    print("Claude Code HTTP 작업 재개 확인 (로컬 모델 응답 고정)", flush=True)


def verify_handoff(codex, claude, bridge, environment, directory, project):
    common = f"[mcp_servers.{SERVER}]\n"
    stdio = common + "command = " + json.dumps(str(bridge)) + "\n"
    http = common + f'url = "{URL}"\nbearer_token_env_var = "KL_SMOKE_MCP_TOKEN"\n'
    with codex_client(codex, environment, project, directory / "codex-stdio", stdio) as client:
        result = call(client, "list_projects")
        ensure([item["id"] for item in result["items"]] == [PROJECT], "격리된 합성 프로젝트 목록이 일치하지 않는다.")
        memory = call(client, "save_memory", project_id=PROJECT, title="합성 인계 참고", body=MEMORY)
        started = call(
            client, "start_task", project_id=PROJECT, request_key="local-client-handoff",
            title=WORK, body=OBJECTIVE, paths=["fixture.rs"],
        )
        ensure(started["title"] == WORK and started["status"] == "in_progress", "stdio 작업이 시작되지 않았다.")
        initial_thread = client[1]
        print(f"Codex stdio: 도구 {client[2]}개 검색 및 작업 시작", flush=True)

    record = {"project_id": PROJECT, "id": started["id"]}
    claude_resume(claude, environment, project, {**record, "takeover_session_id": started["session_id"]})
    with codex_client(codex, environment, project, directory / "codex-http", http) as client:
        ensure(client[1] != initial_thread, "서로 다른 Codex 로컬 스레드가 필요하다.")
        context = call(client, "get_task_context", **record)
        sources = context["context"]["sources"]
        ensure(any(source["id"] == memory["id"] and source["excerpt"] == MEMORY for source in sources),
               "HTTP에서 시작 작업의 저장된 맥락을 찾지 못했다.")
        resumed = call(client, "get_task_run", **record)
        ensure(resumed["body"] == OBJECTIVE, "HTTP에서 작업 목적을 복구하지 못했다.")
        ensure(resumed["id"] == started["id"] and resumed["session_id"] != started["session_id"], "작업 인계 세션이 갱신되지 않았다.")
        done = call(client, "finish_task", **record, body=OUTCOME, session_id=resumed["session_id"])
        ensure(done["status"] == "completed" and done["body"] == OUTCOME, "HTTP 작업 종료 결과가 일치하지 않는다.")
        print(f"Codex Streamable HTTP: 도구 {client[2]}개 검색, 맥락 조회·인계 확인·완료", flush=True)

    with codex_client(codex, environment, project, directory / "codex-readback", stdio) as client:
        saved = call(client, "get_task_run", **record)
        ensure(saved["status"] == "completed" and saved["body"] == OUTCOME, "새 stdio 세션에서 결과를 복구하지 못했다.")
        ensure({"start", "resume", "finish"} <= {event["action"] for event in saved["events"]},
               "작업의 시작·재개·완료 이력이 누락됐다.")
        print("Codex 새 stdio 세션: 완료 상태 및 결과 복구", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cursor", type=Path, help="Cursor CLI 실행 파일 경로")
    parser.add_argument("--bundle", type=Path, default=BUNDLE, help="이미 빌드된 macOS .app 경로")
    options = parser.parse_args()
    macos = options.bundle.resolve() / "Contents/MacOS"
    app, bridge = macos / "knowledge-local", macos / "knowledge-mcp"
    ensure(app.is_file() and bridge.is_file(), "빌드된 macOS 앱과 브리지가 필요하다.")
    codex, claude = shutil.which("codex"), shutil.which("claude")
    ensure(codex and claude, "실제 Codex CLI와 Claude Code가 PATH에 있어야 한다.")
    with socket.socket() as port:
        port.settimeout(1)
        ensure(port.connect_ex(("127.0.0.1", 8765)) != 0, "8765 포트를 사용 중인 로컬 서비스가 있다.")

    # macOS Unix 소켓 경로 길이 제한을 피하도록 짧은 임시 경로를 사용한다.
    with tempfile.TemporaryDirectory(prefix="kl-clients-", dir="/private/tmp") as temporary:
        directory = Path(temporary).resolve()
        project = directory / "합성 프로젝트"
        project.mkdir()
        (project / "fixture.rs").write_text("fn sample() {}\n", encoding="utf-8")
        data = directory / "Library/Application Support/Knowledge Local"
        data.mkdir(parents=True)
        (data / "access.json").write_text('{"read_only":false,"project_id":null}', encoding="utf-8")
        environment = clean_environment(directory)
        print(local_cli([codex, "--version"], {**environment, "CODEX_HOME": str(directory / "version-profile")}, project), flush=True)
        with process([app, "--background"], environment, project, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as native:
            token = prepare_fixture(native, project, data)
            claude_discovery(claude, environment, project, token)
            if options.cursor:
                cursor_discovery(options.cursor.absolute(), environment, project, token, bridge)
            verify_handoff(codex, claude, bridge, {**environment, "KL_SMOKE_MCP_TOKEN": token}, directory, project)


if __name__ == "__main__":
    main()
