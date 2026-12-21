#[path = "taskbar_icon.rs"]
mod icon;
use icon::Icon;
use std::{
    cell::Cell,
    collections::HashSet,
    io,
    os::windows::io::{AsRawHandle, BorrowedHandle, OwnedHandle},
    path::{Path, PathBuf},
    ptr::null_mut,
    thread,
};
use uuid::Uuid;
use windows::{
    core::{GUID, PROPVARIANT},
    Win32::{
        Foundation::HWND as ShellWindow,
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        UI::Shell::{
            PropertiesSystem::SHGetPropertyStoreForWindow,
            PropertiesSystem::{IPropertyStore, PROPERTYKEY},
        },
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{GetProcessId, WaitForSingleObject},
    UI::{
        Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
        WindowsAndMessaging::*,
    },
};

const APP_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};

const GROUP_ICON: PROPERTYKEY = PROPERTYKEY {
    fmtid: APP_ID.fmtid,
    pid: 3,
};
const GROUP_LABEL: PROPERTYKEY = PROPERTYKEY {
    fmtid: APP_ID.fmtid,
    pid: 4,
};

pub(super) fn watch(handle: BorrowedHandle<'_>, directory: &Path, name: &str) -> io::Result<()> {
    let Some(id) = directory
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.parse().ok())
    else {
        return Ok(());
    };
    let directory = directory.to_owned();
    let process = handle.try_clone_to_owned()?;
    let title = profile_title(name);
    thread::Builder::new()
        .name("hutr-taskbar".into())
        .spawn(move || {
            if let Err(error) = track(process, id, &title, directory) {
                eprintln!("Не удалось оформить окна профиля Hutr: {error}");
            }
        })?;
    Ok(())
}

fn profile_title(name: &str) -> String {
    let clean: String = name
        .trim()
        .chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(*ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(128)
        .collect();
    if clean.is_empty() {
        "Hutr".into()
    } else {
        clean
    }
}

fn app_id(id: Uuid) -> String {
    format!("Hutr.Profile.{}", id.simple())
}

fn property_store(window: HWND) -> windows::core::Result<IPropertyStore> {
    unsafe { SHGetPropertyStoreForWindow(ShellWindow(window)) }
}

fn group(
    window: HWND,
    identity: &str,
    label: &str,
    icon: Option<&str>,
) -> windows::core::Result<()> {
    let store = property_store(window)?;
    for (key, text) in [
        (&GROUP_ICON, icon),
        (&GROUP_LABEL, Some(label)),
        (&APP_ID, Some(identity)),
    ] {
        if let Some(text) = text {
            unsafe {
                if store.GetValue(key)?.to_string() != text {
                    store.SetValue(key, &PROPVARIANT::from(text))?;
                }
            }
        }
    }
    Ok(())
}

fn caption(window: HWND) -> String {
    let mut text = [0u16; 2048];
    let length = unsafe { GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32) };
    String::from_utf16_lossy(&text[..length as usize])
}

fn message(window: HWND, what: u32, kind: usize, value: isize) -> Option<usize> {
    let mut result = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            window,
            what,
            kind,
            value,
            SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            120,
            &mut result,
        )
    };
    (sent != 0).then_some(result)
}

struct Windows {
    pid: u32,
    list: Vec<HWND>,
}

unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> i32 {
    let windows = unsafe { &mut *(data as *mut Windows) };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    if pid != windows.pid
        || unsafe { IsWindowVisible(window) } == 0
        || !unsafe { GetWindow(window, GW_OWNER) }.is_null()
        || unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW != 0
    {
        return 1;
    }
    let mut class = [0u16; 64];
    let len = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    if class[..len as usize]
        .iter()
        .copied()
        .eq("Chrome_WidgetWin_1".encode_utf16())
    {
        windows.list.push(window);
    }
    1
}

fn windows_for(pid: u32) -> Vec<HWND> {
    let mut windows = Windows {
        pid,
        list: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(collect), &mut windows as *mut Windows as LPARAM);
    }
    windows.list
}

