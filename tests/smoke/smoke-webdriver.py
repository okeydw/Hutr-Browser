import argparse
import json
import os
import subprocess
import tempfile
import threading
import webdriver_dialogs
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from selenium import webdriver
from selenium.common.exceptions import InvalidSessionIdException, NoSuchWindowException, SessionNotCreatedException, WebDriverException
from selenium.webdriver.remote.client_config import AuthType, ClientConfig
from selenium.webdriver.remote.command import Command
from selenium.webdriver.support.ui import WebDriverWait
from guest_fixture import PORT, start_guest_fixture


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/offline-probe":
            self.server.offline_probe.set()
            self.send_response(200)
            self.end_headers()
            return
        returning = "hutr_test=saved" in self.headers.get("Cookie", "").split("; ")
        title = "Returning" if returning else "First visit"
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Set-Cookie", "hutr_test=saved; Path=/; Max-Age=3600; HttpOnly; SameSite=Strict")
        self.end_headers()
        self.wfile.write(f"<title>{title}</title>".encode())

    def log_message(self, *args):
        pass


def verify_windows(driver, page, foreign_handle):
    home = driver.current_window_handle
    assert driver.window_handles == [home]
    for kind in ("tab", "window"):
        driver.switch_to.new_window(kind)
        other = driver.current_window_handle
        assert other != home and set(driver.window_handles) == {other, home}
        assert driver.current_url == "about:blank"
        driver.get(page + kind)
        driver.switch_to.window(home)
        assert driver.current_url == "about:blank"
        for handle in [foreign_handle, "missing-window", "neighbor-only"]:
            try:
                driver.execute(Command.SWITCH_TO_WINDOW, {"handle": handle})
            except NoSuchWindowException:
                pass
            else:
                raise AssertionError("Switched to an unknown or foreign window")
            assert driver.current_window_handle == home
            try:
                driver.execute_script("return arguments[0]", {"window-fcc6-11e5-b4f8-330a88ab9d7f": handle})
            except NoSuchWindowException:
                pass
            else:
                raise AssertionError("Resolved an unknown or foreign window reference")
        driver.switch_to.window(other)
        assert driver.current_url == page + kind
        driver.close()
        assert driver.window_handles == [home]
        try:
            _ = driver.title
        except NoSuchWindowException:
            pass
        else:
            raise AssertionError("Expected no such window until an open handle is selected")
        driver.switch_to.window(home)
    created = driver.execute(Command.NEW_WINDOW, {"type": "window"})["value"]
    assert created["type"] == "window" and driver.current_window_handle == home
    driver.switch_to.window(created["handle"])
    driver.close()
    driver.switch_to.window(home)
    driver.close()
    try:
        _ = driver.window_handles
    except InvalidSessionIdException:
        pass
    else:
        raise AssertionError("Last window left the WebDriver session active")


def rejected(rpc, method, **params):
    try:
        rpc(method, **params)
    except HTTPError as error:
        with error:
            assert error.code == 400
            message = json.load(error)["error"]
            assert message
            return message
    raise AssertionError(f"Expected {method} to be rejected")


def verify_guest_position(driver, granted, denied):
    def navigate(browser):
        try:
            browser.get(granted)
            return browser.title == "Hutr guest fixture"
        except WebDriverException:
            return False
    WebDriverWait(driver, 10).until(navigate)
    permission = "return navigator.permissions.query({name:'geolocation'}).then(p => p.state)"
    position = """return new Promise(resolve => navigator.geolocation.getCurrentPosition(
        p => resolve(p.coords.toJSON()), e => resolve({error:e.code}), {timeout:5000}))"""
    assert driver.execute_script(permission) == "granted"
    assert driver.execute_script(position) == {"latitude": 51.25, "longitude": -0.5, "accuracy": 2.5,
                                               "altitude": -3.5, "altitudeAccuracy": 1.5, "speed": 4.5, "heading": 0}
    home = driver.current_window_handle
    driver.switch_to.new_window("tab")
    try:
        driver.get(denied)
        assert driver.title == "Hutr guest fixture"
        assert driver.execute_script(permission) == "denied"
        assert driver.execute_script(position) == {"error": 1}
    finally:
        driver.close()
        driver.switch_to.window(home)


