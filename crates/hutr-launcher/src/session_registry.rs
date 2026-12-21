use hutr_core::paths::AppDirs;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    pub profile_id: Uuid,
    pub instance_id: Uuid,
    pub owner: String,
    pub pid: u32,
    pub started_at: u64,
    pub runtime: String,
    pub webdriver: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiEndpointRecord {
    pub origin: String,
    pub token: String,
    pub pid: u32,
}

pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        unsafe { libc::kill(pid as i32, 0) == 0 }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut code = 0u32;
            let ok = GetExitCodeProcess(handle, &mut code);
            CloseHandle(handle);
            ok != 0 && code == 259
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub struct SessionRegistry {
    dirs: AppDirs,
}

impl SessionRegistry {
    pub fn new(data_root: &Path) -> Self {
        Self {
            dirs: AppDirs::new(data_root.to_path_buf()),
        }
    }

    pub fn write(&self, profile_id: Uuid, instance_id: Uuid, owner: &str, runtime: &str, webdriver: bool) {
        let dir = self.dirs.sessions_dir();
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        let record = SessionRecord {
            profile_id,
            instance_id,
            owner: owner.to_owned(),
            pid: std::process::id(),
            started_at: now_secs(),
            runtime: runtime.to_owned(),
            webdriver,
        };
        let target = self.dirs.session_file(profile_id);
        let tmp = dir.join(format!(".{profile_id}-{}.tmp", std::process::id()));
        if let Ok(bytes) = serde_json::to_vec(&record) {
            if fs::write(&tmp, bytes).is_ok() && fs::rename(&tmp, &target).is_err() {
                let _ = fs::remove_file(&tmp);
            }
        }
    }

    pub fn remove(&self, profile_id: Uuid) {
        let _ = fs::remove_file(self.dirs.session_file(profile_id));
    }

    pub fn get_live(&self, profile_id: Uuid) -> Option<SessionRecord> {
        let path = self.dirs.session_file(profile_id);
        let raw = fs::read_to_string(&path).ok()?;
        let rec: SessionRecord = serde_json::from_str(&raw).ok()?;
        if is_pid_alive(rec.pid) {
            Some(rec)
        } else {
            let _ = fs::remove_file(&path);
            None
        }
    }

    pub fn list_live(&self) -> Vec<SessionRecord> {
        let Ok(entries) = fs::read_dir(self.dirs.sessions_dir()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&path) {
                if let Ok(rec) = serde_json::from_str::<SessionRecord>(&raw) {
                    if is_pid_alive(rec.pid) {
                        out.push(rec);
                    } else {
                        let _ = fs::remove_file(&path);
                    }
                }
            }
        }
        out
    }

    pub fn write_api_endpoint(&self, origin: &str, token: &str) {
        let path = self.dirs.api_file();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let rec = ApiEndpointRecord {
            origin: origin.to_owned(),
            token: token.to_owned(),
            pid: std::process::id(),
        };
        let tmp = self.dirs.root.join(format!(".api-{}.tmp", std::process::id()));
        if let Ok(bytes) = serde_json::to_vec(&rec) {
            if fs::write(&tmp, bytes).is_ok() {
                let _ = fs::rename(&tmp, &path);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
                }
            }
        }
    }

    pub fn read_live_api_endpoint(&self) -> Option<ApiEndpointRecord> {
        let path = self.dirs.api_file();
        let raw = fs::read_to_string(&path).ok()?;
        let rec: ApiEndpointRecord = serde_json::from_str(&raw).ok()?;
        if is_pid_alive(rec.pid) {
            Some(rec)
        } else {
            let _ = fs::remove_file(&path);
            None
        }
    }

    pub fn remove_api_endpoint(&self) {
        let _ = fs::remove_file(self.dirs.api_file());
    }
}
