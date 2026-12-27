# hutr-sdk (Ruby)

Ruby 3.0+ gem на стандартной библиотеке (`net/http`, `json`, `open3`, `uri`) без внешних зависимостей.

## Установка

```bash
gem build sdk/ruby/hutr-sdk.gemspec
gem install hutr-sdk-1.4.3.gem
```

Либо подключите напрямую из репозитория:

```ruby
require_relative "sdk/ruby/lib/hutr"
```

## Подключение и запуск

- `Hutr::Client.launch(executable, data_dir: nil, headless: true, launcher: false) { |app| ... }` — запускает `--serve-stdio`, с блоком автоматически закрывает процесс.
- `Hutr::Client.new(origin, token, allow_remote: false)` — по умолчанию разрешён только `http://127.0.0.1:<порт>`.
- `Hutr::Client.from_env(allow_remote: nil)` — читает `HUTR_ORIGIN`, `HUTR_TOKEN` и `HUTR_ALLOW_REMOTE`.

## Пример

```ruby
require "hutr"

Hutr::Client.launch("hutr-daemon", data_dir: "./data", headless: true) do |app|
  id = app.quick_create_profile(name: "iOS", os: "ios", browser: "safari")
  app.start_profile(id, headless: true)
  app.open_tab(id, "https://example.com")
  puts app.list_tabs(id)
  puts app.cdp_call(id, "Runtime.evaluate", params: { expression: "document.title" })
  puts app.get_cookies(id)
rescue Hutr::Error => e
  warn "HTTP #{e.status}: #{e.message}"
end
```

## Справочник методов

| Группа | Методы |
| --- | --- |
| Подключение и RPC | `launch`, `from_env`, `close`, `call` |
| Профили | `list_profiles`, `create_profile`, `quick_create_profile`, `duplicate_profile`, `delete_profile` |
| Запуск | `start_profile`, `stop_profile` |
| Пресеты | `list_presets`, `create_preset` |
| Куки | `get_cookies`, `import_cookies_text`, `export_cookies`, `clear_cookies`, `cookie_robot` |
| Вкладки и управление | `list_tabs`, `open_tab`, `activate_tab`, `close_tab`, `execute`, `move_cursor`, `cdp_call` |
| Сценарии | `save_scenario`, `run_scenario`, `get_run` |
| Прокси и журнал | `check_proxy`, `probe_proxy_ip`, `journal` |

## Проверка

```bash
ruby sdk/ruby/test/hutr_test.rb
```
