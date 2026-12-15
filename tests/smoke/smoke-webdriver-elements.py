import argparse
import json
import os
import subprocess
import tempfile
import threading
import time
from contextlib import ExitStack, contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from selenium import webdriver
from selenium.common.exceptions import (
    ElementClickInterceptedException,
    InvalidSelectorException,
    JavascriptException,
    NoSuchElementException,
    NoSuchFrameException,
    SessionNotCreatedException,
    InvalidArgumentException,
    InvalidSessionIdException,
    NoSuchWindowException,
    StaleElementReferenceException,
    TimeoutException,
    WebDriverException,
)
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.remote.client_config import AuthType, ClientConfig
from selenium.webdriver.support.expected_conditions import staleness_of
from selenium.webdriver.support.ui import Select, WebDriverWait
from guest_fixture import PORT, start_guest_fixture
import webdriver_navigation
import webdriver_dialogs
import webdriver_windows
import webdriver_screenshots
import webdriver_print
import webdriver_actions
import webdriver_pointers
import webdriver_keys
import webdriver_forms
import webdriver_text
import webdriver_upload
import webdriver_capabilities


WINDOW_KEY = "window-fcc6-11e5-b4f8-330a88ab9d7f"
FRAME_KEY = "frame-075b-4da1-b6ba-e579c2d3230a"

PAGE = """<!doctype html><meta charset=utf-8><title>Hutr elements</title>
<form method=post action="/submit" target="result">
  <input name="name"><label><input type="checkbox" name="confirm">Confirm</label>
  <select name="color"><option>Red</option><option>Green</option></select>
  <button id="submit">Submit</button>
</form>
<iframe name="result" title="Result"></iframe>
<button id="load">Load rows</button><table><tbody id="rows"></tbody></table>
<label>Fruit <input id="fruit" role="combobox" aria-controls="choices" aria-expanded="false"></label>
<div role="listbox" id="choices"></div>
<span id="amount-label">Order amount</span><input id="amount" aria-labelledby="amount-label">
<button id="hidden" hidden>Hidden button</button>
<button id="action">Run</button><output id="count">0</output>
<dialog id="dialog"><button id="dismiss">Close</button></dialog>
<button id="open-dialog">Show dialog</button>
<iframe id="outer" src="/outer" title="Outer frame"></iframe>
<div id="component"></div><a id="open-tab" href="/tab" target="_blank">Open tab</a>
<div id="geometry" style="position:absolute;left:1200.5px;top:2300.25px;width:50px;height:40px"></div>
<script>
const byId = id => document.getElementById(id);
window.fixtureWorld = 'top-page';
let revision = 0;
byId('load').onclick = () => setTimeout(() => {
    const row = document.createElement('tr');
    row.insertCell().textContent = String(++revision);
    byId('rows').replaceChildren(row);
}, 80);
byId('open-dialog').onclick = () => byId('dialog').showModal();
byId('dismiss').onclick = () => byId('dialog').close();
byId('action').onclick = () => byId('count').value = String(Number(byId('count').value) + 1);
let update;
byId('fruit').oninput = event => {
    clearTimeout(update);
    const query = event.target.value.toLowerCase();
    update = setTimeout(() => {
        byId('choices').replaceChildren();
        for (const fruit of ['Pear', 'Peach'].filter(name => name.toLowerCase().startsWith(query))) {
            const option = document.createElement('button');
            option.setAttribute('role', 'option');
            option.textContent = fruit;
            option.onclick = () => {
                byId('fruit').value = fruit;
                byId('fruit').setAttribute('aria-expanded', 'false');
                byId('choices').replaceChildren();
            };
            byId('choices').append(option);
        }
        byId('fruit').setAttribute('aria-expanded', String(byId('choices').childElementCount > 0));
    }, 80);
};
byId('component').attachShadow({mode:'open'}).innerHTML = '<button>Shadow button</button>';
</script>"""


