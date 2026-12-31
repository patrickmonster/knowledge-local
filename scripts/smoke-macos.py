"""빌드된 macOS 앱, 별도 브리지와 실제 모델을 임시 계정 경로에서 점검한다."""
import json
import os
from pathlib import Path
import select
import sqlite3
import subprocess
import tempfile
import time
from retrieval import CASES, evaluate

BIN = Path(__file__).resolve().parents[1] / "target/release/bundle/macos/Knowledge Local.app/Contents/MacOS"
MODEL = Path(os.environ["KL_TEST_MODEL"]).resolve()

def request(client, sequence, method, params):
    data = {"jsonrpc": "2.0", "method": method, "params": params}
    if sequence is not None:
        data["id"] = sequence
    client.stdin.write(json.dumps(data).encode() + b"\n")
    client.stdin.flush()
    if sequence is None:
        return
    assert select.select([client.stdout], [], [], 45)[0], "브리지 시간 초과"
    reply = json.loads(client.stdout.readline())
    assert "result" in reply and not reply["result"].get("isError"), reply
    return reply["result"]

def tool(client, name, **args):
    response = request(client, 2, "tools/call", {"name": name, "arguments": args})
    return response["structuredContent"]

def verify_vector_recovery(client, data):
    # Inject one transient write error in the disposable app home. Do not manually
    # resume the job or touch the project while waiting for the scheduled retry.
    with sqlite3.connect(data / "vectors.db") as db:
        db.execute("""CREATE TRIGGER transient_failure BEFORE INSERT ON vectors
                      BEGIN SELECT RAISE(ABORT,'smoke retry'); END;""")
    db.close()
    tool(client, "create_document", project_id="one", title="임베딩 복구", body="자동 재시도 확인")
    for _ in range(100):
        status = tool(client, "get_index_status", project_id="one")
        if status.get("state") == "failed" and status.get("retry_at"):
            break
        time.sleep(.25)
    assert status.get("embedding_attempts") == 1 and status.get("retry_at"), status
    with sqlite3.connect(data / "vectors.db") as db:
        db.execute("DROP TRIGGER transient_failure")
    db.close()
    for _ in range(240):
        status = tool(client, "get_index_status", project_id="one")
        if status.get("state") == "ready":
            break
        time.sleep(.25)
    assert status.get("state") == "ready", status
    report = tool(client, "search_knowledge", project_id="one", query="임베딩 복구",
                  mode="semantic", diagnostics=True)
    assert report["actual_mode"] == "semantic" and report["diagnostics"]["unindexed_chunks"] == 0, report
    assert any(hit["title"] == "임베딩 복구" for hit in report["hits"]), report
    print("임베딩 자동 재시도 복구 확인", report["diagnostics"]["indexed_chunks"])
    tool(client, "reindex_project_embeddings", project_id="one")
    for dimensions in (2, 3):
        plot = tool(client, "vector_projection", project_id="one", dimensions=dimensions)
        assert len(plot["points"]) >= 2
        point = plot["points"][0]
        assert len(point["coordinates"]) == dimensions
        result = tool(client, "vector_neighbors", project_id="one", id=point["id"])
        assert result["neighbors"]
    print("MCP 재색인, 2D·3D 투영과 유사 청크 확인")

def run():
    benchmark = os.environ.get("KL_EVALUATE") == "1"
    cases = CASES if benchmark else CASES[:2]
    with tempfile.TemporaryDirectory(dir="/private/tmp") as home:
        data = Path(home) / "Library/Application Support/Knowledge Local"
        data.mkdir(parents=True)
        project = Path(home) / "테스트 프로젝트"
        project.mkdir()
        (project / "main.rs").write_text("fn signin() { verify(); } fn verify() {}", encoding="utf-8")
        (data / "access.json").write_text('{"read_only":false,"project_id":null}')
        (data / "models").mkdir()
        (data / "models/bge-m3").symlink_to(MODEL, target_is_directory=True)
        env = {**os.environ, "HOME":home, "CFFIXED_USER_HOME":home}
        for attempt in range(2):
            app = subprocess.Popen([BIN / "knowledge-local", "--background"], env=env)
            client = None
            try:
                for _ in range(100):
                    assert app.poll() is None, "앱 시작 실패"
                    if (data / "mcp.sock").exists():
                        break
                    time.sleep(0.1)
                assert (data / "mcp.sock").exists()
                if attempt == 0:
                    with sqlite3.connect(data / "knowledge.db") as db:
                        db.execute("INSERT INTO projects(id,name,path) VALUES('one','계정',?)",(str(project),))
                        db.execute("INSERT INTO project_paths(project_id,path) VALUES('one',?)",(str(project),))
                    db.close()
                client = subprocess.Popen([BIN / "knowledge-mcp"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
                request(client, 1, "initialize", {"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}})
                request(client, None, "notifications/initialized", {})
                assert tool(client, "get_embedding_status")["ready"]
                if attempt == 0:
                    for title,body,_ in cases:
                        tool(client, "create_document", project_id="one", title=title, body=body)
                    task = tool(client, "start_task", project_id="one", request_key="login", title="로그인 테스트")
                    tool(client, "finish_task", project_id="one", id=task["id"], body="로그인 검증 완료")
                else:
                    restored=tool(client,"get_task_run",project_id="one",id=task["id"])
                    assert restored["status"]=="completed"
                for _ in range(120):
                    status = tool(client, "get_index_status", project_id="one")
                    if status.get("state")=="ready" and status.get("documents",0)>=len(cases)+1:
                        break
                    time.sleep(.25)
                assert status.get("state")=="ready" and status["symbols"]>=2 and status["documents"]>=len(cases)+1, status
                hits=tool(client, "search_knowledge", project_id="one", mode="semantic", query="How to reset my password?")["items"]
                assert hits and hits[0]["title"]=="계정 보안", hits
                print("실행",attempt+1,"문서",status["documents"],"심볼",status["symbols"],"영한 검색 1위",hits[0]["title"])
                if attempt == 0 and os.environ.get("KL_TEST_RETRY") == "1":
                    verify_vector_recovery(client, data)
                if benchmark and attempt == 1:
                    def search(mode, query):
                        return tool(client, "search_knowledge", project_id="one", mode=mode, query=query)["items"]
                    evaluate(search, MODEL / "tokenizer.json")
            finally:
                if client:
                    client.stdin.close()
                    client.wait(timeout=5)
                app.terminate()
                app.wait(timeout=10)
                (data / "mcp.sock").unlink(missing_ok=True)
if __name__=="__main__":
    run()
