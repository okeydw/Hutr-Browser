import argparse
import json
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
from threading import Event, Thread
from unittest.mock import patch

from selenium import webdriver
from selenium.common.exceptions import SessionNotCreatedException
from selenium.webdriver.common.by import By
from selenium.webdriver.remote.file_detector import LocalFileDetector, UselessFileDetector
from selenium.webdriver.support.ui import WebDriverWait


@contextmanager
def local_page(hold=None):
    class Page(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path == "/hold" and hold:
                arrived, release = hold
                arrived.set()
                if not release.wait(20):
                    self.send_error(504)
                    return
                self.path = "/"
            if self.path.startswith("/no-content?"):
                self.send_response(204)
                self.end_headers()
                return
            if self.path == "/":
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.end_headers()
                self.wfile.write(("<title>Форма</title><link rel='icon' href='data:,'>"
                                   "<input id='name'><input id='files' type='file' multiple>"
                                   "<button id='count' onclick='this.textContent=Number(this.textContent)+1'>0</button>").encode())
                return
            self.send_error(404)

        def do_POST(self):
            self.rfile.read(int(self.headers.get('Content-Length', 0)))
            self.server.requests.append(self.path)
            self.send_response(302)
            self.send_header("Location", "/redirect")
            self.end_headers()

        def log_message(self, *args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Page) as server:
        server.requests = []
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            yield f"http://127.0.0.1:{server.server_port}", server.requests
        finally:
            server.shutdown()


def expect(error, action):
    try:
        action()
    except error:
        return
    raise AssertionError(f"Expected {error.__name__}")


def verify_parent_exit(binary, directory, data, profile):
    child = """
import os
import sys
from hutr import Hutr
with Hutr.launch(sys.argv[1], data_dir=sys.argv[2]) as app:
    driver = app.driver(sys.argv[3])
    assert driver.window_handles
    print(app._port, flush=True)
    os._exit(0)
"""
    run = subprocess.run([sys.executable, "-c", child, binary, data, profile],
                         cwd=directory, stdout=subprocess.PIPE, timeout=120, check=True)
    port = int(run.stdout.strip())
    deadline = time.monotonic() + 40
    while True:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=6):
                pass
        except ConnectionRefusedError:
            break
        except TimeoutError:
            pass
        assert time.monotonic() < deadline, "Hutr failed to stop after Python exit"
        time.sleep(0.1)
    from hutr import Hutr
    with Hutr.launch(binary, data_dir=data) as restarted:
        while True:
            try:
                with restarted.driver(profile) as fresh:
                    assert fresh.window_handles
                break
            except SessionNotCreatedException:
                if time.monotonic() >= deadline:
                    raise
                time.sleep(0.1)
    print("Unexpected Python exit released the API and profile")


def verify_cleanup(root, stage):
    deadline = time.monotonic() + 8
    while entries := list(root.glob("Hutr-*")):
        if time.monotonic() >= deadline:
            names = [[f.name for f in path.iterdir()][:10] for path in entries]
            raise AssertionError(f"Portable runtime still present after {stage}: {names}")
        time.sleep(0.1)


def check_templates(app, source, preset, origin):
    from hutr import HutrError
    portable = app.export_profile_startup(source)
    assert json.loads(portable) == {"version":1,"changes":{"windowSize":[1160,740],"searchProvider":"brave"}}
    complete = app.export_preset_startup(preset, include_urls=True)
    assert json.loads(complete)["changes"]["startUrls"] == [origin + "/#one",origin + "/#two"]
    assert app.export_profile_startup(source, include_urls=True) == complete
    one = app.import_startup_preset("Из шаблона", complete)
    two = app.import_startup_preset("Из шаблона", portable)
    assert one != two and app.preset_startup(one).start_page_count == 2
    assert app.preset_startup(two).start_page_count == 0
    assert app.import_profile_startup(source, portable) == 1
    assert app.profile_startup(source).start_page_count == 2
    expect(TypeError, lambda: app.export_profile_startup(source, include_urls="false"))
    expect(HutrError, lambda: app.import_profile_startup(source, '{"version":1,"changes":{"scriptIds":[]}}'))
    app.update_startup(source, window_size=None, search_provider=None)
    app.delete_preset(one)
    app.delete_preset(two)
    print("Startup template export, selective import, duplicate names and invalid fields passed")


