import argparse
import json
import os
import select
import subprocess
import sys
import time
import uuid
from contextlib import contextmanager
from pathlib import Path


class Cdp:
    def __init__(self, process):
        self.process = process
        self.seq = 0
        self.buffer = bytearray()

    def call(self, method, params=None, session=None):
        self.seq += 1
        request = {"id": self.seq, "method": method, "params": params or {}}
        if session is not None:
            request["sessionId"] = session
        self.process.stdin.write(json.dumps(request).encode() + b"\0")
        self.process.stdin.flush()
        deadline = time.monotonic() + 150
        while time.monotonic() < deadline:
            end = self.buffer.find(0)
            if end < 0:
                ready, _, _ = select.select([self.process.stdout], [], [], max(0, deadline - time.monotonic()))
                if not ready:
                    break
                chunk = os.read(self.process.stdout.fileno(), 65536)
                if not chunk:
                    raise RuntimeError(f"Launcher closed stdout during {method}")
                self.buffer.extend(chunk)
                continue
            response = json.loads(self.buffer[:end])
            del self.buffer[:end + 1]
            if response.get("id") != self.seq:
                continue
            if "error" in response:
                raise RuntimeError(f"{method}: {response['error']}")
            return response["result"]
        raise TimeoutError(f"Timed out waiting for {method}")


@contextmanager
def launch(args, profile, close_input=False):
    command = [sys.executable, args.launcher, "--profile", str(profile), "--state", args.state]
    for key in ("chromium_window", "internet", "nested", "gpu"):
        if getattr(args, key, False):
            command.append("--" + key.replace("_", "-"))
    for key in ("socket", "ctr"):
        value = getattr(args, key)
        if value is not None:
            command.extend(["--" + key, value])
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
        peer = Cdp(process)
        try:
            version = peer.call("Browser.getVersion")
            print(f"{profile}: {version['product']}", flush=True)
            yield peer
            if close_input:
                process.stdin.close()
            else:
                peer.call("Browser.close")
            if process.wait(timeout=45) != 0:
                raise RuntimeError("Launcher failed during shutdown")
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=45)
                except subprocess.TimeoutExpired:
                    process.kill()


