#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod ai;
mod updater;
use knowledge_host::Host;
use serde_json::{Value, json};
use tauri::{
    Manager,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};
#[cfg(target_os = "macos")]
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;

fn show(app: &tauri::AppHandle) {
    // Windows에서는 트레이 이벤트 처리 중 동기적으로 WebView2를 만들면 멈출 수 있다.
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        static OPEN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = OPEN.lock().unwrap_or_else(|err| err.into_inner());
        let window = if let Some(window) = app.get_webview_window("main") {
            window
        } else {
            let Some(config) = app.config().app.windows.iter().find(|w| w.label == "main") else {
                return;
            };
            match tauri::WebviewWindowBuilder::from_config(&app, config)
                .and_then(|builder| builder.build())
            {
                Ok(window) => window,
                Err(err) => {
                    eprintln!("기본 창을 열 수 없습니다: {err}");
                    return;
                }
            }
        };
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    });
}

#[tauri::command]
async fn ai_ask(
    host: tauri::State<'_, Host>,
    args: Value,
    on_delta: tauri::ipc::Channel<Value>,
) -> Result<Value, String> {
    ai::ask(&args, Some(&host), &|event| {
        let _ = on_delta.send(event);
    })
    .await
}

#[tauri::command]
async fn dispatch(
    app: tauri::AppHandle,
    host: tauri::State<'_, Host>,
    op: String,
    args: Value,
) -> Result<Value, String> {
    match op.as_str() {
        "ai_login" => ai::login(&args).await,
        "ai_cancel_login" => Ok(ai::cancel_login(&args)),
        "ai_status" => Ok(ai::status().await),
        "ai_limits" => ai::limits(&args).await,
        "ai_models" => ai::models(&args).await,
        "ai_attach_file" => {
            let Some(files) = app.dialog().file().blocking_pick_files() else {
                return Ok(Value::Null);
            };
            let paths = files
                .into_iter()
                .map(|file| file.into_path())
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            let selected = tokio::task::spawn_blocking(move || {
                let mut results = Vec::new();
                for path in paths {
                    match knowledge_host::chat::attachments(&path) {
                        Ok(files) => results.extend(files),
                        Err(err) => results.push(json!({"error":format!("{err:#}")})),
                    }
                }
                results
            })
            .await
            .map_err(|_| "aiFailed")?;
            Ok(Value::Array(selected))
        }
        "ai_paste_file" => tokio::task::spawn_blocking(move || {
            let name = args["name"].as_str().ok_or("aiInvalid")?;
            let data = args["data_base64"].as_str().ok_or("aiInvalid")?;
            knowledge_host::chat::pasted_attachments(name, data)
                .map(Value::Array)
                .map_err(|e| format!("{e:#}"))
        })
        .await
        .map_err(|_| "aiFailed")?,
        "ai_cancel" => Ok(ai::cancel(&args)),
        "ai_confirm" => Ok(ai::confirm(&args)),
        "ai_terminal_access" => Ok(ai::terminal_access(&args)),
        "delete_ai_chat" | "delete_project" | "restore_backup" => {
            let result = host
                .dispatch(&op, args.clone())
                .await
                .map_err(|e| e.to_string())?;
            ai::clear_terminal_access(&op, &args);
            Ok(result)
        }
        "app_version" => Ok(json!({
            "version": app.package_info().version.to_string(),
            "installed": updater::installed(),
        })),
        "check_update" => updater::check(&app).await,
        "install_update" => {
            updater::install(&app, args["version"].as_str().ok_or("version")?).await
        }
        "index_project" => host
            .dispatch("resume_index", args)
            .await
            .map_err(|e| e.to_string()),
        "choose_project" => {
            let Some(selected) = app.dialog().file().blocking_pick_folder() else {
                return Ok(Value::Null);
            };
            let path = selected.into_path().map_err(|e| e.to_string())?;
            host.register(path).await.map_err(|e| e.to_string())
        }
        "export_project" => {
            let markdown = args["markdown"] == true;
            let (name, ext) = if markdown {
                ("knowledge.zip", "zip")
            } else {
                ("knowledge.json", "json")
            };
            let Some(file) = app
                .dialog()
                .file()
                .set_file_name(name)
                .add_filter(ext, &[ext])
                .blocking_save_file()
            else {
                return Ok(Value::Null);
            };
            let path = file.into_path().map_err(|e| e.to_string())?;
            let data = host
                .dispatch(&op, json!({"project_id":args["project_id"]}))
                .await
                .map_err(|e| e.to_string())?;
            let contents = knowledge_host::archive::export_bytes(&data, markdown)
                .map_err(|e| e.to_string())?;
            if path.is_symlink() {
                return Err("링크에 내보낼 수 없습니다".into());
            }
            let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or("저장 폴더 누락")?)
                .map_err(|e| e.to_string())?;
            std::io::Write::write_all(&mut temp, &contents).map_err(|e| e.to_string())?;
            temp.persist(&path).map_err(|e| e.to_string())?;
            Ok(json!(path))
        }
        "import_graphify" => {
            let Some(file) = app
                .dialog()
                .file()
                .add_filter("Graphify", &["json"])
                .blocking_pick_file()
            else {
                return Ok(Value::Null);
            };
            let path = file.into_path().map_err(|e| e.to_string())?;
            if path.is_symlink() {
                return Err("링크를 선택할 수 없습니다".into());
            }
            let mut args = args;
            args["path"] = json!(path.canonicalize().map_err(|err| err.to_string())?);
            host.dispatch(&op, args).await.map_err(|e| e.to_string())
        }
        "import_project" => {
            let Some(file) = app
                .dialog()
                .file()
                .add_filter("Knowledge", &["json", "zip"])
                .blocking_pick_file()
            else {
                return Ok(Value::Null);
            };
            let path = file.into_path().map_err(|e| e.to_string())?;
            let data = knowledge_host::archive::read_import(&path).map_err(|e| e.to_string())?;
            let mut input =
                json!({"project_id":args["project_id"],"data":data,"merge":true,"preview":true});
            let preview = host
                .dispatch(&op, input.clone())
                .await
                .map_err(|e| e.to_string())?;
            let counts = (
                &preview["document_count"],
                &preview["entry_count"],
                &preview["link_count"],
                &preview["skipped"],
            );
            let message = if args["language"] == "en" {
                format!(
                    "Import {} documents, {} entries and {} links? {} duplicates will be skipped.",
                    counts.0, counts.1, counts.2, counts.3
                )
            } else {
                format!(
                    "문서 {}개, 항목 {}개, 링크 {}개를 가져올까요? 중복 {}개는 건너뜁니다.",
                    counts.0, counts.1, counts.2, counts.3
                )
            };
            if !app
                .dialog()
                .message(message)
                .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel)
                .blocking_show()
            {
                return Ok(Value::Null);
            }
            input["preview"] = json!(false);
            input["expected"] = preview;
            host.dispatch(&op, input).await.map_err(|e| e.to_string())
        }
        "get_autostart" | "set_autostart" => {
            let requested = if op == "set_autostart" {
                Some(args["enabled"].as_bool().ok_or("자동 실행 설정 누락")?)
            } else {
                None
            };
            autostart(&app, requested).map(Value::Bool)
        }
        _ => host.dispatch(&op, args).await.map_err(|e| e.to_string()),
    }
}