def create_startup_profiles(app, origin, isolated):
    from hutr import HutrError
    pages = [origin + "/#one", origin + "/#two"]
    key = app.create_preset("Рабочий стол", search_provider="brave", start_urls=pages, window_size=(1160, 740))
    unused = app.create_preset("Временный")
    app.delete_preset(unused)
    expect(HutrError, lambda: app.preset_startup(unused))
    expect(ValueError, lambda: app.create_preset("  "))
    expect(ValueError, lambda: app.update_preset(key))
    expect(HutrError, lambda: app.update_preset(key, name="Ошибка", start_urls=["file:///private.txt"]))
    choices = app.list_presets()
    assert [row.name for row in choices[:3]] == ["Стандартный", "Повседневная работа", "Исследования"]
    assert choices[0].id is None and (key, "Рабочий стол") in [(row.id, row.name) for row in choices]
    expect(ValueError, lambda: app.create_profile("Bad", preset_id="unknown"))
    expect(ValueError, lambda: app.create_profile("Bad", window_size=(True, 800)))
    expect(TypeError, lambda: app.create_profile("Bad", start_urls=origin))
    expect(HutrError, lambda: app.create_profile("Bad", start_urls=["file:///private.txt"]))
    inherited = app.create_profile("Основной", preset_id=key)
    check_templates(app, inherited, key, origin)
    runtime = "isolated" if isolated else "local"
    system = app.create_profile("Без адресов", preset_id=key, window_size="system", start_urls=[], runtime=runtime)
    fixed = app.create_profile("Свой размер", preset_id=key, window_size=(1024, 700), start_urls=[origin])
    summary = app.profile_startup(inherited)
    assert summary.preset_id == key and summary.search_provider == "brave"
    assert summary.window_size == (1160, 740) and summary.start_page_count == 2
    with app.driver(inherited) as driver:
        handles = driver.window_handles
        assert len(handles) == 2, handles
        urls = set()
        for handle in handles:
            driver.switch_to.window(handle)
            WebDriverWait(driver, 5).until(lambda d: d.title == "Форма")
            urls.add(driver.current_url)
        assert urls == set(pages), urls
        assert driver.get_window_size() == {"width": 1160, "height": 740}, driver.get_window_size()
    expect(HutrError, lambda: app.delete_preset(key))
    summary = app.update_preset(key, name="Обновлённый")
    assert summary.profile_count == 3 and summary.archived_count == 0
    assert summary.start_page_count == 2 and summary.window_size == (1160, 740)
    summary = app.update_preset(key, window_size=(1180, 760), start_urls=[origin + "/#edited"], search_provider="yandex")
    assert summary.name == "Обновлённый" and summary == app.preset_startup(key)
    return inherited, system, fixed


def verify_startup_profiles(app, origin, baseline, inherited, system, fixed):
    for profile in (inherited, system, fixed):
        assert app.profile_startup(profile).search_provider == "yandex"
    for profile, url, size in [(inherited, origin + "/#edited", (1180, 760)), (fixed, origin + "/", (1024, 700))]:
        summary = app.profile_startup(profile)
        assert summary.window_size == size and summary.start_page_count == 1
        with app.driver(profile) as driver:
            assert len(driver.window_handles) == 1
            WebDriverWait(driver, 5).until(lambda d: d.current_url == url)
            assert driver.get_window_size() == {"width": size[0], "height": size[1]}, driver.get_window_size()
    summary = app.profile_startup(system)
    assert summary.window_size is None and summary.start_page_count == 0
    with app.driver(baseline) as driver:
        default = driver.get_window_size()
    with app.driver(system) as driver:
        assert len(driver.window_handles) == 1 and driver.current_url == "about:blank", driver.current_url
        assert driver.get_window_size() == default, (driver.get_window_size(), default)


def update_startup_profiles(app, origin, isolated, inherited, system, fixed):
    from hutr import HutrError
    from uuid import UUID
    before = {key: app.profile_startup(key) for key in (inherited, system, fixed)}
    expect(ValueError, lambda: app.update_startup(fixed))
    expect(ValueError, lambda: app.update_startup([], window_size=None))
    expect(ValueError, lambda: app.update_startup([fixed, UUID(fixed)], start_urls=[]))
    expect(ValueError, lambda: app.update_startup(fixed, window_size=(400, False)))
    expect(TypeError, lambda: app.update_startup(fixed, start_urls=origin))
    expect(ValueError, lambda: app.update_startup(fixed, search_provider="unknown"))
    expect(HutrError, lambda: app.update_startup([fixed, inherited], start_urls=["file:///private.txt"]))
    if isolated:
        expect(HutrError, lambda: app.update_startup([fixed, system], start_urls=[origin], window_size="system"))
        expect(HutrError, lambda: app.update_startup([fixed, system], start_urls=None))
    assert all(app.profile_startup(key) == value for key, value in before.items())
    with app.driver(fixed) as active:
        handle = active.current_window_handle
        assert app.update_startup([UUID(fixed), system], window_size=(1090, 715), start_urls=[],
                                  search_provider="brave") == 2
        assert app.profile_startup(system) == app.profile_startup(fixed)
        assert app.update_startup(fixed, start_urls=[origin + "/#updated"]) == 1
        assert app.update_startup(UUID(fixed), search_provider={"name": "Local", "url": origin + "/?q={!query}"}) == 1
        assert active.current_window_handle == handle and active.current_url == origin + "/"
        assert active.get_window_size() == {"width": 1024, "height": 700}
    assert app.profile_startup(inherited) == before[inherited]


