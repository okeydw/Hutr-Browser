# Hutr.Sdk (C# / .NET 8)

.NET 8 клиент без внешних NuGet-зависимостей для Hutr Browser и `hutr-daemon`.

## Подключение и сборка

```bash
dotnet build sdk/csharp/Hutr.Sdk.csproj
```

Подключение из вашего `.csproj`:

```xml
<ItemGroup>
  <ProjectReference Include="..\Hutr-Browser\sdk\csharp\Hutr.Sdk.csproj" />
</ItemGroup>
```

## Подключение и запуск

- `HutrClient.LaunchAsync(executable, dataDir, headless, launcher, cancellationToken)` — запускает `--serve-stdio` и освобождает процесс через `Dispose()`.
- `new HutrClient(origin, token, allowRemote: false, httpClient: null)` — по умолчанию разрешён только `http://127.0.0.1:<порт>`.
- `HutrClient.FromEnv(allowRemote: null)` — читает `HUTR_ORIGIN`, `HUTR_TOKEN` и `HUTR_ALLOW_REMOTE`.

## Пример

```csharp
using Hutr.Sdk;

using var client = await HutrClient.LaunchAsync("hutr-daemon", "./data", headless: true);
var profileId = await client.QuickCreateProfileAsync(new QuickProfileSpec(
    Name: "iOS",
    Browser: "safari",
    Os: "ios"
));
await client.StartProfileAsync(profileId, headless: true);
await client.OpenTabAsync(profileId, "https://example.com");
try
{
    var result = await client.CdpCallAsync(profileId, "Runtime.evaluate", new { expression = "document.title" });
    var cookies = await client.GetCookiesAsync(profileId);
    Console.WriteLine($"{result}\n{cookies}");
}
catch (HutrException ex)
{
    Console.Error.WriteLine($"HTTP {ex.StatusCode}: {ex.Message}");
}
```

## Модели

- `QuickProfileSpec(Name, Browser, Os, Folder, Disposable)`
- `CookieRobotSpec(Urls, DwellSecs, Headless, CloseAfter)`
- `CursorMoveSpec(Selector, X, Y, FromX, FromY, DurationMs, Click, ScrollY, ShowCursor, Tab)`

## Справочник методов

| Группа | Методы |
| --- | --- |
| Подключение и RPC | `LaunchAsync`, `FromEnv`, `CallAsync`, `Dispose` |
| Профили | `ListProfilesAsync`, `CreateProfileAsync`, `QuickCreateProfileAsync`, `DuplicateProfileAsync`, `DeleteProfileAsync` |
| Запуск | `StartProfileAsync`, `StopProfileAsync` |
| Пресеты | `ListPresetsAsync`, `CreatePresetAsync` |
| Куки | `GetCookiesAsync`, `ImportCookiesTextAsync`, `ExportCookiesAsync`, `ClearCookiesAsync`, `CookieRobotAsync` |
| Вкладки и управление | `ListTabsAsync`, `OpenTabAsync`, `ActivateTabAsync`, `CloseTabAsync`, `ExecuteAsync`, `MoveCursorAsync`, `CdpCallAsync` |
| Сценарии | `SaveScenarioAsync`, `RunScenarioAsync`, `GetRunAsync` |
| Прокси и журнал | `CheckProxyAsync`, `ProbeProxyIpAsync`, `JournalAsync` |