def verify_ready_runtime(rpc, connect, local, page, isolated, probe):
    granted, denied = f"http://127.0.0.1:{PORT}", f"http://localhost:{PORT}"
    emulation = {"coordinates": [51.25, -0.5], "geolocationOrigins": [granted], "geolocationDeniedOrigins": [denied],
                 "geolocationOptions": {"accuracy": 2.5, "altitude": -3.5, "altitudeAccuracy": 1.5, "speed": 4.5, "heading": 0}}
    preset = rpc("save", entity="preset", value={"name": "Guest position", "emulation": emulation})["id"]
    rpc("save", entity="profile", id=isolated, value={"name": "Isolated smoke", "presetId": preset})
    local.get(page + "offline-probe")
    assert probe.wait(5), "Local profile could not reach the control HTTP server"
    probe.clear()
    with connect(isolated) as guest:
        first_session = guest.session_id
        assert guest.capabilities["platformName"] == "linux"
        assert guest.capabilities["hutr:runtime"] == "isolated"
        assert guest.capabilities["hutr:profileId"] == isolated
        assert rpc("state")["sessions"][isolated]["route"] == "offline"
        platform, clicks = guest.execute_script("""
            const button = document.createElement('button');
            document.body.append(button);
            window.clicks = 0;
            button.onclick = () => ++window.clicks;
            button.click();
            return [navigator.platform, window.clicks];
        """)
        assert platform.startswith("Linux") and clicks == 1
        assert guest.execute_script("return window.clicks") == 1
        message = rejected(rpc, "web_request", request={
            "profileId": isolated, "method": "GET", "url": page + "offline-probe"
        })
        assert "без сетевого маршрута" in message, message
        assert not probe.is_set(), "Offline web request reached the host network"
        start_guest_fixture(isolated, {"/": "<title>Hutr guest fixture</title>"})
        verify_guest_position(guest, granted, denied)
    assert isolated not in rpc("state")["sessions"]
    emulation.update(geolocationOrigins=[denied], geolocationDeniedOrigins=[granted])
    rpc("save", entity="preset", id=preset, value={"name": "Guest position", "emulation": emulation})
    with connect(isolated) as returning:
        assert returning.session_id != first_session and returning.capabilities["hutr:profileId"] == isolated
        assert returning.execute_script("return typeof window.clicks") == "undefined"
        assert local.current_url == page + "offline-probe"
        start_guest_fixture(isolated, {"/": "<title>Hutr guest fixture</title>"})
        verify_guest_position(returning, denied, granted)
    assert isolated not in rpc("state")["sessions"]
    assert not probe.is_set(), "Late offline request arrived on the host network"
    print(f"Offline Selenium, all seven coordinates and reversed origin permissions after restart passed for {isolated}")


def verify_runtimes(rpc, connect, local, page, unavailable, ready, probe):
    before = rpc("state")["config"]["profiles"]
    rejected(rpc, "save", entity="profile", value={"name": "Invalid", "settings": {"runtime": "invalid"}})
    assert rpc("state")["config"]["profiles"] == before
    isolated = rpc("save", entity="profile", value={"name": "Isolated smoke", "settings": {"runtime": "isolated"}})["id"]
    rejected(rpc, "save", entity="profile", id=isolated, value={"name": "Wrong runtime", "settings": {"runtime": "local"}})
    stored = rpc("state")["config"]["profiles"][isolated]
    assert stored["settings"]["runtime"] == "isolated" and stored["name"] == "Isolated smoke"
    rpc("save", entity="profile", id=isolated, value={"name": "Legacy client edit"})
    assert rpc("state")["config"]["profiles"][isolated]["settings"]["runtime"] == "isolated"
    if unavailable:
        message = rejected(rpc, "start", id=isolated)
        assert isolated not in rpc("state")["sessions"]
        try:
            with connect(isolated):
                raise AssertionError("Isolated profile unexpectedly launched")
        except SessionNotCreatedException as error:
            assert message in error.msg, error.msg
        assert isolated not in rpc("state")["sessions"]
        local.get(page + "still-local")
        assert local.current_url == page + "still-local"
    if ready:
        verify_ready_runtime(rpc, connect, local, page, isolated, probe)


