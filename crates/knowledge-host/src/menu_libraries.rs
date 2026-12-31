//! Fetch versioned, self-contained ES modules. Only package identifiers leave the app.
use super::*;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use ureq::tls::{TlsConfig, TlsProvider};

const MAX_BYTES: u64 = 3 * 1024 * 1024;
const ORIGIN: &str = "https://esm.sh";

fn valid_part(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
}

fn valid_spec(spec: &str) -> bool {
    let Some((name, version)) = spec.rsplit_once('@') else {
        return false;
    };
    let valid_name = if let Some(scoped) = name.strip_prefix('@') {
        scoped
            .split_once('/')
            .is_some_and(|(scope, package)| valid_part(scope) && valid_part(package))
    } else {
        valid_part(name)
    };
    spec.len() <= 180
        && valid_name
        && version.split('.').count() == 3
        && version.split('.').all(|part| {
            !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit())
        })
}

fn packages(value: &Value) -> Result<Vec<&str>> {
    let items = value.as_array().context("라이브러리 목록이 필요합니다")?;
    ensure!(
        (1..=4).contains(&items.len()),
        "라이브러리는 1~4개까지 지원합니다"
    );
    let mut names = std::collections::HashSet::new();
    let mut result = vec![];
    for item in items {
        let spec = item.as_str().unwrap_or_default();
        ensure!(
            valid_spec(spec) && names.insert(spec.rsplit_once('@').unwrap().0),
            "고유한 패키지 이름과 정확한 버전이 필요합니다"
        );
        result.push(spec);
    }
    Ok(result)
}

pub(super) fn validate_tool(tool: &Value) -> Result<()> {
    packages(&tool["packages"])?;
    for (key, max) in [("label", 80), ("code", 16000)] {
        ensure!(
            tool[key]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= max),
            "잘못된 라이브러리 동작 설정: {key}"
        );
    }
    Ok(())
}

fn fetch(client: &ureq::Agent, path: &str, limit: u64) -> Result<String> {
    let mut response = client.get(format!("{ORIGIN}/{path}")).call()?;
    ensure!(response.status().is_success(), "라이브러리 응답 오류");
    let body = response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_string()?;
    ensure!(
        !body.trim().is_empty() && !body.trim_start().starts_with('<'),
        "잘못된 모듈 응답입니다"
    );
    Ok(body)
}

fn download(spec: &str) -> Result<String> {
    let client = ureq::config::Config::builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(18)))
        .build()
        .new_agent();
    let entry = fetch(&client, &format!("{spec}?bundle&target=es2020"), 65536)?;
    let prefix = format!("/{spec}/es2020/");
    let file = entry
        .split('"')
        .find_map(|s| s.strip_prefix(&prefix))
        .filter(|file| file.ends_with(".bundle.mjs") && valid_part(file))
        .context("독립 실행 가능한 브라우저 번들을 찾지 못했습니다")?;
    fetch(&client, &format!("{spec}/es2020/{file}"), MAX_BYTES)
}

fn cached(dir: &Path, spec: &str, load: impl FnOnce(&str) -> Result<String>) -> Result<String> {
    let key = format!("{:x}", Sha256::digest(spec.as_bytes()));
    let path = dir.join(key);
    if path.exists() {
        let mut file = String::new();
        fs::File::open(&path)?
            .take(MAX_BYTES + 66)
            .read_to_string(&mut file)?;
        if let Some((hash, body)) = file.split_once('\n')
            && body.len() <= MAX_BYTES as usize
            && hash == format!("{:x}", Sha256::digest(body.as_bytes()))
        {
            return Ok(body.to_owned());
        }
    }
    let source = load(spec)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    writeln!(tmp, "{:x}", Sha256::digest(source.as_bytes()))?;
    tmp.write_all(source.as_bytes())?;
    tmp.persist(path)?;
    Ok(source)
}

impl Host {
    pub(super) async fn menu_libraries(&self, args: Value) -> Result<Value> {
        let dir = self.0.root.join("menu-libraries");
        tokio::task::spawn_blocking(move || {
            let specs = packages(&args["packages"])?;
            private_dir(&dir)?;
            let mut modules = json!({});
            for spec in specs {
                let source = cached(&dir, spec, download)
                    .with_context(|| format!("라이브러리를 준비하지 못했습니다: {spec}"))?;
                modules[spec.rsplit_once('@').unwrap().0] = Value::String(source);
            }
            Ok(modules)
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_packages_only() {
        assert!(packages(&json!(["dayjs@1.11.13", "@turf/distance@7.2.0"])).is_ok());
        for spec in [
            "dayjs",
            "a@latest",
            "//evil@1.2.3",
            "../lib@1.2.3",
            "a@1.0.0?url",
            "a@1.2.3/path",
            "https://example.org/x@1.1.1",
            "@a/../b@1.2.3",
        ] {
            assert!(!valid_spec(spec));
        }
        assert!(packages(&json!(["a@1.0.0", "a@1.0.1"])).is_err());
    }

    #[test]
    fn verified_cache_reuses_source_and_repairs_damage() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let spec = "package@1.2.3";
        cached(tmp.path(), spec, |_| Ok("first".into()))?;
        assert_eq!(cached(tmp.path(), spec, |_| panic!())?, "first");
        let file = fs::read_dir(tmp.path())?.next().unwrap()?.path();
        fs::write(file, "broken")?;
        assert_eq!(cached(tmp.path(), spec, |_| Ok("second".into()))?, "second");
        Ok(())
    }

    #[test]
    #[ignore = "requires network access to esm.sh"]
    fn fetch_public_modules() -> Result<()> {
        for spec in ["dayjs@1.11.13", "decimal.js@10.5.0", "@turf/distance@7.2.0"] {
            assert!(download(spec)?.contains("export"));
        }
        Ok(())
    }
}
