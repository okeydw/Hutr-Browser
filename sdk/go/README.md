# hutr-sdk (Go)

Go 1.22+ клиент на стандартной библиотеке без внешних зависимостей.

## Подключение

```bash
go get github.com/okeydw/Hutr-Browser/sdk/go
```

Для локального использования внутри репозитория добавьте директиву `replace` в ваш `go.mod`:

```go
replace github.com/okeydw/Hutr-Browser/sdk/go => ../Hutr-Browser/sdk/go
```

## Подключение и запуск

- `Launch(executable, LaunchOptions{DataDir, Headless, Launcher, Timeout})` — запускает `--serve-stdio` и ждёт адрес/токен.
- `NewClient(origin, token, &ClientOptions{AllowRemote, HTTPClient})` — по умолчанию принимает только `http://127.0.0.1:<порт>`.
- `FromEnv()` — читает `HUTR_ORIGIN`, `HUTR_TOKEN` и `HUTR_ALLOW_REMOTE`.

## Пример

```go
package main

import (
	"context"
	"errors"
	"fmt"
	"log"

	hutr "github.com/okeydw/Hutr-Browser/sdk/go"
)

func main() {
	ctx := context.Background()
	client, err := hutr.Launch("hutr-daemon", hutr.LaunchOptions{
		DataDir:  "./data",
		Headless: true,
	})
	if err != nil {
		log.Fatal(err)
	}
	defer client.Close()

	id, err := client.QuickCreateProfile(ctx, hutr.QuickProfileSpec{
		Name:    "Android",
		OS:      "android",
		Browser: "chrome",
	})
	if err != nil {
		log.Fatal(err)
	}
	headless := true
	if _, err := client.StartProfile(ctx, id, &headless); err != nil {
		log.Fatal(err)
	}
	if _, err := client.OpenTab(ctx, id, "https://example.com", false); err != nil {
		log.Fatal(err)
	}
	res, err := client.CdpCall(ctx, id, "", "Runtime.evaluate", map[string]any{"expression": "document.title"})
	if err != nil {
		var apiErr *hutr.APIError
		if errors.As(err, &apiErr) {
			log.Fatalf("API %d: %s", apiErr.Status, apiErr.Message)
		}
		log.Fatal(err)
	}
	fmt.Println(res)
}
```

## Справочник методов

| Группа | Методы |
| --- | --- |
| Подключение и RPC | `Launch`, `NewClient`, `FromEnv`, `Close`, `Call` |
| Профили | `ListProfiles`, `CreateProfile`, `QuickCreateProfile`, `DuplicateProfile`, `DeleteProfile` |
| Запуск | `StartProfile`, `StopProfile` |
| Пресеты | `ListPresets`, `CreatePreset` |
| Куки | `GetCookies`, `ImportCookiesText`, `ExportCookies`, `ClearCookies`, `CookieRobot` |
| Вкладки и управление | `ListTabs`, `OpenTab`, `ActivateTab`, `CloseTab`, `Execute`, `MoveCursor`, `CdpCall` |
| Сценарии | `SaveScenario`, `RunScenario`, `GetRun` |
| Прокси и журнал | `CheckProxy`, `ProbeProxyIP`, `Journal` |

## Проверка

```bash
cd sdk/go && go test -v ./...
```