def verify_startup_update(app, origin, inherited, system, fixed):
    for profile, search, url in [(fixed, "custom", origin + "/#updated"), (system, "brave", "about:blank")]:
        summary = app.profile_startup(profile)
        assert summary.window_size == (1090, 715) and summary.search_provider == search
        with app.driver(profile) as driver:
            WebDriverWait(driver, 5).until(lambda d: d.current_url == url)
            assert driver.get_window_size() == {"width": 1090, "height": 715}, driver.get_window_size()
    assert app.update_startup(fixed, start_urls=None, window_size=None, search_provider=None) == 1
    assert app.profile_startup(fixed) == app.profile_startup(inherited)
    assert app.update_startup(system, window_size="system", search_provider=None) == 1
    assert app.profile_startup(system).window_size is None
    assert app.profile_startup(system).start_page_count == 0
    assert app.profile_startup(system).search_provider == "yandex"


def check_catalog(app, source, other, error):
    assert app.organize_profiles([source, other], folder="Команда", add_tags=["Web", "Тест"]) == 2
    assert app.organize_profiles(source, pinned=True, remove_tags=["web"], add_tags=["Проверка"]) == 1
    assert app.profile_catalog(folder="команда", tags=["ТЕСТ", "проверка"])[0].id == source
    assert [row.id for row in app.profile_catalog(folder=" команда ")] == [source, other]
    assert not app.profile_catalog(folder="")
    assert app.profile_catalog(tags=["Web"])[0].id == other
    expect(ValueError, lambda: app.profile_catalog(tags="Web"))
    expect(TypeError, lambda: app.profile_catalog(open=1))
    expect(ValueError, lambda: app.organize_profiles([source, source], pinned=True))
    expect(ValueError, lambda: app.restore_profiles([]))
    expect(TypeError, lambda: app.copy_profile(source, "Копия", runtime="isolated", window_size=1))
    copied = app.copy_profile(source, "Копия", runtime="isolated", folder_and_tags=True, window_size=True)
    found = app.profile_catalog(query="КОП   команда", runtime="isolated", open=False, pinned=False)
    assert len(found) == 1 and found[0].id == copied
    assert found[0].tags == ("Тест", "Проверка") and found[0].archived_at is None
    assert app.archive_profiles(copied) == 1
    expect(error, lambda: app.organize_profiles((source, copied), folder="Смена"))
    assert app.profile_catalog(query=source)[0].folder == "Команда"
    assert not app.profile_catalog(query=copied)
    assert len(app.list_profiles()) == 2
    return copied


