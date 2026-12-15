import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import time
from urllib.error import HTTPError

from packaged_scenarios import connect, local_api, prepare_form


def waiting_run(rpc, profile, scenario):
    rpc("start", id=profile)
    key = rpc("run", id=profile, scenario=scenario, inputs={"city": "Тестовое значение"})["id"]
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        status = rpc("get_run", id=key, waitMs=100)
        if status["state"] == "running" and status["step"] == 2:
            assert len(status["results"]) == 2
            return status
        assert status["state"] in ("running", "queued"), status["state"]
    raise TimeoutError("The test form never reached its waiting step")


def exercise(binary, data):
    prepare_form(data)
    env = dict(os.environ, HUTR_PORT="0", HUTR_HEADLESS="1", HUTR_DATA_DIR=str(data))
    with subprocess.Popen([binary, "--serve-stdio"], env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True, encoding="utf-8") as child:
        try:
            rpc = connect(child)
            profile = rpc("save", entity="profile", value={"name": "Проверка"})["id"]
            scenario = rpc("save", entity="scenario", value={
                "name": "Ожидание формы",
                "steps": [
                    {"action": "wait", "selector": "#city"},
                    {"action": "fill", "selector": "#city", "template": True, "value": "{{city}}"},
                    {"action": "wait", "selector": "#absent", "timeout_ms": 60000},
                ],
            })["id"]
            before = waiting_run(rpc, profile, scenario)
            key = before["id"]
            with local_api(binary, env) as other:
                assert not other("state")["runs"]
                assert all(event["details"].get("state") != "interrupted"
                           for event in other("journal", filter={"runId": key})["events"])
            assert rpc("get_run", id=key)["state"] == "running"
            child.kill()
            assert child.wait(10) != 0
        finally:
            if child.poll() is None:
                child.stdin.close()
                child.wait(30)
    with local_api(binary, env) as restarted:
        current = restarted("state")
        assert not current["sessions"]
        report = restarted("get_run", id=key, waitMs=5000)
        assert report["state"] == "interrupted" and not report["results"]
        assert current["runs"] == [report]
        for field in ("id", "profileId", "scenarioId", "startedAt", "step", "total"):
            assert report[field] == before[field], field
        assert "Тестовое значение" not in str(current)
        assert not restarted("journal", filter={"currentOnly": True})["events"]
        history = restarted("journal", filter={"runId": key})["events"]
        assert history[-1]["details"]["state"] == "interrupted"
        assert not history[-1]["currentInstance"]
        try:
            restarted("control", id=key, action="continue")
        except HTTPError as error:
            assert error.code == 400
            error.close()
        else:
            raise AssertionError("Recovered steps must not be resumed")
        explicit = waiting_run(restarted, profile, scenario)
        assert explicit["id"] != key
        restarted("stop", id=profile)
        assert restarted("get_run", id=explicit["id"], waitMs=5000)["state"] == "cancelled"
    with local_api(binary, env) as final:
        assert final("journal", filter={"runId": key})["events"] == history
        assert final("state")["runs"] == [report]
        assert not final("state")["sessions"]
    print("Verified live owner, interrupted step 3/3 after process exit, no replay, explicit restart and normal cancellation")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as root:
        exercise(args.binary.resolve(strict=True), Path(root) / "Восстановление")
