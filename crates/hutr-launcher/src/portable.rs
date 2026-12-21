use anyhow::{ensure, Context, Result};
use flate2::read::ZlibDecoder;
use ring::digest::{digest, SHA256};
use std::{
    io::{BufReader, Read},
    path::PathBuf,
    sync::Arc,
};
use tempfile::TempDir;
use tokio::sync::Mutex;
use windows_sys::Win32::System::LibraryLoader::{
    FindResourceW, GetModuleHandleW, LoadResource, LockResource, SizeofResource,
};

#[derive(Clone)]
pub struct Runtime {
    payload: &'static [u8],
    directory: Arc<Mutex<Option<TempDir>>>,
}

impl Runtime {
    pub(crate) async fn binary(&self) -> Result<PathBuf> {
        let mut directory = self.directory.clone().lock_owned().await;
        if let Some(dir) = directory.as_ref() {
            return Ok(dir.path().join("chrome.exe"));
        }
        let payload = self.payload;
        tokio::task::spawn_blocking(move || {
            let dir = extract(payload).context("Не удалось открыть встроенный Chromium")?;
            let binary = dir.path().join("chrome.exe");
            *directory = Some(dir);
            Ok(binary)
        })
        .await
        .context("Не удалось подготовить Chromium")?
    }

    pub(crate) async fn close(&self) -> Result<()> {
        let mut directory = self.directory.lock().await;
        if let Some(dir) = directory.take() {
            cleanup(dir).await?;
        }
        Ok(())
    }

    pub(crate) async fn sing_box(&self) -> Result<PathBuf> {
        let clients = self.binary().await?.with_file_name("clients");
        tokio::task::spawn_blocking(move || verify_client(clients)).await?
    }
}

fn verify_client(clients: PathBuf) -> Result<PathBuf> {
    let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../packaging/sing-box.json"))?;
    for name in ["sing-box.exe", "libcronet.dll"] {
        let mut file = std::fs::File::open(clients.join(name))
            .with_context(|| format!("В Portable отсутствует {name}"))?;
        let mut hash = ring::digest::Context::new(&SHA256);
        let mut buffer = vec![0; 128 * 1024];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 { break; }
            hash.update(&buffer[..count]);
        }
        let actual: String = hash.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
        ensure!(manifest["files"][name] == actual, "Повреждён файл {name} в Portable");
    }
    Ok(clients.join("sing-box.exe"))
}

pub(crate) fn detect() -> Result<Option<Runtime>> {
    Ok(resource("HUTR_CHROMIUM\0")?.map(|payload| Runtime {
        payload,
        directory: Arc::default(),
    }))
}

fn resource(name: &str) -> Result<Option<&'static [u8]>> {
    let name = name.encode_utf16().collect::<Vec<_>>();
    let data = unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        ensure!(!module.is_null(), "Не удалось открыть приложение");
        let resource = FindResourceW(module, name.as_ptr(), 10usize as *const u16);
        if resource.is_null() {
            return Ok(None);
        }
        let length = SizeofResource(module, resource) as usize;
        let handle = LoadResource(module, resource);
        ensure!(
            !handle.is_null() && length > 32,
            "Повреждён комплект Portable"
        );
        let ptr = LockResource(handle);
        ensure!(!ptr.is_null(), "Повреждён ресурс Chromium");
        std::slice::from_raw_parts(ptr.cast::<u8>(), length)
    };
    Ok(Some(data))
}

fn extract(data: &[u8]) -> Result<TempDir> {
    unpack(data, "chrome.exe")
}

fn unpack(data: &[u8], required: &str) -> Result<TempDir> {
    let (checksum, payload) = data
        .split_at_checked(32)
        .context("Неполный комплект Portable")?;
    ensure!(
        digest(&SHA256, payload).as_ref() == checksum,
        "Контрольная сумма Chromium не совпадает"
    );
    let temp = tempfile::Builder::new().prefix("Hutr-").tempdir()?;
    let mut stream = BufReader::with_capacity(256 * 1024, ZlibDecoder::new(payload));
    let mut total = 0u64;
    let mut count = 0;
    loop {
        let mut length = [0; 2];
        stream.read_exact(&mut length)?;
        let length = u16::from_le_bytes(length) as usize;
        if length == 0 {
            break;
        }
        count += 1;
        ensure!(length < 256 && count <= 512, "Некорректный список файлов");
        let mut name = vec![0; length];
        stream.read_exact(&mut name)?;
        let name = std::str::from_utf8(&name)?;
        ensure!(
            name.split('/').all(|part| !part.is_empty()
                && !part.ends_with(['.', ' '])
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_.-+ ".contains(&c))),
            "Некорректное имя файла Chromium"
        );
        let mut size = [0; 8];
        stream.read_exact(&mut size)?;
        let size = u64::from_le_bytes(size);
        ensure!(size <= (1 << 30) - total, "Комплект Chromium слишком велик");
        total += size;
        let path = temp.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap())?;
        let mut file = std::fs::File::create_new(path)?;
        ensure!(
            std::io::copy(&mut stream.by_ref().take(size), &mut file)? == size,
            "Неполный файл Chromium"
        );
    }
    ensure!(
        stream.read(&mut [0])? == 0 && stream.get_ref().total_in() == payload.len() as u64,
        "Лишние данные в комплекте Chromium"
    );
    ensure!(
        temp.path().join(required).is_file(),
        "Не найден компонент Portable · {required}"
    );
    Ok(temp)
}

pub async fn cleanup(dir: TempDir) -> Result<()> {
    for delay in [25, 50, 100, 200, 400, 800, 1000, 1000] {
        match std::fs::remove_dir_all(dir.path()) {
            Ok(()) => {
                let _ = dir.keep();
                return Ok(());
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && !dir.path().try_exists()? =>
            {
                let _ = dir.keep();
                return Ok(());
            }
            Err(error) if matches!(error.raw_os_error(), Some(5 | 32 | 33 | 145)) => {
                tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            }
            Err(error) => return Err(error).context("Не удалось удалить временный Chromium"),
        }
    }
    dir.close().context("Не удалось удалить временный Chromium")
}

#[cfg(test)]
#[path = "../../../tests/unit/portable.rs"]
mod tests;
