import json
import os
from pathlib import Path
from queue import Empty, Queue
import re
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from contextlib import contextmanager
from urllib.error import HTTPError
from urllib.parse import parse_qs, urlsplit
from urllib.request import ProxyHandler, Request, build_opener


class ProbePage(BaseHTTPRequestHandler):
    visits = Queue()

    def do_GET(self):
        path = urlsplit(self.path).path
        if path in {"/probe", "/result"}:
            self.visits.put((self.path, self.headers.get("Referer")))
        if path == "/source":
            body = (b'<a id="link" href="/probe?utm_source=hutr&gclid=fixture&keep=1" referrerpolicy="unsafe-url">Open test page</a>'
                    b'<a id="plain" href="/probe?keep=2" referrerpolicy="unsafe-url">Open without tracking</a>')
        else:
            body = b'<p id="ready"></p><script>document.querySelector("#ready").textContent = JSON.stringify({referrer:document.referrer})</script>'
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Referrer-Policy", "unsafe-url")
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        data = self.rfile.read(int(self.headers["Content-Length"]))
        result = {"body": data.decode("utf-8"), "fixture": self.headers.get("X-Hutr-Fixture")}
        if self.path == "/collection":
            result["authorized"] = self.headers.get("Authorization") == "Bearer fixture-secret-value"
        body = json.dumps(result).encode()
        self.send_response(201)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class FixtureProxy(BaseHTTPRequestHandler):
    def do_GET(self):
        if not self.server.ready.is_set():
            self.close_connection = True
            return
        path = urlsplit(self.path).path
        status = 204 if path == "/proxy-health" else 200
        body = self.server.label.encode() if status == 200 else b""
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


@contextmanager
def fixture_proxy(label):
    with ThreadingHTTPServer(("127.0.0.1", 0), FixtureProxy) as server:
        server.ready = threading.Event()
        server.ready.set()
        server.label = label
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield server
        finally:
            server.shutdown()
            worker.join(timeout=5)


def check_collections(call, site_url):
    collection = call("save", entity="request_collection", value={
        "name": "Package collection", "variables": {"BASE": site_url, "MESSAGE": "проверка"},
        "secretNames": ["TOKEN"],
    })["id"]
    template = {"method": "POST", "url": "{{BASE}}/collection", "body": "{{MESSAGE}}", "headers": [
        ["Authorization", "Bearer {{TOKEN}}"], ["X-Hutr-Fixture", "collection"],
    ]}
    saved = {"name": "Package request", "collectionId": collection, "request": template}
    raw_auth = {**template, "headers": [["Authorization", "Bearer fixture-secret-value"]]}
    try:
        call("save", entity="saved_request", value={**saved, "request": raw_auth})
    except RuntimeError as error:
        if "Authorization" not in str(error):
            raise
    else:
        raise AssertionError("A raw Authorization header was saved")
    request_id = call("save", entity="saved_request", value=saved)["id"]
    result = call("web_request", saved_id=request_id, secrets={"TOKEN": "fixture-secret-value"})
    expected = {"body": "проверка", "fixture": "collection", "authorized": True}
    if result["status"] != 201 or json.loads(result["body"]) != expected:
        raise AssertionError("Saved request did not resolve its variables")
    state = call("state")
    history = state["requestHistory"][0]
    if history["requestId"] != request_id or history["status"] != 201 or "fixture-secret-value" in json.dumps(state):
        raise AssertionError("Request history lost its metadata or retained a secret")
    return request_id


