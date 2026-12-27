# Hutr Browser SDKs

Клиенты для всех 9 языков работают с единым JSON RPC API (`POST /api/v1` с заголовком `Authorization: Bearer <token>`) автономного демона `hutr-daemon` и десктопного `hutr-browser`.

## Каталог SDK

| Язык | Каталог и документация | Зависимости | Особенности |
| --- | --- | --- | --- |
| Rust | [`crates/hutr-sdk/README.md`](../crates/hutr-sdk/README.md) | workspace | `Client::from_env()`, полный async-API, `cdp_call`, SSE-события |
| Python | [`sdk/python/README.md`](./python/README.md) | нет (`selenium` опционально) | `pip install ./sdk/python`, `Hutr.launch()`, `allow_remote`, WebDriver |
| JavaScript / TS | [`sdk/js/README.md`](./js/README.md) | нет (Node.js 18+) | ESM + `index.d.ts`, `Hutr.launch()`, `allowRemote`, `cdpCall` |
| Go | [`sdk/go/README.md`](./go/README.md) | только stdlib | `go.mod` (`go 1.22`), `Launch`, `FromEnv`, `CdpCall`, `httptest`-тесты |
| C# / .NET | [`sdk/csharp/README.md`](./csharp/README.md) | только .NET 8 BCL | `Hutr.Sdk.csproj`, `HutrClient`, `LaunchAsync`, `CdpCallAsync` |
| C | [`sdk/c/README.md`](./c/README.md) | нет (POSIX / Winsock2) | C11, `CMakeLists.txt`, поддержка `Content-Length` и `chunked` |
| C++ | [`sdk/cpp/README.md`](./cpp/README.md) | нет (обёртка над `sdk/c`) | header-only C++17 RAII `hutr::Client` |
| Ruby | [`sdk/ruby/README.md`](./ruby/README.md) | только stdlib | `hutr-sdk.gemspec`, `Hutr::Client.launch`, `cdp_call` |
| Bash | [`sdk/bash/README.md`](./bash/README.md) | `curl` (`jq` опционально) | библиотека для `source` и прямой CLI-режим |

## Общий протокол HTTP API

- **Endpoint**: `POST /api/v1`
- **Заголовки**:
  - `Authorization: Bearer <64-hex-token>`
  - `Content-Type: application/json`
- **Тело запроса**: JSON-объект с обязательным полем `"method"` и параметрами метода.
- **Успешный ответ**: HTTP `200`, JSON-объект.
- **Ошибка**: HTTP `400` / `401` / `403`, JSON-объект вида `{"error": "описание"}`.
- **Редиректы**: запрещены всеми клиентами.
- **По умолчанию разрешён только loopback (`http://127.0.0.1:<port>`)**. Для подключения к удалённому хосту или Docker-контейнеру включите режим удалённого подключения (`allow_remote=True` / `allowRemote: true` / `AllowRemote: true` / `allow_remote = 1` или `HUTR_ALLOW_REMOTE=1`).

## Переменные окружения

### Сервер (`hutr-daemon` / `hutr-browser`)

| Переменная | По умолчанию | Назначение |
| --- | --- | --- |
| `HUTR_BIND` | `127.0.0.1` | IP-адрес прослушивания (`0.0.0.0` для Docker) |
| `HUTR_PORT` | `0` | Порт (`0` — случайный свободный порт) |
| `HUTR_TOKEN` | случайный | Фиксированный токен из 64 символов `[0-9a-f]` |
| `HUTR_DATA_DIR` | платформенный каталог | Каталог базы SQLite и данных профилей |
| `HUTR_HEADLESS` | `1` (daemon) / `0` (desktop) | Запуск Chromium без окна (`1`) или с окном (`0`) |
| `HUTR_MAX_PROFILES` | `5` | Лимит одновременно открытых профилей (`1`–`50`) |
| `HUTR_CHROMIUM` | автопоиск | Путь к исполняемому файлу Chromium |

### Клиенты SDK

| Переменная | Назначение |
| --- | --- |
| `HUTR_ORIGIN` | Адрес API, например `http://127.0.0.1:47777` |
| `HUTR_TOKEN` | Bearer-токен из 64 lowercase-hex символов |
| `HUTR_ALLOW_REMOTE` | `1` разрешает подключение не к `127.0.0.1` (и `https://`) |

## Основные методы `/api/v1`

| Метод | Параметры | Возвращает |
| --- | --- | --- |
| `list_profiles` | — | `{"profiles": [...]}` |
| `profile_catalog` | `filter` | `{"profiles": [...]}` |
| `save` | `entity` (`"profile"`/`"preset"`/`"scenario"`), `id` (опц.), `value` | `{"id": "<uuid>"}` |
| `quick_create_profile` | `spec` (`name`, `browser`, `os`: `windows`/`macos`/`linux`/`android`/`ios`, `folder`, `disposable`) | `{"id": "<uuid>"}` |
| `duplicate_profile` | `id` | `{"id": "<uuid>"}` |
| `delete_profile` | `id`, `wipeDisk` | `{"id": "<uuid>"}` |
| `start` | `id`, `headless` (опц.) | данные запуска |
| `stop` | `id` | статус остановки |
| `start_batch` | `ids`, `scenario` (опц.), `inputs` (опц.) | `{"profiles": [...]}` |
| `stop_batch` | `targets` | `{"profiles": [...]}` |
| `list_presets` | — | `{"presets": [...]}` |
| `create_preset` | `name`, `changes` | `{"id": "<uuid>"}` |
| `get_cookies` | `id` | `{"cookies": [...]}` |
| `import_cookies_text` | `id`, `text` | `{"imported": <n>}` |
| `export_cookies` | `id`, `format` (`"json"`/`"netscape"`) | `{"data": "..."}` |
| `clear_cookies` | `id` | `{"cleared": true}` |
| `cookie_robot` | `id`, `spec` (`urls`, `dwellSecs`, `headless`, `closeAfter`) | результат обхода |
| `list_tabs` | `id` | `{"tabs": [...]}` |
| `open_tab` | `id`, `url` (опц.), `background` | данные вкладки |
| `activate_tab` | `id`, `tab` | статус |
| `close_tab` | `id`, `tab` | статус |
| `execute` | `id`, `tab` (опц.), `step` | результат шага |
| `move_cursor` | `id`, `spec` (`selector`/`x`/`y`, `fromX`/`fromY`, `durationMs`, `click`, `scrollY`, `showCursor`, `tab`) | результат движения |
| `cdp_call` | `id`, `tab` (опц., `"browser"` для уровня браузера), `cdpMethod`, `params` | ответ CDP |
| `run` | `id`, `scenario`, `tab` (опц.), `inputs` | `{"id": "<run-uuid>"}` |
| `get_run` | `id`, `waitMs` | снимок прогона |
| `check_proxy` | `id` | статус прокси |
| `probe_proxy_ip` | `id` | `ip`, `country`, `latencyMs`, `suggestedTimezone`, `suggestedLocale` |
| `journal` | `filter` | `{"events": [...], "incomplete": bool}` |