def verify_scenario_sdk(app, driver, profile, origin):
    from hutr import HutrError
    from uuid import UUID, uuid4

    assert app.list_scenarios() == []
    expect(ValueError, lambda: app.save_scenario("Пустой", []))
    expect(HutrError, lambda: app.get_run(uuid4()))
    expect(ValueError, lambda: app.get_run(uuid4(), wait_ms=30001))
    expect(ValueError, lambda: app.control_run(uuid4(), "unknown"))
    initial = driver.current_window_handle
    driver.switch_to.new_window("tab")
    driver.get(origin)
    tab = driver.current_window_handle
    driver.execute_script("""
        document.body.innerHTML = '<button>Сохранить</button><output id="result">Ожидание</output>';
        window.clicks = 0;
        document.querySelector('button').onclick = () => {
            window.clicks++;
            setTimeout(() => document.querySelector('output').textContent = 'Готово', 120);
        };
    """)
    driver.switch_to.window(initial)
    scenario = app.save_scenario("Отчёт", [
        {"action": "click", "selector": "role=button:Сохранить"},
        {"action": "check", "selector": "#result", "condition": "text_equals", "expected": "Готово"},
        {"action": "read", "selector": "#result"},
        {"action": "screenshot"},
    ])
    row, = app.list_scenarios()
    assert (row.id, row.name, row.step_count) == (scenario, "Отчёт", 4)
    run = app.run_scenario(UUID(profile), scenario, tab=tab)
    result = app.get_run(UUID(run), wait_ms=8000)
    assert result.state == "completed" and not result.error, (result, result.error)
    assert (result.id, result.profile_id, result.scenario_id) == (run, profile, scenario)
    assert result.step == 3 and result.total == 4 and result.screenshot_steps == (3,)
    assert result.results[2] == "Готово" and "Готово" not in repr(result)
    png = Path(result.results[3]["path"]).read_bytes()
    assert png.startswith(b"\x89PNG")
    size = int.from_bytes(png[16:20], "big"), int.from_bytes(png[20:24], "big")
    assert driver.current_window_handle == initial
    assert driver.execute_script("return !document.hidden")
    assert driver.find_element(By.ID, "name").get_property("value") == "Привет"
    driver.switch_to.window(tab)
    viewport = driver.execute_script("return [innerWidth*devicePixelRatio, innerHeight*devicePixelRatio]")
    assert all(abs(a - b) <= 1 for a, b in zip(size, viewport)), (size, viewport)
    assert driver.execute_script("return window.clicks") == 1
    expect(HutrError, lambda: app.control_run(run, "retry"))
    slow = [{"action": "wait", "selector": "#later", "timeoutMs": 10000}]
    assert app.save_scenario("Ожидание", slow, scenario_id=UUID(scenario)) == scenario
    waiting = app.run_scenario(profile, scenario, tab=tab)
    assert app.get_run(waiting, wait_ms=75).state in ("queued", "running")
    app.control_run(waiting, "cancel")
    assert app.get_run(waiting, wait_ms=3000).state == "cancelled"
    assert app.get_run(run) == result
    absent = [{"action": "click", "selector": "#absent"}]
    choice = app.save_scenario("Без повтора", absent)
    uncertain = app.run_scenario(profile, choice, tab=tab)
    assert app.get_run(uncertain, wait_ms=3000).state == "ambiguous"
    app.control_run(uncertain, "skip")
    skipped = app.get_run(uncertain, wait_ms=3000)
    assert skipped.state == "completed" and skipped.results == ({"skipped": True},)
    assert driver.execute_script("return window.clicks") == 1
    driver.execute_script("""
        document.body.innerHTML = '<label>Город<input></label><p></p>';
        document.querySelector('input').oninput = e => document.querySelector('p').textContent = e.target.value;
    """)
    form = app.save_scenario("Города", [
        {"action": "fill", "selector": "role=textbox:Город", "template": True, "value": "{{city}}"},
        {"action": "check", "selector": "p", "condition": "text_equals", "template": True, "expected": "{{city}}"},
    ])
    assert next(item for item in app.list_scenarios() if item.id == form).inputs == ("city",)
    expect(TypeError, lambda: app.run_scenario(profile, form, inputs={"city": 10}))
    expect(HutrError, lambda: app.run_scenario(profile, form))
    expect(HutrError, lambda: app.run_scenario(profile, form, inputs={"city": "А", "typo": "Б"}))
    assert driver.find_element(By.TAG_NAME, "input").get_property("value") == ""
    for city in ["Омск", 'Томск "А" {{literal}}']:
        key = app.run_scenario(profile, form, tab=tab, inputs={"city": city})
        report = app.get_run(key, wait_ms=6000)
        assert report.state == "completed", report.error
        assert city not in str(report.results)
        assert driver.find_element(By.TAG_NAME, "input").get_property("value") == city
        assert city not in str(app.journal(run_id=key))
        assert city not in str(app._rpc("state")["config"]["scenarios"][form])
    print("Scenario inputs bound once on two launches without changing saved steps or journal")
    driver.close()
    driver.switch_to.window(initial)
    print("Scenario SDK selected a separate tab, returned a PNG and handled timeout, cancellation and skip")


