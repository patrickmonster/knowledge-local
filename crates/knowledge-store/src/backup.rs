use super::{DATABASE_NAME, configure, migrate, open_database, schema, setting, validate_schema};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Component, Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

fn copy_database(source: &Connection, destination: &mut Connection) -> Result<()> {
    let backup = Backup::new(source, destination)?;
    let mut last_progress = Instant::now();
    let mut remaining = -1;
    loop {
        match backup.step(256)? {
            StepResult::Done => return Ok(()),
            StepResult::More => {
                let current = backup.progress().remaining;
                if remaining < 0 || current < remaining {
                    last_progress = Instant::now();
                    remaining = current;
                }
            }
            StepResult::Busy | StepResult::Locked => thread::sleep(Duration::from_millis(50)),
            _ => bail!("지원하지 않는 SQLite 백업 상태입니다"),
        }
        ensure!(
            last_progress.elapsed() < Duration::from_secs(10),
            "SQLite 백업 작업을 완료할 수 없습니다"
        );
    }
}

fn validate(connection: &Connection) -> Result<()> {
    let (application, version) = schema(connection)?;
    validate_schema(connection, application, version, false)?;
    let mut foreign_keys = connection.prepare("PRAGMA foreign_key_check")?;
    ensure!(
        !foreign_keys.exists([])?,
        "백업의 참조 무결성이 손상되었습니다"
    );
    Ok(())
}

fn reparse_point(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.is_symlink()
    }
}

fn backup_directory(path: &Path, create: bool) -> Result<bool> {
    if create {
        fs::create_dir_all(path).context("백업 폴더를 만들 수 없습니다")?;
    }
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !create => return Ok(false),
        Err(error) => return Err(error).context("백업 폴더를 읽을 수 없습니다"),
    };
    ensure!(
        metadata.is_dir() && !reparse_point(&metadata),
        "링크 또는 재분석 지점인 백업 폴더는 열 수 없습니다"
    );
    Ok(true)
}

pub(super) fn create_backup(
    source: &Connection,
    backup_dir: &Path,
    reason: &str,
) -> Result<PathBuf> {
    backup_directory(backup_dir, true)?;
    let timestamp: String =
        source.query_row("SELECT strftime('%Y%m%dT%H%M%fZ', 'now')", [], |row| {
            row.get(0)
        })?;
    let name = format!("knowledge-{reason}-{timestamp}-{}.sqlite3", Uuid::new_v4());
    let path = backup_dir.join(name);
    let temp = NamedTempFile::new_in(backup_dir)?;
    {
        let mut destination = open_database(temp.path(), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        configure(&destination)?;
        copy_database(source, &mut destination)
            .context("SQLite 데이터베이스 백업에 실패했습니다")?;
        destination.pragma_update(None, "journal_mode", "DELETE")?;
        validate(&destination)?;
    }
    temp.as_file().sync_all()?;
    // SQLite와 임시 파일 핸들을 닫은 뒤 Windows에서도 이름을 변경한다.
    temp.into_temp_path()
        .persist_noclobber(&path)
        .context("백업 파일을 저장할 수 없습니다")?;
    #[cfg(unix)]
    fs::File::open(backup_dir)?.sync_all()?;
    Ok(path)
}

fn retention(connection: &Connection, backup_dir: &Path, newest: &Path) -> Result<()> {
    let settings = setting(connection, "global")?;
    let Some(count) = settings.get("backup_retention").and_then(Value::as_u64) else {
        return Ok(());
    };
    let backups = backup_files(backup_dir)?;
    let count = usize::try_from(count.max(1)).unwrap_or(usize::MAX);
    let voluntary = backups.iter().filter(|file| {
        file.name.starts_with("knowledge-manual-") || file.name.starts_with("knowledge-automatic-")
    });
    for backup in voluntary.filter(|file| file.path != newest).skip(count - 1) {
        fs::remove_file(&backup.path).context("오래된 백업을 정리할 수 없습니다")?;
    }
    Ok(())
}

pub(super) fn backup(connection: &Connection, dir: &Path) -> Result<Value> {
    let backup_dir = dir.join("backups");
    let path = create_backup(connection, &backup_dir, "manual")?;
    retention(connection, &backup_dir, &path)?;
    Ok(json!({"path": path.to_string_lossy()}))
}

pub(super) fn automatic(connection: &Connection, dir: &Path) -> Result<Value> {
    let settings = setting(connection, "global")?;
    let hours = settings
        .get("backup_interval_hours")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if hours == 0 {
        return Ok(Value::Null);
    }
    let backup_dir = dir.join("backups");
    let interval = Duration::from_secs(hours.saturating_mul(3600));
    let latest = backup_files(&backup_dir)?.into_iter().find(|file| {
        file.name.starts_with("knowledge-manual-") || file.name.starts_with("knowledge-automatic-")
    });
    if latest.is_some_and(|file| file.modified.elapsed().unwrap_or_default() < interval) {
        return Ok(Value::Null);
    }
    let path = create_backup(connection, &backup_dir, "automatic")?;
    retention(connection, &backup_dir, &path)?;
    Ok(json!({"path": path.to_string_lossy()}))
}

struct BackupFile {
    name: String,
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

fn valid_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(part)) if part == std::ffi::OsStr::new(name))
        && components.next().is_none()
        && name.starts_with("knowledge-")
        && name.ends_with(".sqlite3")
        && name
            .bytes()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, b'.' | b'-'))
}

