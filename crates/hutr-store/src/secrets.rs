use anyhow::{Context, Result};
use base64::engine::general_purpose::STANDARD;
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use uuid::Uuid;

pub struct Secrets {
    memory: Mutex<HashMap<Uuid, String>>,
    fallback_dir: Mutex<Option<PathBuf>>,
}

impl Default for Secrets {
    fn default() -> Self {
        Self::new()
    }
}

impl Secrets {
    pub fn new() -> Self {
        Self {
            memory: Mutex::new(HashMap::new()),
            fallback_dir: Mutex::new(None),
        }
    }

    pub fn with_data_dir(data: PathBuf) -> Self {
        Self {
            memory: Mutex::new(HashMap::new()),
            fallback_dir: Mutex::new(Some(data)),
        }
    }

    fn key_and_store_paths(&self) -> Option<(PathBuf, PathBuf)> {
        let dir = self.fallback_dir.lock().ok()?.clone()?;
        Some((dir.join(".secret_key"), dir.join("secrets.bin")))
    }

    fn load_or_create_key(key_path: &Path) -> Result<[u8; 32]> {
        if let Ok(bytes) = fs::read(key_path) {
            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                return Ok(key);
            }
        }
        if let Some(parent) = key_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut key = [0u8; 32];
        SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| anyhow::anyhow!("Генератор ключей недоступен"))?;
        fs::write(key_path, key)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(key_path, fs::Permissions::from_mode(0o600));
        }
        Ok(key)
    }

    fn read_local_map(key_path: &Path, store_path: &Path) -> Result<HashMap<Uuid, String>> {
        if !store_path.is_file() {
            return Ok(HashMap::new());
        }
        let raw = fs::read(store_path)?;
        if raw.len() < 12 + 16 {
            return Ok(HashMap::new());
        }
        let key_bytes = Self::load_or_create_key(key_path)?;
        let key = LessSafeKey::new(
            UnboundKey::new(&AES_256_GCM, &key_bytes)
                .map_err(|_| anyhow::anyhow!("Некорректный ключ локального хранилища"))?,
        );
        let mut nonce_bytes = [0u8; 12];
        nonce_bytes.copy_from_slice(&raw[..12]);
        let mut ct = raw[12..].to_vec();
        let pt = key
            .open_in_place(Nonce::assume_unique_for_key(nonce_bytes), Aad::empty(), &mut ct)
            .map_err(|_| anyhow::anyhow!("Не удалось расшифровать локальное хранилище секретов"))?;
        Ok(serde_json::from_slice(pt)?)
    }

    fn write_local_map(key_path: &Path, store_path: &Path, map: &HashMap<Uuid, String>) -> Result<()> {
        let key_bytes = Self::load_or_create_key(key_path)?;
        let key = LessSafeKey::new(
            UnboundKey::new(&AES_256_GCM, &key_bytes)
                .map_err(|_| anyhow::anyhow!("Некорректный ключ локального хранилища"))?,
        );
        let mut nonce_bytes = [0u8; 12];
        SystemRandom::new()
            .fill(&mut nonce_bytes)
            .map_err(|_| anyhow::anyhow!("Генератор nonce недоступен"))?;
        let mut buf = serde_json::to_vec(map)?;
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::empty(),
            &mut buf,
        )
        .map_err(|_| anyhow::anyhow!("Не удалось зашифровать секреты"))?;
        let mut out = Vec::with_capacity(12 + buf.len());
        out.extend_from_slice(&nonce_bytes);
        out.extend_from_slice(&buf);
        if let Some(parent) = store_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut tmp = tempfile::NamedTempFile::new_in(store_path.parent().unwrap())?;
        use std::io::Write;
        tmp.write_all(&out)?;
        tmp.as_file().sync_all()?;
        tmp.persist(store_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(store_path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn set(&self, id: Uuid, secret: String, persist: bool) -> Result<()> {
        if persist {
            let mut stored_in_keyring = false;
            #[cfg(any(windows, target_os = "linux"))]
            {
                if keyring::Entry::new("Hutr Browser", &id.to_string())
                    .and_then(|e| e.set_password(&secret))
                    .is_ok()
                {
                    stored_in_keyring = true;
                }
            }
            if !stored_in_keyring {
                if let Some((key_path, store_path)) = self.key_and_store_paths() {
                    let mut map = Self::read_local_map(&key_path, &store_path).unwrap_or_default();
                    map.insert(id, secret.clone());
                    Self::write_local_map(&key_path, &store_path, &map)
                        .context("Не удалось сохранить секрет в зашифрованное хранилище")?;
                } else {
                    #[cfg(any(windows, target_os = "linux"))]
                    anyhow::bail!("Системное хранилище паролей недоступно. Выберите хранение до закрытия приложения");
                    #[cfg(not(any(windows, target_os = "linux")))]
                    anyhow::bail!("Для этой ОС настройте каталог данных для локального хранилища секретов");
                }
            }
        }
        self.memory
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище секретов недоступно"))?
            .insert(id, secret);
        Ok(())
    }

    pub fn get(&self, id: Uuid) -> Result<String> {
        if let Some(value) = self
            .memory
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище секретов недоступно"))?
            .get(&id)
        {
            return Ok(value.clone());
        }
        #[cfg(any(windows, target_os = "linux"))]
        if let Ok(value) = keyring::Entry::new("Hutr Browser", &id.to_string())
            .and_then(|e| e.get_password())
        {
            return Ok(value);
        }
        if let Some((key_path, store_path)) = self.key_and_store_paths() {
            if let Ok(map) = Self::read_local_map(&key_path, &store_path) {
                if let Some(val) = map.get(&id) {
                    return Ok(val.clone());
                }
            }
        }
        anyhow::bail!("Пароль прокси недоступен")
    }

    pub fn contains_temporary(&self, id: Uuid) -> bool {
        self.memory
            .lock()
            .is_ok_and(|memory| memory.contains_key(&id))
    }

    pub fn forget(&self, id: Uuid, persisted: bool) -> Result<()> {
        self.memory
            .lock()
            .map_err(|_| anyhow::anyhow!("Хранилище секретов недоступно"))?
            .remove(&id);
        if persisted {
            #[cfg(any(windows, target_os = "linux"))]
            {
                if let Ok(entry) = keyring::Entry::new("Hutr Browser", &id.to_string()) {
                    let _ = entry.delete_credential();
                }
            }
            if let Some((key_path, store_path)) = self.key_and_store_paths() {
                if store_path.is_file() {
                    if let Ok(mut map) = Self::read_local_map(&key_path, &store_path) {
                        if map.remove(&id).is_some() {
                            let _ = Self::write_local_map(&key_path, &store_path, &map);
                        }
                    }
                }
            }
        }
        let _ = STANDARD;
        Ok(())
    }
}
