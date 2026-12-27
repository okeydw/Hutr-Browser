# hutr-sdk (C++17)

Header-only RAII-обёртка на C++17 поверх [`sdk/c`](../c/README.md) без внешних зависимостей. Класс `hutr::Client` некопируемый, перемещаемый и автоматически освобождает дескриптор в деструкторе.

## Сборка

Через CMake:

```bash
cmake -S sdk/cpp -B build-cpp
cmake --build build-cpp
```

Вручную через GCC/Clang (рекомендуется компилировать `.c` компилятором C и линковать объектный файл):

```bash
gcc -std=c11 -Wall -Wextra -Werror -c sdk/c/hutr_sdk.c -o hutr_sdk.o
g++ -std=c++17 -Wall -Wextra -Werror -Isdk/cpp sdk/cpp/example.cpp hutr_sdk.o -lws2_32 -o hutr_cpp_example.exe
```

На Linux/macOS опустите флаг `-lws2_32`.

## Пример

```cpp
#include "hutr_sdk.hpp"
#include <iostream>

int main() {
    try {
        auto client = hutr::Client::from_env();
        std::cout << client.list_profiles() << "\n";
        std::cout << client.quick_create_profile("Mobile", "safari", "ios", false) << "\n";
        return 0;
    } catch (const hutr::Error &err) {
        std::cerr << "HTTP " << err.status() << ": " << err.what() << "\n";
        return 1;
    }
}
```

## Справочник методов `hutr::Client`

| Группа | Методы |
| --- | --- |
| Подключение и RPC | `Client(origin, token, allow_remote)`, `Client::from_env()`, `call_raw` |
| Профили | `list_profiles`, `create_profile`, `quick_create_profile`, `duplicate_profile`, `delete_profile` |
| Запуск | `start_profile`, `stop_profile` |
| Пресеты | `list_presets` |
| Куки | `get_cookies`, `import_cookies_text`, `export_cookies`, `clear_cookies` |
| Вкладки и CDP | `list_tabs`, `open_tab`, `activate_tab`, `close_tab`, `cdp_call` |
| Прокси и журнал | `check_proxy`, `probe_proxy_ip`, `journal` |