def verify_operations(binary, data, origin):
    from concurrent.futures import ThreadPoolExecutor
    from uuid import uuid4
    from hutr import Hutr, HutrError
    with Hutr.launch(binary, data_dir=data) as app:
        one = app.create_profile("Форма", start_urls=[origin])
        two = app.create_profile("Копия", start_urls=[origin])
        key = uuid4()
        command = {"method": "start", "id": one}
        with ThreadPoolExecutor(max_workers=4) as pool:
            ids = list(pool.map(lambda _: app.submit_operation(key, command), range(4)))
        assert len(set(ids)) == 1
        launch, = app.wait_operation(ids[0]).launches()
        assert launch.instance_id and not launch.already_running
        expect(HutrError, lambda: app.submit_operation(key, dict(command, id=two)))
        expect(ValueError, lambda: app.get_operation(ids[0], wait_ms=30001))
        expect(ValueError, lambda: app.submit_operation(uuid4(), {"method": "stop", "id": one}))
        scenario = app.save_scenario("Проверка", [{"action": "wait", "selector": "#name"}])
        run_key = uuid4()
        run = {"method": "run", "id": one, "scenario": scenario}
        accepted = app.submit_operation(run_key, run)
        snapshot = app.get_operation(accepted, wait_ms=5000)
        assert snapshot.state == "completed" and app.get_run(snapshot.result["id"], wait_ms=5000).state == "completed"
        assert app.submit_operation(run_key, run) == accepted
        click_key = uuid4()
        click = {"method": "execute", "id": one, "step": {"action": "click", "selector": "#count"}}
        app.submit_operation(click_key, click)
        retried = app.submit_operation(click_key, click)
        assert app.get_operation(retried, wait_ms=5000).state == "completed"
        assert app.submit_operation(click_key, click) == retried
        read = {"method": "execute", "id": one, "step": {"action": "read", "selector": "#count"}}
        assert app.get_operation(app.submit_operation(uuid4(), read), wait_ms=5000).result == "1"
        step = {"method": "execute", "id": one, "step": {"action": "wait", "selector": "#missing", "timeout_ms": 700}}
        delayed = app.submit_operation(uuid4(), step)
        assert app.get_operation(delayed, wait_ms=10).state == "running"
        assert app.get_operation(delayed, wait_ms=4000).state == "failed"
        assert app.stop_profile(launch) == "stopped"
        assert app.submit_operation(key, command) == ids[0]
        assert app.get_operation(ids[0]).launches() == [launch]
        assert not any(p.open for p in app.list_profiles())
        batch_key = uuid4()
        batch = {"method": "start_batch", "ids": [one, two, str(uuid4())], "scenario": scenario}
        operation = app.submit_operation(batch_key, batch)
        completed = app.wait_operation(operation)
        rows = completed.launches()
        assert [p.profile_id for p in rows] == batch["ids"], completed
        assert rows[2].error and all(app.get_run(p.run_id, wait_ms=5000).state == "completed" for p in rows[:2])
        assert app.stop_batch(rows) == ["stopped", "stopped", "skipped"]
        assert app.submit_operation(batch_key, batch) == operation
        assert app.get_operation(operation).launches() == rows
        assert not any(p.open for p in app.list_profiles())
    print("Operation retries, concurrent requests, partial results and scenario ownership passed")


def verify_batch_cancel(binary, data):
    from uuid import uuid4
    from hutr import Hutr, HutrError
    arrived, release = Event(), Event()
    with local_page((arrived, release)) as (origin, _), Hutr.launch(binary, data_dir=data) as app:
        first = app.create_profile("Открыт", start_urls=[origin])
        current = app.create_profile("Открывается", start_urls=[origin + "/hold"])
        pending = app.create_profile("В очереди", start_urls=[origin])
        key = uuid4()
        command = {"method": "start_batch", "ids": [first, current, current, pending]}
        operation = app.submit_operation(key, command)
        try:
            assert arrived.wait(20), "Second launch did not reach local page"
            snapshot = app.get_operation(operation)
            assert snapshot.state == "running" and snapshot.current_profile_id == current, snapshot
            assert snapshot.processed == 1 and snapshot.total == 3 and not snapshot.cancel_requested
            expect(HutrError, snapshot.launches)
            expect(TypeError, lambda: snapshot.launches(allow_partial="no"))
            expect(ValueError, lambda: app.wait_operation(operation, timeout_ms=0))
            expect(TimeoutError, lambda: app.wait_operation(operation, timeout_ms=50))
            ready, = snapshot.launches(allow_partial=True)
            assert ready.profile_id == first and ready.instance_id
            cancelled = app.cancel_start_batch(operation)
            assert cancelled.cancel_requested and cancelled.current_profile_id == current
            assert app.cancel_start_batch(operation) == cancelled
            assert app.submit_operation(key, command) == operation
        finally:
            release.set()
        final = app.wait_operation(operation)
        assert final.state == "completed" and final.cancel_requested and final.current_profile_id is None, final
        assert final.processed == 2 and final.total == 3
        rows = final.launches()
        assert [p.profile_id for p in rows] == [first, current, pending]
        assert [p.state for p in rows] == ["running", "running", "cancelled"], rows
        assert rows[0] == ready and not rows[2].instance_id and not rows[2].error
        assert app.cancel_start_batch(operation) == final
        assert not app.journal(profile_id=pending).events
        assert app.check(current, "#name", "visible")
        assert app.stop_batch(rows) == ["stopped", "stopped", "skipped"]
        standalone = app.submit_operation(uuid4(), {"method": "start", "id": pending})
        expect(HutrError, lambda: app.cancel_start_batch(standalone))
        standalone_row, = app.wait_operation(standalone).launches()
        assert app.stop_profile(standalone_row) == "stopped"
    print("Queue cancellation preserved current and previous launches, skipped queued profile and allowed a fresh launch")


