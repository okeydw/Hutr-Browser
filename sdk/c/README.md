# hutr-sdk (C11)

Кроссплатформенный HTTP/1.1 клиент на чистом C11 без сторонних зависимостей (POSIX sockets на Linux/macOS, Winsock2 на Windows). Поддерживает ответы с `Content-Length` и `Transfer-Encoding: chunked`.

## Сборка

Через CMake:

```bash
cmake -S sdk/c -B build-c
cmake --build build-c
```

Вручную через GCC/Clang на Windows:

```bash
gcc -std=c11 -Wall -Wextra -Werror sdk/c/hutr_sdk.c sdk/c/example.c -lws2_32 -o hutr_c_example.exe
```

На Linux/macOS:

```bash
cc -std=c11 -Wall -Wextra -Werror sdk/c/hutr_sdk.c sdk/c/example.c -o hutr_c_example
```

## Управление памятью и коды возврата

- `hutr_client_create(origin, token, allow_remote)` возвращает `NULL` при неверном адресе (по умолчанию допускается только `http://127.0.0.1:<порт>`) или токене (не 64 lowercase-hex символа).
- `hutr_client_from_env()` читает `HUTR_ORIGIN`, `HUTR_TOKEN` и `HUTR_ALLOW_REMOTE`.
- Все функции запросов возвращают:
  - `0` — HTTP `2xx`;
  - HTTP-статус (`300+` / `400+`) — сервер вернул ошибку (текст в `resp.body`);
  - отрицательный код (`-1`…`-9`) — ошибка аргументов, сокета или разбора HTTP (`resp.error_code`).
- После каждого вызова освобождайте буфер ответа через `hutr_response_free(&resp)`.
- По завершении работы освободите клиент через `hutr_client_destroy(client)`.

## Пример

```c
#include "hutr_sdk.h"
#include <stdio.h>

int main(void) {
    hutr_client_t *client = hutr_client_from_env();
    if (!client) {
        return 1;
    }
    hutr_response_t resp;
    int rc = hutr_quick_create_profile(client, "Mobile", "chrome", "android", 0, &resp);
    if (rc == 0) {
        printf("%s\n", resp.body ? resp.body : "{}");
    } else {
        fprintf(stderr, "rc=%d status=%d body=%s\n", rc, resp.status, resp.body ? resp.body : "");
    }
    hutr_response_free(&resp);
    hutr_client_destroy(client);
    return rc == 0 ? 0 : 1;
}
```

## Справочник функций

| Группа | Функции |
| --- | --- |
| Жизненный цикл | `hutr_client_create`, `hutr_client_from_env`, `hutr_client_destroy`, `hutr_response_free` |
| Произвольный RPC | `hutr_call_raw` |
| Профили | `hutr_list_profiles`, `hutr_create_profile`, `hutr_quick_create_profile`, `hutr_duplicate_profile`, `hutr_delete_profile` |
| Запуск | `hutr_start_profile`, `hutr_stop_profile` |
| Пресеты | `hutr_list_presets` |
| Куки | `hutr_get_cookies`, `hutr_import_cookies_text`, `hutr_export_cookies`, `hutr_clear_cookies` |
| Вкладки и CDP | `hutr_list_tabs`, `hutr_open_tab`, `hutr_activate_tab`, `hutr_close_tab`, `hutr_cdp_call` |
| Прокси и журнал | `hutr_check_proxy`, `hutr_probe_proxy_ip`, `hutr_journal` |