def verify(address, server, unavailable, ready):
    page = f"http://127.0.0.1:{server.server_port}/"
    origin, token = address.split("/#", 1)
    endpoint = origin + "/webdriver"
    headers = {"Authorization": f"Bearer {token}", "Content-Type": "application/json"}

    def rpc(method, **params):
        payload = json.dumps({"method": method, **params}).encode()
        with urlopen(Request(origin + "/api/v1", data=payload, headers=headers), timeout=30) as reply:
            return json.load(reply)

    profile_data = {"name": "Selenium smoke"}
    profile = rpc("save", entity="profile", value=profile_data)["id"]
    client = ClientConfig(remote_server_addr=endpoint, auth_type=AuthType.BEARER, token=token)

    def connect(profile_id=profile):
        options = webdriver.ChromeOptions()
        options.set_capability("hutr:profileId", profile_id)
        options.set_capability("setWindowRect", True)
        return webdriver.Remote(command_executor=endpoint, options=options, client_config=client)

    try:
        with ThreadPoolExecutor(max_workers=2) as workers:
            requests = [workers.submit(connect) for _ in range(2)]
            acquired = []
            try:
                for request in requests:
                    try:
                        acquired.append(request.result())
                    except SessionNotCreatedException:
                        pass
                assert len(acquired) == 1, "Exactly one caller should acquire the profile"
            finally:
                for driver in acquired:
                    driver.quit()
        for expected in ["First visit", "Returning"]:
            with connect() as driver:
                session = driver.session_id
                active = rpc("state")["sessions"][profile]
                assert active["canDiagnose"] is False and active["canShowWindow"] is False
                driver.get(page)
                assert driver.title == expected, driver.title
                assert driver.current_url == page
                assert f"<title>{expected}</title>" in driver.page_source
                assert driver.get_screenshot_as_png().startswith(b"\x89PNG\r\n\x1a\n")
            assert profile not in rpc("state")["sessions"]
        second = rpc("save", entity="profile", value={"name": "Second session", "settings": {"runtime": "local"}})["id"]
        with connect(second) as neighbor:
            driver = connect()
            try:
                driver.set_script_timeout(3)
                driver.implicitly_wait(0.5)
                driver.set_page_load_timeout(12)
                assert neighbor.timeouts.script == 30 and neighbor.timeouts.implicit_wait == 0
                assert neighbor.timeouts.page_load == 60
                assert driver.capabilities["setWindowRect"] is True
                driver.execute_script("window.reply = prompt('First dialog')")
                alert = webdriver_dialogs.waiting(driver)
                alert.send_keys("synthetic-answer-1")
                neighbor.execute_script("window.reply = prompt('Second dialog')")
                adjacent = webdriver_dialogs.waiting(neighbor)
                adjacent.send_keys("synthetic-answer-2")
                assert adjacent.text == "Second dialog" and alert.text == "First dialog"
                assert "synthetic-answer" not in json.dumps(rpc("state"))
                adjacent.accept()
                assert neighbor.execute_script("return window.reply") == "synthetic-answer-2"
                assert alert.text == "First dialog"
                alert.accept()
                assert driver.execute_script("return window.reply") == "synthetic-answer-1"
                before = rpc("state")["config"]["profiles"][profile]
                neighbor_rect = neighbor.get_window_rect()
                expected_rect = {"x": 17, "y": 21, "width": 720, "height": 490}
                assert driver.set_window_rect(**expected_rect) == expected_rect
                driver.maximize_window()
                assert neighbor.get_window_rect() == neighbor_rect
                assert driver.set_window_rect(**expected_rect) == expected_rect
                assert rpc("state")["config"]["profiles"][profile] == before
                neighbor.execute_script("window.name = 'neighbor-only'")
                verify_windows(driver, page, neighbor.current_window_handle)
                assert neighbor.execute_script("return window.name") == "neighbor-only"
                neighbor.execute_script("window.name = ''")
                assert neighbor.get_window_rect() == neighbor_rect
            finally:
                try:
                    driver.quit()
                except InvalidSessionIdException:
                    pass
            assert profile not in rpc("state")["sessions"] and neighbor.current_url == "about:blank"
            assert rpc("state")["sessions"][second]["runtime"] == "local"
            verify_runtimes(rpc, connect, neighbor, page, unavailable, ready, server.offline_probe)
        with connect() as pending:
            pending.execute_script("prompt('Pending at quit')")
            assert webdriver_dialogs.waiting(pending).text == "Pending at quit"
        assert profile not in rpc("state")["sessions"]
        with connect() as fresh:
            webdriver_dialogs.absent(fresh)
        print("Independent prompts in simultaneous profiles, quit and restart passed")
        rpc("start", id=profile)
        try:
            with connect():
                raise AssertionError("WebDriver took ownership of a manually opened profile")
        except SessionNotCreatedException:
            pass
        try:
            with urlopen(Request(f"{endpoint}/session/{session}", headers=headers, method="DELETE")):
                raise AssertionError("Expired session accepted")
        except HTTPError as error:
            assert error.code == 404 and json.load(error)["value"]["error"] == "invalid session id"
        assert profile in rpc("state")["sessions"]
    finally:
        rpc("stop", id=profile)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("hutr")
    parser.add_argument("chromium")
    runtime = parser.add_mutually_exclusive_group()
    runtime.add_argument("--isolated-unavailable", action="store_true", help="Verify launch failures on a host without a ready isolated runtime")
    runtime.add_argument("--isolated-ready", action="store_true", help="Test Selenium launches on a configured isolated runtime")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as data, ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        server.offline_probe = threading.Event()
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        env = dict(os.environ, HUTR_CHROMIUM=args.chromium, HUTR_DATA_DIR=data, HUTR_HEADLESS="1", HUTR_PORT="0")
        with subprocess.Popen([args.hutr, "--serve-only"], env=env, stdout=subprocess.PIPE, text=True) as service:
            try:
                line = service.stdout.readline().strip()
                if not line.startswith("Hutr Browser: "):
                    raise RuntimeError("Hutr did not provide its API address")
                verify(line.removeprefix("Hutr Browser: "), server, args.isolated_unavailable, args.isolated_ready)
            finally:
                service.terminate()
                server.shutdown()
        print("Selenium profile lifecycle, cookie persistence and isolated window handling passed")


if __name__ == "__main__":
    main()
