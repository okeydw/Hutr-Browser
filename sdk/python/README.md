# hutr-sdk (Python)

Python-клиент (3.10+) для управления профилями, сессиями, куки, вкладками, сценариями и CDP в Hutr Browser и `hutr-daemon`. Базовый клиент не требует сторонних пакетов; `selenium` подключается опционально.

## Установка

```bash
pip install ./sdk/python
pip install "./sdk/python[selenium]"
```

Также модуль можно выгрузить напрямую из бинарника:

```powershell
.\target\release\hutr-daemon.exe --export-python-sdk hutr.py
```

## Подключение и запуск

- `Hutr.launch(executable, data_dir=..., headless=True, launcher=False)` — поднимает процесс с `--serve-stdio`, читает адрес и токен, завершает процесс при выходе из `with`.
- `Hutr(origin, token, allow_remote=False)` — подключение к уже запущенному API.
- `Hutr.from_env(allow_remote=None)` — читает `HUTR_ORIGIN`, `HUTR_TOKEN` и `HUTR_ALLOW_REMOTE`.

Для удалённого хоста или Docker (`HUTR_BIND=0.0.0.0`):

```python
app = Hutr("http://host:47777", token, allow_remote=True)
```

## Пример

```python
from hutr import Hutr, HutrError

with Hutr.launch("hutr-daemon", data_dir="./data", headless=True) as app:
    profile_id = app.quick_create_profile(name="Mobile", browser="chrome", os="android")
    app.start_profile(profile_id, headless=True)
    app.open_tab(profile_id, "https://example.com")
    tabs = app.list_tabs(profile_id)
    title = app.cdp_call(profile_id, "Runtime.evaluate", {"expression": "document.title"})
    cookies = app.get_cookies(profile_id)
    print(tabs, title, len(cookies))
    try:
        app.call("unknown_method")
    except HutrError as err:
        print(err)
```

Работа через Selenium WebDriver (после установки `hutr-sdk[selenium]`):

```python
from hutr import Hutr
from selenium.webdriver.common.by import By

with Hutr.launch("hutr-daemon", data_dir="./data") as app:
    profile_id = app.create_profile("Selenium", runtime="local")
    with app.driver(profile_id) as driver:
        driver.get("https://example.com")
        print(driver.find_element(By.TAG_NAME, "h1").text)
```

## Справочник методов

| Группа | Методы |
| --- | --- |
| Подключение и RPC | `launch`, `from_env`, `call` |
| Профили | `list_profiles`, `profile_catalog`, `create_profile`, `quick_create_profile`, `duplicate_profile`, `copy_profile`, `delete_profile`, `organize_profiles`, `archive_profiles`, `restore_profiles`, `profile_startup`, `update_startup`, `export_profile_startup`, `import_profile_startup` |
| Запуск и остановка | `start_profile`, `stop_profile`, `open_profile`, `start_batch`, `stop_batch` |
| Расширения | `profile_extensions`, `set_profile_extensions`, `patch_profile_extensions` |
| Пресеты | `list_presets`, `create_preset`, `preset_startup`, `update_preset`, `delete_preset`, `export_preset_startup`, `import_startup_preset` |
| Куки | `get_cookies`, `import_cookies_text`, `export_cookies(id, fmt="json")`, `clear_cookies`, `cookie_robot` |
| Вкладки и управление | `list_tabs`, `open_tab`, `activate_tab`, `close_tab`, `execute`, `move_cursor`, `cdp_call`, `check`, `driver` |
| Сценарии и операции | `list_scenarios`, `save_scenario`, `run_scenario`, `get_run`, `control_run`, `submit_operation`, `get_operation`, `wait_operation`, `cancel_start_batch` |
| Прокси и журнал | `check_proxy`, `probe_proxy_ip`, `journal` |

Значения `browser`: `chrome`, `edge`, `safari`, `firefox`. Значения `os`: `windows`, `macos`, `linux`, `android`, `ios`.

## Проверка

```bash
py -3 -m py_compile sdk/python/hutr.py
```
