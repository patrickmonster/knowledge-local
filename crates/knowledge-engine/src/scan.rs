use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result, ensure};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, Metadata, OpenOptions};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use regex::Regex;

use crate::office::{Format, MAX_DOCUMENT_BYTES};

pub(crate) const MAX_SOURCE_BYTES: u64 = 1_000_000;
pub(crate) const MAX_IMPORT_BYTES: u64 = 32_000_000;
const MAX_FILES: usize = 30_000;
const MAX_TOTAL_BYTES: usize = 512 * 1024 * 1024;

pub(crate) struct Scanner {
    pub root: PathBuf,
    directory: Dir,
}

impl Scanner {
    pub fn open(root: &Path) -> Result<Self> {
        let root = fs::canonicalize(root).context("프로젝트 폴더를 확인할 수 없습니다")?;
        let mut components = root.components();
        let mut volume = PathBuf::new();
        for part in components.by_ref() {
            match part {
                Component::Prefix(_) => volume.push(part),
                Component::RootDir => {
                    volume.push(part);
                    break;
                }
                _ => anyhow::bail!("프로젝트 경로에 볼륨 루트가 없습니다"),
            }
        }
        let mut directory = Dir::open_ambient_dir(&volume, ambient_authority())?;
        for part in components {
            directory = directory.open_dir_nofollow(part.as_os_str())?;
        }
        Ok(Self { root, directory })
    }

    pub fn relative(&self, path: &Path) -> Result<String> {
        let relative = if path.is_absolute() {
            path.strip_prefix(&self.root)
                .context("경로가 승인된 프로젝트 폴더 밖에 있습니다")?
        } else {
            path
        };
        normalized_relative(relative).context("프로젝트 내부의 유효한 경로가 필요합니다")
    }

    pub fn read(&self, relative: &str, limit: u64) -> Result<Option<String>> {
        let path = Path::new(relative);
        ensure!(
            normalized_relative(path).as_deref() == Some(relative)
                && path
                    .components()
                    .all(|part| part.as_os_str().eq_ignore_ascii_case("graph.json")
                        || !blocked(part.as_os_str().to_str().unwrap_or(""))),
            "색인 제외 경로입니다"
        );
        let mut parent = self.directory.try_clone()?;
        let mut parts = path.components().peekable();
        while let Some(part) = parts.next() {
            let name = part.as_os_str();
            if parts.peek().is_some() {
                parent = parent.open_dir_nofollow(name)?;
                continue;
            }

            return read_text(&parent, name, limit).map_err(Into::into);
        }
        Ok(None)
    }

    pub fn scan(
        &self,
        cache_dir: &Path,
        exclude: &[String],
        visit: impl FnMut(&str, &[u8]) -> Result<()>,
    ) -> Result<usize> {
        let mut overrides = GitignoreBuilder::new(&self.root);
        for pattern in exclude {
            let pattern = pattern.trim_start_matches('!');
            if !pattern.trim().is_empty() {
                overrides.add_line(None, pattern)?;
            }
        }
        let mut scan = Walk {
            cache_dir,
            overrides: overrides.build()?,
            layers: Vec::new(),
            skipped: 0,
            files: 0,
            bytes: 0,
            visit,
        };
        scan.directory(&self.directory, &self.root, Path::new(""), 0)?;
        Ok(scan.skipped)
    }
}

struct Walk<'a, F> {
    cache_dir: &'a Path,
    overrides: Gitignore,
    layers: Vec<Gitignore>,
    skipped: usize,
    files: usize,
    bytes: usize,
    visit: F,
}

