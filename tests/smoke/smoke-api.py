import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from urllib.error import HTTPError
from urllib.request import build_opener, ProxyHandler, Request


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("executable", type=Path)
    parser.add_argument("--full", action="store_true", help="Inspect the native window and close it after the API check")
    args = parser.parse_args()
    opener = build_opener(ProxyHandler({}))
    with tempfile.TemporaryDirectory() as data:
        env = dict(os.environ, HUTR_DATA_DIR=data, HUTR_PORT="0", HUTR_HEADLESS="0",
                   HUTR_CHROMIUM=str(Path(data) / "missing"))
        args_list = [str(args.executable.resolve(strict=True))]
        if not args.full:
            args_list.append("--serve-only")
        with subprocess.Popen(args_list,
                              env=env, stdout=subprocess.PIPE, text=True) as proc:
            try:
                line = proc.stdout.readline().strip()
                assert line.startswith("Hutr Browser: http://127.0.0.1:")
                base, token = line.removeprefix("Hutr Browser: ").split("/#")
                headers = {"Authorization": "Bearer " + token, "Content-Type": "application/json"}
                for path in ["/", "/app.js", "/style.css"]:
                    try:
                        opener.open(base + path, timeout=5).close()
                    except HTTPError as error:
                        assert error.code == 404
                    else:
                        raise AssertionError("Unexpected HTML launcher assets")

                def rpc(method, **params):
                    data = json.dumps(dict(method=method, **params)).encode()
                    with opener.open(Request(base + "/api/v1", data, headers), timeout=5) as reply:
                        return json.load(reply)

                state = rpc("state")
                assert not state["sessions"] and not state["config"]["profiles"]
                if args.full:
                    print(f"Native window PID {proc.pid}", flush=True)
                    time.sleep(18)
                preset = next(iter(state["config"]["presets"]))
                saved = rpc("save", entity="profile", value={"name": "Native smoke", "presetId": preset})
                assert rpc("state")["config"]["profiles"][saved["id"]]["presetId"] == preset
                other = rpc("save", entity="profile", value={"name":"Organization smoke","organization":{"note":"My note","tags":["Web"]}})
                ids = [saved["id"], other["id"]]
                changes = {"folder":"QA", "addTags":["Desktop","desktop"], "pinned":True}
                assert rpc("organize_profiles", ids=ids, changes=changes)["updated"] == 2
                profiles = rpc("state")["config"]["profiles"]
                assert profiles[saved["id"]]["presetId"] == preset
                assert profiles[saved["id"]]["organization"] == {"folder":"QA","tags":["Desktop"],"pinned":True,"note":""}
                assert profiles[other["id"]]["organization"] == {"folder":"QA","tags":["Web","Desktop"],"pinned":True,"note":"My note"}
                rpc("delete",entity="profile",id=other["id"])
                assert other["id"] not in rpc("state")["config"]["profiles"]
                for extra in [
                    {"alwaysMatch": {"platformName":123,"hutr:profileId":saved["id"]}},
                    {"alwaysMatch": {"hutr:profileId":saved["id"]}, "firstMatch":[{}, {"browserVersion":False}]},
                    {"alwaysMatch": {"hutr:profileId":saved["id"]}, "firstMatch":[{}, {"timeouts":{"script":-1}}]},
                    {"alwaysMatch": {"unhandledPromptBehavior":"other", "hutr:profileId":saved["id"]}},
                    {"alwaysMatch": {"hutr:profileId":saved["id"]}, "firstMatch":[{}, {"unhandledPromptBehavior":None}]},
                    {"alwaysMatch": {"pageLoadStrategy":"fast", "hutr:profileId":saved["id"]}},
                    {"alwaysMatch": {"hutr:profileId":saved["id"]}, "firstMatch":[{}, {"pageLoadStrategy":42}]},
                    {"alwaysMatch": {"hutr:profileId":saved["id"], "pageLoadStrategy":"normal"},
                     "firstMatch":[{"pageLoadStrategy":"eager"}]},
                ]:
                    request = Request(base + "/webdriver/session", json.dumps({"capabilities":extra}).encode(), headers)
                    try:
                        opener.open(request, timeout=5).close()
                    except HTTPError as error:
                        assert error.code == 400 and json.load(error)["value"]["error"] == "invalid argument"
                    else:
                        raise AssertionError("Invalid WebDriver capabilities were accepted")
                wrong = {"capabilities":{"alwaysMatch":{"platformName":"unknown-platform","hutr:profileId":saved["id"]}}}
                try:
                    opener.open(Request(base + "/webdriver/session", json.dumps(wrong).encode(), headers), timeout=5).close()
                except HTTPError as error:
                    value = json.load(error)["value"]
                    assert error.code == 500 and value["error"] == "session not created"
                    assert "платформ" in value["message"], value
                else:
                    raise AssertionError("Mismatching platform was accepted")
                assert not rpc("state")["sessions"]
                with opener.open(Request(base + "/webdriver/status", headers=headers), timeout=5) as reply:
                    assert json.load(reply)["value"]["ready"]
                if args.full:
                    print("Profile saved through API. Check the native window and close it.", flush=True)
                    assert proc.wait(timeout=240) == 0
            finally:
                proc.terminate()
    print("API and WebDriver status passed without Chromium or web launcher")


if __name__ == "__main__":
    main()
