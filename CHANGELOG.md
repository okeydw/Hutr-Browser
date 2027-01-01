# История изменений Hutr Browser

## v1.4.8

- Добавлена вкладка **Настройки → О программе** с диагностикой (версия, тип сборки и установщика, подробная версия ОС, CPU/ОЗУ/диски, движки Chromium и системный Google Chrome, размеры хранилища, `hutr.log` / `hutr-setup.log` с маскировкой секретов) и кнопками «Скопировать диагностику» / «Сохранить отчёт…».
- Вкладка **Настройки → Хранилище** дополнена выборочным выбором путей для основного каталога данных и 7 категорий (`profiles`, `workspaces`, `engines`, `media`, `screenshots`, `extensions`, `vault`) с безопасным переносом (проверка места, прогресс, `VACUUM INTO`-бэкап SQLite, опциональное удаление старых файлов и сброс по умолчанию).

## v1.4.7

- Исправлено падение вкладок (`Crashpad_NotConnectedToHandler` / CDP `errorCode: -36861`) в Chromium 156 на сайтах с `blob:` Web Worker'ами (включая Cloudflare Turnstile): в `fingerprint.js` проверка `globalThis.location` для `diagnostics.html` теперь пропускается внутри `WorkerGlobalScope`.
- Добавлен модульный тест `fingerprint_script_guards_location_in_workers` для защиты от регрессий.
- Обновлён переносимый скил `docs/hutr-browser-skill/SKILL.md` под возможности и диагностику `v1.4.6`+.

## v1.4.6

- Исправлен тихий краш при запуске `Hutr.app` на macOS (фильтрация флага `-psn_*` от Finder/LaunchServices), добавлена запись логов запуска/паник (`~/Library/Logs/Hutr Browser/hutr.log`, `%LOCALAPPDATA%\hutr-browser\hutr.log`) и нативное окно ошибок на macOS.
- Улучшена сборка macOS: добавлены `hutr-daemon`, Retina-иконка `AppIcon.icns`, расширенный `Info.plist`, обязательная ad-hoc подпись `codesign`, smoke-тест `.app` и `.dmg` с ярлыком `Applications` и инструкцией.
- Полностью переработан установщик Windows (`Hutr-Full-Setup.exe` + MSI): современный тёмный GUI с выбором папки установки, ярлыком на рабочем столе, проверкой запущенного `hutr-browser.exe`, прогресс-баром SHA-256, логом `%TEMP%\hutr-setup.log`, флагом `--silent` и фирменными иконками.

## v1.4.5

- Устранены утечки JS-подмены для входа в Google-аккаунт: свойства `navigator` патчатся только на прототипах, убран глобальный символ `Symbol.for(...)`, `navigator.userAgentData` сохраняет прототип `NavigatorUAData`, а `Function.prototype.toString` маскируется лениво.
- Для профилей Chrome (кроме iOS) сохраняется заголовок `X-Client-Data`, все флаги `--disable-blink-features` объединяются в один аргумент без дублей, а CDP-аттач не включает лишний `Page.enable` и `waitForDebuggerOnStart` без переопределений эмуляции.
- Добавлен выбор системного Google Chrome в настройках движка профиля и режим «Чистый запуск без CDP (вход в Google)» в интерфейсе, RPC (`start_clean_auth`) и MCP (`launch_clean_auth`).

## v1.4.4

- Исправлена паника Tokio (`Cannot start a runtime from within a runtime`) при вызове `move_cursor` и других RPC-инструментов через `hutr-browser --mcp` и `hutr-daemon --mcp`.
- Режим `--mcp` теперь запускается без лишнего внешнего Tokio runtime, а `hutr-mcp` безопасно работает даже при вызове из уже активного async-контекста.

## v1.4.3

- Добавлены системные пресеты `iOS` (Safari, WebKit) и `Android` (Chrome) с автоматической миграцией для существующих баз.
- Добавлена мобильная эмуляция: экраны, масштаб, сенсорный ввод (Touch), мобильные GPU, User-Agent, Client Hints и CDP-метрики.
- Добавлен выбор систем `iOS` и `Android` в редакторе профиля, мастере настройки, быстром создании профиля и MCP.
- Добавлен автономный headless-демон `hutr-daemon` без GUI-зависимостей, сборка в Docker / Docker Compose, переменные `HUTR_BIND` / `HUTR_TOKEN` и прямой RPC-метод `cdp_call`.
- Добавлены клиенты SDK без лишних зависимостей и документация на 9 языках: Rust, Python, JavaScript/TypeScript, Go, C#, C, C++, Ruby и Bash.
- Добавлен переносимый скил для нейросетей и агентов (`docs/hutr-browser-skill/SKILL.md`).
- Прямой доступ MCP к инструментам `browser_*` (`browser_snapshot`, `browser_take_screenshot`, `browser_click`, `browser_type` и др.) для созданных агентом и разрешённых для MCP профилей без ручного `HUTR_MCP_SHARE`.
- Сборка macOS вынесена в отдельный неблокирующий workflow `Build macOS`, чтобы не задерживать релизы Windows и Linux.

## v1.4.2

- Добавлен выбор доменов и правил GeoSite (`geosite:`, `ext:<файл>.dat:<категория>`, `domain:`, `full:`, `regexp:`, `keyword:`) рядом со всеми полями доменов и ссылок, просмотр списков доменов и импорт дополнительных `.dat`-файлов.
- Добавлена тема оформления «Ледяное стекло» с поддержкой прозрачности, размытия и фонового изображения.
- В диагностике профиля добавлен экспорт отчёта в JSON, HTML и копирование в буфер обмена.
- Добавлена публикация сборок для macOS (Apple Silicon: `.dmg` и `.tar.gz`) вместе с пакетами для Windows (MSI, Setup, Portable) и Linux.

## v1.4.1

- Добавлен пресет "Анонимный" с продвинутой эмуляцией железа и защитой WebRTC.
- Исправлена работа WebRTC в режиме proxy_only.
- Улучшена стабильность сборки на различных платформах.

## v1.4.0

- В редакторе профиля появились выбор системы, параметры эмуляции, выбор города и часового пояса.
- Изолированные профили получили виртуальную камеру и микрофон, а также новые настройки окна и запуска.
- В настройках изоляции появился запуск одноразовой VM с Chromium. Архивы гостевой системы и QEMU для Windows доступны в файлах релиза.
- Добавлено руководство по SDK и подключению клиентов MCP.
- Релиз включает Portable, Setup и MSI для Windows x64 и DEB, RPM, AppImage, RUN и Flatpak для Linux x64.

## v1.0.0

Hutr Full для Windows x64 и Linux x64 / ARM64. В комплекте Chromium, нативный лаунчер, локальный API и WebDriver.

### Установка

- На Windows выберите один файл Portable, установщик Setup или MSI. Для обновления Portable закройте Hutr и замените EXE, сохранив папку `Data`.
- На Linux доступны DEB, RPM, AppImage и RUN. Для x64 также есть Flatpak.
- Сверьте SHA-256 загрузки с файлом `SHA256SUMS`.
