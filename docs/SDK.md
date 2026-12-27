# Hutr SDK и MCP

Hutr предоставляет отдельный headless-демон `hutr-daemon` (без GUI-зависимостей), локальный/сетевой HTTP API для профилей, куки, вкладок, сценариев и CDP, WebDriver для Selenium и MCP через стандартный ввод-вывод для агентов.

| Задача | Интерфейс |
| --- | --- |
| Запустить только движок и API без окна лаунчера | `hutr-daemon --serve-only` (или Docker) |
| Выбрать/создать профиль (в т.ч. `ios`/`android`), куки, вкладки, сценарии, CDP | Python `Hutr` (`pip install ./sdk/python`), Rust `hutr_sdk::Client` или любой из клиентов в [`sdk/`](../sdk/README.md) |
| Открыть URL, работать с DOM через Selenium | Python `Hutr.driver()` (`pip install "./sdk/python[selenium]"`) |
| Дать нейросети доступ к открытой вкладке или профилям | MCP (`hutr-daemon --mcp` или **Настройки → MCP**) |

## Поддерживаемые языки

Готовые клиенты без лишних внешних зависимостей находятся в [`sdk/`](../sdk/README.md):

| Язык | Документация | Быстрый старт |
| --- | --- | --- |
| Rust | [`crates/hutr-sdk/README.md`](../crates/hutr-sdk/README.md) | `Client::from_env()` |
| Python | [`sdk/python/README.md`](../sdk/python/README.md) | `pip install ./sdk/python` (опц. `[selenium]`) |
| JavaScript / TS | [`sdk/js/README.md`](../sdk/js/README.md) | `npm install ./sdk/js` |
| Go | [`sdk/go/README.md`](../sdk/go/README.md) | `go get github.com/okeydw/Hutr-Browser/sdk/go` |
| C# / .NET | [`sdk/csharp/README.md`](../sdk/csharp/README.md) | `dotnet build sdk/csharp/Hutr.Sdk.csproj` |
| C | [`sdk/c/README.md`](../sdk/c/README.md) | `cmake -S sdk/c -B build-c` |
| C++ | [`sdk/cpp/README.md`](../sdk/cpp/README.md) | `cmake -S sdk/cpp -B build-cpp` |
| Ruby | [`sdk/ruby/README.md`](../sdk/ruby/README.md) | `gem build sdk/ruby/hutr-sdk.gemspec` |
| Bash | [`sdk/bash/README.md`](../sdk/bash/README.md) | `source sdk/bash/hutr.sh` или CLI |

### Краткие примеры для остальных языков

JavaScript:

```js
import { Hutr } from "hutr-sdk";
const app = Hutr.fromEnv();
console.log(await app.listProfiles());
```

Go:

```go
client, err := hutr.FromEnv()
profiles, err := client.ListProfiles(ctx)
```

C#:

```csharp
using var client = HutrClient.FromEnv();
var profiles = await client.ListProfilesAsync();
```

C:

```c
hutr_client_t *client = hutr_client_from_env();
hutr_response_t resp;
hutr_list_profiles(client, &resp);
hutr_response_free(&resp);
hutr_client_destroy(client);
```

C++:

```cpp
auto client = hutr::Client::from_env();
std::cout << client.list_profiles() << "\n";
```

Ruby:

```ruby
app = Hutr::Client.from_env
puts app.list_profiles
```

Bash:

```bash
./sdk/bash/hutr.sh list-profiles
```

## Автономный демон `hutr-daemon`

Бинарник `apps/hutr-daemon` собирается без `hutr-ui` и запускает только менеджер профилей, HTTP API, WebDriver и MCP:

```bash
cargo build --release --locked -p hutr-daemon --bin hutr-daemon
./target/release/hutr-daemon --serve-only
```

Поддерживаемые флаги:
- `--serve-only` — фоновый HTTP API и WebDriver до `SIGINT`/`SIGTERM` (режим по умолчанию).
- `--serve-stdio` — жизненный цикл привязан к `stdin` родительского процесса.
- `--mcp` — запуск MCP-сервера поверх `stdin`/`stdout`.
- `--engine-path` — показать путь к найденному Chromium.
- `--check-isolation` — проверить окружение изоляции.
- `--import-isolated-image <oci-archive>` — импорт OCI-образа Chromium.
- `--export-python-sdk <new-hutr.py>` — выгрузить встроенный `hutr.py`.
- `--version` / `--help` — версия и справка.

Переменные окружения:
- `HUTR_BIND` — адрес прослушивания (по умолчанию `127.0.0.1`; для контейнера — `0.0.0.0`).
- `HUTR_PORT` — порт (по умолчанию `0` — случайный свободный порт).
- `HUTR_TOKEN` — фиксированный Bearer-токен (ровно 64 символа `[0-9a-f]`); если не задан, генерируется автоматически и выводится в строке запуска.
- `HUTR_DATA_DIR` — каталог профилей и базы SQLite.
- `HUTR_HEADLESS` — `1` по умолчанию для `hutr-daemon`, `0` для видимого окна Chromium.
- `HUTR_MAX_PROFILES` — лимит одновременных профилей (`1`–`50`, по умолчанию `5`).
- `HUTR_CHROMIUM` — путь к бинарнику Chromium.

