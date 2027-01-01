use std::path::PathBuf;

pub fn pick_file(title: &str, filter_label: &str, extensions: &[&str]) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        return pick_file_windows(title, filter_label, extensions);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = filter_label;
        return pick_file_macos(title, extensions);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return pick_file_linux(title, filter_label, extensions);
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (title, filter_label, extensions);
        None
    }
}

pub fn pick_folder(title: &str) -> Option<PathBuf> {
    pick_folder_in(title, None)
}

pub fn pick_folder_in(title: &str, initial_dir: Option<&std::path::Path>) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        return pick_folder_windows(title, initial_dir);
    }
    #[cfg(target_os = "macos")]
    {
        return pick_folder_macos(title, initial_dir);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return pick_folder_linux(title, initial_dir);
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (title, initial_dir);
        None
    }
}

pub fn save_file(title: &str, default_name: &str, filter_label: &str, extensions: &[&str]) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        return save_file_windows(title, default_name, filter_label, extensions);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (filter_label, extensions);
        return save_file_macos(title, default_name);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return save_file_linux(title, default_name, filter_label, extensions);
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (title, default_name, filter_label, extensions);
        None
    }
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn build_filter(filter_label: &str, extensions: &[&str]) -> Vec<u16> {
    let pattern = if extensions.is_empty() {
        "*.*".to_owned()
    } else {
        extensions
            .iter()
            .map(|e| format!("*.{}", e.trim_start_matches('.')))
            .collect::<Vec<_>>()
            .join(";")
    };
    let mut wide = Vec::new();
    wide.extend(filter_label.encode_utf16());
    wide.push(0);
    wide.extend(pattern.encode_utf16());
    wide.push(0);
    wide.extend("All files".encode_utf16());
    wide.push(0);
    wide.extend("*.*".encode_utf16());
    wide.push(0);
    wide.push(0);
    wide
}

#[cfg(windows)]
fn pick_file_windows(title: &str, filter_label: &str, extensions: &[&str]) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
    };
    let filter = build_filter(filter_label, extensions);
    let title_w = to_wide(title);
    let mut buf = vec![0u16; 32768];
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetOpenFileNameW(&mut ofn) } != 0 {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    } else {
        None
    }
}

#[cfg(windows)]
fn save_file_windows(title: &str, default_name: &str, filter_label: &str, extensions: &[&str]) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OPENFILENAMEW,
    };
    let filter = build_filter(filter_label, extensions);
    let title_w = to_wide(title);
    let mut buf = vec![0u16; 32768];
    let initial = to_wide(default_name);
    let copy_len = initial.len().min(buf.len());
    buf[..copy_len].copy_from_slice(&initial[..copy_len]);
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.Flags = OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR;
    if unsafe { GetSaveFileNameW(&mut ofn) } != 0 {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    } else {
        None
    }
}

#[cfg(windows)]
struct ComGuard(bool);

#[cfg(windows)]
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(windows)]
fn nearest_existing_dir(path: &std::path::Path) -> Option<PathBuf> {
    let mut current = path;
    loop {
        if current.is_dir() {
            return Some(current.to_path_buf());
        }
        current = current.parent()?;
    }
}

#[cfg(windows)]
fn pick_folder_windows(title: &str, initial_dir: Option<&std::path::Path>) -> Option<PathBuf> {
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoTaskMemFree,
    };
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
        IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    };
    use windows::core::PCWSTR;

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return None;
        }
        let _com = ComGuard(hr == S_OK || hr == S_FALSE);
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(
                opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR,
            )
            .ok()?;
        let title_w = to_wide(title);
        let _ = dialog.SetTitle(PCWSTR(title_w.as_ptr()));
        if let Some(dir) = initial_dir.and_then(nearest_existing_dir) {
            let dir_w: Vec<u16> = dir
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            if let Ok(item) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(dir_w.as_ptr()), None)
            {
                let _ = dialog.SetFolder(&item);
            }
        }
        dialog.Show(None).ok()?;
        let item = dialog.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let result = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        result.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;

