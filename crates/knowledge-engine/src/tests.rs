use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::Engine;

struct Fixture {
    data: TempDir,
    project: TempDir,
    engine: Engine,
}

impl Fixture {
    fn new() -> Self {
        let data = TempDir::new().unwrap();
        let project = tempfile::Builder::new()
            .prefix("한글 프로젝트 ")
            .tempdir()
            .unwrap();
        let engine = Engine::open(data.path()).unwrap();
        Self {
            data,
            project,
            engine,
        }
    }

    fn file(&self, name: &str, body: &str) {
        let path = self.project.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    fn index(&mut self, documents: Value) -> Value {
        self.engine
            .call(
                "index_project",
                json!({
                    "project_id": "test", "path": self.project.path(), "documents": documents,
                }),
            )
            .unwrap()
    }

    fn call(&mut self, op: &str, mut args: Value) -> Value {
        args["project_id"] = json!("test");
        self.engine.call(op, args).unwrap()
    }

    fn symbol(&mut self, name: &str, path: &str) -> String {
        self.call("search_symbols", json!({"query": name}))
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["label"] == name && node["path"] == path)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

#[test]
fn status_does_not_pin_graph_and_eviction_preserves_results() {
    let mut f = Fixture::new();
    f.file("src/lib.rs", "pub fn first() { second(); } fn second() {}");
    let status = f.index(json!([]));
    assert_eq!(status["symbols"], 2);
    assert!(f.engine.graph.is_none());
    assert_eq!(f.call("get_index_status", json!({})), status);
    assert!(f.engine.graph.is_none());

    let search = json!({"query":"first"});
    let hits = f.call("graph_search", search.clone());
    assert!(!hits.as_array().unwrap().is_empty());
    f.call("idle", json!({}));
    f.engine.graph.as_mut().unwrap().last_use -= std::time::Duration::from_secs(61);
    assert_eq!(f.call("get_index_status", json!({})), status);
    f.call("idle", json!({}));
    assert!(f.engine.graph.is_none());
    assert_eq!(f.call("graph_search", search), hits);

    f.file("src/lib.rs", "pub fn replacement() { unknown(); }");
    let updated = f.index(json!([]));
    assert_eq!(updated["symbols"], 1);
    assert_eq!(updated["unresolved_relationships"], 1);
    assert!(f.engine.graph.is_none());
    assert_eq!(f.call("get_index_status", json!({})), updated);
    f.call("remove_index", json!({}));
    assert!(f.engine.graph_counts.is_empty());
}

#[test]
fn rust_calls_imports_paths_and_reverse_impact() {
    let mut f = Fixture::new();
    f.file("src/lib.rs", "mod db;\nuse crate::db::lookup;\n\n/// 사용자 로그인\npub fn login() { lookup(); unknown(); }\n");
    f.file("src/db.rs", "pub fn lookup() { sink(); }\nfn sink() {}\n");
    f.file("src/other.rs", "pub fn lookup() {}\n");
    let status = f.index(json!([]));
    assert_eq!(status["files"], 3);
    assert!(status["symbols"].as_i64().unwrap() >= 4);
    assert!(status["unresolved_relationships"].as_i64().unwrap() >= 1);
    let login = f.symbol("login", "src/lib.rs");
    let lookup = f.symbol("lookup", "src/db.rs");
    let sink = f.symbol("sink", "src/db.rs");
    let wrong_lookup = f.symbol("lookup", "src/other.rs");
    assert_ne!(lookup, wrong_lookup);

    let callees = f.call("get_callees", json!({"node_id": login}));
    let edges = callees["edges"].as_array().unwrap();
    assert!(
        edges
            .iter()
            .any(|edge| edge["kind"] == "calls" && edge["target"] == lookup)
    );
    assert!(
        edges
            .iter()
            .any(|edge| edge["kind"] == "calls" && edge["resolved"] == false)
    );
    assert!(!edges.iter().any(|edge| edge["target"] == wrong_lookup));
    let dependencies = f.call("get_dependencies", json!({"node_id": "file:src/lib.rs"}));
    assert!(
        dependencies["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| { edge["kind"] == "imports" && edge["target"] == "file:src/db.rs" })
    );

    let shortest = f.call(
        "find_path",
        json!({"source": login, "target": sink, "directed": true}),
    );
    assert_eq!(shortest["path"], json!([login, lookup, sink]));
    let impact = f.call("analyze_impact", json!({"node_id": sink}));
    assert!(
        impact["impacted"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["id"] == login)
    );
    assert_eq!(impact["routes"][1]["distance"], 2);
    let details = f.call("get_graph_node", json!({"node_id": login}));
    assert_eq!(details["line"], 5);
    assert!(
        details["documentation"]
            .as_str()
            .unwrap()
            .contains("사용자 로그인")
    );
    let file = f.call(
        "get_file_context",
        json!({"path": "src/lib.rs", "line": 5, "limit": 1}),
    );
    assert_eq!(file["chunks"][0]["title"], "login");
}

#[test]
fn indexes_javascript_typescript_python_and_go() {
    let mut f = Fixture::new();
    f.file("functions.ts", "export function helper() { return 1; }");
    f.file(
        "main.tsx",
        "import { helper } from './functions.js';\nexport const run = () => helper();",
    );
    f.file(
        "example.js",
        "export function js_example() { return true; }",
    );
    f.file(
        "jobs.py",
        "from core import run_job\nclass Jobs:\n    def run(self):\n        run_job()\n",
    );
    f.file("core.py", "def run_job():\n    return 1\n");
    f.file(
        "cmd/main.go",
        "package main\nfunc main() { run() }\nfunc run() {}\n",
    );
    f.index(json!([]));
    let run = f.symbol("run", "main.tsx");
    let helper = f.symbol("helper", "functions.ts");
    assert_eq!(
        f.call(
            "find_path",
            json!({"source": run, "target": helper, "directed": true})
        )["found"],
        true
    );
    let python = f.symbol("run", "jobs.py");
    assert_eq!(
        f.call("get_graph_node", json!({"node_id": python}))["qualified_name"],
        "Jobs::run"
    );
    let go = f.symbol("run", "cmd/main.go");
    assert_eq!(
        f.call("get_graph_node", json!({"node_id": go}))["language"],
        "go"
    );
    let javascript = f.symbol("js_example", "example.js");
    assert_eq!(
        f.call("get_graph_node", json!({"node_id": javascript}))["language"],
        "javascript"
    );
}

#[test]
fn honors_ignore_rules_and_excludes_links_binary_build_and_secrets() {
    let mut f = Fixture::new();
    f.file(".gitignore", "ignore_me.rs\n");
    f.file(".knowledgeignore", "ignore_local.rs\n");
    for path in [
        "ignore_me.rs",
        "ignore_local.rs",
        "build/art.rs",
        "target/main.rs",
        "node_modules/pkg/main.js",
        ".env.prod",
        "secrets.json",
        "PRIVATE.KEY",
    ] {
        f.file(path, "fn secret_marker() {}");
    }
    f.file(
        "docs/private.txt",
        "-----BEGIN PRIVATE KEY-----\nsecret_marker",
    );
    f.file("docs/binary.md", "binary\0secret_marker");
    f.file("소스 디렉터리/일반 코드.rs", "pub fn welcome_message() {}");
    let outside = f.data.path().join("outside.rs");
    fs::write(&outside, "pub fn secret_marker() {}").unwrap();
    fs::hard_link(&outside, f.project.path().join("hard.rs")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&outside, f.project.path().join("linked.rs")).unwrap();
        symlink(f.data.path(), f.project.path().join("linked_directory")).unwrap();
    }

    let status = f.index(json!([]));
    assert_eq!(status["files"], 1);
    let search = f.call("search_code", json!({"query": "welcome message"}));
    assert_eq!(search[0]["path"], "소스 디렉터리/일반 코드.rs");
    assert_eq!(search[0]["line"], 1);
    assert_eq!(
        f.call("search_index", json!({"query":"secret_marker"})),
        json!([])
    );
}

#[test]
fn incrementally_updates_rows_recovers_after_restart_and_isolates_projects() {
    let mut f = Fixture::new();
    assert_eq!(f.call("get_index_status", json!({})), Value::Null);
    f.file("a.rs", "pub fn on_update() { starting_token(); }");
    f.file("b.rs", "pub fn starting_token() {}");
    let document = json!({"id":"stable-document","title":"원본 기록","body":"검색 본문","revision":1,"kind":"decision"});
    let first = f.index(json!([document]));
    assert_eq!(first["changed_files"], 2);
    assert_eq!(first["changed_documents"], 1);
    let unchanged = f.index(json!([document]));
    assert_eq!(unchanged["changed_files"], 0);
    assert_eq!(unchanged["changed_documents"], 0);
    let id = f.symbol("on_update", "a.rs");

    f.file("a.rs", "\n\npub fn on_update() { latest_token(); }");
    fs::remove_file(f.project.path().join("b.rs")).unwrap();
    let changed = f.index(json!([]));
    assert_eq!(changed["changed_files"], 1);
    assert_eq!(changed["removed_files"], 1);
    assert_eq!(changed["removed_documents"], 1);
    assert_eq!(
        f.call("search_code", json!({"query":"starting"})),
        json!([])
    );
    assert_eq!(f.symbol("on_update", "a.rs"), id);

    let other = TempDir::new().unwrap();
    fs::write(other.path().join("a.rs"), "fn secluded_marker() {}").unwrap();
    f.engine
        .call(
            "index_project",
            json!({"project_id":"second","path":other.path()}),
        )
        .unwrap();
    assert_eq!(
        f.call("search_code", json!({"query":"secluded_marker"})),
        json!([])
    );
    assert!(
        f.engine
            .call(
                "get_graph_node",
                json!({"project_id":"second","node_id":id})
            )
            .is_err()
    );
    f.engine = Engine::open(f.data.path()).unwrap();
    assert_eq!(f.call("get_graph_node", json!({"node_id":id}))["line"], 3);
    assert_eq!(
        f.call("search_code", json!({"query":"latest_token"}))[0]["path"],
        "a.rs"
    );
}

#[test]
fn expands_hybrid_seeds_to_markdown_code_and_task_evidence_with_budget() {
    let mut f = Fixture::new();
    f.file("src/adapter.rs", "pub fn adapt_payload() {}");
    let decision = json!({
        "id": "dec-1", "title": "동기 처리 결정", "kind": "decision", "revision": 3,
        "body": "# 실시간 모드\n전송량을 제한하기 위해 동기식 변환을 선택했다.\n#[heading]\n",
        "code_links": ["file:src/adapter.rs"], "document_links": ["task-1"],
    });
    let task = json!({
        "id":"task-1","title":"과거 작업","kind":"task",
        "body":"변환 모듈 구현 작업이 종료되었다.",
    });
    f.index(json!([decision, task]));
    let keyword = f.call("search_index", json!({"query":"전송량"}));
    assert_eq!(keyword[0]["document_id"], "dec-1");
    assert_eq!(keyword[0]["revision"], 3);
    assert_eq!(keyword[0]["section"], "실시간 모드");
    let graph = f.call(
        "graph_search",
        json!({
            "query":"관련 관계", "seeds":[{"id":"dec-1"}], "budget":256, "depth":2, "limit":6,
        }),
    );
    let results = graph.as_array().unwrap();
    assert!(results.iter().any(|item| {
        item["document_id"] == "task-1"
            && item["graph_edges"]
                .as_array()
                .is_some_and(|edges| !edges.is_empty())
    }));
    assert!(
        results
            .iter()
            .any(|item| item["path"] == "src/adapter.rs" && item["source"]["line"] == 1)
    );
    assert!(results.iter().any(|item| item["document_id"] == "dec-1"));
    let limited = f.call(
        "graph_search",
        json!({"query":"동기식", "budget":32, "limit":1}),
    );
    let body = limited[0]["body"].as_str().unwrap();
    assert!(super::token_estimate(body) <= 32);
    assert_eq!(limited[0]["end_line"], limited[0]["source"]["end_line"]);
}

#[test]
fn imports_graphify_once_and_keeps_deduplicated_native_evidence() {
    let mut f = Fixture::new();
    f.file("a.rs", "fn parent() { child(); }\nfn child() {}\n");
    f.file("graphify-out/graph.json", r#"{
        "directed": true, "multigraph": true, "graph": {"hyperedges":[]},
        "nodes": [
          {"id":"p","label":"parent()","file_type":"code","source_file":"a.rs","source_location":"L1"},
          {"id":"c","label":"child","file_type":"code","source_file":"a.rs","source_location":"L2"},
          {"id":21,"name":"concept", "node_type":"concept", "path":"../outside.md"}
        ],
        "links": [
          {"source":"p","target":"c","relation":"calls","confidence":"EXTRACTED","source_file":"a.rs","source_location":"L1"},
          {"source":{"id":21},"target":"p","relation":"relates","confidence":"INFERRED","confidence_score":0.7,"source_file":"a.rs","source_location":"L1",
           "also_seen":[{"confidence":"AMBIGUOUS","source_file":"a.rs","source_location":"L2"}]}
        ]
    }"#);
    let status = f.index(json!([]));
    assert_eq!(status["files"], 1);
    let parent = f.symbol("parent", "a.rs");
    let child = f.symbol("child", "a.rs");
    let imported = f.call(
        "import_graphify",
        json!({"path": "graphify-out/graph.json"}),
    );
    assert_eq!(imported["graphify_imports"], 1);
    assert_eq!(imported["imported_nodes"], 3);
    let again = f.call(
        "import_graphify",
        json!({"path": "graphify-out/graph.json"}),
    );
    assert_eq!(again["nodes"], imported["nodes"]);
    assert_eq!(again["edges"], imported["edges"]);
    let graph = f.call("get_graph", json!({"node_id":parent}));
    let matching: Vec<_> = graph["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|edge| {
            edge["source"] == parent && edge["target"] == child && edge["kind"] == "calls"
        })
        .collect();
    assert_eq!(matching.len(), 1);
    assert_eq!(matching[0]["evidence"].as_array().unwrap().len(), 2);
    assert!(graph["edges"].as_array().unwrap().iter().any(|edge| {
        edge["kind"] == "related_to"
            && edge["evidence"][0]["inferred"] == true
            && edge["evidence"][0]["original"]["also_seen"][0]["confidence"] == "AMBIGUOUS"
    }));
    assert!(
        graph["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["label"] == "concept" && node["path"].is_null())
    );
    let external = f.data.path().join("graph.json");
    fs::write(&external, "[]").unwrap();
    assert!(
        f.engine
            .call(
                "import_graphify",
                json!({"project_id":"test","path":external})
            )
            .is_err()
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&external, f.project.path().join("outside.json")).unwrap();
        assert!(
            f.engine
                .call(
                    "import_graphify",
                    json!({"project_id":"test","path":"outside.json"})
                )
                .is_err()
        );
    }
}

#[test]
fn malformed_import_rollback_and_index_reset_keep_cache_consistent() {
    let mut f = Fixture::new();
    f.file("a.rs", "fn a() { b(); }\nfn b() { a(); }");
    f.index(json!([]));
    let architecture = f.call("get_architecture", json!({}));
    assert_eq!(architecture["cyclic"], true);
    assert_eq!(architecture["cycles"][0].as_array().unwrap().len(), 2);
    let invalid = json!({"project_id": "test", "path": f.project.path(), "documents": [
        {"id":"duplicated","title":"제목"}, {"id":"duplicated","title":"중복"},
    ]});
    f.file("a.rs", "fn rollback_token() {}");
    assert!(f.engine.call("index_project", invalid).is_err());
    assert_eq!(
        f.call("search_code", json!({"query":"rollback_token"})),
        json!([])
    );
    f.engine.call("reset", json!({})).unwrap();
    assert_eq!(f.call("get_index_status", json!({})), Value::Null);
    assert_eq!(f.call("get_architecture", json!({}))["edges"], 0);
}

#[test]
fn chunk_splitting_keeps_valid_utf8_and_line_locations() {
    let mut f = Fixture::new();
    let text = format!("# 섹션\n{}\n마지막줄", "한국어청크".repeat(800));
    f.index(json!([{"id":"long","title":"긴 문서","body":text}]));
    let page = f.call("list_chunks", json!({"scope":"document","limit":2}));
    let following = f.call(
        "list_chunks",
        json!({"scope":"document","limit":2,"offset":2}),
    );
    assert_eq!(page.as_array().unwrap().len(), 2);
    assert!(!following.as_array().unwrap().is_empty());
    for chunk in page
        .as_array()
        .unwrap()
        .iter()
        .chain(following.as_array().unwrap())
    {
        assert_eq!(chunk["section"], "섹션");
        assert!(chunk["body"].as_str().unwrap().chars().count() <= 1536);
    }
    assert_ne!(page[0]["id"], following[0]["id"]);
}

#[test]
fn scanner_paths_reject_parent_and_windows_alternate_streams() {
    use crate::scan::normalized_relative;
    assert_eq!(
        normalized_relative(Path::new("dir/공백 이름.rs")).as_deref(),
        Some("dir/공백 이름.rs")
    );
    assert!(normalized_relative(Path::new("dir/../outside.rs")).is_none());
    assert!(normalized_relative(Path::new("file.rs:content")).is_none());
}

#[test]
fn indexes_local_pdf_docx_and_xlsx_with_source_locations() {
    let mut f = Fixture::new();
    fs::write(
        f.project.path().join("paper.pdf"),
        pdf_fixture(&["Papercut test first page", "Moonstone test second page"]),
    )
    .unwrap();
    fs::write(
        f.project.path().join("word.docx"),
        archive_fixture(&[("word/document.xml", r#"
          <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body>
              <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>테스트 제목</w:t></w:r></w:p>
              <w:p><w:r><w:t>Wordle &amp; 한국어문서</w:t></w:r></w:p>
            </w:body>
          </w:document>
        "#)]),
    ).unwrap();
    fs::write(
        f.project.path().join("workbook.xlsx"),
        archive_fixture(&[
          ("xl/workbook.xml", r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="자료 시트" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
          ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
          ("xl/sharedStrings.xml", r#"<sst><si><t>Sharedcell</t></si></sst>"#),
          ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="8"><c r="A8" t="s"><v>0</v></c><c r="B8" t="inlineStr"><is><t>한글셀본문</t></is></c><c r="C8"><f>UNSAFEFORMULA()</f><v>83</v></c></row></sheetData></worksheet>"#),
        ]),
    ).unwrap();
    let indexed = f.index(json!([]));
    assert_eq!(indexed["files"], 3);
    assert_eq!(indexed["extraction_errors"], 0);
    let pdf = f.call("search_index", json!({"query":"Moonstone"}));
    assert_eq!(pdf[0]["location"]["page"], 2);
    assert_eq!(pdf[0]["source"]["path"], "paper.pdf");
    assert_eq!(pdf[0]["source"]["location"]["page"], 2);
    let docx = f.call("search_index", json!({"query":"wordle"}));
    assert_eq!(docx[0]["location"]["paragraph"], 2);
    assert_eq!(docx[0]["section"], "테스트 제목");
    assert_eq!(docx[0]["body"], "Wordle & 한국어문서");
    let xlsx = f.call("search_index", json!({"query":"sharedcell"}));
    assert_eq!(xlsx[0]["location"]["sheet"], "자료 시트");
    assert_eq!(xlsx[0]["location"]["row"], 8);
    assert!(xlsx[0]["body"].as_str().unwrap().contains("B8: 한글셀본문"));
    assert!(xlsx[0]["body"].as_str().unwrap().contains("C8: 83"));
    assert_eq!(
        f.call("search_index", json!({"query":"UNSAFEFORMULA"})),
        json!([])
    );
    assert_eq!(f.index(json!([]))["changed_files"], 0);
}

#[test]
fn document_failures_do_not_block_other_sources_or_read_external_paths() {
    let mut f = Fixture::new();
    f.file("unreadable.pdf", "%PDF-1.4\n몰래숨김문자열");
    f.file("good.rs", "fn surviving_index() {}");
    let large = f.project.path().join("sparse.docx");
    fs::File::create(&large)
        .unwrap()
        .set_len(crate::office::MAX_DOCUMENT_BYTES + 1)
        .unwrap();
    fs::write(
        f.project.path().join("bad.docx"),
        archive_fixture(&[
            ("../outside.txt", "outside_marker"),
            ("word/document.xml", "<w:document/>"),
        ]),
    )
    .unwrap();
    fs::write(
        f.project.path().join("bomb.docx"),
        archive_fixture(&[("word/document.xml", &"repeat".repeat(2_200_000))]),
    )
    .unwrap();
    fs::write(
        f.project.path().join("external.xlsx"),
        archive_fixture(&[
          ("xl/workbook.xml", r#"<workbook xmlns:r="relationships"><sheets><sheet name="외부" r:id="1"/></sheets></workbook>"#),
          ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="1" Type="x/worksheet" Target="../escape.xml"/></Relationships>"#),
        ]),
    ).unwrap();
    let indexed = f.index(json!([]));
    assert_eq!(indexed["extraction_errors"], 4);
    assert_eq!(indexed["skipped_files"], 1);
    assert_eq!(
        f.call("search_code", json!({"query":"surviving"}))[0]["path"],
        "good.rs"
    );
    assert_eq!(
        f.call("search_index", json!({"query":"outside_marker"})),
        json!([])
    );
    assert_eq!(f.index(json!([]))["changed_files"], 0);
}

fn archive_fixture(entries: &[(&str, &str)]) -> Vec<u8> {
    use std::io::{Cursor, Write};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for &(name, value) in entries {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .unwrap();
        zip.write_all(value.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn pdf_fixture(contents: &[&str]) -> Vec<u8> {
    use lopdf::content::{Content, Operation};
    use lopdf::{Document, Object, Stream, dictionary};

    let mut pdf = Document::with_version("1.5");
    let pages = pdf.new_object_id();
    let font = pdf.add_object(
        dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica"},
    );
    let resources = pdf.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let mut kids = Vec::new();
    for &text in contents {
        let source = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 12.into()]),
                Operation::new("Tj", vec![Object::string_literal(text)]),
                Operation::new("ET", vec![]),
            ],
        }
        .encode()
        .unwrap();
        let content = pdf.add_object(Stream::new(dictionary! {}, source));
        let page = pdf.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Resources" => resources, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), 480.into(), 640.into()],
        });
        kids.push(Object::Reference(page));
    }
    pdf.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Count" => contents.len() as i64, "Kids" => kids,
        }),
    );
    let catalog = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    pdf.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

#[test]
fn java_packages_overloads_imports_and_impact_use_ast_types() {
    let mut f = Fixture::new();
    f.file("src/데이터/Repo.java", "package demo.data;\npublic class Repo {\n  public int read() { return 1; }\n  public int read(int offset) { return offset; }\n}");
    f.file(
        "src/Contract.java",
        "package demo; public interface Contract { int run(); }",
    );
    f.file(
        "src/Other.java",
        "package example; public class Other { public int read() { return 2; } }",
    );
    f.file(
        "src/Service.java",
        r#"package demo;
    import demo.data.Repo;
    public class Service implements Contract {
        private final Repo repository;
        Service(Repo repository) { this.repository = repository; }
        public int run() { return repository.read(7); }
        public int wrapper() { return run(); }
    }"#,
    );
    let status = f.index(json!([]));
    assert_eq!(status["syntax_errors"], 0);
    let repo = f.call("search_symbols", json!({"query":"read"}));
    let correct = repo
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["path"] == "src/데이터/Repo.java" && node["arity"] == 1)
        .unwrap();
    let read = correct["id"].as_str().unwrap();
    assert_eq!(correct["qualified_name"], "demo::data::Repo::read");
    let run = f.symbol("run", "src/Service.java");
    let wrapper = f.symbol("wrapper", "src/Service.java");
    let chain = f.call(
        "find_path",
        json!({"source":wrapper,"target":read,"directed":true}),
    );
    assert_eq!(chain["path"], json!([wrapper, run, read]));
    let callers = f.call("analyze_impact", json!({"node_id":read}));
    assert!(
        callers["impacted"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["id"] == wrapper)
    );
    let dependencies = f.call(
        "get_dependencies",
        json!({"node_id":"file:src/Service.java"}),
    );
    assert!(
        dependencies["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["kind"] == "imports" && edge["target"] == "file:src/데이터/Repo.java")
    );
    let service = f.symbol("Service", "src/Service.java");
    let service = f.call("get_dependencies", json!({"node_id":service}));
    assert!(
        service["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["kind"] == "implements")
    );
}

#[test]
fn csharp_namespace_using_alias_properties_and_typed_method_calls() {
    let mut f = Fixture::new();
    f.file(
        "Store.cs",
        "namespace Local.Data; public class Store { public int Read(int count) => count; }",
    );
    f.file(
        "Other.cs",
        "namespace Other; public class Store { public int Read(int count) => 0; }",
    );
    f.file(
        "Worker.cs",
        r#"using Backend = Local.Data.Store;
    namespace Local.App {
        public interface IWorker { int Run(); }
        public record Worker(Backend Service) : IWorker {
            public Backend Configured { get; } = new Backend();
            public int Run() { Backend local = Configured; return local.Read(3); }
            public int Reenter() => Run();
        }
    }"#,
    );
    let status = f.index(json!([]));
    assert_eq!(status["syntax_errors"], 0);
    let read = f.symbol("Read", "Store.cs");
    let local = f.call("get_graph_node", json!({"node_id":read}));
    assert_eq!(local["qualified_name"], "Local::Data::Store::Read");
    let other = f.symbol("Read", "Other.cs");
    let methods = f.call("search_symbols", json!({"query":"Run"}));
    let run = methods
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["qualified_name"] == "Local::App::Worker::Run")
        .unwrap()["id"]
        .as_str()
        .unwrap();

    let reenter = f.symbol("Reenter", "Worker.cs");
    let path = f.call(
        "find_path",
        json!({"source":reenter,"target":read,"directed":true}),
    );
    assert_eq!(path["path"], json!([reenter, run, read]));
    assert_eq!(
        f.call(
            "find_path",
            json!({"source":run,"target":other,"directed":true})
        )["found"],
        false
    );
    let config = f.symbol("Configured", "Worker.cs");
    assert_eq!(
        f.call("get_graph_node", json!({"node_id":config}))["kind"],
        "property"
    );
    let record = f.symbol("Worker", "Worker.cs");
    let dependencies = f.call("get_dependencies", json!({"node_id":record}));
    assert!(
        dependencies["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["kind"] == "implements")
    );
}

#[test]
fn c_and_cpp_resolve_headers_native_functions_and_namespaces() {
    let mut f = Fixture::new();
    f.file("include/한글 폴더/api.h", "int write_data(int value);");
    f.file(
        "lib.c",
        "#include \"include\\한글 폴더\\api.h\"\nint write_data(int value) { return value + 1; }",
    );
    f.file(
        "client.c",
        "#include \"include/한글 폴더/api.h\"\nint save() { return write_data(21); }",
    );
    f.file(
        "service.cpp",
        r#"namespace product {
        struct Worker { int Read(int value) { return value; } };
        int load(Worker worker) { return worker.Read(5); }
    }"#,
    );
    assert_eq!(f.index(json!([]))["syntax_errors"], 0);
    let header = "file:include/한글 폴더/api.h";
    let context = f.call(
        "get_file_context",
        json!({"path":r"include\한글 폴더\api.h"}),
    );
    assert_eq!(context["path"], "include/한글 폴더/api.h");

    let dependencies = f.call("get_dependencies", json!({"node_id":"file:lib.c"}));
    assert!(
        dependencies["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["kind"] == "imports" && edge["target"] == header)
    );
    let write = f.symbol("write_data", "lib.c");
    let save = f.symbol("save", "client.c");
    assert_eq!(
        f.call(
            "find_path",
            json!({"source":save,"target":write,"directed":true})
        )["path"],
        json!([save, write])
    );
    let load = f.symbol("load", "service.cpp");
    let read = f.symbol("Read", "service.cpp");
    assert_eq!(
        f.call(
            "find_path",
            json!({"source":load,"target":read,"directed":true})
        )["path"],
        json!([load, read])
    );
}

#[test]
fn sql_tables_columns_and_data_flow_feed_reverse_impact() {
    let mut f = Fixture::new();
    f.file("tables.sql", "CREATE TABLE app.books (book_id BIGINT PRIMARY KEY, title TEXT); CREATE TABLE app.events (id BIGINT);");
    f.file("work.sql", "CREATE VIEW app.recent_books AS SELECT * FROM app.books;\nINSERT INTO app.events (id) SELECT book_id FROM app.books;\nUPDATE app.books SET title = 'next';\nDELETE FROM app.events WHERE id = 1;");
    let status = f.index(json!([]));
    assert_eq!(status["syntax_errors"], 0);
    let books = f.symbol("books", "tables.sql");
    let events = f.symbol("events", "tables.sql");
    let view = f.symbol("recent_books", "work.sql");
    assert_eq!(
        f.call("get_graph_node", json!({"node_id":books}))["qualified_name"],
        "app::books"
    );
    let column = f.symbol("book_id", "tables.sql");
    assert_eq!(
        f.call("get_graph_node", json!({"node_id":column}))["kind"],
        "column"
    );
    let reads = f.call("get_dependencies", json!({"node_id":view}));
    assert!(
        reads["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["kind"] == "reads" && edge["target"] == books)
    );
    let impact = f.call("analyze_impact", json!({"node_id":events}));

    assert!(
        impact["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["kind"] == "writes" && edge["target"] == events)
    );
    assert!(
        impact["impacted"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["label"] == "DELETE")
    );
}

#[test]
fn reparses_preexisting_text_index_when_native_grammar_is_added() {
    let mut f = Fixture::new();
    f.file(
        "Add.java",
        "class Add { int plus(int left, int right) { return left + right; } }",
    );
    f.index(json!([]));
    f.engine
        .conn
        .execute(
            "UPDATE sources SET content_hash = substr(content_hash, 9),
         payload = json_set(payload, '$.nodes', json('[]')) WHERE source_key = 'Add.java'",
            [],
        )
        .unwrap();
    f.engine = Engine::open(f.data.path()).unwrap();
    assert_eq!(f.index(json!([]))["changed_files"], 1);
    assert!(!f.symbol("plus", "Add.java").is_empty());
    assert_eq!(f.index(json!([]))["changed_files"], 0);
}
