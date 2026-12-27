# hutr-sdk

Python-клиент для управления профилями, сессиями, куки, вкладками, сценариями и CDP в Hutr Browser и `hutr-daemon`.

## Установка

Базовый клиент (без внешних зависимостей):

```bash
pip install ./sdk/python
```

С поддержкой Selenium WebDriver (`app.driver()`):

```bash
pip install "./sdk/python[selenium]"
```

## Использование

```python
from hutr import Hutr

with Hutr.launch("hutr-daemon", data_dir="./data") as app:
    profile_id = app.quick_create_profile(os="android", browser="chrome")
    app.start_profile(profile_id, headless=True)
    app.open_tab(profile_id, "https://example.com")
    tabs = app.list_tabs(profile_id)
    result = app.cdp_call(profile_id, "Runtime.evaluate", {"expression": "document.title"})
    cookies = app.get_cookies(profile_id)
```

Для подключения к удалённому контейнеру/хосту (`HUTR_BIND=0.0.0.0`):

```python
app = Hutr("http://host:47777", token, allow_remote=True)
```