## Docker

```bash
docker compose up -d --build
```

По умолчанию порт проброшен только на `127.0.0.1:47777` с `shm_size: 2gb` и томом `./data:/data`. Для фиксированного токена задайте `HUTR_TOKEN` (64 hex-символа) в окружении перед запуском.

## Python

Базовый SDK не требует сторонних пакетов. Selenium ставится опционально для `app.driver()`:

```bash
pip install ./sdk/python
pip install "./sdk/python[selenium]"
```

Также клиент можно выгрузить из бинарника:

```powershell
.\target\release\hutr-daemon.exe --export-python-sdk hutr.py
```

```python
from hutr import Hutr

with Hutr.launch("hutr-daemon", data_dir="./data") as app:
    profile_id = app.quick_create_profile(name="Mobile", browser="chrome", os="android")
    app.start_profile(profile_id, headless=True)
    app.open_tab(profile_id, "https://example.com")
    tabs = app.list_tabs(profile_id)
    title = app.cdp_call(profile_id, "Runtime.evaluate", {"expression": "document.title"})
    cookies = app.get_cookies(profile_id)
```

Для подключения к удалённому хосту/контейнеру передайте `allow_remote=True` (или `HUTR_ALLOW_REMOTE=1` при использовании `Hutr.from_env()`):

```python
app = Hutr("http://host:47777", token, allow_remote=True)
```

| Операция | Вызов |
| --- | --- |
| Быстрый профиль с антидетектом (`windows`, `macos`, `linux`, `android`, `ios`) | `app.quick_create_profile(browser="safari", os="ios")` |
| Дублировать / удалить профиль | `app.duplicate_profile(id)` / `app.delete_profile(id, wipe_disk=True)` |
| Найти / создать профиль | `app.list_profiles()`, `app.profile_catalog(query="имя")`, `app.create_profile(...)` |
| Куки | `app.get_cookies(id)`, `app.import_cookies_text(id, text)`, `app.export_cookies(id, fmt="netscape")`, `app.clear_cookies(id)` |
| Прогрев куки | `app.cookie_robot(id, ["https://example.com"], dwell_secs=4)` |
| Вкладки | `app.list_tabs(id)`, `app.open_tab(id, url)`, `app.activate_tab(id, tab)`, `app.close_tab(id, tab)` |
| Плавный курсор / шаг / CDP | `app.move_cursor(id, selector="#btn", click=True)`, `app.execute(id, step)`, `app.cdp_call(id, "Page.captureScreenshot", {})` |
| Проверка прокси | `app.check_proxy(proxy_id)`, `app.probe_proxy_ip(proxy_id)` |
| Selenium WebDriver | `with app.driver(profile_id) as driver:` |
| Сценарии и журнал | `app.save_scenario(...)`, `app.run_scenario(...)`, `app.get_run(...)`, `app.journal(...)` |
| Произвольный RPC | `app.call("method_name", ...)` |

## Rust

Добавьте `hutr-sdk` из репозитория через Cargo:

```toml
[dependencies]
anyhow = "1"
hutr-sdk = { path = "путь-к-Hutr-Browser/crates/hutr-sdk" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use hutr_sdk::Client;
use serde_json::json;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let origin = std::env::var("HUTR_ORIGIN")?;
    let token = std::env::var("HUTR_TOKEN")?;
    let app = Client::new(&origin, token)?;
    for profile in app.list_profiles().await? {
        println!("{} {}", profile.id, profile.name);
        let title = app
            .cdp_call(
                profile.id,
                None,
                "Runtime.evaluate",
                json!({"expression": "document.title"}),
            )
            .await?;
        println!("{title}");
    }
    Ok(())
}
```

Для `operatingSystem` доступны `windows`, `macos`, `linux`, `android`, `ios` и `null` для штатных значений Chromium.

## Нейросеть через MCP

1. Откройте нужную HTTP(S)-страницу в обычном окне профиля. Для изолированного профиля выберите **Окно Chromium**.
2. Откройте **Настройки → MCP**, включите отображение нужного профиля и нажмите **Показать открытые вкладки** (или запустите `hutr-daemon --mcp` с `HUTR_DATA_DIR`).
3. Сверьте профиль, заголовок и адрес вкладки. Нажмите **Разрешить доступ**, затем **Скопировать доступ**. Добавьте скопированную stdio-конфигурацию в MCP-клиент.
4. Агент вызывает `browser_snapshot`, берёт ссылку `ref` на элемент и передаёт её нужному инструменту (`browser_click`, `browser_type` и т.д.). После изменения страницы запрашивается новый снимок.
5. Для отзыва доступа используйте **Отключить** в Hutr или `browser_release`.

Примеры проверок в репозитории — [Python SDK](../tests/smoke/smoke-python-sdk.py), [WebDriver](../tests/smoke/smoke-webdriver.py) и [MCP](../tests/smoke/smoke-mcp-client.py).