impl<F: FnMut(&str, &[u8]) -> Result<()>> Walk<'_, F> {
    fn directory(&mut self, dir: &Dir, root: &Path, relative: &Path, depth: usize) -> Result<()> {
        ensure!(depth < 128, "프로젝트 디렉터리 깊이 제한을 초과했습니다");
        let absolute = root.join(relative);
        if absolute.starts_with(self.cache_dir) {
            return Ok(());
        }
        let mut rules = GitignoreBuilder::new(&absolute);
        for name in [".gitignore", ".ignore", ".knowledgeignore"] {
            let name = OsStr::new(name);
            match read_text(dir, name, MAX_SOURCE_BYTES) {
                Ok(Some(text)) => {
                    for line in text.lines() {
                        rules.add_line(None, line)?;
                    }
                }
                Ok(None) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error).context("제외 규칙 파일을 읽을 수 없습니다"),
            }
        }
        self.layers.push(rules.build()?);
        let mut entries = dir.entries()?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_unstable_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name();
            let Some(filename) = name.to_str() else {
                self.skipped += 1;
                continue;
            };
            if filename.eq_ignore_ascii_case("graphify-out") || blocked(filename) {
                continue;
            }
            let kind = entry.file_type()?;
            #[cfg(windows)]
            if is_reparse_point(&entry.metadata()?) {
                self.skipped += 1;
                continue;
            }
            if kind.is_symlink() {
                self.skipped += 1;
                continue;
            }
            let path = absolute.join(&name);
            if path.starts_with(self.cache_dir) || self.ignored(&path, kind.is_dir()) {
                continue;
            }
            let relative_path = relative.join(&name);
            if kind.is_dir() {
                match dir.open_dir_nofollow(&name) {
                    Ok(child) => self.directory(&child, root, &relative_path, depth + 1)?,
                    Err(error) if skipped_io(&error) => self.skipped += 1,
                    Err(error) => {
                        return Err(error).context("프로젝트 폴더를 완전히 탐색하지 못했습니다");
                    }
                }
            } else if kind.is_file() && supported(&path) {
                let document = Format::from_path(&path).is_some();
                let limit = if document {
                    MAX_DOCUMENT_BYTES
                } else {
                    MAX_SOURCE_BYTES
                };
                let Some(relative_name) = normalized_relative(&relative_path) else {
                    self.skipped += 1;
                    continue;
                };
                match read_file(dir, &name, limit) {
                    Ok(Some(bytes))
                        if document
                            || std::str::from_utf8(&bytes).is_ok_and(|text| {
                                !bytes.contains(&0) && !contains_secrets(text)
                            }) =>
                    {
                        self.files += 1;
                        self.bytes += bytes.len();
                        ensure!(
                            self.files <= MAX_FILES && self.bytes <= MAX_TOTAL_BYTES,
                            "프로젝트 색인 크기 제한을 초과했습니다. 제외 규칙으로 범위를 줄여 주세요"
                        );
                        (self.visit)(&relative_name, &bytes)?;
                    }
                    Ok(_) => self.skipped += 1,
                    Err(error) if skipped_io(&error) => self.skipped += 1,
                    Err(error) => {
                        return Err(error).context("프로젝트 파일을 안전하게 읽지 못했습니다");
                    }
                }
            }
        }
        self.layers.pop();
        Ok(())
    }

    fn ignored(&self, path: &Path, is_dir: bool) -> bool {
        if self.overrides.matched(path, is_dir).is_ignore() {
            return true;
        }
        self.layers
            .iter()
            .rev()
            .map(|rules| rules.matched(path, is_dir))
            .find(|rule| !rule.is_none())
            .is_some_and(|rule| rule.is_ignore())
    }
}

fn skipped_io(error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::NotFound {
        return true;
    }
    #[cfg(unix)]
    return error.raw_os_error() == Some(libc::ELOOP);
    #[cfg(windows)]
    return matches!(error.raw_os_error(), Some(681 | 1920 | 4390 | 4393 | 4394));
}

