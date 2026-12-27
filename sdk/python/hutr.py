from __future__ import annotations

import json
import os
import re
import subprocess
from collections.abc import Iterator
from contextlib import contextmanager
from copy import deepcopy
from dataclasses import dataclass, field
from http.client import HTTPConnection, HTTPSConnection
from pathlib import Path
from queue import Empty, Queue
from threading import Thread
from time import monotonic
from urllib.parse import urlsplit
from uuid import UUID

try:
    from selenium import webdriver
    from selenium.common.exceptions import InvalidSessionIdException
    from selenium.webdriver.common.proxy import Proxy, ProxyType
    from selenium.webdriver.remote.client_config import ClientConfig
    from selenium.webdriver.remote.file_detector import UselessFileDetector
    from selenium.webdriver.remote.remote_connection import RemoteConnection
    _HAS_SELENIUM = True
except ModuleNotFoundError:
    webdriver = None
    InvalidSessionIdException = Exception
    Proxy = None
    ProxyType = None
    ClientConfig = None
    UselessFileDetector = None
    RemoteConnection = object
    _HAS_SELENIUM = False


class HutrError(RuntimeError):
    pass


class _Unchanged:
    pass


_KEEP = _Unchanged()


_ProfileIds = str | UUID | list[str | UUID] | tuple[str | UUID, ...]


def _profile_ids(profile_ids: _ProfileIds) -> list[str]:
    if isinstance(profile_ids, (str, UUID)):
        profile_ids = [profile_ids]
    if not isinstance(profile_ids, (list, tuple)) or not profile_ids:
        raise ValueError("Выберите хотя бы один профиль")
    ids = [str(UUID(str(item))) for item in profile_ids]
    if len(set(ids)) != len(ids):
        raise ValueError("Профили повторяются")
    return ids


def _tags(values) -> list[str]:
    if not isinstance(values, (list, tuple)) or not all(isinstance(s, str) and s.strip() for s in values):
        raise ValueError("Передайте метки списком непустых строк")
    return list(values)


def _validate_size(value):
    if value is None or value == "system":
        return
    if (not isinstance(value, (list, tuple)) or len(value) != 2 or
            not all(type(n) is int and 200 <= n <= 8192 for n in value)):
        raise ValueError('Укажите "system" или пару размеров от 200 до 8192')


def _validate_pages(value):
    if value is not None and (not isinstance(value, list) or not all(isinstance(url, str) for url in value)):
        raise TypeError("start_urls должен быть списком адресов")


def _startup_changes(window_size, start_urls, search_provider) -> dict:
    changes = {}
    if window_size is not _KEEP:
        _validate_size(window_size)
        changes["windowSize"] = "inherit" if window_size is None else window_size
    if start_urls is not _KEEP:
        _validate_pages(start_urls)
        changes["startUrls"] = "inherit" if start_urls is None else start_urls
    if search_provider is not _KEEP:
        if search_provider is None:
            changes["searchProvider"] = "inherit"
        elif isinstance(search_provider, dict):
            if set(search_provider) != {"name", "url"} or not all(isinstance(v, str) for v in search_provider.values()):
                raise ValueError("Укажите название и шаблон поиска в полях name и url")
            changes["searchProvider"] = {"custom": search_provider}
        elif search_provider in ("duckduckgo", "google", "bing", "yandex", "brave", "chromium"):
            changes["searchProvider"] = search_provider
        else:
            raise ValueError("Неизвестный поисковик")
    return changes


def _preset_name(name: str) -> str:
    if not isinstance(name, str) or not name.strip():
        raise ValueError("Укажите название пресета")
    return name.strip()


@dataclass(frozen=True)
class ExtensionInfo:
    id: str
    name: str
    version: str
    permissions: tuple[str, ...]
    enabled: bool


@dataclass(frozen=True)
class Profile:
    id: str
    name: str
    runtime: str
    open: bool
    webdriver: bool
    tab_count: int
    isolated_window: bool = field(default=False, kw_only=True)


@dataclass(frozen=True)
class ProfileLaunch:
    profile_id: str
    instance_id: str | None
    runtime: str | None
    state: str
    already_running: bool
    webdriver: bool
    headless: bool | None
    run_id: str | None
    error: str | None
    scenario_error: str | None
    stage: str | None = None
    start_page_number: int | None = None

    @classmethod
    def _read(cls, row: dict, expected: str) -> ProfileLaunch:
        if row.get("id") != expected:
            raise HutrError("В ответе сервиса другой профиль")
        existing = row.get("alreadyRunning", False)
        webdriver = row.get("webdriver", False)
        state = row.get("state", "failed")
        instance = None
        if not existing and not webdriver and state in ("running", "waiting_proxy"):
            if not row.get("instanceId"):
                raise HutrError("Сервис не вернул ID запуска. Обновите Hutr и проверьте открытые профили")
            instance = str(UUID(row["instanceId"]))
        return cls(expected, instance, row.get("runtime"), state, existing, webdriver,
                   row.get("headless"), row.get("run"), row.get("error"), row.get("scenarioError"),
                   row.get("stage"), row.get("startPageNumber"))


