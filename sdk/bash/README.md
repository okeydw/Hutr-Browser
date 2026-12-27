# hutr-sdk (Bash)

Библиотека и CLI-обёртка на Bash без обязательных зависимостей кроме `curl` (если установлен `jq`, он используется для экранирования JSON-строк).

## CLI-режим

```bash
export HUTR_ORIGIN="http://127.0.0.1:47777"
export HUTR_TOKEN="<64-hex-token>"

./sdk/bash/hutr.sh list-profiles
./sdk/bash/hutr.sh quick-create android chrome "Mobile"
./sdk/bash/hutr.sh start <profile-id> true
./sdk/bash/hutr.sh open-tab <profile-id> "https://example.com"
./sdk/bash/hutr.sh list-tabs <profile-id>
./sdk/bash/hutr.sh get-cookies <profile-id>
./sdk/bash/hutr.sh cdp <profile-id> "Runtime.evaluate" '{"expression":"document.title"}'
./sdk/bash/hutr.sh stop <profile-id>
./sdk/bash/hutr.sh call '{"method":"list_presets"}'
```

## Режим библиотеки (`source`)

```bash
source sdk/bash/hutr.sh
hutr_launch ./target/release/hutr-daemon ./data 1
trap hutr_stop_daemon EXIT

hutr_quick_create_profile ios safari "iPhone"
hutr_list_profiles
```

Для подключения к уже работающему серверу:

```bash
source sdk/bash/hutr.sh
hutr_init "http://127.0.0.1:47777" "<64-hex-token>"
hutr_list_profiles
```

## Справочник функций

| Группа | Функции |
| --- | --- |
| Жизненный цикл | `hutr_init`, `hutr_launch`, `hutr_stop_daemon`, `hutr_call` |
| Профили | `hutr_list_profiles`, `hutr_create_profile`, `hutr_quick_create_profile`, `hutr_duplicate_profile`, `hutr_delete_profile` |
| Запуск | `hutr_start_profile`, `hutr_stop_profile` |
| Пресеты | `hutr_list_presets` |
| Куки | `hutr_get_cookies`, `hutr_import_cookies_text`, `hutr_export_cookies`, `hutr_clear_cookies` |
| Вкладки и CDP | `hutr_list_tabs`, `hutr_open_tab`, `hutr_activate_tab`, `hutr_close_tab`, `hutr_cdp_call` |
| Прокси и журнал | `hutr_check_proxy`, `hutr_probe_proxy_ip`, `hutr_journal` |
| Утилиты | `hutr_json_escape` |

## Проверка синтаксиса

```bash
bash -n sdk/bash/hutr.sh
```