def verify_owned_profiles(binary, data, origin):
    from hutr import Hutr, HutrError
    with Hutr.launch(binary, data_dir=data) as app:
        first, second, extra = [app.create_profile(name, start_urls=[origin]) for name in ("One", "Two", "Three")]
        expect(TypeError, lambda: app.start_profile(first, headless="no"))
        expect(ValueError, lambda: app.start_batch([first, first]))
        expect(ValueError, lambda: app.start_batch([first], inputs={"v": "test"}))
        expect(TypeError, lambda: app.stop_profile(first))
        existing = app.start_profile(first)
        assert existing.instance_id and existing.headless and not existing.webdriver
        try:
            with app.open_profile(first):
                raise AssertionError("Reused an existing window")
        except HutrError:
            pass
        scenario = app.save_scenario("Local form", [
            {"action":"wait","selector":"#name"},
            {"action":"fill","selector":"#name","template":True,"value":"{{city}}"},
        ])
        rows = app.start_batch([first, second, extra], scenario_id=scenario, inputs={"city":"Томск"})
        assert rows[0].already_running and rows[0].scenario_error and not rows[0].instance_id
        assert rows[1].instance_id and rows[1].run_id and not rows[1].scenario_error, rows
        assert rows[2].error and rows[2].state == "failed" and rows[2].stage == "capacity", rows
        assert all(row.start_page_number is None for row in rows)
        assert rows[0].stage is None and rows[1].stage is None
        assert app.get_run(rows[1].run_id, wait_ms=8000).state == "completed"
        assert app.stop_batch(rows) == ["skipped", "stopped", "skipped"]
        assert [p.id for p in app.list_profiles() if p.open] == [first]
        assert app.stop_profile(existing) == "stopped"
        assert app.stop_profile(existing) == "already_closed"
        try:
            with app.open_profile(first) as new:
                assert new.instance_id != existing.instance_id
                assert app.stop_profile(existing) == "replaced"
                assert app.check(first, "#name", "visible")
                raise LookupError("finish")
        except LookupError as exc:
            assert str(exc) == "finish"
        assert all(not p.open for p in app.list_profiles())
        print("SDK owned launches, partial batch, skipped profiles, stale references and cleanup passed")


def verify_start_page_failure(binary, data, origin):
    from hutr import Hutr
    with Hutr.launch(binary, data_dir=data) as app:
        bad = app.create_profile("Two pages", start_urls=[origin, origin + "/no-content?private-marker"])
        good = app.create_profile("Local form", start_urls=[origin])
        first, second = app.start_batch([bad, good])
        assert first.state == "failed" and first.stage == "start_urls" and first.start_page_number == 2, first
        assert "№2" in first.error and "private-marker" not in first.error
        assert second.instance_id and second.stage is None and second.start_page_number is None
        assert app.check(good, "#name", "visible")
        try:
            with app.driver(bad):
                raise AssertionError("Unexpected session after failed navigation")
        except SessionNotCreatedException as error:
            assert "№2" in str(error) and "private-marker" not in str(error)
        assert [p.id for p in app.list_profiles() if p.open] == [good]
        app.update_startup(bad, start_urls=[origin])
        with app.driver(bad) as driver:
            WebDriverWait(driver, 5).until(lambda d: d.title == "Форма")
        assert app.stop_batch([first, second]) == ["skipped", "stopped"]
    with Hutr.launch(binary, data_dir=data) as app:
        journal = app.journal(profile_id=bad)
        assert not journal.incomplete
        failed = [e.details for e in journal.events if e.kind == "profile.start.failed"]
        assert len(failed) == 2 and {d["webdriver"] for d in failed} == {True, False}, failed
        for event in failed:
            assert event == {"id":bad, "stage":"start_urls", "startPageNumber":2, "webdriver":event["webdriver"]}
        assert origin not in str(journal) and "private-marker" not in str(journal)
    print("Failed second startup page, independent batch item, Selenium retry and journal passed")


