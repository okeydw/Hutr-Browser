from contextlib import contextmanager
import json
from pathlib import Path
from queue import Empty, Queue
import re
import subprocess
from threading import Thread
from urllib.error import HTTPError
from urllib.request import build_opener, ProxyHandler, Request
from uuid import uuid4


def prepare_form(data):
    home = data / "home"
    home.mkdir(parents=True, exist_ok=True)
    (home / "index.html").write_text(
        """<!doctype html><meta charset="utf-8"><h1>Перенос страницы</h1>
<input id="city" oninput="document.querySelector('p').textContent=this.value"><p></p>""",
        encoding="utf-8",
    )
    (data / "home.json").write_text('"file"', encoding="utf-8")


def connect(proc):
    opener = build_opener(ProxyHandler({}))
    startup = Queue()
    Thread(target=lambda: startup.put(proc.stdout.readline()), daemon=True).start()
    try:
        status = startup.get(timeout=45).strip()
    except Empty as error:
        raise TimeoutError("Hutr did not start within 45 seconds") from error
    match = re.fullmatch(r"Hutr Browser: (http://127\.0\.0\.1:[0-9]+)/#(\S+)", status)
    if not match:
        raise RuntimeError("Hutr did not provide a local endpoint")
    base, token = match.groups()
    headers = {"Authorization": "Bearer " + token, "Content-Type": "application/json"}

    def rpc(method, **params):
        body = json.dumps(dict(method=method, **params)).encode()
        with opener.open(Request(base + "/api/v1", body, headers), timeout=45) as reply:
            return json.load(reply)

    return rpc


@contextmanager
def local_api(executable, env):
    with subprocess.Popen([executable, "--serve-stdio"], env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True, encoding="utf-8") as proc:
        try:
            yield connect(proc)
        finally:
            proc.stdin.close()
            try:
                code = proc.wait(30)
            except subprocess.TimeoutExpired:
                proc.terminate()
                raise
        if code:
            raise RuntimeError(f"Hutr exited with code {code}")


def save_template(rpc):
    return rpc("save", entity="scenario", value={
        "name": "Проверка формы",
        "steps": [
            {"action": "wait", "selector": "#city"},
            {"action": "fill", "selector": "#city", "value": "{{city}}", "template": True},
            {"action": "check", "selector": "p", "condition": "text_equals",
             "expected": "{{city}}", "template": True},
        ],
    })["id"]


def verify_session_pages(data, profiles):
    source = Path(__file__).resolve().parents[2] / "crates" / "hutr-fingerprint" / "assets" / "session"
    assets = [path for path in source.iterdir() if path.suffix in {".js", ".html", ".css", ".woff2", ".svg"}]
    assets.append(source.parent / "clean-links.js")
    for profile in profiles:
        extension = data / "profiles" / profile / "hutr-extensions" / "SearchProvider"
        manifest = json.loads((extension / "manifest.json").read_text(encoding="utf-8"))
        assert manifest["action"]["default_popup"] == "popup.html"
        for path in assets:
            assert (extension / path.name).read_bytes() == path.read_bytes(), path.name
    print(f"Verified {len(assets)} session assets per profile, including player and diagnostics")


def verify_group(rpc, profiles, scenario):
    names = {row["id"]: row for row in rpc("list_scenarios")["scenarios"]}
    assert names[scenario]["inputs"] == ["city"]
    assert names[scenario]["stepCount"] == 3
    assert not rpc("state")["sessions"]
    try:
        rpc("start_batch", ids=profiles, scenario=scenario)
    except HTTPError as error:
        with error:
            assert "Заполните переменную city" in json.load(error)["error"]
    else:
        raise AssertionError("A required scenario input was ignored")
    assert not rpc("state")["sessions"]
    city = 'Омск "А" {{literal}}'
    key = str(uuid4())
    command = dict(method="start_batch", ids=profiles, scenario=scenario, inputs={"city": city})
    ticket = rpc("submit_operation", key=key, command=command)
    assert rpc("submit_operation", key=key, command=command) == ticket
    snapshot = rpc("get_operation", id=ticket["id"], waitMs=30000)
    assert snapshot["state"] == "completed", snapshot.get("error")
    assert snapshot["processed"] == snapshot["total"] == len(profiles)
    assert not snapshot["cancelRequested"] and not snapshot.get("currentProfileId")
    assert rpc("cancel_start_batch", id=ticket["id"]) == snapshot
    rows = snapshot["result"]["profiles"]
    assert [row["id"] for row in rows] == profiles
    assert len({row["run"] for row in rows}) == len(profiles)
    for row in rows:
        run = rpc("get_run", id=row["run"], waitMs=12000)
        assert run["state"] == "completed", run.get("error")
        assert run["scenarioId"] == scenario and run["profileId"] == row["id"]
        assert rpc("execute", id=row["id"], step={"action": "read", "selector": "p"}) == city
    assert rpc("submit_operation", key=key, command=command) == ticket
    assert rpc("get_operation", id=ticket["id"]) == snapshot
    state = rpc("state")
    assert state["config"]["scenarios"][scenario]["steps"][1]["value"] == "{{city}}"
    assert city not in str(state["journal"])
    assert city not in str(state["runs"])
    print("Verified operation retries, required inputs, two independent runs, form results and unchanged template")
