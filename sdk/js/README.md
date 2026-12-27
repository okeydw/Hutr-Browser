# hutr-sdk (JavaScript / TypeScript)

ESM-клиент для Node.js 18+ без внешних зависимостей, с готовыми типами TypeScript (`index.d.ts`).

## Установка

```bash
npm install ./sdk/js
```

## Подключение и запуск

- `Hutr.launch(executable, { dataDir, headless, launcher, timeoutMs })` — запускает `--serve-stdio` и читает адрес/токен. Для остановки вызовите `await app.close()`.
- `new Hutr(origin, token, { allowRemote })` — подключение к запущенному API (по умолчанию разрешён только `http://127.0.0.1:<порт>`).
- `Hutr.fromEnv({ allowRemote })` — читает `HUTR_ORIGIN`, `HUTR_TOKEN` и `HUTR_ALLOW_REMOTE`.

Для удалённого хоста или Docker:

```js
const app = new Hutr("https://hutr.example:8443", token, { allowRemote: true });
```

## Пример

```js
import { Hutr, HutrError } from "hutr-sdk";

const app = await Hutr.launch("hutr-daemon", { dataDir: "./data", headless: true });
try {
  const id = await app.quickCreateProfile({ name: "Android", os: "android", browser: "chrome" });
  await app.startProfile(id, { headless: true });
  await app.openTab(id, "https://example.com");
  const tabs = await app.listTabs(id);
  const title = await app.cdpCall(id, "Runtime.evaluate", { expression: "document.title" });
  const cookies = await app.getCookies(id);
  console.log({ tabs, title, cookies });
} catch (error) {
  if (error instanceof HutrError) {
    console.error(error.status, error.message);
  } else {
    throw error;
  }
} finally {
  await app.close();
}
```

## Справочник методов

| Группа | Методы |
| --- | --- |
| Подключение и RPC | `launch`, `fromEnv`, `close`, `call` |
| Профили | `listProfiles`, `profileCatalog`, `createProfile`, `quickCreateProfile`, `duplicateProfile`, `deleteProfile` |
| Запуск | `startProfile`, `stopProfile`, `startBatch`, `stopBatch` |
| Пресеты | `listPresets`, `createPreset` |
| Куки | `getCookies`, `importCookiesText`, `exportCookies`, `clearCookies`, `cookieRobot` |
| Вкладки и управление | `listTabs`, `openTab`, `activateTab`, `closeTab`, `execute`, `moveCursor`, `cdpCall` |
| Сценарии | `saveScenario`, `runScenario`, `getRun` |
| Прокси и журнал | `checkProxy`, `probeProxyIp`, `journal` |

## Проверка

```bash
node sdk/js/test.mjs
```