def test_sdk(binary, root, isolated):
    destination = root / "Мой проект"
    destination.mkdir()
    module = destination / "hutr.py"
    export = [binary, "--export-python-sdk", module]
    subprocess.run(export, check=True, timeout=15)
    source = Path(__file__).resolve().parents[2] / "sdk" / "python" / "hutr.py"
    assert module.read_bytes() == source.read_bytes()
    module.write_text("custom", encoding="utf-8")
    assert subprocess.run(export, capture_output=True, timeout=15).returncode != 0
    assert module.read_text(encoding="utf-8") == "custom"
    module.unlink()
    subprocess.run(export, check=True, timeout=15)
    sys.path.insert(0, str(destination))
    from hutr import Hutr, HutrError
    import hutr
    assert Path(hutr.__file__).resolve() == module.resolve()
    data = root / "Данные Hutr"
    for origin in ["http://localhost:5000", "http://127.0.0.1:42/api", "https://127.0.0.1:443",
                   "http://127.0.0.1:5@invalid", "http://127.0.0.1:0", "http://127.0.0.1:65536"]:
        expect(ValueError, lambda: Hutr(origin, "0"*64))
    with local_page() as (origin, requests):
        redirect = Hutr(origin, "0"*64)
        expect(HutrError, redirect.list_profiles)
        expect(HutrError, lambda: redirect.driver("11111111-1111-1111-1111-111111111111"))
        assert requests == ["/api/v1", "/webdriver/session"]
        verify_owned_profiles(binary, root / "SDK launches", origin)
        verify_operations(binary, root / "SDK operations", origin)
        verify_batch_cancel(binary, root / "SDK cancel")
        verify_start_page_failure(binary, root / "Startup failure", origin)
        with Hutr.launch(binary, data_dir=data) as app:
            assert app.list_profiles() == []
            expect(ValueError, lambda: app.create_profile(" "))
            expect(ValueError, lambda: app.create_profile("Test", runtime="unknown"))
            expect(ValueError, lambda: app.driver("invalid"))
            first = app.create_profile("Работа")
            second = app.create_profile("Работа", runtime="isolated" if isolated else "local")
            assert first != second
            with patch.dict(os.environ, HUTR_ORIGIN=app._origin, HUTR_TOKEN=app._token):
                connected = Hutr.from_env()
            assert repr(connected).find(app._token) == -1
            rows = {p.id: p for p in connected.list_profiles()}
            assert set(rows) == {first, second} and rows[first].name == "Работа"
            assert not rows[first].open and not rows[first].webdriver and rows[first].tab_count == 0
            options = webdriver.ChromeOptions()
            options.page_load_strategy = "eager"
            with app.driver(first, options=options) as driver:
                assert isinstance(driver, webdriver.Remote)
                assert driver.capabilities["hutr:profileId"] == first
                assert driver.capabilities["pageLoadStrategy"] == "eager"
                assert "hutr:profileId" not in options.capabilities
                driver.get(origin)
                field = driver.find_element(By.ID, "name")
                field.send_keys("Привет")
                assert field.get_property("value") == "Привет"
                assert app.check(first, "#name", "enabled", tab=driver.current_window_handle)
                expect(ValueError, lambda: app.check(first, "#name", "text_contains"))
                expect(ValueError, lambda: app.check(first, "#name", "enabled", timeout_ms=99))
                expect(HutrError, lambda: app.check(first, "#name", "disabled", timeout_ms=200))
                files = driver.find_element(By.ID, "files")
                samples = [destination / "Первый.txt", destination / "Второй.txt"]
                for path in samples:
                    path.write_text("тест", encoding="utf-8")
                assert isinstance(driver.file_detector, UselessFileDetector)
                with driver.file_detector_context(LocalFileDetector):
                    files.send_keys("\n".join(map(str, samples)))
                assert isinstance(driver.file_detector, UselessFileDetector)
                assert driver.execute_script("return Array.from(arguments[0].files, f => f.name)", files) == [
                    path.name for path in samples
                ]
                files.clear()
                print("Exported SDK selected two files and restored ordinary text input")
                expect(SessionNotCreatedException, lambda: connected.driver(first))
                with connected.driver(second) as other:
                    assert other.capabilities["hutr:profileId"] == second
                    assert other.capabilities["hutr:runtime"] == rows[second].runtime
                    log = app.journal(current_only=True)
                    assert not log.incomplete
                    events = log.events
                    assert all(event.current_instance and not event.pending and event.date_utc for event in events)
                    first_log = connected.journal(profile_id=first)
                    assert len(first_log.events) == 2 and all(row.details["id"] == first for row in first_log.events)
                    assert not app.journal(run_id=first).events
                    expect(ValueError, lambda: app.journal(profile_id="wrong"))
                    expect(TypeError, lambda: app.journal(current_only="True"))
                    starts = [event.details for event in events if event.kind == "profile.started"]
                    assert [(row["id"], row["runtime"], row["webdriver"]) for row in starts] == [
                        (first, "local", True), (second, rows[second].runtime, True)
                    ]
                    failures = [event.details for event in events if event.kind == "profile.start.failed"]
                    assert failures == [{"id": first, "stage": "busy", "webdriver": True}]
                    assert "Привет" not in str(events)
                    assert all(path.name not in str(events) for path in samples)
                    other.execute_script("document.title='Second'")
                    other.execute_script("""
                        const message = document.createElement('p');
                        message.dataset.testid = 'status';
                        document.body.append(message);
                        setTimeout(() => message.textContent = 'Готово', 250);
                    """)
                    assert connected.check(second, "testid=status", "text_equals", expected="Готово",
                                           timeout_ms=3000, tab=other.current_window_handle)
                    print("SDK condition checks and timeout passed on explicitly selected tabs")
                    assert driver.title == "Форма" and other.title == "Second"
                    other.switch_to.new_window("tab")
                    WebDriverWait(other, 5).until(lambda _: {p.id: p.tab_count for p in app.list_profiles()}
                                                == {first: 1, second: 2})
                    assert all(p.open and p.webdriver for p in app.list_profiles())
                    live = app.profile_catalog(open=True, webdriver=True)
                    assert {row.id: row.tab_count for row in live} == {first: 1, second: 2}
                    assert not app.profile_catalog(webdriver=False)
                    assert [row.id for row in app.profile_catalog(runtime="isolated")] == ([second] if isolated else [])
                    expect(HutrError, lambda: app.archive_profiles([first, second]))
                    other.close()
                    other.switch_to.window(other.window_handles[0])
                    other.close()
                assert driver.title == "Форма"
                assert [p.id for p in app.list_profiles() if p.open] == [first]
                verify_scenario_sdk(app, driver, first, origin)
            driver.quit()
            try:
                with connected.driver(first):
                    raise LookupError("body")
            except LookupError as error:
                assert str(error) == "body"
            else:
                raise AssertionError("Original exception lost")
            assert not any(p.open for p in app.list_profiles())
            abandoned = app.driver(first)
            assert abandoned.session_id
        verify_cleanup(root, "first shutdown")
        expect(HutrError, app.list_profiles)
        with Hutr.launch(binary, data_dir=data) as restarted:
            assert {p.id for p in restarted.list_profiles()} == {first, second}
            history = restarted.journal()
            assert not history.incomplete
            assert not restarted.journal(current_only=True).events
            assert history.events and all(not row.current_instance for row in history.events)
            assert [row.id for row in history.events[:len(events)]] == [row.id for row in events]
            assert not any(row.open for row in restarted.list_profiles())
            with restarted.driver(first) as fresh:
                assert fresh.session_id != abandoned.session_id
                assert fresh.capabilities["hutr:profileId"] == first
            copied = check_catalog(restarted, first, second, HutrError)
            profiles = create_startup_profiles(restarted, origin, isolated)
        verify_cleanup(root, "second shutdown")
        with Hutr.launch(binary, data_dir=data) as restored:
            verify_startup_profiles(restored, origin, second, *profiles)
            update_startup_profiles(restored, origin, isolated, *profiles)
        verify_cleanup(root, "preset changes")
        with Hutr.launch(binary, data_dir=data) as updated:
            verify_startup_update(updated, origin, *profiles)
            archive = updated.profile_catalog(archived=True, folder="Команда", tags=["тест"])
            assert len(archive) == 1 and archive[0].id == copied and archive[0].archived_at > 0
            assert updated.restore_profiles(copied) == 1
            assert not updated.profile_catalog(archived=True)
            assert updated.organize_profiles(copied, folder="", remove_tags=["Тест", "Проверка"]) == 1
            restored_copy = updated.profile_catalog(query=copied, folder="")[0]
            assert restored_copy.tags == () and restored_copy.runtime == "isolated"
            print("SDK catalog, live sessions, filtering, organization, copy, archive, rollback and restore passed")
        verify_cleanup(root, "preset restart")
        if not isolated:
            verify_parent_exit(binary, destination, data, first)
        print("SDK export, profile summary, startup presets and edits, Selenium form, concurrent sessions, quit, exception cleanup and restart passed",
              "with Hutr-Runtime" if isolated else "locally")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--isolated", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as work:
        root = Path(work).resolve()
        env = dict(TEMP=str(root), TMP=str(root), HUTR_MAX_PROFILES="2", HUTR_DATA_DIR=str(root / "unused"))
        with patch.dict(os.environ, env):
            test_sdk(args.binary.resolve(strict=True), root, args.isolated)
        assert not (root / "unused").exists()
        verify_cleanup(root, "parent exit")


if __name__ == "__main__":
    main()