PAGES = {
    **webdriver_navigation.PAGES,
    **webdriver_dialogs.PAGES,
    **webdriver_screenshots.PAGES,
    **webdriver_print.PAGES,
    "/files": webdriver_upload.PAGE,
    "/": PAGE,
    "/outer": '<iframe id="inner" title="Inner frame" src="/inner"></iframe>',
    "/inner": '<button id="marker">Nested frame</button><script>window.fixtureWorld = "nested-page"</script>',
    "/tab": "<title>Second tab</title>",
}


class Fixture(BaseHTTPRequestHandler):
    def handle(self):
        try:
            super().handle()
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            pass

    def respond(self, page, content_type="text/html"):
        body = page.encode()
        self.send_response(200)
        self.send_header("Content-Type", content_type + "; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        gate = self.server.gate
        if gate and gate.handle(self):
            return
        if self.path == "/version-start" and hasattr(self.server, "start_seen"):
            self.server.start_seen.set()
            self.respond("<title>Version accepted</title>")
        elif self.path == "/slow-page":
            threading.Event().wait(1)
            self.respond("<title>Slow</title>")
        elif self.path == "/submissions":
            self.respond("\n".join(self.server.submissions), "text/plain")
        elif self.path in PAGES:
            self.respond(PAGES[self.path])
        else:
            self.send_error(404)

    def do_POST(self):
        if self.path == "/gated" and self.server.gate:
            self.rfile.read(int(self.headers.get("Content-Length", 0)))
            self.server.gate.handle(self)
            return
        if self.path not in ("/submit", "/file-echo"):
            self.send_error(404)
            return
        length = int(self.headers.get("Content-Length", "0"))
        if not 0 < length <= 2048:
            self.send_error(400)
            return
        if self.path == "/file-echo":
            self.respond(self.rfile.read(length).decode(), "text/plain")
            return
        self.server.submissions.append(self.rfile.read(length).decode())
        self.respond("<title>Submitted</title>")

    def log_message(self, *args):
        pass


def expect(error, action):
    try:
        action()
    except error:
        return
    raise AssertionError(f"Expected {error.__name__}")


def verify_waits(driver):
    assert driver.timeouts.script == 4
    driver.set_script_timeout(2)
    assert driver.timeouts.script == 2
    field = driver.find_element(By.ID, "amount")
    reply = driver.execute_async_script("""
        const [field, done] = arguments;
        setTimeout(() => { done({node:field, text:"готово"}); done(null); }, 40);
    """, field)
    assert reply == {"node": field, "text": "готово"}
    expect(JavascriptException, lambda: driver.execute_async_script("throw new Error('test exception')"))
    if "hutr:runtime" in driver.capabilities:
        assert driver.execute_async_script("return Promise.resolve(7)") == 7
        expect(JavascriptException, lambda: driver.execute_async_script("return Promise.reject(new Error('rejected'))"))
    driver.set_script_timeout(0.25)
    expect(TimeoutException, lambda: driver.execute_async_script("return 3"))
    expect(TimeoutException, lambda: driver.execute_script("return new Promise(() => {})"))
    driver.set_script_timeout(4)
    assert driver.execute_script("return 2 + 3") == 5
    driver.implicitly_wait(2)
    assert driver.timeouts.implicit_wait == 2
    for many in (False, True):
        driver.execute_script("""
            document.getElementById("late")?.remove();
            setTimeout(() => {
                const child = document.createElement("span");
                child.id = "late";
                document.body.appendChild(child);
            }, 180);
        """)
        if many:
            assert len(driver.find_elements(By.ID, "late")) == 1
        else:
            assert driver.find_element(By.ID, "late").tag_name == "span"
    driver.implicitly_wait(0)
    assert driver.timeouts.implicit_wait == 0 and driver.timeouts.script == 4


def verify(driver, origin):
    wait = WebDriverWait(driver, 10)

    def open_fixture(browser):
        try:
            browser.get(origin + "/")
            return browser.title == "Hutr elements"
        except WebDriverException:
            return False

    def submissions():
        raw = driver.execute_script("return fetch('/submissions').then(r => r.text())")
        return [parse_qs(line) for line in raw.splitlines()]

    wait.until(open_fixture)
    verify_waits(driver)
    def find(selector):
        return driver.find_element(By.CSS_SELECTOR, selector)

    geometry = find("#geometry")
    expected_rect = {"x": 1200.5, "y": 2300.25, "width": 50, "height": 40}
    assert geometry.rect == expected_rect, geometry.rect
    driver.execute_script("window.scrollTo(200, 400)")
    assert driver.execute_script("return scrollX > 0 && scrollY > 0")
    assert geometry.rect == expected_rect, geometry.rect
    assert geometry.size == {"width": 50, "height": 40}
    driver.execute_script("window.scrollTo(0, 0)")

    field = find('[name="name"]')
    field.click()
    assert driver.switch_to.active_element == field
    assert field.aria_role == "textbox" and field.accessible_name == ""
    amount = find("#amount")
    assert amount.accessible_name == "Order amount"
    driver.execute_script("document.getElementById('amount-label').textContent = 'New amount'")
    assert amount.accessible_name == "New amount"
    assert (find("#hidden").aria_role, find("#hidden").accessible_name) == ("none", "")
    driver.execute_script("arguments[0].customField = {label: 'имя', control: arguments[0]}", field)
    assert field.get_property("customField") == {"label": "имя", "control": field}
    roundtrip = driver.execute_script("""
        return Promise.resolve({
            marker: window.fixtureWorld, 'a/b~c': [arguments[0].fields[0]],
            missing: null
        });
    """, {"fields": [field]})
    assert roundtrip == {"marker": "top-page", "a/b~c": [field], "missing": None}
    expect(JavascriptException, lambda: driver.execute_script("throw new Error('test exception')"))
    expect(JavascriptException, lambda: driver.execute_script("const x = {}; x.x = x; return x"))
    field.send_keys("temporary")
    field.send_keys(Keys.CONTROL, "a", Keys.NULL, "ёлка", Keys.ARROW_LEFT, Keys.BACKSPACE)
    assert field.get_property("value") == "ёла"
    field.clear()
    field.send_keys("Hutr")
    find('[name="confirm"]').click()
    Select(find("select")).select_by_visible_text("Green")
    find("#submit").click()
    expected = [{"name": ["Hutr"], "confirm": ["on"], "color": ["Green"]}]
    assert wait.until(lambda _: submissions()) == expected

    find("#load").click()
    first = wait.until(lambda _: find("#rows td"))
    assert first.text == "1"
    find("#load").click()
    wait.until(staleness_of(first))
    wait.until(lambda _: find("#rows td").text == "2")
    expect(StaleElementReferenceException, lambda: first.text)
    expect(StaleElementReferenceException, lambda: first.accessible_name)
    expect(StaleElementReferenceException, lambda: first.rect)
    assert find("#fruit").aria_role == "combobox" and find("#fruit").accessible_name == "Fruit"
    find("#fruit").send_keys("pe")
    peach = wait.until(lambda d: next((el for el in d.find_elements(By.CSS_SELECTOR, '[role="option"]')
                                       if el.text == "Peach"), None))
    peach.click()
    assert find("#fruit").get_property("value") == "Peach"
    assert find("#fruit").get_attribute("aria-expanded") == "false"

    find("#open-dialog").click()
    expect(ElementClickInterceptedException, lambda: find("#action").click())
    find("#dismiss").click()
    find("#action").click()
    assert find("#count").text == "1"

    top = {WINDOW_KEY: driver.current_window_handle}
    assert driver.execute_script("return window") == top
    outer = driver.execute_script("return arguments[0].contentWindow", find("#outer"))
    assert isinstance(outer.get(FRAME_KEY), str) and outer[FRAME_KEY]
    assert driver.execute_script("return { 'a/b~': [window, arguments[0].contentWindow, arguments[0]] }", find("#outer")) == {
        "a/b~": [top, outer, find("#outer")]
    }
    try:
        assert driver.execute_script("return [self, window, top]") == [top, top, top]
    except WebDriverException as error:
        if "hutr:runtime" in driver.capabilities or "Unable to resolve weakLocalObjectReference" not in str(error):
            raise
        print("ChromeDriver reference failed to resolve the same Window three times")
    assert driver.execute_script("return arguments[0][0] === window && arguments[0][1].frameElement === arguments[1]", [top, outer], find("#outer"))
    driver.switch_to.frame(find("#outer"))
    assert driver.execute_script("return [self, parent]") == [outer, top]
    driver.switch_to.frame(find("#inner"))
    assert find("#marker").text == "Nested frame"
    marker = find("#marker")
    marker.click()
    assert driver.switch_to.active_element == marker
    assert (marker.aria_role, marker.accessible_name) == ("button", "Nested frame")
    assert driver.execute_script("return window.fixtureWorld") == "nested-page"
    assert driver.execute_async_script("setTimeout(arguments[0], 10, window.fixtureWorld)") == "nested-page"
    nested = driver.execute_script("return [self, parent, top]")
    assert nested[0][FRAME_KEY] != outer[FRAME_KEY] and nested[1:] == [outer, top]
    try:
        assert driver.execute_script("""
            const [inner, outer, root] = arguments[0].windows;
            return inner === self && outer === parent && root === top;
        """, {"windows": nested})
    except NoSuchWindowException:
        if "hutr:runtime" in driver.capabilities:
            raise
        print("ChromeDriver reference rejected window arguments in a nested frame")
    driver.switch_to.default_content()
    shadow = find("#component").shadow_root
    shadow_button = shadow.find_element(By.CSS_SELECTOR, "button")
    assert shadow_button.text == shadow_button.accessible_name == "Shadow button"
    assert shadow_button.rect["width"] > 0
    shadow_button.click()
    assert driver.switch_to.active_element == find("#component")
    assert driver.execute_script("return {root: arguments[0]}", shadow)["root"] == shadow

    home = driver.current_window_handle
    find("#open-tab").click()
    other = wait.until(lambda d: next((h for h in d.window_handles if h != home), None))
    driver.switch_to.window(other)
    wait.until(lambda d: d.title == "Second tab")
    assert driver.execute_script("return window") == {WINDOW_KEY: other}
    driver.close()
    driver.switch_to.window(home)
    expect(NoSuchWindowException, lambda: driver.switch_to.window(other))
    if "hutr:runtime" in driver.capabilities:
        expect(NoSuchWindowException, lambda: driver.execute_script("return true", {WINDOW_KEY: other}))
        expect(NoSuchFrameException, lambda: driver.execute_script("return true", {FRAME_KEY: home}))
        expect(InvalidArgumentException, lambda: driver.execute_script("return true", {FRAME_KEY: 42}))
        driver.execute_script("arguments[0].remove()", find("#outer"))
        expect(NoSuchFrameException, lambda: driver.execute_script("return true", outer))
    expect(NoSuchElementException, lambda: find(".absent"))
    expect(InvalidSelectorException, lambda: find("["))
    assert driver.title == "Hutr elements"
    assert submissions() == expected, "Form submitted more than once"
    driver.get(origin + "/tab")
    expect(StaleElementReferenceException, lambda: field.text)


@contextmanager
def temporary_profile(hutr, engine, runtime):
    with tempfile.TemporaryDirectory() as data:
        env = dict(os.environ, HUTR_DATA_DIR=data, HUTR_HEADLESS="1", HUTR_PORT="0", HUTR_MAX_PROFILES="3")
        if engine:
            env["HUTR_CHROMIUM"] = engine
        with subprocess.Popen([hutr, "--serve-stdio"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as service:
            try:
                address = service.stdout.readline().strip()
                if not address.startswith("Hutr Browser: "):
                    raise RuntimeError("Hutr did not provide its API address")
                origin, token = address.removeprefix("Hutr Browser: ").split("/#", 1)

                def rpc(method, **params):
                    payload = json.dumps({"method": method, **params}).encode()
                    headers = {"Content-Type": "application/json", "Authorization": f"Bearer {token}"}
                    with urlopen(Request(origin + "/api/v1", data=payload, headers=headers), timeout=30) as reply:
                        return json.load(reply)

                profile = rpc("save", entity="profile", value={"name": "Elements smoke", "settings": {"runtime": runtime}})["id"]
                try:
                    yield origin + "/webdriver", token, profile, rpc
                finally:
                    rpc("stop", id=profile)
            finally:
                service.stdin.close()
                try:
                    code = service.wait(timeout=45)
                except subprocess.TimeoutExpired:
                    service.terminate()
                    raise
                assert code == 0, f"Hutr exited with code {code}"


def verify_profile_copy(driver, profile, rpc, connect, origin, isolated):
    source = rpc("state")["config"]["profiles"][profile]
    driver.get(origin + "/tab")
    driver.execute_script("localStorage.setItem('test-marker', 'source')")
    options = {"name": "Copy local", "runtime": "local", "windowSize": True, "searchEngine": True}
    copied = rpc("copy_profile", id=profile, options=options)["id"]
    assert copied != profile
    with connect("normal", target=copied) as clone:
        assert clone.capabilities["hutr:profileId"] == copied
        assert clone.capabilities["hutr:runtime"] == "local"
        assert set(rpc("state")["sessions"]) == {profile, copied}
        if isolated:
            destination = rpc("copy_profile", id=copied, options={
                "name": "Copy isolated", "runtime": "isolated", "windowSize": True
            })["id"]
            with connect("normal", target=destination) as guest:
                assert guest.capabilities["hutr:runtime"] == "isolated"
                assert guest.capabilities["hutr:profileId"] == destination
                assert set(rpc("state")["sessions"]) == {profile, copied, destination}
                start_guest_fixture(destination, {"/tab": PAGES["/tab"]})
                guest.get(origin + "/tab")
                assert guest.execute_script("return localStorage.getItem('test-marker')") is None
                guest.execute_script("localStorage.setItem('test-marker','copy')")
        else:
            clone.get(origin + "/tab")
            assert clone.execute_script("return localStorage.getItem('test-marker')") is None
            clone.execute_script("localStorage.setItem('test-marker', 'copy')")
    assert driver.execute_script("return localStorage.getItem('test-marker')") == "source"
    state = rpc("state")
    assert set(state["sessions"]) == {profile}
    assert state["config"]["profiles"][profile] == source
    print("Independent profile copies, separate storage and concurrent Selenium sessions passed")


def verify_last_tab(connect, profile, rpc, endpoint, token):
    driver = connect("normal")
    try:
        def verify_tabs(expected):
            def matches(_):
                sessions = rpc("state")["sessions"]
                return profile in sessions and set(sessions[profile]["tabs"]) == expected

            WebDriverWait(driver, 5, poll_frequency=0.1).until(matches)

        original = driver.current_window_handle
        instance = rpc("state")["sessions"][profile]["instanceId"]
        verify_tabs({original})
        request = Request(endpoint.removesuffix("/webdriver") + "/api/v1/events",
                          headers={"Authorization": f"Bearer {token}"})
        with urlopen(request, timeout=6) as stream:
            def notification():
                event_id = None
                for line in stream:
                    if line.startswith(b"id:"):
                        event_id = line[3:].strip().decode()
                    if line.startswith(b"data:"):
                        event = json.loads(line[5:])
                        if event["type"] == "profile.tabs.changed":
                            assert event_id and event_id == event["id"]
                            assert event["details"] == {"id": profile, "instanceId": instance}
                            return event_id
                raise AssertionError("Missing tab notification")

            driver.switch_to.new_window("tab")
            opened = notification()
            verify_tabs({original, driver.current_window_handle})
            driver.close()
            driver.switch_to.window(original)
            assert notification() != opened
            verify_tabs({original})
        assert rpc("state")["sessions"][profile]["instanceId"] == instance
        driver.close()
        assert profile not in rpc("state")["sessions"]
        expect(InvalidSessionIdException, lambda: driver.window_handles)
        with connect("normal") as fresh:
            assert rpc("state")["sessions"][profile]["instanceId"] != instance
            assert fresh.session_id != driver.session_id
            expect(InvalidSessionIdException, driver.quit)
            assert len(fresh.window_handles) == 1
    finally:
        try:
            driver.quit()
        except InvalidSessionIdException:
            pass
    assert profile not in rpc("state")["sessions"]
    print("SSE tab updates, tab count, last tab close, immediate restart and expired driver protection passed")


def verify_batch_stop(driver, profile, rpc, isolated, endpoint, token):
    def check_slots(expected):
        request = Request(endpoint + "/status", headers={"Authorization": f"Bearer {token}"})
        deadline = time.monotonic() + 5
        while True:
            with urlopen(request, timeout=5) as response:
                status = json.load(response)["value"]
            if status["hutr:availableSlots"] == expected:
                assert status["ready"] is (expected > 0) and status["message"], status
                return
            assert time.monotonic() < deadline, status
            time.sleep(0.05)

    def create(name, runtime):
        return rpc("save", entity="profile", value={"name": name, "settings": {"runtime": runtime}})["id"]

    def target(state, key):
        return {"id": key, "instanceId": state["sessions"][key]["instanceId"]}

    def stop(*targets):
        rows = rpc("stop_batch", targets=list(targets))["profiles"]
        assert [row["id"] for row in rows] == [item["id"] for item in targets]
        return [row["state"] for row in rows]

    first = create("Manual 1", "local")
    second = create("Manual 2", "isolated" if isolated else "local")
    try:
        extra = create("Over capacity", "local")
        rows = rpc("start_batch", ids=[first, first, profile, second, extra])["profiles"]
        assert [row["id"] for row in rows] == [first, profile, second, extra]
        assert rows[0]["state"] == "running" and rows[0]["alreadyRunning"] is False
        assert rows[0]["runtime"] == "local"
        assert rows[1]["alreadyRunning"] is True
        assert rows[2]["state"] == "running" and rows[2]["alreadyRunning"] is False
        assert rows[2]["runtime"] == ("isolated" if isolated else "local")
        assert "лимит" in rows[3]["error"], rows[3]
        check_slots(0)
        before = rpc("state")
        failed = [row["details"] for row in before["journal"] if row["type"] == "profile.start.failed"
                  and row["details"]["id"] == extra]
        assert failed == [{"id": extra, "stage": "capacity", "webdriver": False}]
        print("Verified profile capacity failure in journal")
        assert before["sessions"][profile]["webdriver"] is True
        assert before["sessions"][first]["webdriver"] is False
        automated = target(before, profile)
        assert automated["instanceId"] != driver.session_id
        a, b = target(before, first), target(before, second)
        for invalid in [[], [a, a], [a, {"id": second}], [a] * 51]:
            try:
                rpc("stop_batch", targets=invalid)
            except HTTPError as error:
                assert error.code in (400, 422)
            else:
                raise AssertionError("Invalid stop request succeeded")
        assert set(rpc("state")["sessions"]) == {profile, first, second}
        rpc("stop", id=first)
        rpc("start", id=first, headless=True)
        replacement = target(rpc("state"), first)
        assert replacement != a
        assert stop(automated, a, b) == ["webdriver", "replaced", "stopped"]
        assert set(rpc("state")["sessions"]) == {profile, first}
        check_slots(1)
        assert stop(b) == ["already_closed"]
        assert driver.execute_script("return document.readyState") == "complete"
        scenario = rpc("save", entity="scenario", value={
            "name": "Wait for local test", "steps": [
                {"action": "wait", "selector": "#absent-batch-stop-test", "timeout_ms": 15000}
            ]
        })["id"]
        skipped = rpc("start_batch", ids=[profile], scenario=scenario)["profiles"][0]
        assert skipped["alreadyRunning"] and "scenarioError" in skipped and "run" not in skipped
        assert not rpc("state")["runs"]
        print("Batch start: per-profile results, duplicate, busy slot, existing Selenium and runtime selection passed")
        run = rpc("run", id=first, scenario=scenario)["id"]
        try:
            assert stop(replacement) == ["busy"]
            assert target(rpc("state"), first) == replacement
        finally:
            rpc("control", id=run, action="cancel")
        deadline = time.monotonic() + 20
        while stop(replacement) == ["busy"]:
            assert time.monotonic() < deadline
            time.sleep(0.1)
        assert set(rpc("state")["sessions"]) == {profile}
        rpc("start", id=first, headless=True)
        rpc("start", id=second, headless=True)
        current = rpc("state")
        assert stop(target(current, second), target(current, first)) == ["stopped", "stopped"]
        assert set(rpc("state")["sessions"]) == {profile}
        check_slots(2)
        print("WebDriver status: full capacity and slot recovery passed")
        print("Batch stop: ordered results, stale selection, duplicate rejection, busy and Selenium protection passed")
    finally:
        rpc("stop", id=first)
        rpc("stop", id=second)


def main():
    parser = argparse.ArgumentParser()
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--chromium", help="Chromium binary for the reference ChromeDriver run")
    group.add_argument("--profile", help="UUID of a local profile in a running Hutr API service")
    group.add_argument("--hutr", help="Hutr binary for a standalone run with a temporary profile")
    parser.add_argument("--engine", help="Chromium binary for use with --hutr")
    parser.add_argument("--navigation-only", action="store_true")
    parser.add_argument("--isolated", action="store_true", help="Create a temporary Hutr container and serve the fixture inside it")
    args = parser.parse_args()
    if args.isolated and not args.hutr:
        parser.error("--isolated requires --hutr")
    if args.engine and not args.hutr:
        parser.error("--engine requires --hutr")
    options = webdriver.ChromeOptions()
    options.set_capability("timeouts", {"script": 4000})
    with ExitStack() as stack:
        if args.chromium:
            options.binary_location = args.chromium
            options.add_argument("--headless")
            options.add_argument("--remote-debugging-pipe")
        else:
            if args.hutr:
                runtime = "isolated" if args.isolated else "local"
                endpoint, token, profile, rpc = stack.enter_context(temporary_profile(args.hutr, args.engine, runtime))
            else:
                endpoint, token, profile = os.environ["HUTR_WEBDRIVER_URL"], os.environ["HUTR_TOKEN"], args.profile

        def connect(strategy, behavior=None, target=None):
            if behavior:
                options.unhandled_prompt_behavior = behavior
            options.page_load_strategy = strategy
            if args.chromium:
                return webdriver.Chrome(options=options)
            options.set_capability("hutr:profileId", target or profile)
            config = ClientConfig(remote_server_addr=endpoint, auth_type=AuthType.BEARER, token=token)
            return webdriver.Remote(command_executor=endpoint, options=options, client_config=config)

        if args.navigation_only:
            if not args.hutr or args.isolated:
                parser.error("--navigation-only requires a temporary local Hutr profile")
            server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Fixture))
            server.gate = None
            threading.Thread(target=server.serve_forever, daemon=True).start()
            stack.callback(server.shutdown)
            origin = f"http://127.0.0.1:{server.server_port}"
            for strategy in ["normal", "eager", "none"]:
                with connect(strategy) as driver:
                    webdriver_navigation.verify_input_navigation(driver, origin, server, strategy)
            return

        with connect("normal") as driver:
            if args.hutr:
                try:
                    rpc("archive_profiles", ids=[profile])
                except HTTPError as error:
                    assert error.code == 400 and "закройте" in json.load(error)["error"]
                else:
                    raise AssertionError("Running profile moved to archive")
            if args.isolated:
                assert driver.capabilities["hutr:runtime"] == "isolated" and driver.capabilities["platformName"] == "linux"
                start_guest_fixture(profile, PAGES)
                port = PORT
            else:
                server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Fixture))
                server.submissions = []
                server.gate = None
                threading.Thread(target=server.serve_forever, daemon=True).start()
                stack.callback(server.shutdown)
                port = server.server_port
            origin = f"http://127.0.0.1:{port}"
            if not args.profile:
                upload_handle = webdriver_upload.verify(driver, origin, bool(args.hutr))
            if args.hutr:
                verify_profile_copy(driver, profile, rpc, connect, origin, args.isolated)
                verify_batch_stop(driver, profile, rpc, args.isolated, endpoint, token)
            verify(driver, origin)
            webdriver_text.verify(driver, origin)
            webdriver_navigation.verify_history(driver, origin)
            webdriver_dialogs.verify_dialogs(driver, origin)
            webdriver_dialogs.verify_behavior(driver, origin, "dismiss and notify")
            if not args.profile:
                webdriver_actions.verify_actions(driver, origin)
                if args.hutr:
                    webdriver_pointers.verify(driver, origin)
                webdriver_forms.verify_forms(driver, origin)
                if args.hutr:
                    webdriver_forms.verify_focus_changes(driver, origin)
                webdriver_keys.verify_keys(driver, origin)
                webdriver_print.verify_print(driver, origin)
                webdriver_screenshots.verify_captures(driver, origin)
                if args.hutr:
                    webdriver_screenshots.verify_frame_transforms(driver, origin)
                webdriver_windows.verify_names(driver, origin)
                webdriver_windows.verify_rect(driver)
            if not args.isolated:
                driver.set_page_load_timeout(0.2)
                assert driver.timeouts.page_load == 0.2
                expect(TimeoutException, lambda: driver.get(origin + "/slow-page"))
                driver.set_page_load_timeout(10)
                driver.get(origin + "/tab")
                assert driver.title == "Second tab"
                webdriver_navigation.verify_strategy(driver, origin, server, "normal")
                if args.hutr:
                    webdriver_navigation.verify_input_navigation(driver, origin, server, "normal")
        if args.hutr:
            webdriver_capabilities.verify(endpoint, token, profile, rpc, args.isolated,
                                          driver.capabilities["browserVersion"],
                                          None if args.isolated else server, origin)
            before = rpc("state")["config"]["profiles"][profile]
            assert rpc("archive_profiles", ids=[profile])["updated"] == 1
            snapshot = rpc("state")["config"]
            assert profile not in snapshot["profiles"] and profile in snapshot["archivedProfiles"]
            expect(SessionNotCreatedException, lambda: connect("normal"))
            assert rpc("restore_profiles", ids=[profile])["updated"] == 1
            assert rpc("state")["config"]["profiles"][profile] == before
            options.set_capability("strictFileInteractability", True)
            with connect("normal") as reopened:
                assert reopened.capabilities["hutr:profileId"] == profile
                if args.isolated:
                    start_guest_fixture(profile, {"/files": webdriver_upload.PAGE})
                webdriver_upload.verify_strict(reopened, origin, upload_handle)
            options.set_capability("strictFileInteractability", False)
            print("Archive, launch guards, restore and Selenium restart passed")
            verify_last_tab(connect, profile, rpc, endpoint, token)
        if not args.profile and not args.isolated:
            for strategy in ["eager", "none"]:
                with connect(strategy) as driver:
                    webdriver_navigation.verify_strategy(driver, origin, server, strategy)
                    if args.hutr:
                        webdriver_navigation.verify_input_navigation(driver, origin, server, strategy)
            for behavior in ["ignore", "accept", "dismiss", "accept and notify"]:
                with connect("normal", behavior) as driver:
                    webdriver_dialogs.verify_behavior(driver, origin, behavior)
    print("Async callbacks, script deadlines and implicit waits passed")
    print("Forms, focus, computed role and name, rerendering, modal clicks, nested frames, Shadow DOM and tabs passed")
    if args.hutr or args.profile:
        print("Hutr Window references, round trips and stale references passed")


if __name__ == "__main__":
    main()