def check_proxy_journal(call, site_url):
    with fixture_proxy("primary") as primary, fixture_proxy("backup") as backup:
        call("set_probes", probes=[{"url": site_url + "/proxy-health", "status": 204}])
        endpoints = [f"http://127.0.0.1:{server.server_port}" for server in (primary, backup)]
        first, second = call("import_proxies", lines=endpoints)["ids"]

        def probe(proxy_id):
            for _ in range(20):
                status = call("check_proxy", id=proxy_id)["status"]
                if status != "checking":
                    return status
                time.sleep(0.1)
            raise AssertionError("Fixture proxy check did not finish")

        if probe(first) != "healthy" or probe(second) != "healthy":
            raise AssertionError("Fixture proxies did not pass their health checks")
        group = call("save", entity="group", value={"name": "Fixture group", "proxyIds": [first, second]})["id"]
        profile = call("save", entity="profile", value={
            "name": "Fixture profile", "settings": {"proxy": {"mode": "group", "id": group}},
        })["id"]
        try:
            call("start", id=profile)
            request = {"profileId": profile, "method": "GET", "url": site_url + "/route"}
            if call("web_request", request=request)["body"] != "primary":
                raise AssertionError("The profile did not start with its primary proxy")
            primary.ready.clear()
            for _ in range(2):
                probe(first)
                time.sleep(0.1)
            if call("web_request", request=request)["body"] != "backup":
                raise AssertionError("Requests did not switch to the backup proxy")
            event = call("state")["proxyEvents"][0]["details"]
            if (event["from"], event["to"], event["reason"], event["profileId"]) != (first, second, "offline", profile):
                raise AssertionError(f"Unexpected proxy switch: {event}")
            if not event["fromLabel"] or not event["toLabel"] or event["durationMs"] <= 0:
                raise AssertionError("The proxy switch is missing labels or elapsed time")
            backup.ready.clear()
            for _ in range(2):
                probe(second)
            state = call("state")
            if state["sessions"][profile]["route"] != "waiting_proxy" or state["proxyEvents"][0]["details"]["to"]:
                raise AssertionError("The profile should wait after losing both proxies")
            try:
                call("web_request", request=request)
            except RuntimeError as error:
                if "ожидает" not in str(error):
                    raise
            else:
                raise AssertionError("The profile sent a request without an active route")
            primary.ready.set()
            if probe(first) != "healthy" or call("web_request", request=request)["body"] != "primary":
                raise AssertionError("The profile did not resume after recovery")
            event = call("state")["proxyEvents"][0]["details"]
            if event["reason"] != "recovered" or event["to"] != first:
                raise AssertionError(f"Unexpected proxy recovery: {event}")
            return profile
        finally:
            call("stop", id=profile)


def wait_for_panel(process, log):
    pattern = re.compile(r"Hutr Browser: (http://127\.0\.0\.1:\d+)/#([0-9a-f]{64})")
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"Hutr Browser exited with code {process.returncode}")
        found = pattern.search(log.read_text(encoding="utf-8", errors="replace"))
        if found:
            return found.groups()
        time.sleep(0.15)
    raise TimeoutError("Hutr Browser did not open its local API")