@dataclass(frozen=True)
class OperationSnapshot:
    id: str
    method: str
    state: str
    processed: int | None
    result: object
    error: str | None
    total: int | None = None
    current_profile_id: str | None = None
    cancel_requested: bool = False

    @classmethod
    def _read(cls, row: dict, expected: str) -> OperationSnapshot:
        if row.get("id") != expected:
            raise HutrError("В ответе сервиса другая операция")
        return cls(expected, row["method"], row["state"], row.get("processed"),
                   row.get("result"), row.get("error"), row.get("total"),
                   row.get("currentProfileId"), row.get("cancelRequested", False))

    def launches(self, *, allow_partial: bool = False) -> list[ProfileLaunch]:
        if not isinstance(allow_partial, bool):
            raise TypeError("allow_partial должен быть логическим значением")
        if self.state == "running" and not allow_partial:
            raise HutrError("Запуск продолжается. Дождитесь результата через wait_operation или укажите allow_partial=True")
        if self.method == "start" and self.state == "completed":
            rows = [self.result]
        elif self.method == "start_batch" and self.state in ("running", "completed") and isinstance(self.result, dict):
            rows = self.result["profiles"]
        else:
            raise HutrError(self.error or "Нет результатов запуска профилей")
        return [ProfileLaunch._read(row, str(UUID(row["id"]))) for row in rows]


@dataclass(frozen=True)
class CatalogEntry(Profile):
    folder: str
    tags: tuple[str, ...]
    pinned: bool
    archived_at: int | None


@dataclass(frozen=True)
class Preset:
    id: str | None
    name: str


@dataclass(frozen=True)
class PresetStartup:
    id: str
    name: str
    search_provider: str
    window_size: tuple[int, int] | None
    start_page_count: int
    profile_count: int
    archived_count: int

    @classmethod
    def _read(cls, row: dict) -> PresetStartup:
        window = row["windowSize"]
        return cls(row["id"], row["name"], row["searchProvider"],
                   tuple(window) if window is not None else None, row["startPageCount"],
                   row["profileCount"], row["archivedCount"])


@dataclass(frozen=True)
class ScenarioInfo:
    id: str
    name: str
    step_count: int
    inputs: tuple[str, ...] = ()


@dataclass(frozen=True)
class RunSnapshot:
    id: str
    profile_id: str
    scenario_id: str
    started_at: int
    name: str
    state: str
    step: int
    total: int
    results: tuple[object, ...] = field(repr=False)
    screenshot_steps: tuple[int, ...]
    error: str | None = field(repr=False)


@dataclass(frozen=True)
class Startup:
    preset_id: str | None
    search_provider: str
    window_size: tuple[int, int] | None
    start_page_count: int
    isolated_window: bool = False


@dataclass(frozen=True)
class JournalEvent:
    id: str
    time: int
    date_utc: str | None
    kind: str
    current_instance: bool
    pending: bool
    details: dict


@dataclass(frozen=True)
class JournalSnapshot:
    events: tuple[JournalEvent, ...]
    incomplete: bool


def _read_startup(proc: subprocess.Popen) -> tuple[str, str]:
    lines = Queue(maxsize=1)

    def receive():
        try:
            lines.put(proc.stdout.readline(256))
        except OSError:
            lines.put(b"")

    Thread(target=receive, daemon=True).start()
    try:
        line = lines.get(timeout=90)
    except Empty:
        raise HutrError("Hutr не ответил за 90 секунд") from None
    match = re.fullmatch(rb"Hutr Browser: (http://127\.0\.0\.1:[0-9]{1,5})/#([0-9a-f]{64})\r?\n", line)
    if not match:
        raise HutrError("Hutr не сообщил адрес API. Проверьте версию и каталог данных")
    return match[1].decode("ascii"), match[2].decode("ascii")


def _require_selenium():
    if not _HAS_SELENIUM:
        raise HutrError("Для app.driver() установите Selenium: pip install 'hutr-sdk[selenium]'")


class _Connection(RemoteConnection):
    def __init__(self, client: Hutr):
        _require_selenium()
        self._client = client
        self._endpoint = client._origin + "/webdriver"
        config = ClientConfig(remote_server_addr=self._endpoint,
                              proxy=Proxy(raw={"proxyType": ProxyType.DIRECT}), timeout=180)
        super().__init__(client_config=config)

    def _request(self, method, url, body=None):
        if not url.startswith(self._endpoint + "/"):
            raise HutrError("Команда вне локального WebDriver")
        status, data = self._client._request(method, url[len(self._client._origin):],
                                             body if method in ("POST", "PUT") else None)
        if status >= 400:
            return {"status": status, "value": data}
        return json.loads(data)


if _HAS_SELENIUM:
    class Driver(webdriver.Remote):
        def quit(self):
            if self.session_id is None:
                return
            try:
                super().quit()
            except InvalidSessionIdException:
                pass
            finally:
                self.session_id = None
else:
    class Driver:
        pass


