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
    #[cfg(windows)]
    {
        return pick_folder_windows(title);
    }
    #[cfg(target_os = "macos")]
    {
        return pick_folder_macos(title);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return pick_folder_linux(title);
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = title;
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
fn pick_folder_windows(title: &str) -> Option<PathBuf> {
    let escaped = title.replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = '{escaped}'; if ($d.ShowDialog() -eq 'OK') {{ $d.SelectedPath }}"
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", &script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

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
fn pick_folder_macos(title: &str) -> Option<PathBuf> {
    let escaped = title.replace('"', "\\\"");
    let script = format!("POSIX path of (choose folder with prompt \"{escaped}\")");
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
fn pick_folder_linux(title: &str) -> Option<PathBuf> {
    if let Ok(out) = std::process::Command::new("zenity")
        .args(["--file-selection", "--directory", "--title", title])
        .output()
    {
        if out.status.success() {
            let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !path.is_empty() {
                return Some(PathBuf::from(path));
            }
        }
        return None;
    }
    let out = std::process::Command::new("kdialog")
        .args(["--getexistingdirectory", ".", "--title", title])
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