pub(super) fn show_window(process: BorrowedHandle<'_>) -> anyhow::Result<()> {
    let handle = process.as_raw_handle();
    let pid = unsafe { GetProcessId(handle) };
    anyhow::ensure!(pid != 0, "Нет процесса Chromium");
    let windows = windows_for(pid);
    let window = windows
        .iter()
        .copied()
        .find(|&w| unsafe { IsIconic(w) == 0 })
        .or_else(|| windows.first().copied())
        .ok_or_else(|| anyhow::anyhow!("Профиль ещё не открыл окно"))?;
    unsafe {
        let mut owner = 0;
        GetWindowThreadProcessId(window, &mut owner);
        anyhow::ensure!(
            owner == pid && WaitForSingleObject(handle, 0) == WAIT_TIMEOUT,
            "Окно профиля уже закрыто"
        );
        if IsIconic(window) != 0 {
            anyhow::ensure!(
                ShowWindowAsync(window, SW_RESTORE) != 0,
                "Не удалось восстановить окно"
            );
        }
        if GetForegroundWindow() != window && SetForegroundWindow(window) == 0 {
            let mut flash = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd: window,
                dwFlags: FLASHW_TRAY,
                uCount: 3,
                dwTimeout: 0,
            };
            FlashWindowEx(&mut flash);
        }
    }
    Ok(())
}

thread_local! { static DIRTY: Cell<bool> = const { Cell::new(true) }; }

unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object == 0 && child == 0 {
        DIRTY.set(true);
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn read_badge(directory: &Path) -> (Option<String>, Option<u8>) {
    let Ok(bytes) = std::fs::read(directory.join("hutr-badge.json")) else {
        return (None, None);
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return (None, None);
    };
    let icon = value["icon"].as_str().map(str::to_owned);
    let color = value["iconColor"].as_u64().and_then(|v| u8::try_from(v).ok());
    (icon, color)
}

fn track(process: OwnedHandle, id: Uuid, name: &str, directory: PathBuf) -> anyhow::Result<()> {
    let handle = process.as_raw_handle();
    let pid = unsafe { GetProcessId(handle) };
    anyhow::ensure!(pid != 0, "Нет процесса Chromium");
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    let _com = Apartment;
    let (badge_icon, badge_color) = read_badge(&directory);
    let large = Icon::new(id, name, badge_icon.as_deref(), badge_color, 48)?;
    let small = Icon::new(id, name, badge_icon.as_deref(), badge_color, 16)?;
    let prefix = format!("{name}  ·  ");
    let label = format!("Hutr · {name}");
    let resource = icon::save(&directory, id, name, badge_icon.as_deref(), badge_color)
        .map_err(|error| {
            eprintln!("Не удалось сохранить значок группы Hutr: {error}");
        })
        .ok();
    let identity = app_id(id);
    let hooks = [EVENT_OBJECT_SHOW, EVENT_OBJECT_NAMECHANGE].map(|event| unsafe {
        SetWinEventHook(
            event,
            event,
            null_mut(),
            Some(changed),
            pid,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    });
    let interval = if hooks.iter().any(|hook| hook.is_null()) {
        500
    } else {
        3500
    };
    let mut tracked = HashSet::new();
    let mut reported = false;
    while unsafe { WaitForSingleObject(handle, 0) } == WAIT_TIMEOUT {
        if DIRTY.replace(false) {
            let current = windows_for(pid);
            tracked.retain(|w| current.contains(w));
            for &window in &current {
                let mut owner = 0;
                unsafe {
                    GetWindowThreadProcessId(window, &mut owner);
                }
                if owner != pid || unsafe { WaitForSingleObject(handle, 0) } != WAIT_TIMEOUT {
                    continue;
                }
                let title = caption(window);
                if !title.starts_with(&prefix) {
                    let text: Vec<_> = format!("{prefix}{title}")
                        .encode_utf16()
                        .chain([0])
                        .collect();
                    message(window, WM_SETTEXT, 0, text.as_ptr() as isize);
                }
                for (kind, icon) in [(ICON_BIG, &large), (ICON_SMALL, &small)] {
                    if message(window, WM_GETICON, kind as usize, 0) != Some(icon.0 as usize) {
                        message(window, WM_SETICON, kind as usize, icon.0 as isize);
                    }
                }
                if !tracked.contains(&window) {
                    match group(window, &identity, &label, resource.as_deref()) {
                        Ok(()) => {
                            tracked.insert(window);
                        }
                        Err(err) if !reported => {
                            eprintln!("Группировка окон Hutr недоступна: {err}");
                            reported = true;
                        }
                        Err(_) => {}
                    }
                }
            }
        }
        let status = unsafe {
            MsgWaitForMultipleObjectsEx(1, &handle, interval, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if status == WAIT_TIMEOUT {
            tracked.clear();
            DIRTY.set(true);
        } else if status == WAIT_OBJECT_0 + 1 {
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        } else {
            break;
        }
    }
    for hook in hooks {
        if !hook.is_null() {
            unsafe {
                UnhookWinEvent(hook);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../tests/unit/taskbar.rs"]
mod tests;
