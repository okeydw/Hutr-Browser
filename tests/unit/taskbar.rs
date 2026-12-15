use super::*;

#[test]
fn separate_identity_and_safe_title() {
    let id = Uuid::new_v4();
    assert_eq!(app_id(id), format!("Hutr.Profile.{}", id.simple()));
    assert_ne!(app_id(id), app_id(Uuid::new_v4()));
    assert_eq!(profile_title(" Рабочая\n\0почта "), "Рабочаяпочта");
    assert_eq!(profile_title(" "), "Hutr");
}

use super::super::{find_chromium, Browser, BrowserChild};
use crate::model::ProfileSettings;
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::os::windows::ffi::OsStrExt;
use std::time::Duration;

async fn process_id(browser: &Browser) -> u32 {
    let child = browser.child.lock().await;
    let Some(BrowserChild::Native(child)) = child.as_ref() else {
        panic!()
    };
    unsafe { GetProcessId(child.handle().as_raw_handle()) }
}

async fn inspect(pid: u32, name: &str, id: Uuid, count: usize, title: &str) -> Result<usize> {
    let mut last = String::new();
    for _ in 0..45 {
        tokio::time::sleep(Duration::from_millis(120)).await;
        let mut icons = HashSet::new();
        let mut matches = 0;
        let mut has_title = false;
        last.clear();
        for window in windows_for(pid) {
            let store = property_store(window)?;
            let actual = unsafe { store.GetValue(&APP_ID)? }.to_string();
            let label = unsafe { store.GetValue(&GROUP_LABEL)? }.to_string();
            let resource = unsafe { store.GetValue(&GROUP_ICON)? }.to_string();
            let text = caption(window);
            let icon = message(window, WM_GETICON, ICON_BIG as usize, 0).unwrap_or_default();
            let small = message(window, WM_GETICON, ICON_SMALL as usize, 0).unwrap_or_default();
            last.push_str(&format!(
                "{actual:?}, {text:?}, {label:?}, {resource:?}, icons {icon} {small} "
            ));
            if actual == app_id(id)
                && label == format!("Hutr · {name}")
                && resource.ends_with(&format!(r"{id}\hutr-profile.ico,0"))
                && resource
                    .strip_suffix(",0")
                    .is_some_and(|p| Path::new(p).is_file())
                && text.starts_with(&format!("{name}  ·  "))
                && text.matches(name).count() == 1
                && icon != 0
                && small != 0
            {
                matches += 1;
                has_title |= text.contains(title);
                icons.insert(icon);
            }
        }
        if matches == count && has_title && icons.len() == 1 {
            return Ok(*icons.iter().next().unwrap());
        }
    }
    anyhow::bail!("Expected {count} windows for {name} with {title}, got {last}")
}

#[tokio::test]
#[ignore = "opens two temporary Chromium profiles on the Windows desktop"]
async fn windows_follow_profile() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    let _com = Apartment;
    let engine = find_chromium()?;
    let root = tempfile::tempdir()?;
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let first = "Рабочая почта";
    let second = "Проект 2";
    let launch = async |id: Uuid, name: &str| {
        let settings = ProfileSettings {
            name: name.into(),
            ..Default::default()
        };
        Browser::start(
            &engine,
            &root.path().join(id.to_string()),
            root.path(),
            &settings,
            &[],
            None,
            false,
        )
        .await
    };
    let one = launch(a, first)
        .await
        .context("Не запущен первый профиль")?;
    let two = match launch(b, second).await {
        Ok(browser) => browser,
        Err(error) => {
            one.stop().await;
            return Err(error.context("Не запущен второй профиль"));
        }
    };
    let result = async {
        let pid = process_id(&one).await;
        let other = process_id(&two).await;
        let first_icon = inspect(pid, first, a, 1, "").await?;
        let second_icon = inspect(other, second, b, 1, "").await?;
        for id in [a, b] {
            let path = root.path().join(id.to_string()).join("hutr-profile.ico");
            let file = path
                .as_os_str()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>();
            let loaded = unsafe {
                LoadImageW(
                    null_mut(),
                    file.as_ptr(),
                    IMAGE_ICON,
                    32,
                    32,
                    LR_LOADFROMFILE,
                )
            };
            ensure!(!loaded.is_null(), "Windows could not read the taskbar icon");
            unsafe {
                DestroyIcon(loaded);
            }
        }
        ensure!(
            first_icon != second_icon,
            "Both profiles have the same window icon"
        );
        let tab = one
            .tab(None)
            .await
            .context("Недоступна исходная вкладка первого профиля")?;
        one.eval(&tab, "document.title='Входящие'; true", None)
            .await?;
        ensure!(inspect(pid, first, a, 1, "Входящие").await? == first_icon);
        let target = one
            .cdp
            .call(None, "Target.createTarget", json!({"url":"about:blank"}))
            .await?;
        let new_tab = one
            .tab(target["targetId"].as_str())
            .await
            .context("Недоступна вторая вкладка первого профиля")?;
        one.eval(&new_tab, "document.title='Архив'; true", None)
            .await?;
        ensure!(inspect(pid, first, a, 1, "Архив").await? == first_icon);
        one.cdp
            .call(
                None,
                "Target.createTarget",
                json!({"url":"about:blank","newWindow":true}),
            )
            .await?;
        ensure!(inspect(pid, first, a, 2, "Архив").await? == first_icon);
        tokio::time::sleep(Duration::from_secs(4)).await;
        ensure!(inspect(pid, first, a, 2, "Архив").await? == first_icon);
        ensure!(inspect(other, second, b, 1, "").await? == second_icon);
        Ok(())
    }
    .await;
    one.stop().await;
    two.stop().await;
    result
}