fn read_file(parent: &Dir, name: &OsStr, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let metadata = parent.symlink_metadata(name)?;
    if !metadata.is_file() || metadata.len() > limit || is_reparse_point(&metadata) {
        return Ok(None);
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = parent.open_with(name, &options)?;
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.len() > limit
        || is_reparse_point(&metadata)
        || is_hard_link(&metadata)
    {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(limit + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

fn read_text(parent: &Dir, name: &OsStr, limit: u64) -> io::Result<Option<String>> {
    Ok(read_file(parent, name, limit)?
        .filter(|bytes| !bytes.contains(&0))
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .filter(|text| !contains_secrets(text)))
}

#[cfg(windows)]
fn is_reparse_point(metadata: &Metadata) -> bool {
    use cap_std::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &Metadata) -> bool {
    false
}

#[cfg(unix)]
fn is_hard_link(metadata: &Metadata) -> bool {
    use cap_std::fs::MetadataExt;
    metadata.nlink() > 1
}

#[cfg(windows)]
fn is_hard_link(metadata: &Metadata) -> bool {
    use cap_fs_ext::MetadataExt;
    metadata.nlink() > 1
}

pub(crate) fn normalized_relative(path: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(value) => {
                let value = value.to_str()?;
                if value.contains(['\\', ':']) {
                    return None;
                }
                parts.push(value);
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub(crate) fn blocked(name: &str) -> bool {
    let name = name.to_lowercase();
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    matches!(
        name.as_str(),
        ".git"
            | ".svn"
            | ".hg"
            | "node_modules"
            | "vendor"
            | "target"
            | "dist"
            | "build"
            | "out"
            | ".venv"
            | "venv"
            | "__pycache__"
            | ".cache"
            | ".next"
            | ".turbo"
            | ".ssh"
            | ".aws"
            | ".gnupg"
            | ".idea"
            | ".gradle"
            | "coverage"
            | "secrets"
            | "credentials"
            | ".npmrc"
            | ".pypirc"
            | ".netrc"
            | ".git-credentials"
            | "id_rsa"
            | "id_dsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "known_hosts"
            | "package-lock.json"
            | "pnpm-lock.yaml"
            | "yarn.lock"
            | "bun.lock"
            | "cargo.lock"
            | ".ds_store"
            | "graph.json"
    ) || name.starts_with(".env")
        || name.starts_with("credentials.")
        || name.starts_with("secrets.")
        || name.ends_with(".secrets.json")
        || name.contains("service-account")
        || matches!(
            extension,
            Some("pem" | "key" | "p12" | "pfx" | "crt" | "cer" | "der" | "kdbx" | "keystore")
        )
}

static KNOWN_CREDENTIALS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?m)\b(?:AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{40,}|xox[baprs]-[A-Za-z0-9-]{20,}|AIza[0-9A-Za-z_-]{35})\b").ok()
});

pub(crate) fn contains_secrets(text: &str) -> bool {
    KNOWN_CREDENTIALS
        .as_ref()
        .is_some_and(|pattern| pattern.is_match(text))
        || text.lines().any(|line| {
            let line = line.trim();
            (line.starts_with("-----BEGIN ") && line.ends_with("PRIVATE KEY-----"))
                || line.contains("-----BEGIN OPENSSH PRIVATE KEY-----")
                || line.contains("-----BEGIN PRIVATE KEY-----")
                || line.contains("-----BEGIN PGP PRIVATE KEY BLOCK-----")
        })
}

fn supported(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|part| part.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    Format::from_path(path).is_some()
        || matches!(
            extension.as_str(),
            "rs" | "js"
                | "jsx"
                | "mjs"
                | "cjs"
                | "ts"
                | "tsx"
                | "mts"
                | "cts"
                | "py"
                | "pyi"
                | "go"
                | "java"
                | "cs"
                | "c"
                | "h"
                | "cpp"
                | "cc"
                | "hpp"
                | "cxx"
                | "c++"
                | "hxx"
                | "hh"
                | "h++"
                | "csx"
                | "sql"
                | "rb"
                | "sh"
                | "zsh"
                | "ps1"
                | "swift"
                | "kt"
                | "kts"
                | "lua"
                | "vue"
                | "svelte"
                | "md"
                | "mdx"
                | "markdown"
                | "rst"
                | "txt"
                | "json"
                | "jsonc"
                | "toml"
                | "yaml"
                | "yml"
                | "html"
                | "css"
                | "scss"
                | "xml"
        )
        || path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                matches!(
                    name,
                    "README" | "LICENSE" | "CHANGELOG" | "Dockerfile" | "Makefile" | "Justfile"
                )
            })
}