fn backup_files(dir: &Path) -> Result<Vec<BackupFile>> {
    if !backup_directory(dir, false)? {
        return Ok(Vec::new());
    }
    let directory = fs::read_dir(dir).context("백업 폴더를 읽을 수 없습니다")?;
    let mut files = Vec::new();
    for item in directory {
        let item = item?;
        let Some(name) = item
            .file_name()
            .into_string()
            .ok()
            .filter(|name| valid_name(name))
        else {
            continue;
        };
        let metadata = fs::symlink_metadata(item.path())?;
        if !metadata.is_file() || reparse_point(&metadata) {
            continue;
        }
        files.push(BackupFile {
            name,
            path: item.path(),
            size: metadata.len(),
            modified: metadata.modified()?,
        });
    }
    files.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| b.name.cmp(&a.name))
    });
    Ok(files)
}

pub(super) fn list(connection: &Connection, dir: &Path) -> Result<Value> {
    let mut statement =
        connection.prepare("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch')")?;
    let mut entries = Vec::new();
    for file in backup_files(&dir.join("backups"))? {
        let seconds = file
            .modified
            .duration_since(UNIX_EPOCH)
            .map(|date| date.as_secs_f64())
            .unwrap_or(0.0);
        let modified: String = statement.query_row([seconds], |row| row.get(0))?;
        entries.push(
            json!({"name": file.name, "path": file.path.to_string_lossy(),
                            "size": file.size, "modified_at": modified}),
        );
    }
    Ok(json!(entries))
}

fn align_page_size(staged: &mut Connection, destination: &Connection) -> Result<()> {
    let page_size = |connection: &Connection| {
        connection.pragma_query_value(None, "page_size", |row| row.get::<_, i64>(0))
    };
    let target_size = page_size(destination)?;
    if page_size(staged)? != target_size {
        staged.pragma_update(None, "journal_mode", "DELETE")?;
        staged.pragma_update(None, "page_size", target_size)?;
        staged.execute_batch("VACUUM")?;
        ensure!(
            page_size(staged)? == target_size,
            "백업의 페이지 크기를 변환하지 못했습니다"
        );
        // VACUUM은 문서 rowid를 변경할 수 있으므로 FTS의 대응 관계를 다시 만든다.
        let tx = staged.transaction()?;
        tx.execute_batch(
            "DELETE FROM document_search;
             INSERT INTO document_search (rowid, title, body, tags)
             SELECT rowid, title, body, tags_text FROM documents WHERE deleted_at IS NULL;",
        )?;
        tx.commit()?;
    }
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct RestoreInput {
    name: String,
}

pub(super) fn restore(
    connection: &mut Connection,
    dir: &Path,
    input: RestoreInput,
) -> Result<Value> {
    ensure!(
        valid_name(&input.name),
        "백업 파일 이름이 올바르지 않습니다"
    );
    let backup_dir = dir.join("backups");
    ensure!(
        backup_directory(&backup_dir, false)?,
        "백업 폴더가 없습니다"
    );
    let path = backup_dir.join(&input.name);
    let metadata = fs::symlink_metadata(&path).context("백업 파일을 찾을 수 없습니다")?;
    ensure!(
        metadata.is_file() && !reparse_point(&metadata),
        "백업 폴더의 일반 파일을 선택하세요"
    );

    // 현재 저장소에 쓰기 전에 별도 파일에서 백업을 복제하고 마이그레이션한다.
    let source = open_database(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    configure(&source)?;
    validate(&source)?;
    let staging = NamedTempFile::new_in(dir)?.into_temp_path();
    let mut staged = open_database(&staging, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    configure(&staged)?;
    copy_database(&source, &mut staged)?;
    migrate(&mut staged)?;
    align_page_size(&mut staged, connection)?;
    validate(&staged)?;
    let safety_backup = create_backup(connection, &backup_dir, "before-restore")?;

    // SQLite는 마지막 백업 단계에서 대상 트랜잭션을 커밋한다.
    connection.flush_prepared_statement_cache();
    copy_database(&staged, connection).context("백업을 복원할 수 없습니다")?;
    Ok(
        json!({"path": dir.join(DATABASE_NAME).to_string_lossy(), "safety_backup": safety_backup.to_string_lossy()}),
    )
}