def check_native_search(engine, directory, site_url, scratch, env):
    extension = scratch / "search-test"
    extension.mkdir()
    query = "проверка & # +"
    manifest = {
        "manifest_version": 3, "name": "Hutr native search test", "version": "1.0",
        "permissions": ["search"],
        "background": {"service_worker": "background.js"},
        "content_scripts": [{"matches": ["http://127.0.0.1/*"], "js": ["trigger.js"]}],
    }
    (extension / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
    (extension / "trigger.js").write_text(
        'if (location.pathname === "/search-trigger") {'
        ' const query = ' + json.dumps(query) + ';'
        ' const retry = async () => {'
        '   try { if ((await chrome.runtime.sendMessage(query))?.accepted) return; } catch (_) {}'
        '   setTimeout(retry, 350);'
        ' };'
        ' setTimeout(retry, 700);'
        '}', encoding="utf-8",
    )
    (extension / "background.js").write_text(
        'chrome.runtime.onMessage.addListener((text, sender, respond) => {'
        ' chrome.search.query({text, tabId: sender.tab.id}).then('
        '   () => respond({accepted:true}), () => respond({accepted:false}));'
        ' return true;'
        '});',
        encoding="utf-8",
    )
    log = scratch / "search-engine.log"
    extensions = [extension]
    if os.name == "nt":
        extensions.append(directory / "hutr-extensions" / "SearchProvider")
    paths = ",".join(str(path) for path in extensions)
    with log.open("wb") as output:
        process = subprocess.Popen([
            str(engine), "--headless", "--no-proxy-server", "--no-first-run", "--no-default-browser-check",
            "--disable-background-networking", f"--user-data-dir={directory}", "--profile-directory=Default",
            f"--load-extension={paths}", site_url + "/search-trigger",
        ], cwd=scratch, env=env, stdout=output, stderr=subprocess.STDOUT)
    try:
        path, _ = ProbePage.visits.get(timeout=25)
        result = urlsplit(path)
        if result.path != "/result" or parse_qs(result.query) != {"q": [query], "source": ["web"]}:
            raise AssertionError(f"Unexpected Chromium search URL: {path}")
    except Empty as error:
        prefs = json.loads((directory / "Default" / "Preferences").read_text(encoding="utf-8"))
        provider = prefs.get("default_search_provider_data", {}).get("template_url_data", {}).get("url")
        print(log.read_text(encoding="utf-8", errors="replace")[-6000:], file=sys.stderr)
        raise AssertionError(f"Chromium did not use the custom search provider: {provider}") from error
    finally:
        stop_process(process)


def stop_process(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=10)


def run_smoke(bundle):
    windows = os.name == "nt"
    application = bundle / ("hutr-browser.exe" if windows else "hutr-browser")
    engine = bundle / "chromium" / ("chrome.exe" if windows else "chrome")
    env = os.environ.copy()
    env.pop("HUTR_CHROMIUM", None)
    env.pop("HUTR_PORT", None)
    env.update(HUTR_HEADLESS="1", HUTR_CHROMIUM_DEBUG="1")
    discovered = subprocess.check_output(
        [str(application), "--engine-path"], env=env, text=True, timeout=10,
    ).strip()
    if Path(discovered).resolve() != engine.resolve():
        raise AssertionError("The application did not select the bundled Chromium")

    with tempfile.TemporaryDirectory(prefix="hutr-package-test-") as scratch:
        scratch = Path(scratch)
        env["HUTR_DATA_DIR"] = str(scratch / "profiles")
        log = scratch / "hutr.log"
        with ThreadingHTTPServer(("127.0.0.1", 0), ProbePage) as site:
            server = threading.Thread(target=site.serve_forever, daemon=True)
            server.start()
            with log.open("wb") as output:
                process = subprocess.Popen(
                    [str(application), "--serve-only"], cwd=scratch, env=env,
                    stdout=output, stderr=subprocess.STDOUT,
                )
            profile = None
            opener = build_opener(ProxyHandler({}))
            try:
                endpoint, token = wait_for_panel(process, log)
                site_url = f"http://127.0.0.1:{site.server_port}"

                def call(method, **payload):
                    request = Request(
                        endpoint + "/api/v1",
                        json.dumps({"method": method, **payload}).encode("utf-8"),
                        {"Content-Type": "application/json", "Authorization": f"Bearer {token}"},
                    )
                    try:
                        with opener.open(request, timeout=50) as response:
                            return json.load(response)
                    except HTTPError as error:
                        data = json.load(error)
                        raise RuntimeError(f"{method} failed: {data['error']}") from error

                state = call("state")
                if len(state["effectiveProbes"]) != 2 or state["config"]["probes"]:
                    raise AssertionError("Default proxy probes are missing")
                result = call("web_request", request={
                    "method": "POST", "url": site_url + "/editor",
                    "headers": [["X-Hutr-Fixture", "works"]], "body": "запрос",
                })
                if result["status"] != 201 or json.loads(result["body"]) != {"body": "запрос", "fixture": "works"}:
                    raise AssertionError(f"Unexpected request editor result: {result}")
                request_id = check_collections(call, site_url)

                script_id = call("save", entity="script", value={
                    "name": "Verify test page", "source": "return [args.label, document.location.pathname]",
                    "enabled": True, "allowedOrigins": [site_url], "phase": "manual",
                })["id"]
                profile = call("save", entity="profile", value={
                    "name": "Package test",
                    "settings": {
                        "scriptIds": [script_id],
                        "privacy": {"cleanUtm": True, "cleanClickIds": True, "referer": "all"},
                        "searchEngine": {"provider":"custom", "name":"Package search",
                                         "url":site_url + "/result?q={!query}&source=web"},
                    },
                })["id"]
                call("start", id=profile)
                call("execute", id=profile, step={"action":"wait", "selector":"#search button:enabled"})
                for selector, expected in (("#profile", "Package test"), ("#provider", "Поиск через Package search")):
                    assert call("execute", id=profile, step={"action":"read", "selector":selector}) == expected
                session = call("state")["sessions"][profile]
                assert session["canDiagnose"] is False and session["canShowWindow"] is False
                call("execute", id=profile, step={"action":"click", "selector":"a.diagnose"})
                for _ in range(60):
                    added = set(call("state")["sessions"][profile]["tabs"]) - set(session["tabs"])
                    if added:
                        break
                    time.sleep(0.1)
                assert len(added) == 1, "Expected a new local diagnostics tab"
                tab = added.pop()
                call("execute", id=profile, tab=tab, step={"action":"wait", "selector":"#save:enabled"})
                assert call("execute", id=profile, tab=tab, step={"action":"read", "selector":"#summary"}) == "Пройдено 7 из 7"
                query = "запрос & # +"
                call("execute", id=profile, step={"action":"fill", "selector":"#query", "value":query})
                call("execute", id=profile, step={"action":"click", "selector":"#search button"})
                result = urlsplit(ProbePage.visits.get(timeout=5)[0])
                assert result.path == "/result" and parse_qs(result.query) == {"q":[query], "source":["web"]}
                call("execute", id=profile, step={
                    "action": "open", "url": site_url + "/probe?utm_source=hutr&gclid=fixture&keep=0",
                })
                observed = ProbePage.visits.get(timeout=5)
                if observed != ("/probe?keep=0", None):
                    raise AssertionError(f"URL parameters survived direct navigation: {observed}")
                for key, expected in [("#plain", "/probe?keep=2"), ("#link", "/probe?keep=1")]:
                    call("execute", id=profile, step={"action": "open", "url": site_url + "/source"})
                    call("execute", id=profile, step={"action": "wait", "selector": key})
                    call("execute", id=profile, step={"action": "click", "selector": key})
                    observed = ProbePage.visits.get(timeout=5)
                    if observed != (expected, None):
                        raise AssertionError(f"Browser sent referral data: {observed}")
                    call("execute", id=profile, step={"action": "wait", "selector": "#ready"})
                    data = call("execute", id=profile, step={"action": "read", "selector": "#ready"})
                    if json.loads(data) != {"referrer": ""}:
                        raise AssertionError(f"Browser exposed the referral through document.referrer: {data}")
                steps = [
                    {"action": "wait", "selector": "#ready", "timeout_ms": 1500},
                    {"action": "script", "id": script_id, "args": {"label": "Проверка"}, "timeout_ms": 2000},
                    {"action": "read", "selector": "#ready"},
                    {"action": "screenshot", "timeout_ms": 5000},
                ]
                scenario_id = call("save", entity="scenario", value={"name": "Local run", "steps": steps})["id"]
                run_id = call("run", id=profile, scenario=scenario_id, tab=session["tabs"][0])["id"]
                for _ in range(120):
                    run = next(r for r in call("state")["runs"] if r["id"] == run_id)
                    if run["state"] not in ("queued", "running"):
                        break
                    time.sleep(.1)
                assert run["state"] == "completed", run
                events = [row for row in call("state")["journal"] if row["details"].get("id") == run_id]
                assert [row["type"] for row in events] == (
                    ["run.state.changed"] + ["run.step.finished"] * 4 + ["run.state.changed"]
                )
                assert all(row["details"]["profileId"] == profile for row in events)
                assert [row["details"]["step"] for row in events[1:-1]] == [0, 1, 2, 3]
                assert all(row["details"]["skipped"] is False for row in events[1:-1])
                assert events[-1]["details"]["state"] == "completed"
                assert not any("results" in row["details"] or "error" in row["details"] for row in events)
                print("Verified scenario journal and profile associations")
                assert run["results"][:3] == [True, ["Проверка", "/probe"], data], run
                screenshot = Path(run["results"][3]["path"])
                assert screenshot.is_relative_to(scratch) and screenshot.read_bytes().startswith(b"\x89PNG")
                call("stop", id=profile)
                directory = Path(env["HUTR_DATA_DIR"]) / "profiles" / profile
                profile = None
                session_assets = directory / "hutr-extensions" / "SearchProvider"
                expected = Path(__file__).resolve().parents[2] / "web" / "session"
                for name in ("start.html", "popup.html", "media.html", "media.js", "media-timeline.js", "playback-monitor.js", "session.js", "session.css", "player.js", "manrope-cyrillic.woff2", "manrope-latin.woff2"):
                    if (session_assets / name).read_bytes() != (expected / name).read_bytes():
                        raise AssertionError(f"Bundled extension asset differs from source: {name}")
                print("Verified packaged session menu and local media player assets")
                check_native_search(engine, directory, site_url, scratch, env)
                journal_profile = check_proxy_journal(call, site_url)
                stop_process(process)
                log.write_text("", encoding="utf-8")
                with log.open("wb") as output:
                    process = subprocess.Popen([str(application), "--serve-only"], cwd=scratch, env=env,
                                               stdout=output, stderr=subprocess.STDOUT)
                endpoint, token = wait_for_panel(process, log)
                persisted = call("state")
                assert persisted["config"]["scenarios"][scenario_id]["steps"] == steps
                saved = [row for row in persisted["journal"] if row["details"].get("id") == run_id]
                assert [row["id"] for row in saved] == [row["id"] for row in events]
                assert all(row["currentInstance"] is False and row["dateUtc"] for row in saved)
                assert all(row["details"]["scenarioId"] == scenario_id for row in saved)
                assert not persisted["runs"] and not persisted["journalIncomplete"]
                selected = call("journal", filter={"runId": run_id, "profileId": saved[0]["details"]["profileId"]})
                assert selected == {"incomplete": False, "events": saved}
                assert not call("journal", filter={"runId": run_id, "currentOnly": True})["events"]
                assert not call("journal", filter={"runId": run_id, "profileId": journal_profile})["events"]
                assert all("results" not in row["details"] and "writer" not in row for row in saved)
                print("Verified saved scenario metadata after restart without results or active runs")
                print("Verified saved scenario, step deadlines, explicit tab, isolated manual script, JSON args, PNG and restart")
                if (request_id not in persisted["config"]["savedRequests"]
                        or not any(item["requestId"] == request_id for item in persisted["requestHistory"])
                        or not any(item["details"]["profileId"] == journal_profile for item in persisted["proxyEvents"])):
                    raise AssertionError("Saved requests or activity history disappeared after restart")
                print("Verified native Chromium search, both referrer surfaces and campaign parameter cleanup")
                print("Verified request collections, secret resolution, proxy failover, and persistent history")
            except Exception:
                diagnostic = log.read_text(encoding="utf-8", errors="replace")
                diagnostic = re.sub(r"#([0-9a-f]{64})", "#[redacted]", diagnostic)
                print("\n".join(diagnostic.splitlines()[-45:]), file=sys.stderr)
                raise
            finally:
                if profile is not None:
                    try:
                        call("stop", id=profile)
                    except Exception:
                        pass
                stop_process(process)
                site.shutdown()
                server.join(timeout=5)


if __name__ == "__main__":
    run_smoke(Path(sys.argv[1]).resolve())