#[cfg(target_os = "macos")]
fn autostart(app: &tauri::AppHandle, requested: Option<bool>) -> Result<bool, String> {
    let start = app.autolaunch();
    if let Some(enabled) = requested {
        if enabled {
            start.enable()
        } else {
            start.disable()
        }
        .map_err(|e| e.to_string())?;
    }
    start.is_enabled().map_err(|e| e.to_string())
}

#[cfg(windows)]
fn autostart(app: &tauri::AppHandle, requested: Option<bool>) -> Result<bool, String> {
    // 상승 권한으로 실행한 경우에도 로그인 설정은 현재 계정에만 적용한다.
    let name = &app.package_info().name;
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let command = format!(
        r#""{}" --background"#,
        exe.to_str().ok_or("실행 경로 인코딩 오류")?
    );
    let key = windows_registry::CURRENT_USER
        .create(r"Software\Microsoft\Windows\CurrentVersion\Run")
        .map_err(|err| err.to_string())?;
    let read = || match key.get_string(name) {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.code().0 as u32 == 0x80070002 => Ok(None),
        Err(err) => Err(err.to_string()),
    };
    match requested {
        Some(true) => key
            .set_string(name, &command)
            .map_err(|err| err.to_string())?,
        Some(false) if read()?.is_some() => {
            key.remove_value(name).map_err(|err| err.to_string())?
        }
        _ => {}
    }
    Ok(read()?.as_deref() == Some(command.as_str()))
}

fn main() -> tauri::Result<()> {
    let mut context = tauri::generate_context!();
    if std::env::args_os().any(|arg| arg == "--background")
        && let Some(main) = context
            .config_mut()
            .app
            .windows
            .iter_mut()
            .find(|w| w.label == "main")
    {
        main.create = false;
    }
    let builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().any(|s| s == "--background") {
                show(app);
            }
        }));
    #[cfg(target_os = "macos")]
    let builder = builder.plugin(
        tauri_plugin_autostart::Builder::new()
            .arg("--background")
            .build(),
    );
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let bridge = std::env::current_exe()?
                .with_file_name(format!("knowledge-mcp{}", std::env::consts::EXE_SUFFIX));
            let resources = app.path().resource_dir()?;
            let host = tauri::async_runtime::block_on(async {
                Host::open(knowledge_host::data_dir()?, resources, bridge)
            })?;
            app.manage(host.clone());
            tauri::async_runtime::spawn(async move {
                if let Err(e) = host.serve().await {
                    eprintln!("로컬 HTTP 연결 실패: {e}");
                }
            });
            let open = MenuItem::with_id(app, "open", "Knowledge Local 열기", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "종료", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            let icon = app.default_window_icon().ok_or("앱 아이콘 누락")?.clone();
            TrayIconBuilder::new()
                .icon(icon)
                .tooltip("Knowledge Local")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![dispatch, ai_ask])
        .build(context)?
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if matches!(_event, tauri::RunEvent::Reopen { .. }) {
                show(_app);
            }
        });
    Ok(())
}
