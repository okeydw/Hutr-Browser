use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use uuid::Uuid;
const BINARY: &str = if cfg!(windows) {
    "chrome.exe"
} else {
    "chrome"
};

pub struct Package {
    pub version: String,
    pub size: u64,
    url: String,
    sha: String,
}

pub fn package() -> Result<Package> {
    let doc: Value = serde_json::from_str(include_str!("../../../packaging/chromium.json"))?;
    let item = &doc[format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)];
    Ok(Package {
        version: doc["version"].as_str().context("Нет версии")?.to_owned(),
        size: item["size"]
            .as_u64()
            .context("Сборка для этой платформы отсутствует")?,
        url: item["url"].as_str().context("Нет источника")?.to_owned(),
        sha: item["sha256"].as_str().context("Нет SHA-256")?.to_owned(),
    })
}

pub fn installed(data: &Path) -> Result<Vec<(Uuid, String)>> {
    let base = hutr_core::paths::AppDirs::load(data).engines_dir();
    let mut list = Vec::new();
    if base.try_exists()? {
        for entry in fs::read_dir(&base)? {
            let entry = entry?;
            let Ok(key) = Uuid::parse_str(&entry.file_name().to_string_lossy()) else {
                continue;
            };
            if !entry.file_type()?.is_dir() {
                continue;
            }
            if let Ok(version) = fs::read_to_string(entry.path().join("version.txt")) {
                if version.len() <= 40 && version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                    list.push((key, version));
                }
            }
        }
    }
    list.sort();
    Ok(list)
}

pub fn binary(data: &Path, key: Uuid) -> Result<PathBuf> {
    let folder = hutr_core::paths::AppDirs::load(data).engines_dir().join(key.to_string()).join("chromium");
    let bin = folder.join(BINARY);
    ensure!(
        bin.is_file()
            && folder.join("resources.pak").is_file()
            && folder.join("icudtl.dat").is_file(),
        "Выбранный Chromium недоступен. Выберите комплект Hutr в настройках движка"
    );
    Ok(bin)
}

pub async fn install(
    data: PathBuf,
    source: Option<PathBuf>,
    progress: Arc<AtomicU64>,
) -> Result<Uuid> {
    let package = package()?;
    let base = hutr_core::paths::AppDirs::load(&data).engines_dir();
    fs::create_dir_all(&base)?;
    let dir = tempfile::tempdir_in(&base)?;
    let path = dir.path().join("archive");
    let mut file = fs::File::create_new(&path)?;
    if let Some(local) = source {
        ensure!(
            local.is_absolute() && local.is_file() && local.metadata()?.len() == package.size,
            "Размер файла отличается от комплекта Hutr"
        );
        let p = progress.clone();
        file = tokio::task::spawn_blocking(move || -> Result<_> {
            std::io::copy(
                &mut fs::File::open(local)?.take(package.size + 1),
                &mut file,
            )?;
            p.store(package.size, Ordering::Relaxed);
            Ok(file)
        })
        .await??;
    } else {
        let mut response = reqwest::Client::builder()
            .https_only(true)
            .timeout(std::time::Duration::from_secs(900))
            .user_agent("Hutr Browser")
            .build()?
            .get(&package.url)
            .send()
            .await?
            .error_for_status()?;
        let mut size = 0;
        while let Some(bytes) = response.chunk().await? {
            size += bytes.len() as u64;
            ensure!(size <= package.size, "Превышен размер пакета");
            file.write_all(&bytes)?;
            progress.store(size, Ordering::Relaxed);
        }
    }
    file.sync_all()?;
    drop(file);
    tokio::task::spawn_blocking(move || {
        verify(&path, &package)?;
        progress.store(package.size + 1, Ordering::Relaxed);
        let stage = dir.path().join("extracted");
        fs::create_dir(&stage)?;
        extract(&path, &stage)?;
        let mut roots = vec![stage.clone()];
        for entry in fs::read_dir(&stage)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                roots.push(entry.path());
            }
        }
        let src = roots
            .into_iter()
            .find(|r| {
                [BINARY, "resources.pak", "icudtl.dat"]
                    .iter()
                    .all(|n| r.join(n).is_file())
            })
            .context("Неполный комплект Chromium")?;
        let ready = dir.path().join("ready");
        fs::create_dir(&ready)?;
        fs::rename(src, ready.join("chromium"))?;
        fs::write(ready.join("version.txt"), package.version)?;
        let key = Uuid::new_v4();
        fs::rename(ready, base.join(key.to_string()))?;
        Ok(key)
    })
    .await?
}

fn verify(path: &Path, package: &Package) -> Result<()> {
    ensure!(
        path.metadata()?.len() == package.size,
        "Неполный архив Chromium"
    );
    let mut h = ring::digest::Context::new(&ring::digest::SHA256);
    let mut input = fs::File::open(path)?;
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        h.update(&buffer[..n]);
    }
    let hex = h
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    ensure!(
        hex == package.sha,
        "Не совпадает SHA-256 пакета. Установка отменена"
    );
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/engines.rs"]
mod tests;

#[cfg(windows)]
fn extract(path: &Path, out: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(fs::File::open(path)?)?;
    for i in 0..archive.len() {
        let mut member = archive.by_index(i)?;
        let target = out.join(
            member
                .enclosed_name()
                .context("Недопустимый путь в архиве")?,
        );
        ensure!(
            !member.is_symlink() && !member.name().contains(':'),
            "Недопустимый файл в архиве"
        );
        if member.is_dir() {
            fs::create_dir_all(target)?;
        } else {
            fs::create_dir_all(target.parent().context("Нет каталога для распаковки")?)?;
            std::io::copy(&mut member, &mut fs::File::create_new(target)?)?;
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn extract(path: &Path, out: &Path) -> Result<()> {
    let status = std::process::Command::new("/usr/bin/tar")
        .env_remove("TAR_OPTIONS")
        .args(["--no-same-owner", "-xJf"])
        .arg(path)
        .arg("-C")
        .arg(out)
        .status()?;
    ensure!(status.success(), "Не удалось распаковать tar.xz");
    Ok(())
}
