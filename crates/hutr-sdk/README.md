# hutr-sdk (Rust)

Асинхронный клиент для HTTP API Hutr Browser и `hutr-daemon`.

## Подключение

```toml
[dependencies]
anyhow = "1"
hutr-sdk = { path = "путь-к-Hutr-Browser/crates/hutr-sdk" }
serde_json = "1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

## Подключение к API

- `Client::new(origin, token)` — проверяет, что `origin` имеет вид `http://127.0.0.1:<порт>` без учётных данных и без прокси.
- `Client::from_env()` — читает `HUTR_ORIGIN` и `HUTR_TOKEN`.

## Пример

```rust
use hutr_sdk::{Client, CookieFormat, QuickProfileSpec};
use serde_json::json;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let app = Client::from_env()?;
    let id = app
        .quick_create_profile(&QuickProfileSpec {
            name: Some("Mobile iOS".into()),
            browser: Some("safari".into()),
            os: Some("ios".into()),
            folder: None,
            disposable: false,
        })
        .await?;
    app.start_headless(id).await?;
    app.open_tab(id, Some("https://example.com"), false).await?;
    let tabs = app.list_tabs(id).await?;
    let title = app
        .cdp_call(
            id,
            None,
            "Runtime.evaluate",
            json!({"expression": "document.title"}),
        )
        .await?;
    let cookies_json = app.export_cookies(id, CookieFormat::Json).await?;
    println!("{tabs}\n{title}\n{cookies_json}");
    app.stop(id).await?;
    Ok(())
}
```

## Поток событий (SSE)

`app.events().await?` возвращает `reqwest::Response` для чтения Server-Sent Events с `/api/v1/events` (заголовок `Authorization: Bearer <token>` подставляется автоматически).

## Основные методы

| Группа | Методы |
| --- | --- |
| Подключение и RPC | `new`, `from_env`, `call`, `state`, `events` |
| Профили | `list_profiles`, `profile_catalog`, `create_profile`, `create_profile_with`, `quick_create_profile`, `duplicate_profile`, `copy_profile`, `delete_profile`, `organize_profiles`, `archive_profiles`, `restore_profiles`, `profile_startup`, `update_startup`, `export_profile_startup`, `import_profile_startup` |
| Запуск и остановка | `start`, `start_headless`, `stop`, `stop_instance`, `start_batch`, `start_batch_with_inputs`, `stop_batch` |
| Расширения | `profile_extensions`, `set_profile_extensions`, `patch_profile_extensions` |
| Пресеты | `list_presets`, `create_preset`, `preset_startup`, `update_preset`, `delete_preset`, `export_preset_startup`, `import_startup_preset` |
| Куки | `get_cookies`, `import_cookies_text`, `export_cookies`, `clear_cookies`, `cookie_robot` |
| Вкладки и управление | `list_tabs`, `open_tab`, `activate_tab`, `close_tab`, `execute`, `move_cursor`, `cdp_call` |
| Сценарии и операции | `list_scenarios`, `save_scenario`, `run`, `run_scenario`, `run_scenario_with_inputs`, `get_run`, `control`, `submit_operation`, `get_operation`, `cancel_start_batch` |
| Прокси и журнал | `check_proxy`, `probe_proxy_ip`, `journal` |

## Проверка

```bash
cargo test -p hutr-sdk --locked --offline
```