def verify_sandbox(peer, chromium_window=False):
    target = peer.call("Target.createTarget", {"url": "chrome://sandbox/"})["targetId"]
    session = peer.call("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]
    deadline = time.monotonic() + 15
    status = {}
    while time.monotonic() < deadline:
        result = peer.call("Runtime.evaluate", {"returnByValue": True, "expression":
            "Array.from(document.querySelectorAll('#sandbox-status tr'), "
            "r => Array.from(r.querySelectorAll('td'), c => c.textContent.trim()))"}, session)
        status = dict(row for row in result["result"]["value"] if len(row) == 2)
        if "Seccomp-BPF sandbox" in status:
            break
        time.sleep(0.1)
    if not (status.get("Layer 1 Sandbox") == "Namespace" or status.get("Namespace Sandbox") == "Yes"):
        raise AssertionError(f"Chromium namespace sandbox: {status}")
    if status.get("Seccomp-BPF sandbox") != "Yes":
        raise AssertionError(f"Chromium Seccomp-BPF sandbox: {status}")
    evaluation = peer.call("Runtime.evaluate", {"returnByValue": True, "expression":
        "document.querySelector('#evaluation')?.textContent.trim()"}, session)
    assert evaluation["result"]["value"] == "You are adequately sandboxed.", evaluation
    if chromium_window:
        window = peer.call("Browser.getWindowForTarget", {"targetId": target})
        assert window["bounds"]["windowState"] in ("maximized", "normal"), window
        assert "HeadlessChrome" not in peer.call("Browser.getVersion")["userAgent"]
        second = peer.call("Target.createTarget", {"url":"chrome://version/"})["targetId"]
        assert peer.call("Browser.getWindowForTarget", {"targetId":second})["windowId"] == window["windowId"]
        peer.call("Target.activateTarget", {"targetId":target})
        peer.call("Target.closeTarget", {"targetId":second})
        print("Chromium window, visible toolbar mode and tab switching passed", flush=True)


def cookie_values(peer):
    return [c["value"] for c in peer.call("Storage.getCookies")["cookies"]
            if c["name"] == "hutr_session_test" and c["domain"] == "hutr-session.test"]


def set_cookie(peer, value):
    peer.call("Storage.setCookies", {"cookies": [{"name": "hutr_session_test", "value": value,
              "url": "https://hutr-session.test/", "httpOnly": True, "secure": True, "expires": time.time() + 3600}]})
    assert cookie_values(peer) == [value]


def verify_limits(root, profiles):
    for profile in profiles:
        group = root / ("hutr-" + str(profile))
        observed = {key: (group / key).read_text().strip() for key in ("cpu.max", "memory.max", "pids.max")}
        expected = {"cpu.max": "200000 100000", "memory.max": "2147483648", "pids.max": "512"}
        if observed != expected or not (group / "cgroup.procs").read_text().strip():
            raise AssertionError(f"Incorrect limits or empty profile cgroup {profile}: {observed}")
        print(f"{profile}: {observed}", flush=True)


def verify_shared_image(args, profiles):
    sys.path.insert(0, str(args.launcher.resolve().parent))
    from hutr_containerd import NAMESPACE, SNAPSHOTTER, rootless_peer
    address = args.socket or Path.home() / ".local/run/hutr/containerd.sock"
    prefix = ["nsenter", "--target", str(rootless_peer(address)), "--user", "--mount", "--",
              str(args.ctr or "/usr/bin/ctr"), "--address", str(address), "--namespace", NAMESPACE,
              "snapshots", "--snapshotter", SNAPSHOTTER]
    parents = set()
    for profile in profiles:
        target = str(args.state.absolute() / str(profile) / "image-root")
        view = json.loads(subprocess.check_output([*prefix, "info", target]))
        usage = subprocess.check_output([*prefix, "usage", target], text=True).splitlines()[-1].strip()
        if view["Kind"] != "View" or usage.rsplit(None, 3) != [target, "0.0", "B", "0"]:
            raise AssertionError(f"Expected a zero-block read-only image view: {view}, {usage}")
        parents.add(view["Parent"])
    if len(parents) != 1:
        raise AssertionError(f"Profiles have different base layers: {parents}")
    print("Both live image views share the same parent and use zero additional image blocks", flush=True)


def create_marker(peer, profile):
    directory = "/home/hutr/profile"
    name = f"marker-{profile}.txt"
    peer.call("Browser.setDownloadBehavior", {"behavior": "allow", "downloadPath": directory})
    target = peer.call("Target.createTarget", {"url": "about:blank"})["targetId"]
    session = peer.call("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]
    script = f"""const a = document.createElement('a');
        a.href = URL.createObjectURL(new Blob(['{profile}'], {{type: 'text/plain'}}));
        a.download = '{name}'; document.body.append(a); a.click();"""
    peer.call("Runtime.evaluate", {"expression": script, "userGesture": True}, session)
    url = f"file://{directory}/{name}"
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        page = peer.call("Page.navigate", {"url": url}, session)
        if not page.get("errorText"):
            result = peer.call("Runtime.evaluate", {"expression": "document.body?.innerText.trim()"}, session)
            if result["result"].get("value") == str(profile):
                return session, name
        time.sleep(0.1)
    raise AssertionError(f"Could not read the file created by its owner: {name}")


def verify_foreign_marker_hidden(peer, session, state, foreign, filename):
    paths = (Path("/home/hutr/profile") / filename, state / str(foreign) / "user-data" / filename)
    for path in paths:
        response = peer.call("Page.navigate", {"url": path.as_uri()}, session)
        if response.get("errorText") not in {"net::ERR_FILE_NOT_FOUND", "net::ERR_ACCESS_DENIED"}:
            raise AssertionError(f"Expected an inaccessible foreign marker at {path}, got {response}")


def verify_web(peer, online):
    target = peer.call("Target.createTarget", {"url": "about:blank"})["targetId"]
    session = peer.call("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]
    result = peer.call("Page.navigate", {"url": "https://example.com/"}, session)
    if online:
        assert not result.get("errorText"), result
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            title = peer.call("Runtime.evaluate", {"expression": "document.title"}, session)
            if title["result"].get("value") == "Example Domain":
                break
            time.sleep(0.1)
        else:
            raise AssertionError("HTTPS page failed to load")
    else:
        assert result.get("errorText") in ("net::ERR_INTERNET_DISCONNECTED", "net::ERR_NAME_NOT_RESOLVED",
                                           "net::ERR_ADDRESS_UNREACHABLE", "net::ERR_NAME_RESOLUTION_FAILED"), result
    print("Public HTTPS:", "connected" if online else result["errorText"], flush=True)
    peer.call("Target.closeTarget", {"targetId": target})


def verify_gpu(peer):
    target = peer.call("Target.createTarget", {"url": "about:blank"})["targetId"]
    session = peer.call("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]
    pixels = peer.call("Runtime.evaluate", {"returnByValue": True, "expression": """(() => {
        const gl = document.createElement('canvas').getContext('webgl');
        if (!gl) return null;
        gl.clearColor(0, 1, 0, 1);
        gl.clear(gl.COLOR_BUFFER_BIT);
        const pixel = new Uint8Array(4);
        gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
        return Array.from(pixel);
    })()"""}, session)
    assert pixels["result"].get("value") == [0, 255, 0, 255], pixels
    peer.call("Target.closeTarget", {"targetId": target})
    gpu = peer.call("SystemInfo.getInfo")["gpu"]
    renderer = gpu["auxAttributes"].get("glRenderer", "")
    print("Renderer:", renderer, "Compositor:", gpu["featureStatus"].get("gpu_compositing"), flush=True)
    assert renderer and not any(s in renderer.lower() for s in ("swiftshader", "llvmpipe", "softpipe")), renderer
    assert gpu["featureStatus"]["opengl"].startswith("enabled"), gpu["featureStatus"]


def main():
    parser = argparse.ArgumentParser(description="Exercise CDP, sandboxing and profile storage through the isolated Chromium launcher")
    parser.add_argument("--launcher", type=Path, default=Path(__file__).resolve().parents[2] / "packaging/isolated-session.py")
    parser.add_argument("--socket", type=Path)
    parser.add_argument("--chromium-window", action="store_true")
    parser.add_argument("--internet", action="store_true", help="Check public HTTPS against an offline peer")
    parser.add_argument("--gpu", action="store_true")
    parser.add_argument("--nested", action="store_true")
    parser.add_argument("--ctr", type=Path)
    parser.add_argument("--state", type=Path, required=True, help="Private disposable profile storage owned by the caller")
    parser.add_argument("--cgroup-root", type=Path, help="Verify live task limits and cleanup in this delegated hutr-isolated cgroup")
    args = parser.parse_args()
    a, b = uuid.uuid4(), uuid.uuid4()
    with launch(args, a) as first:
        verify_sandbox(first, args.chromium_window)
        if args.gpu:
            verify_gpu(first)
        assert not cookie_values(first)
        set_cookie(first, str(a))
        other = argparse.Namespace(**vars(args))
        other.internet = False
        with launch(other, b) as second:
            if args.internet:
                verify_web(first, True)
                verify_web(second, False)
            first_session, first_name = create_marker(first, a)
            second_session, second_name = create_marker(second, b)
            verify_foreign_marker_hidden(first, first_session, args.state.absolute(), b, second_name)
            verify_foreign_marker_hidden(second, second_session, args.state.absolute(), a, first_name)
            print("Both profiles read their own file and could not open the other profile's file", flush=True)
            if args.cgroup_root:
                verify_limits(args.cgroup_root, (a, b))
                verify_shared_image(args, (a, b))
            assert not cookie_values(second)
            set_cookie(second, str(b))
            assert cookie_values(first) == [str(a)]
        assert cookie_values(first) == [str(a)]
    with launch(args, a, close_input=True) as returning:
        assert cookie_values(returning) == [str(a)]
    with launch(args, a) as after_eof:
        assert cookie_values(after_eof) == [str(a)]
    if args.cgroup_root and any((args.cgroup_root / ("hutr-" + str(profile))).exists() for profile in (a, b)):
        raise AssertionError("A test profile cgroup survived shutdown")
    print("CDP, Chromium sandbox, independent live profiles, persistent cookie, clean shutdown and restart after EOF passed")


if __name__ == "__main__":
    main()
