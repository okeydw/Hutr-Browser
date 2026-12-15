import json
import re
import sys
import threading
from urllib.error import HTTPError
from urllib.request import ProxyHandler, Request, build_opener

from selenium import webdriver
from selenium.webdriver.remote.client_config import AuthType, ClientConfig


def verify(endpoint, token, profile, rpc, isolated, version, server, origin):
    platform = "linux" if isolated else {"win32": "windows", "darwin": "mac"}.get(sys.platform, sys.platform)
    assert re.fullmatch(r"[0-9]+(?:\.[0-9]+){3}", version), version
    opener = build_opener(ProxyHandler({}))
    headers = {"Authorization": f"Bearer {token}", "Content-Type": "application/json"}

    def create(common, choices, expected_error=None):
        data = {"capabilities": {"alwaysMatch": common, "firstMatch": choices}}
        request = Request(endpoint + "/session", data=json.dumps(data).encode(), headers=headers)
        try:
            with opener.open(request, timeout=100) as response:
                result = json.load(response)["value"]
        except HTTPError as error:
            response = json.load(error)["value"]
            if not expected_error:
                raise AssertionError(response) from error
            assert response["error"] == expected_error, response
            assert error.code == (400 if expected_error == "invalid argument" else 500)
            assert not rpc("state")["sessions"]
            return response["message"]
        if expected_error:
            close(result)
            raise AssertionError("Unexpected session")
        return result

    def close(session):
        request = Request(endpoint + "/session/" + session["sessionId"], method="DELETE", headers=headers)
        with opener.open(request, timeout=60) as response:
            assert json.load(response)["value"] is None

    common = {"browserName": "chrome", "hutr:profileId": profile}
    create(common, [{"platformName": "missing"}], "session not created")
    create(common, [{}, {"browserVersion": 123}], "invalid argument")
    create(common, [{"strictFileInteractability": "false"}], "invalid argument")
    create(common, [{"browserVersion": version}, {"timeouts": {"script": -1}}], "invalid argument")

    target = profile
    if not isolated:
        server.start_seen = threading.Event()
        target = rpc("save", entity="profile", value={
            "name": "Version startup", "settings": {"startUrls": [origin + "/version-start"]}
        })["id"]
    rejected = {"hutr:profileId": target, "browserVersion": "<1"}
    message = create({"browserName": "chrome"}, [rejected], "session not created")
    assert version in message, message
    if isolated:
        local = rpc("save", entity="profile", value={
            "name": "Version local fallback", "settings": {"runtime": "local"}
        })["id"]
        rejected = {"hutr:profileId": local, "browserVersion": "<1"}
    else:
        assert not server.start_seen.is_set()
    chosen = create({"browserName": "chrome", "timeouts": {"implicit": 222}}, [
        rejected,
        {"hutr:profileId": profile, "platformName": "missing"},
        {"hutr:profileId": profile, "platformName": platform, "browserVersion": ">=" + version,
         "pageLoadStrategy": "eager", "unhandledPromptBehavior": "ignore"},
        {"hutr:profileId": profile, "pageLoadStrategy": "none"},
    ])
    try:
        cap = chosen["capabilities"]
        assert cap["browserVersion"] == version
        assert cap["platformName"] == platform
        assert cap["pageLoadStrategy"] == "eager"
        assert cap["unhandledPromptBehavior"] == "ignore"
        assert cap["timeouts"]["implicit"] == 222
        assert cap["hutr:profileId"] == profile
        assert set(rpc("state")["sessions"]) == {profile}
        if not isolated:
            assert not server.start_seen.is_set()
    finally:
        close(chosen)

    options = webdriver.ChromeOptions()
    options.set_capability("hutr:profileId", target)
    options.platform_name = platform
    options.browser_version = version.split(".")[0]
    config = ClientConfig(remote_server_addr=endpoint, auth_type=AuthType.BEARER, token=token)
    with webdriver.Remote(command_executor=endpoint, options=options, client_config=config) as driver:
        assert driver.capabilities["browserVersion"] == version
        assert driver.capabilities["platformName"] == platform
        if not isolated:
            assert server.start_seen.wait(5)
    assert not rpc("state")["sessions"]
    coverage = "cross-runtime fallback" if isolated else "startup page guard"
    print(f"WebDriver capabilities passed for Chromium {version} on {platform}: version constraints, ordered choices, cleanup and {coverage}")
