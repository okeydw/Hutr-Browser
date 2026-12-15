import hashlib
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from uuid import UUID, uuid4

from packaged_scenarios import local_api

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "sdk" / "python"))
from hutr import Hutr, HutrError


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/download":
            self.send_response(200)
            self.send_header("Content-Type","application/octet-stream")
            self.send_header("Content-Disposition",'attachment; filename="local-example.txt"')
            self.end_headers()
            self.wfile.write(b"Hutr download")
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(b'<body>Extension fixture<a id="download" href="/download">Download</a></body>')

    def do_POST(self):
        data = self.rfile.read(int(self.headers["Content-Length"]))
        self.send_response(201)
        self.send_header("X-Example", self.headers.get("X-Example", ""))
        self.end_headers()
        self.wfile.write(self.path.encode() + b" " + data)

    def log_message(self, *args):
        pass


def check_mcp(binary, data, profile):
    with sqlite3.connect(data / "hutr.db") as db:
        db.execute("INSERT OR REPLACE INTO workspace_options(id,json) VALUES(?,?)",
                   (str(profile),json.dumps({"mcp": True})))
    db.close()
    requests = [
        {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/list"},
        {"id": 3, "method": "tools/call", "params": {"name": "list_profiles"}},
    ]
    request = "".join(json.dumps(dict(item, jsonrpc="2.0")) + "\n" for item in requests)
    mcp = subprocess.run([binary, "--mcp"], env=dict(os.environ,HUTR_DATA_DIR=str(data)),
                         input=request, encoding="utf-8", capture_output=True, timeout=30, check=True)
    init, listing, result = [json.loads(row)["result"] for row in mcp.stdout.splitlines()]
    assert init["serverInfo"]["name"] == "hutr"
    assert {t["name"] for t in listing["tools"]} == {"runtime_status","list_profiles"}
    record, = json.loads(result["content"][0]["text"])["profiles"]
    assert record["id"] == str(profile) and record["name"] == "Один"
    assert set(record) == {"name","id","lastLaunch"}


def verify(binary, root, origin):
    data = root / "data"
    env = dict(os.environ, HUTR_PORT="0", HUTR_DATA_DIR=str(data), HUTR_HEADLESS="1")
    with local_api(binary, env) as rpc:
        request = dict(method="POST", url=origin + "/notes?page=2",
                       headers=[["X-Example", "test"]], body="Заметка")
        response = rpc("web_request", request=request)
        assert response["status"] == 201 and response["body"] == "/notes?page=2 Заметка"
        assert ["x-example", "test"] in response["headers"]
    pattern = "http://127.0.0.1/*"
    library = []
    for name, css in [("Example", "color: rgb(40, 75, 110)"), ("Spacing", "letter-spacing: 7px")]:
        addon = root / ("Local " + name)
        addon.mkdir()
        manifest = json.dumps(dict(name=name, version="1", manifest_version=3,
                                   content_scripts=[dict(matches=[pattern], css=["style.css"])]))
        (addon / "manifest.json").write_bytes(manifest.encode())
        (addon / "style.css").write_text("body { " + css + " !important; }", encoding="utf-8")
        library.append(dict(path=str(addon), access=[pattern], name=name, version="1",
                            digest=list(hashlib.sha256(manifest.encode()).digest()), profiles=[]))
    (data / "extensions.json").write_text(json.dumps(library), encoding="utf-8")
    with Hutr.launch(binary, data_dir=data) as app:
        first = app.create_profile("Один")
        second = app.create_profile("Два")
        with sqlite3.connect(data / "hutr.db") as db:
            for title, targets in [("Оба", []), ("Первый", [str(first)])]:
                db.execute("INSERT INTO bookmarks(id,title,url,targets,revision) VALUES(?,?,?,?,1)",
                           (str(uuid4()), title, origin + "/", json.dumps(targets)))
        db.close()
        check_mcp(binary, data, first)
        entry, spacing = app.profile_extensions(first)
        assert not entry.enabled and entry.permissions == (pattern,) and entry.name == "Example"
        assert app.set_profile_extensions([first, second], [UUID(entry.id)]) == 2
        assert app.set_profile_extensions(second, []) == 1
        assert app.patch_profile_extensions([first, second], enable=[spacing.id]) == 2
        assert [x.enabled for x in app.profile_extensions(first)] == [True, True]
        assert [x.enabled for x in app.profile_extensions(second)] == [False, True]
        try:
            app.patch_profile_extensions(first, enable=[entry.id], disable=[entry.id])
        except ValueError:
            pass
        else:
            raise AssertionError("Conflicting extension selection accepted")
        for invalid, error in [(entry.id, TypeError), ([entry.id, entry.id], ValueError), ([uuid4()], HutrError)]:
            try:
                app.set_profile_extensions(first, invalid)
            except error:
                pass
            else:
                raise AssertionError("Invalid extension selection accepted")
    with Hutr.launch(binary, data_dir=data) as app:
        selected, shared = app.profile_extensions(first)
        assert selected.id == entry.id and selected.enabled and shared.enabled
        assert app.profile_extensions(second) == [entry, shared]
        with app.driver(first) as enabled, app.driver(second) as disabled:
            assert app.patch_profile_extensions(first, disable=[UUID(entry.id)]) == 1
            for driver, expected in [(enabled, True), (disabled, False)]:
                addon = data / "profiles" / str(first if expected else second) / "hutr-extensions" / "SearchProvider"
                config = json.loads((addon / "profile.json").read_text(encoding="utf-8"))
                titles = ["Оба", "Первый"] if expected else ["Оба"]
                assert config["bookmarks"] == [{"title": title, "url": origin + "/"} for title in titles]
                driver.get(origin)
                color = driver.execute_script("return getComputedStyle(document.body).color")
                assert (color == "rgb(40, 75, 110)") == expected, color
                assert driver.execute_script("return getComputedStyle(document.body).letterSpacing") == "7px"
                driver.find_element("id", "download").click()
                path = data / "workspaces" / str(first if expected else second) / "Downloads" / "local-example.txt"
                for _ in range(100):
                    if path.is_file() and path.read_bytes() == b"Hutr download":
                        break
                    time.sleep(.1)
                else:
                    folder = data / "profiles" / str(first if expected else second) / "Default"
                    prefs = json.loads((folder / "Preferences").read_text(encoding="utf-8"))
                    print("Download prefs", prefs.get("download"), "test files", list(root.rglob("*local-example*")))
                    raise AssertionError(f"Download missing at {path}")
        assert app.profile_extensions(first) == [entry, shared]
        with app.driver(first) as restarted:
            restarted.get(origin)
            assert restarted.execute_script("return getComputedStyle(document.body).color") != "rgb(40, 75, 110)"
            assert restarted.execute_script("return getComputedStyle(document.body).letterSpacing") == "7px"
    with sqlite3.connect(data / "hutr.db") as db:
        for profile, count in [(first, 2), (second, 1)]:
            assert db.execute("SELECT launches FROM profile_totals WHERE id=?", (str(profile),)).fetchone() == (count,)
            assert db.execute("SELECT count(*) FROM profile_log WHERE id=? AND duration IS NOT NULL", (str(profile),)).fetchone() == (count,)
    db.close()
    print("Local POST, MCP stdio selection, separate downloads, SDK extension choices, bookmark scope, history, restart and concurrent profiles passed")


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server, tempfile.TemporaryDirectory() as work:
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            verify(Path(sys.argv[1]).resolve(strict=True), Path(work), f"http://127.0.0.1:{server.server_port}")
        finally:
            server.shutdown()
