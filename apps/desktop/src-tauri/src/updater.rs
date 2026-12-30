use serde_json::{Value, json};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tauri_plugin_updater::{Update, UpdaterExt};

const DOWNLOAD_ROOT: &str = "https://github.com/patrickmonster/knowledge-local/releases/download/";
const ASSET: &str = if cfg!(windows) {
    "Knowledge-Setup-x64.exe"
} else {
    "Knowledge-Local-arm64.app.tar.gz"
};

// 개발 바이너리의 부모 디렉터리를 앱 번들로 교체하지 않는다.
pub fn installed() -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    let Ok(path) = std::env::current_exe() else {
        return false;
    };
    if cfg!(target_os = "macos") {
        path.ends_with("Contents/MacOS/knowledge-local")
            && !path.starts_with("/Volumes")
            && !path
                .components()
                .any(|p| p.as_os_str() == "AppTranslocation")
    } else {
        cfg!(windows) && path.with_file_name("uninstall.exe").is_file()
    }
}

fn trusted_asset(url: &str, version: &str) -> bool {
    url.strip_prefix(&format!("{DOWNLOAD_ROOT}v{version}-pr."))
        .and_then(|tail| tail.split_once('/'))
        .is_some_and(|(number, name)| {
            !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) && name == ASSET
        })
}

async fn latest(app: &tauri::AppHandle) -> Result<Option<Update>, String> {
    if !installed() {
        return Err("not_installed".into());
    }
    let updater = app
        .updater_builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let update = updater.check().await.map_err(|e| e.to_string())?;
    if let Some(item) = &update
        && !trusted_asset(item.download_url.as_str(), &item.version)
    {
        return Err("unexpected_asset".into());
    }
    Ok(update)
}

pub async fn check(app: &tauri::AppHandle) -> Result<Value, String> {
    Ok(json!(latest(app).await?.map(|update| update.version)))
}

static INSTALLING: AtomicBool = AtomicBool::new(false);

pub async fn install(app: &tauri::AppHandle, version: &str) -> Result<Value, String> {
    if INSTALLING.swap(true, Ordering::AcqRel) {
        return Err("busy".into());
    }
    let result = install_confirmed(app, version).await;
    INSTALLING.store(false, Ordering::Release);
    result
}

async fn install_confirmed(app: &tauri::AppHandle, version: &str) -> Result<Value, String> {
    // URL과 서명은 클라이언트에서 받지 않는다. 확인한 버전이 바뀌면 다시 동의를 받는다.
    let mut update = latest(app)
        .await?
        .filter(|item| item.version == version)
        .ok_or("release_changed")?;
    update.timeout = Some(Duration::from_secs(180));
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    // Windows는 설치 프로그램으로 제어권을 전달하면서 앱을 종료한다.
    app.restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_announced_release_and_platform() {
        let url = format!("{DOWNLOAD_ROOT}v0.2.15-pr.4/{ASSET}");
        assert!(trusted_asset(&url, "0.2.15"));
        assert!(!trusted_asset(&url, "0.2.16"));
        for bad in [
            url.replace("https:", "http:"),
            url.replace("github.com", "github.com.example.org"),
            url.replace("patrickmonster", "other"),
            url.replace("pr.4", "pr."),
            url.replace("pr.4", "pr.4/subdir"),
            url.replace(ASSET, "other.exe"),
        ] {
            assert!(!trusted_asset(&bad, "0.2.15"));
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "npm run package로 만든 플랫폼별 업데이트 파일과 Tauri CLI 필요"]
fn verify_update_bundle() {
    use std::{fs, path::Path, process::Command};
    use tauri::test::{mock_builder, mock_context, noop_assets};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let sign = |args: &[&str]| {
        let result = Command::new("node")
            .arg(root.join("node_modules/@tauri-apps/cli/tauri.js"))
            .arg("signer")
            .args(args)
            .current_dir(dir)
            .env_remove("TAURI_SIGNING_PRIVATE_KEY")
            .env("TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    fs::copy(
        root.join("target/distribution").join(ASSET),
        dir.join(ASSET),
    )
    .unwrap();
    sign(&["generate", "--ci", "-w", "test.key"]);
    sign(&["sign", "-f", "test.key", "--app-version", "0.2.11", ASSET]);

    let mut context = mock_context(noop_assets());
    let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let mut plugin = config["plugins"]["updater"].clone();
    plugin["pubkey"] = json!(fs::read_to_string(dir.join("test.key.pub")).unwrap().trim());
    context
        .config_mut()
        .plugins
        .0
        .insert("updater".into(), plugin);
    let app = mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .unwrap();
    let executable = dir.join("Test.app/Contents/MacOS/knowledge-local");
    fs::create_dir_all(executable.parent().unwrap()).unwrap();
    fs::write(&executable, b"old").unwrap();
    let updater = app
        .updater_builder()
        .executable_path(&executable)
        .build()
        .unwrap();
    let platform = if cfg!(windows) {
        "windows-x86_64"
    } else {
        "darwin-aarch64"
    };
    let mut manifest = json!({
        "version": "0.2.11",
        "platforms": { (platform): {
            "url": format!("{DOWNLOAD_ROOT}v0.2.11-pr.1/{ASSET}"),
            "signature": fs::read_to_string(dir.join(format!("{ASSET}.sig"))).unwrap().trim()
        }}
    });
    let update = updater.restore_update(manifest.clone()).unwrap().unwrap();
    let mut bytes = fs::read(dir.join(ASSET)).unwrap();
    update.verify(&bytes).unwrap();
    manifest["version"] = json!("0.2.12");
    assert!(
        updater
            .restore_update(manifest.clone())
            .unwrap()
            .unwrap()
            .verify(&bytes)
            .is_err()
    );
    manifest["version"] = json!("0.0.1");
    assert!(updater.restore_update(manifest).unwrap().is_none());
    bytes[0] ^= 1;
    assert!(update.verify(&bytes).is_err());
    #[cfg(target_os = "macos")]
    {
        bytes[0] ^= 1;
        update.install(bytes).unwrap();
        assert!(fs::metadata(&executable).unwrap().len() > 3);
        assert!(executable.with_file_name("knowledge-mcp").is_file());
        assert!(
            Command::new("codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(dir.join("Test.app"))
                .status()
                .unwrap()
                .success()
        );
    }
}
