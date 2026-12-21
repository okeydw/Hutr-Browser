use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::{Arc, LazyLock, atomic::{AtomicU64, Ordering}},
    time::Duration,
};

#[derive(Deserialize)]
struct Catalog {
    version: String,
    guest: Package,
    #[serde(default)]
    guest_arm64: Option<Package>,
    windows: Package,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    size: u64,
    sha256: String,
    files: BTreeMap<String, (u64, String)>,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../packaging/vm-packages.json")).expect("VM package catalog")
});

fn active_guest() -> &'static Package {
    if cfg!(target_arch = "aarch64") {
        CATALOG.guest_arm64.as_ref().unwrap_or(&CATALOG.guest)
    } else {
        &CATALOG.guest
    }
}

fn packages() -> impl Iterator<Item = &'static Package> {
    std::iter::once(active_guest()).chain(cfg!(windows).then_some(&CATALOG.windows))
}

pub fn version() -> &'static str { &CATALOG.version }

pub fn size() -> u64 { packages().map(|p| p.size).sum() }

pub fn location(base: &Path) -> PathBuf {
    base.join(format!("hutr-vm-{}-{}", version(), std::env::consts::OS))
}

pub fn validate(path: &Path) -> Result<()> {
    ensure!(
        cfg!(any(target_arch = "x86_64", target_arch = "aarch64")),
        "Для VM нужен процессор x86-64 или ARM64"
    );
    ensure!(path.is_absolute() && !path.components().any(|c| matches!(c, Component::ParentDir)), "Выберите абсолютный путь без ..");
    #[cfg(windows)]
    ensure!(matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_))), "Выберите папку на локальном диске");
    Ok(())
}

fn inspect(path: &Path, dir: bool) -> Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path).with_context(|| format!("Нет файла или каталога {}",path.display()))?;
    ensure!(if dir { meta.is_dir() } else { meta.is_file() }, "Неожиданный тип файла {}",path.display());
    #[cfg(windows)]
    ensure!(std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 == 0, "Ссылки в модуле VM запрещены");
    Ok(meta)
}

fn check(path: &Path, length: u64, hash: &str) -> Result<File> {
    ensure!(inspect(path,false)?.len()==length, "Неверный размер {}", path.display());
    let mut file = File::open(path)?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = vec![0;128*1024];
    loop {
        let n=file.read(&mut buffer)?;
        if n==0 {break}
        ctx.update(&buffer[..n]);
    }
    let actual:String=ctx.finish().as_ref().iter().map(|b|format!("{b:02x}")).collect();
    ensure!(actual==hash,"Не совпадает SHA-256 файла {}",path.display());
    std::io::Seek::rewind(&mut file)?;
    Ok(file)
}

fn verify(root: &Path) -> Result<()> {
    inspect(root,true)?;
    let mut expected = packages().flat_map(|p|p.files.iter()).collect::<BTreeMap<_,_>>();
    let mut folders=vec![root.to_owned()];
    while let Some(dir)=folders.pop() {
        for entry in fs::read_dir(dir)? {
            let path=entry?.path();
            let name=path.strip_prefix(root)?.to_str().context("Недопустимый путь VM")?;
            if cfg!(windows) && name=="share" {
                inspect(&path,true)?;
                folders.push(path);
                continue;
            }
            let key=name.replace('\\',"/");
            let (length,hash)=expected.remove(&key).with_context(||format!("Лишний файл в VM: {name}"))?;
            ensure!(path==root.join(key),"Неверное имя файла VM");
            check(&path,*length,hash)?;
        }
    }
    ensure!(expected.is_empty(),"Отсутствуют файлы VM");
    Ok(())
}

pub fn ready(base: &Path) -> Result<PathBuf> {
    validate(base)?;
    inspect(base,true)?;
    let root=location(base);
    ensure!(root.is_dir(),"Установите пакеты VM в настройках изоляции");
    verify(&root)?;
    Ok(root)
}

fn extract(file: File, package: &Package, root: &Path) -> Result<()> {
    let mut archive=zip::ZipArchive::new(file)?;
    ensure!(archive.len()==package.files.len(),"Неверный состав пакета");
    for (name,(length,_)) in &package.files {
        let entry=archive.by_name(name)?;
        ensure!(entry.is_file() && !entry.is_symlink() && entry.size()==*length && entry.enclosed_name().as_deref()==Some(Path::new(name)), "Недопустимый файл в пакете");
        let target=root.join(name);
        fs::create_dir_all(target.parent().context("Нет родительской папки")?)?;
        let mut output=File::create_new(target)?;
        ensure!(std::io::copy(&mut entry.take(length+1),&mut output)?==*length,"Повреждён файл {name}");
    }
    Ok(())
}

fn release_url(package: &Package) -> String {
    format!(
        "https://github.com/okeydw/Hutr-Browser/releases/download/{}/{}.zip",
        version(),
        package.name
    )
}

fn release_host(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some("github.com" | "release-assets.githubusercontent.com" | "objects.githubusercontent.com")
        )
}

async fn download(package: &Package, path: &Path, progress: &AtomicU64) -> Result<()> {
    let client=reqwest::Client::builder().https_only(true).user_agent("Hutr-VM")
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 4 && release_host(attempt.url()) {
                attempt.follow()
            } else { attempt.error("Недопустимое перенаправление GitHub Releases") }
        })).connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(1800)).build()?;
    let mut response=client.get(release_url(package))
        .send().await.map_err(reqwest::Error::without_url)?
        .error_for_status().map_err(reqwest::Error::without_url)?;
    let mut out=File::create_new(path)?;
    let mut bytes=0;
    while let Some(block)=response.chunk().await.map_err(reqwest::Error::without_url)? {
        bytes+=block.len() as u64;
        ensure!(bytes<=package.size,"Превышен размер пакета");
        out.write_all(&block)?;
        progress.fetch_add(block.len() as u64,Ordering::Relaxed);
    }
    ensure!(bytes==package.size,"Загрузка прервалась");
    Ok(())
}

pub async fn install(base: PathBuf, local: Option<PathBuf>, progress: Arc<AtomicU64>) -> Result<PathBuf> {
    validate(&base)?;
    if let Some(dir)=&local {validate(dir)?;}
    fs::create_dir_all(&base)?;
    inspect(&base,true)?;
    let target=location(&base);
    if target.try_exists()? {
        return tokio::task::spawn_blocking(move|| ready(&base)).await?;
    }
    let temp=tempfile::Builder::new().prefix(".hutr-install-").tempdir_in(&base)?;
    let staging=temp.path().join("module");
    fs::create_dir(&staging)?;
    for item in packages() {
        let path=local.as_deref().unwrap_or(temp.path()).join(format!("{}.zip",item.name));
        if local.is_none() {
            download(item,&path,&progress).await.with_context(||format!("Не удалось скачать {}",item.name))?;
        }
        let output=staging.clone();
        tokio::task::spawn_blocking(move || {
            extract(check(&path,item.size,&item.sha256)?,item,&output)
        }).await??;
        if local.is_some(){progress.fetch_add(item.size,Ordering::Relaxed);}
    }
    tokio::task::spawn_blocking(move || {
        let _dir=temp;
        verify(&staging)?;
        ensure!(!target.try_exists()?,"Каталог VM уже занят");
        fs::rename(staging,&target)?;
        Ok(target)
    }).await?
}

#[cfg(test)]
#[path="../../../../tests/unit/vm_packages.rs"]
mod tests;