class Hutr:
    def __init__(self, origin: str, token: str, *, allow_remote: bool = False):
        if not isinstance(allow_remote, bool):
            raise TypeError("allow_remote должен быть логическим значением")
        if not re.fullmatch(r"[0-9a-f]{64}", token):
            raise ValueError("Неверный формат токена Hutr")
        if allow_remote:
            parsed = urlsplit(origin.strip())
            if (parsed.scheme not in ("http", "https") or not parsed.hostname
                    or parsed.path not in ("", "/") or parsed.query or parsed.fragment
                    or parsed.username is not None or parsed.password is not None):
                raise ValueError("Укажите адрес Hutr в формате http(s)://host:порт")
            port = parsed.port
            if port is None:
                port = 443 if parsed.scheme == "https" else 80
            if not 1 <= port <= 65535:
                raise ValueError("Некорректный порт Hutr")
            self._scheme = parsed.scheme
            self._host = parsed.hostname
            self._port = port
            self._origin = f"{parsed.scheme}://{parsed.netloc}"
        else:
            match = re.fullmatch(r"http://127\.0\.0\.1:([1-9][0-9]{0,4})/?", origin)
            if not match or int(match[1]) > 65535:
                raise ValueError("Укажите локальный адрес Hutr в формате http://127.0.0.1:порт")
            self._scheme = "http"
            self._host = "127.0.0.1"
            self._port = int(match[1])
            self._origin = origin.rstrip("/")
        self._allow_remote = allow_remote
        self._token = token

    @classmethod
    def from_env(cls, *, allow_remote: bool | None = None) -> Hutr:
        remote = os.environ.get("HUTR_ALLOW_REMOTE") == "1" if allow_remote is None else allow_remote
        return cls(os.environ["HUTR_ORIGIN"], os.environ["HUTR_TOKEN"], allow_remote=remote)

    @classmethod
    @contextmanager
    def launch(cls, executable: str | Path, *, data_dir: str | Path | None = None,
               headless: bool | _Unchanged = _KEEP, launcher: bool = False) -> Iterator[Hutr]:
        if not isinstance(launcher, bool):
            raise TypeError("launcher должен быть логическим значением")
        if headless is _KEEP:
            headless = not launcher
        if not isinstance(headless, bool):
            raise TypeError("headless должен быть логическим значением")
        if launcher and headless:
            raise ValueError("Для запуска панели отключите headless")
        binary = Path(executable).resolve(strict=True)
        env = dict(os.environ, HUTR_PORT="0", HUTR_HEADLESS="1" if headless else "0")
        env.pop("HUTR_TOKEN", None)
        env.pop("HUTR_ORIGIN", None)
        if data_dir is not None:
            env["HUTR_DATA_DIR"] = str(Path(data_dir).resolve())
        flags = subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0
        command = [str(binary), "--serve-stdio"]
        if launcher:
            command.append("--with-launcher")
        proc = subprocess.Popen(command, stdin=subprocess.PIPE,
                                stdout=subprocess.PIPE, env=env, creationflags=flags)
        client = None
        try:
            client = cls(*_read_startup(proc))
            yield client
        finally:
            if client is not None:
                client._token = None
            proc.stdin.close()
            try:
                code = proc.wait(timeout=90)
            except subprocess.TimeoutExpired:
                raise HutrError(f"Процесс Hutr {proc.pid} не завершился за 90 секунд") from None
            finally:
                proc.stdout.close()
            if code and client is not None:
                raise HutrError(f"Сервис Hutr завершился с кодом {code}")

    def _request(self, method: str, path: str, body: str | None = None) -> tuple[int, str]:
        if self._token is None:
            raise HutrError("Сервис Hutr уже закрыт")
        headers = {"Authorization": "Bearer " + self._token, "Content-Type": "application/json"}
        conn_cls = HTTPSConnection if self._scheme == "https" else HTTPConnection
        connection = conn_cls(self._host, self._port, timeout=180)
        try:
            connection.request(method, path, body.encode("utf-8") if body is not None else None, headers)
            reply = connection.getresponse()
            if 300 <= reply.status < 400:
                raise HutrError("Локальный API Hutr вернул перенаправление")
            if reply.status in (401, 403):
                raise HutrError("Нет доступа к локальному API Hutr")
            return reply.status, reply.read().decode("utf-8")
        finally:
            connection.close()

    def _rpc(self, method: str, **fields) -> dict:
        status, data = self._request("POST", "/api/v1", json.dumps({"method": method, **fields}))
        result = json.loads(data)
        if status >= 400:
            raise HutrError(result.get("error", "Ошибка API Hutr"))
        return result

    def call(self, method: str, **params) -> dict:
        if not isinstance(method, str) or not method.strip():
            raise ValueError("Укажите имя метода API")
        return self._rpc(method.strip(), **params)

    def quick_create_profile(self, *, name: str | None = None, browser: str | None = None,
                             os: str | None = None, folder: str | None = None,
                             disposable: bool = False) -> str:
        if browser is not None and browser not in ("chrome", "edge", "safari", "firefox"):
            raise ValueError("Допустимые браузеры: chrome, edge, safari, firefox")
        if os is not None and os not in ("windows", "macos", "linux", "android", "ios"):
            raise ValueError("Допустимые ОС: windows, macos, linux, android, ios")
        if not isinstance(disposable, bool):
            raise TypeError("disposable должен быть логическим значением")
        spec = {
            "name": name,
            "browser": browser,
            "os": os,
            "folder": folder,
            "disposable": disposable,
        }
        return self._rpc("quick_create_profile", spec=spec)["id"]

    def duplicate_profile(self, profile_id: str | UUID) -> str:
        return self._rpc("duplicate_profile", id=str(UUID(str(profile_id))))["id"]

    def delete_profile(self, profile_id: str | UUID, *, wipe_disk: bool = False) -> None:
        if not isinstance(wipe_disk, bool):
            raise TypeError("wipe_disk должен быть логическим значением")
        self._rpc("delete_profile", id=str(UUID(str(profile_id))), wipeDisk=wipe_disk)

    def get_cookies(self, profile_id: str | UUID) -> list[dict]:
        return self._rpc("get_cookies", id=str(UUID(str(profile_id))))["cookies"]

    def import_cookies_text(self, profile_id: str | UUID, text: str) -> int:
        if not isinstance(text, str) or not text.strip():
            raise ValueError("Передайте куки непустой строкой")
        return self._rpc("import_cookies_text", id=str(UUID(str(profile_id))), text=text)["imported"]

    def export_cookies(self, profile_id: str | UUID, *, fmt: str = "json") -> str:
        if fmt not in ("json", "netscape"):
            raise ValueError("Формат куки: json или netscape")
        return self._rpc("export_cookies", id=str(UUID(str(profile_id))), format=fmt)["data"]

    def clear_cookies(self, profile_id: str | UUID) -> None:
        self._rpc("clear_cookies", id=str(UUID(str(profile_id))))

    def cookie_robot(self, profile_id: str | UUID, urls: list[str] | tuple[str, ...], *,
                     dwell_secs: int = 4, headless: bool = False,
                     close_after: bool = False) -> dict:
        if not isinstance(urls, (list, tuple)) or not urls or not all(isinstance(u, str) and u.strip() for u in urls):
            raise ValueError("Передайте непустой список URL")
        if type(dwell_secs) is not int or not 1 <= dwell_secs <= 300:
            raise ValueError("dwell_secs должен быть от 1 до 300")
        if not isinstance(headless, bool) or not isinstance(close_after, bool):
            raise TypeError("headless и close_after должны быть логическими значениями")
        spec = {
            "urls": list(urls),
            "dwellSecs": dwell_secs,
            "headless": headless,
            "closeAfter": close_after,
        }
        return self._rpc("cookie_robot", id=str(UUID(str(profile_id))), spec=spec)

    def move_cursor(self, profile_id: str | UUID, *, selector: str | None = None,
                    x: float | None = None, y: float | None = None,
                    from_x: float | None = None, from_y: float | None = None,
                    duration_ms: int | None = None, click: bool = False,
                    scroll_y: int = 0, show_cursor: bool | None = None,
                    tab: str | None = None) -> dict:
        if selector is None and (x is None or y is None):
            raise ValueError("Укажите selector или пару координат x и y")
        spec = {
            "selector": selector,
            "x": x,
            "y": y,
            "fromX": from_x,
            "fromY": from_y,
            "durationMs": duration_ms,
            "click": bool(click),
            "scrollY": int(scroll_y),
            "showCursor": show_cursor,
            "tab": tab,
        }
        return self._rpc("move_cursor", id=str(UUID(str(profile_id))), spec=spec)

    def list_tabs(self, profile_id: str | UUID) -> list[dict]:
        return self._rpc("list_tabs", id=str(UUID(str(profile_id))))["tabs"]

    def open_tab(self, profile_id: str | UUID, url: str | None = None, *,
                 background: bool = False) -> dict:
        return self._rpc("open_tab", id=str(UUID(str(profile_id))), url=url, background=bool(background))

    def activate_tab(self, profile_id: str | UUID, tab: str) -> dict:
        if not isinstance(tab, str) or not tab.strip():
            raise ValueError("Укажите идентификатор вкладки")
        return self._rpc("activate_tab", id=str(UUID(str(profile_id))), tab=tab)

    def close_tab(self, profile_id: str | UUID, tab: str) -> dict:
        if not isinstance(tab, str) or not tab.strip():
            raise ValueError("Укажите идентификатор вкладки")
        return self._rpc("close_tab", id=str(UUID(str(profile_id))), tab=tab)

    def execute(self, profile_id: str | UUID, step: dict, *, tab: str | None = None):
        if not isinstance(step, dict) or not step.get("action"):
            raise ValueError("Передайте словарь шага с полем action")
        return self._rpc("execute", id=str(UUID(str(profile_id))), tab=tab, step=step)

    def cdp_call(self, profile_id: str | UUID, cdp_method: str, params: dict | None = None, *,
                 tab: str | None = None):
        if not isinstance(cdp_method, str) or "." not in cdp_method.strip():
            raise ValueError("Укажите команду CDP в формате Domain.method")
        if params is not None and not isinstance(params, dict):
            raise TypeError("params должен быть словарём")
        return self._rpc(
            "cdp_call",
            id=str(UUID(str(profile_id))),
            tab=tab,
            cdpMethod=cdp_method.strip(),
            params=params or {},
        )

    def check_proxy(self, proxy_id: str | UUID) -> dict:
        return self._rpc("check_proxy", id=str(UUID(str(proxy_id))))

    def probe_proxy_ip(self, proxy_id: str | UUID) -> dict:
        return self._rpc("probe_proxy_ip", id=str(UUID(str(proxy_id))))

    def submit_operation(self, key: str | UUID, command: dict) -> str:
        key = UUID(str(key))
        if not key.int:
            raise ValueError("Задайте ненулевой UUID операции")
        if not isinstance(command, dict) or command.get("method") not in ("start", "start_batch", "run", "execute"):
            raise ValueError("Допустимые операции — start, start_batch, run и execute")
        row = self._rpc("submit_operation", key=str(key), command=command)
        return str(UUID(row["id"]))

    def get_operation(self, operation_id: str | UUID, *, wait_ms: int = 0) -> OperationSnapshot:
        if type(wait_ms) is not int or not 0 <= wait_ms <= 30000:
            raise ValueError("Укажите время ожидания от 0 до 30 000 мс")
        key = str(UUID(str(operation_id)))
        row = self._rpc("get_operation", id=key, waitMs=wait_ms)
        return OperationSnapshot._read(row, key)

    def cancel_start_batch(self, operation_id: str | UUID) -> OperationSnapshot:
        key = str(UUID(str(operation_id)))
        return OperationSnapshot._read(self._rpc("cancel_start_batch", id=key), key)

    def wait_operation(self, operation_id: str | UUID, *, timeout_ms: int = 90000) -> OperationSnapshot:
        if type(timeout_ms) is not int or timeout_ms <= 0:
            raise ValueError("Укажите положительный тайм-аут в миллисекундах")
        deadline = monotonic() + timeout_ms / 1000
        remaining = timeout_ms
        while remaining > 0:
            snapshot = self.get_operation(operation_id, wait_ms=min(remaining, 30000))
            if snapshot.state != "running":
                return snapshot
            remaining = round((deadline - monotonic()) * 1000)
        raise TimeoutError(f"Операция {operation_id} ещё выполняется. Повторите ожидание по тому же ID")

    def journal(self, *, profile_id: str | UUID | None = None, run_id: str | UUID | None = None,
                current_only: bool = False) -> JournalSnapshot:
        if not isinstance(current_only, bool):
            raise TypeError("current_only должен быть логическим значением")
        filters = {"currentOnly": current_only}
        if profile_id is not None:
            filters["profileId"] = str(UUID(str(profile_id)))
        if run_id is not None:
            filters["runId"] = str(UUID(str(run_id)))
        data = self._rpc("journal", filter=filters)
        events = tuple(JournalEvent(row["id"], row["time"], row.get("dateUtc"), row["type"],
                                    row["currentInstance"], row.get("pending", False), row["details"])
                       for row in data["events"])
        return JournalSnapshot(events, data["incomplete"])

    def list_profiles(self) -> list[Profile]:
        return [Profile(p["id"], p["name"], p["runtime"], p["open"], p["webdriver"], p["tabCount"],
                        isolated_window=p.get("isolatedWindow", False))
                for p in self._rpc("list_profiles")["profiles"]]

    def profile_extensions(self, profile_id: str | UUID) -> list[ExtensionInfo]:
        rows = self._rpc("profile_extensions", id=str(UUID(str(profile_id))))["extensions"]
        return [ExtensionInfo(row["id"], row["name"], row["version"], tuple(row["permissions"]), row["enabled"])
                for row in rows]

    @staticmethod
    def _extension_ids(extensions: list[str | UUID] | tuple[str | UUID, ...]) -> list[str]:
        if not isinstance(extensions, (list, tuple)):
            raise TypeError("Укажите список идентификаторов расширений")
        selected = [str(UUID(str(item))) for item in extensions]
        if len(set(selected)) != len(selected):
            raise ValueError("Расширения повторяются")
        return selected

    def set_profile_extensions(self, profile_ids: _ProfileIds,
                               extensions: list[str | UUID] | tuple[str | UUID, ...]) -> int:
        selected = self._extension_ids(extensions)
        return self._rpc("set_profile_extensions", ids=_profile_ids(profile_ids), extensions=selected)["updated"]

    def patch_profile_extensions(self, profile_ids: _ProfileIds, *,
                                 enable: list[str | UUID] | tuple[str | UUID, ...] = (),
                                 disable: list[str | UUID] | tuple[str | UUID, ...] = ()) -> int:
        added = self._extension_ids(enable)
        removed = self._extension_ids(disable)
        if not added and not removed:
            raise ValueError("Выберите расширения для изменения")
        if not set(added).isdisjoint(removed):
            raise ValueError("Нельзя включить и отключить одно расширение")
        return self._rpc("patch_profile_extensions", ids=_profile_ids(profile_ids),
                         enable=added, disable=removed)["updated"]

    def start_profile(self, profile_id: str | UUID, *, headless: bool | None = None) -> ProfileLaunch:
        key = str(UUID(str(profile_id)))
        if headless is not None and not isinstance(headless, bool):
            raise TypeError("headless должен быть логическим значением или None")
        options = {} if headless is None else {"headless": headless}
        return ProfileLaunch._read(self._rpc("start", id=key, **options), key)

    def start_batch(self, profile_ids: _ProfileIds, *, scenario_id: str | UUID | None = None,
                    inputs: dict[str, str] | None = None) -> list[ProfileLaunch]:
        ids = _profile_ids(profile_ids)
        if len(ids) > 50:
            raise ValueError("За один раз можно открыть до 50 профилей")
        scenario = None if scenario_id is None else str(UUID(str(scenario_id)))
        if inputs is not None and (not isinstance(inputs, dict) or not all(
                isinstance(k, str) and isinstance(v, str) for k, v in inputs.items())):
            raise TypeError("Передайте переменные словарём строк")
        if inputs and scenario is None:
            raise ValueError("Для переменных нужен сценарий")
        rows = self._rpc("start_batch", ids=ids, scenario=scenario, inputs=inputs or {})["profiles"]
        if len(rows) != len(ids):
            raise HutrError("Сервис не вернул все результаты запуска")
        return [ProfileLaunch._read(row, key) for row, key in zip(rows, ids)]

    def stop_batch(self, launches: list[ProfileLaunch] | tuple[ProfileLaunch, ...]) -> list[str]:
        if not isinstance(launches, (list, tuple)) or not all(isinstance(p, ProfileLaunch) for p in launches):
            raise TypeError("Передайте результаты start_profile или start_batch")
        if not 1 <= len(launches) <= 50:
            raise ValueError("Выберите от 1 до 50 профилей")
        if len({p.profile_id for p in launches}) != len(launches):
            raise ValueError("Профили повторяются")
        targets = [{"id": p.profile_id, "instanceId": p.instance_id} for p in launches
                   if p.instance_id and not p.already_running and not p.webdriver]
        if not targets:
            return ["skipped"] * len(launches)
        rows = self._rpc("stop_batch", targets=targets)["profiles"]
        if [row["id"] for row in rows] != [p["id"] for p in targets]:
            raise HutrError("Сервис вернул неожиданные результаты закрытия")
        results = {row["id"]: row["state"] for row in rows}
        return [results.get(p.profile_id, "skipped") for p in launches]

    def stop_profile(self, launch: ProfileLaunch) -> str:
        return self.stop_batch([launch])[0]

    @contextmanager
    def open_profile(self, profile_id: str | UUID, *, headless: bool | None = None) -> Iterator[ProfileLaunch]:
        launch = self.start_profile(profile_id, headless=headless)
        if launch.instance_id is None:
            raise HutrError("Профиль уже открыт" if launch.already_running else "Профиль не запущен")
        try:
            yield launch
        finally:
            state = self.stop_profile(launch)
            if state not in ("stopped", "already_closed", "replaced"):
                raise HutrError(f"Не удалось закрыть запуск {launch.instance_id} ({state})")

    def profile_catalog(self, *, archived: bool = False, query: str = "", folder: str | None = None,
                        tags: list[str] | tuple[str, ...] = (), pinned: bool | None = None,
                        runtime: str | None = None, open: bool | None = None,
                        webdriver: bool | None = None) -> list[CatalogEntry]:
        if not isinstance(archived, bool) or not isinstance(query, str):
            raise TypeError("Укажите строку query и логическое значение archived")
        if folder is not None and not isinstance(folder, str):
            raise TypeError("Укажите название папки строкой")
        if runtime not in (None, "local", "isolated"):
            raise ValueError("Выберите local или isolated")
        for flag in (pinned, open, webdriver):
            if flag is not None and not isinstance(flag, bool):
                raise TypeError("Флаги pinned, open и webdriver должны быть логическими")
        filters = {"archived": archived, "query": query, "folder": folder, "tags": _tags(tags),
                   "pinned": pinned, "runtime": runtime, "open": open, "webdriver": webdriver}
        rows = self._rpc("profile_catalog", filter=filters)["profiles"]
        return [CatalogEntry(p["id"], p["name"], p["runtime"], p["open"], p["webdriver"], p["tabCount"],
                             p["folder"], tuple(p["tags"]), p["pinned"], p["archivedAt"],
                             isolated_window=p.get("isolatedWindow", False)) for p in rows]

    def organize_profiles(self, profile_ids: _ProfileIds, *, folder: str | None = None,
                          pinned: bool | None = None, add_tags: list[str] | tuple[str, ...] = (),
                          remove_tags: list[str] | tuple[str, ...] = ()) -> int:
        if folder is not None and not isinstance(folder, str):
            raise TypeError("Укажите название папки строкой")
        if pinned is not None and not isinstance(pinned, bool):
            raise TypeError("Укажите логическое значение pinned")
        changes = {"folder": folder, "pinned": pinned, "addTags": _tags(add_tags), "removeTags": _tags(remove_tags)}
        if folder is None and pinned is None and not add_tags and not remove_tags:
            raise ValueError("Выберите хотя бы одно изменение")
        return self._rpc("organize_profiles", ids=_profile_ids(profile_ids), changes=changes)["updated"]

    def archive_profiles(self, profile_ids: _ProfileIds) -> int:
        return self._rpc("archive_profiles", ids=_profile_ids(profile_ids))["updated"]

    def restore_profiles(self, profile_ids: _ProfileIds) -> int:
        return self._rpc("restore_profiles", ids=_profile_ids(profile_ids))["updated"]

    def copy_profile(self, profile_id: str | UUID, name: str, *, runtime: str, window_size: bool = False,
                     search_engine: bool = False, start_urls: bool = False, site_rules: bool = False,
                     folder_and_tags: bool = False) -> str:
        if runtime not in ("local", "isolated"):
            raise ValueError("Выберите local или isolated")
        if not isinstance(name, str) or not name.strip():
            raise ValueError("Укажите название копии")
        options = {"windowSize": window_size, "searchEngine": search_engine, "startUrls": start_urls,
                   "siteRules": site_rules, "folderAndTags": folder_and_tags}
        if not all(isinstance(value, bool) for value in options.values()):
            raise TypeError("Выбор настроек копии задаётся логическими значениями")
        options.update(name=name.strip(), runtime=runtime)
        return self._rpc("copy_profile", id=str(UUID(str(profile_id))), options=options)["id"]

    def list_presets(self) -> list[Preset]:
        return [Preset(item["id"], item["name"]) for item in self._rpc("list_presets")["presets"]]

    def create_preset(self, name: str, *, window_size: tuple[int, int] | str | None = None,
                      start_urls: list[str] | None = None,
                      search_provider: str | dict[str, str] | None = None) -> str:
        changes = _startup_changes(window_size, start_urls, search_provider)
        return self._rpc("create_preset", name=_preset_name(name), changes=changes)["id"]

    def preset_startup(self, preset_id: str | UUID) -> PresetStartup:
        return PresetStartup._read(self._rpc("preset_startup", id=str(UUID(str(preset_id)))))

    def update_preset(self, preset_id: str | UUID, *, name: str | _Unchanged = _KEEP,
                      window_size: tuple[int, int] | str | None | _Unchanged = _KEEP,
                      start_urls: list[str] | None | _Unchanged = _KEEP,
                      search_provider: str | dict[str, str] | None | _Unchanged = _KEEP) -> PresetStartup:
        changes = _startup_changes(window_size, start_urls, search_provider)
        if not changes and name is _KEEP:
            raise ValueError("Выберите изменение пресета")
        title = None if name is _KEEP else _preset_name(name)
        return PresetStartup._read(self._rpc("update_preset", id=str(UUID(str(preset_id))),
                                             name=title, changes=changes))

    def delete_preset(self, preset_id: str | UUID) -> None:
        self._rpc("delete", entity="preset", id=str(UUID(str(preset_id))))

    def profile_startup(self, profile_id: str | UUID) -> Startup:
        item = self._rpc("profile_startup", id=str(UUID(str(profile_id))))
        window = item["windowSize"]
        return Startup(item["presetId"], item["searchProvider"],
                       tuple(window) if window is not None else None, item["startPageCount"],
                       item.get("isolatedWindow", False))

    def _export_startup(self, source: dict[str, str], include_urls: bool) -> str:
        if not isinstance(include_urls, bool):
            raise TypeError("include_urls должен быть логическим значением")
        return self._rpc("export_startup", source=source, includeUrls=include_urls)["template"]

    def export_profile_startup(self, profile_id: str | UUID, *, include_urls: bool = False) -> str:
        return self._export_startup({"profile": str(UUID(str(profile_id)))}, include_urls)

    def export_preset_startup(self, preset_id: str | UUID, *, include_urls: bool = False) -> str:
        return self._export_startup({"preset": str(UUID(str(preset_id)))}, include_urls)

    def import_startup_preset(self, name: str, template: str) -> str:
        if not isinstance(template, str):
            raise TypeError("Передайте содержимое шаблона как строку JSON")
        return self._rpc("import_startup", target={"preset": _preset_name(name)}, template=template)["id"]

    def import_profile_startup(self, profile_ids: _ProfileIds, template: str) -> int:
        if not isinstance(template, str):
            raise TypeError("Передайте содержимое шаблона как строку JSON")
        return self._rpc("import_startup", target={"profiles": _profile_ids(profile_ids)}, template=template)["updated"]

    def update_startup(self, profile_ids: _ProfileIds, *,
                       isolated_window: bool | _Unchanged = _KEEP,
                       window_size: tuple[int, int] | str | None | _Unchanged = _KEEP,
                       start_urls: list[str] | None | _Unchanged = _KEEP,
                       search_provider: str | dict[str, str] | None | _Unchanged = _KEEP) -> int:
        ids = _profile_ids(profile_ids)
        changes = _startup_changes(window_size, start_urls, search_provider)
        if isolated_window is not _KEEP:
            if not isinstance(isolated_window, bool):
                raise TypeError("isolated_window должен быть логическим значением")
            changes["isolatedWindow"] = isolated_window
        if not changes:
            raise ValueError("Выберите хотя бы одну настройку запуска")
        return self._rpc("update_startup", ids=ids, changes=changes)["updated"]

    def create_profile(self, name: str, *, runtime: str = "local",
                       isolated_window: bool = False,
                       preset_id: str | UUID | None = None,
                       window_size: tuple[int, int] | str | None = None,
                       start_urls: list[str] | None = None) -> str:
        if runtime not in ("local", "isolated"):
            raise ValueError("Выберите local или isolated")
        if not isinstance(name, str) or not name.strip():
            raise ValueError("Укажите название профиля")
        _validate_size(window_size)
        _validate_pages(start_urls)
        settings = {"runtime": runtime}
        if not isinstance(isolated_window, bool):
            raise TypeError("isolated_window должен быть логическим значением")
        if isolated_window:
            if runtime != "isolated":
                raise ValueError("Для isolated_window нужен изолированный профиль")
            settings["isolatedWindow"] = True
        if start_urls is not None:
            settings["startUrls"] = start_urls
        if window_size == "system":
            settings["systemWindowSize"] = True
        elif window_size is not None:
            settings["windowSize"] = window_size
        preset = str(UUID(str(preset_id))) if preset_id is not None else None
        value = {"name": name.strip(), "presetId": preset, "settings": settings}
        return self._rpc("save", entity="profile", value=value)["id"]

    def list_scenarios(self) -> list[ScenarioInfo]:
        return [ScenarioInfo(row["id"], row["name"], row["stepCount"], tuple(row.get("inputs", ())))
                for row in self._rpc("list_scenarios")["scenarios"]]

    def save_scenario(self, name: str, steps: list[dict], *, scenario_id: str | UUID | None = None) -> str:
        if not isinstance(name, str) or not name.strip():
            raise ValueError("Укажите название сценария")
        if not isinstance(steps, list) or not 1 <= len(steps) <= 100 or not all(isinstance(s, dict) for s in steps):
            raise ValueError("Передайте список из 1–100 шагов")
        key = None if scenario_id is None else str(UUID(str(scenario_id)))
        return self._rpc("save", entity="scenario", id=key, value={"name": name.strip(), "steps": steps})["id"]

    def run_scenario(self, profile_id: str | UUID, scenario_id: str | UUID, *, tab: str | None = None,
                     inputs: dict[str, str] | None = None) -> str:
        if tab is not None and (not isinstance(tab, str) or not tab.strip()):
            raise ValueError("Укажите идентификатор вкладки")
        if inputs is None:
            inputs = {}
        if not isinstance(inputs, dict) or not all(isinstance(k, str) and isinstance(v, str) for k, v in inputs.items()):
            raise TypeError("Передайте переменные словарём строк")
        return self._rpc("run", id=str(UUID(str(profile_id))), scenario=str(UUID(str(scenario_id))),
                         tab=tab, inputs=inputs)["id"]

    def get_run(self, run_id: str | UUID, *, wait_ms: int = 0) -> RunSnapshot:
        if type(wait_ms) is not int or not 0 <= wait_ms <= 30000:
            raise ValueError("Укажите время ожидания от 0 до 30 000 мс")
        row = self._rpc("get_run", id=str(UUID(str(run_id))), waitMs=wait_ms)
        return RunSnapshot(row["id"], row["profileId"], row["scenarioId"], row["startedAt"],
                           row["name"], row["state"], row["step"], row["total"], tuple(row["results"]),
                           tuple(row.get("screenshotSteps", ())), row.get("error"))

    def control_run(self, run_id: str | UUID, action: str) -> None:
        if action not in ("pause", "continue", "cancel", "retry", "skip"):
            raise ValueError("Выберите pause, continue, cancel, retry или skip")
        self._rpc("control", id=str(UUID(str(run_id))), action=action)

    def check(self, profile_id: str | UUID, selector: str, condition: str, *,
              expected: str | None = None, timeout_ms: int = 10000, tab: str | None = None) -> bool:
        if not isinstance(selector, str) or not selector.strip():
            raise ValueError("Укажите CSS, testid=значение или role=button:Сохранить")
        if type(timeout_ms) is not int or not 100 <= timeout_ms <= 60000:
            raise ValueError("Укажите время ожидания от 100 до 60 000 мс")
        if tab is not None and (not isinstance(tab, str) or not tab):
            raise ValueError("Укажите идентификатор вкладки")
        step = {"action": "check", "selector": selector, "condition": condition, "timeout_ms": timeout_ms}
        if condition in ("text_equals", "text_contains"):
            if not isinstance(expected, str) or not expected.strip():
                raise ValueError("Укажите ожидаемый текст")
            step["expected"] = expected
        elif condition not in ("visible", "hidden", "missing", "enabled", "disabled", "checked", "unchecked"):
            raise ValueError("Неизвестное условие проверки")
        elif expected is not None:
            raise ValueError("Для этого условия текст не требуется")
        result = self._rpc("execute", id=str(UUID(str(profile_id))), tab=tab, step=step)
        return result["matched"]

    def driver(self, profile_id: str | UUID, *, options=None) -> Driver:
        _require_selenium()
        target = str(UUID(str(profile_id)))
        options = deepcopy(options) if options is not None else webdriver.ChromeOptions()
        options.set_capability("hutr:profileId", target)
        executor = _Connection(self)
        try:
            return Driver(command_executor=executor, options=options, file_detector=UselessFileDetector())
        except BaseException:
            executor.close()
            raise