#[cfg(target_os = "macos")]
fn run_osascript(script: &str) -> Option<PathBuf> {
    let out = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

#[cfg(target_os = "macos")]
fn pick_file_macos(title: &str, extensions: &[&str]) -> Option<PathBuf> {
    let escaped = title.replace('"', "\\\"");
    let type_clause = if extensions.is_empty() {
        String::new()
    } else {
        let items = extensions
            .iter()
            .map(|e| format!("\"{}\"", e.trim_start_matches('.')))
            .collect::<Vec<_>>()
            .join(", ");
        format!(" of type {{{items}}}")
    };
    let script = format!("POSIX path of (choose file with prompt \"{escaped}\"{type_clause})");
    run_osascript(&script)
}

#[cfg(target_os = "macos")]
fn pick_folder_macos(title: &str, initial_dir: Option<&std::path::Path>) -> Option<PathBuf> {
    let escaped = title.replace('"', "\\\"");
    let default_clause = initial_dir
        .filter(|p| p.is_dir())
        .map(|p| {
            let loc = p.display().to_string().replace('"', "\\\"");
            format!(" default location POSIX file \"{loc}\"")
        })
        .unwrap_or_default();
    let script = format!("POSIX path of (choose folder with prompt \"{escaped}\"{default_clause})");
    run_osascript(&script)
}

#[cfg(target_os = "macos")]
fn save_file_macos(title: &str, default_name: &str) -> Option<PathBuf> {
    let escaped = title.replace('"', "\\\"");
    let name_esc = default_name.replace('"', "\\\"");
    let script = format!(
        "POSIX path of (choose file name with prompt \"{escaped}\" default name \"{name_esc}\")"
    );
    run_osascript(&script)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn pick_file_linux(title: &str, filter_label: &str, extensions: &[&str]) -> Option<PathBuf> {
    let mut cmd = std::process::Command::new("zenity");
    cmd.args(["--file-selection", "--title", title]);
    if !extensions.is_empty() {
        let patterns = extensions
            .iter()
            .map(|e| format!("*.{}", e.trim_start_matches('.')))
            .collect::<Vec<_>>()
            .join(" ");
        cmd.arg(format!("--file-filter={filter_label} | {patterns}"));
    }
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !path.is_empty() {
                return Some(PathBuf::from(path));
            }
        }
        return None;
    }
    let out = std::process::Command::new("kdialog")
        .args(["--getopenfilename", ".", "--title", title])
        .output()
        .ok()?;
    if out.status.success() {
        let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!path.is_empty()).then(|| PathBuf::from(path))
    } else {
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn pick_folder_linux(title: &str, initial_dir: Option<&std::path::Path>) -> Option<PathBuf> {
    let mut cmd = std::process::Command::new("zenity");
    cmd.args(["--file-selection", "--directory", "--title", title]);
    if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
        cmd.arg(format!("--filename={}/", dir.display()));
    }
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !path.is_empty() {
                return Some(PathBuf::from(path));
            }
        }
        return None;
    }
    let start = initial_dir
        .filter(|p| p.is_dir())
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| ".".to_owned());
    let out = std::process::Command::new("kdialog")
        .args(["--getexistingdirectory", &start, "--title", title])
        .output()
        .ok()?;
    if out.status.success() {
        let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!path.is_empty()).then(|| PathBuf::from(path))
    } else {
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn save_file_linux(title: &str, default_name: &str, filter_label: &str, extensions: &[&str]) -> Option<PathBuf> {
    let mut cmd = std::process::Command::new("zenity");
    cmd.args([
        "--file-selection",
        "--save",
        "--confirm-overwrite",
        "--title",
        title,
        "--filename",
        default_name,
    ]);
    if !extensions.is_empty() {
        let patterns = extensions
            .iter()
            .map(|e| format!("*.{}", e.trim_start_matches('.')))
            .collect::<Vec<_>>()
            .join(" ");
        cmd.arg(format!("--file-filter={filter_label} | {patterns}"));
    }
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !path.is_empty() {
                return Some(PathBuf::from(path));
            }
        }
        return None;
    }
    let out = std::process::Command::new("kdialog")
        .args(["--getsavefilename", default_name, "--title", title])
        .output()
        .ok()?;
    if out.status.success() {
        let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!path.is_empty()).then(|| PathBuf::from(path))
    } else {
        None
    }
}
