import argparse
from contextlib import ExitStack, contextmanager
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import secrets
import socket
import struct
import subprocess
import tempfile
import threading
import time
from urllib.error import HTTPError
from urllib.request import build_opener, ProxyHandler, Request
import uuid


HOST = "127.0.0.1"
PROTOCOLS = ("vless", "hysteria2")
OPENER = build_opener(ProxyHandler({}))


class Fixture(BaseHTTPRequestHandler):
    def do_GET(self):
        body = f"<title>{self.server.label}</title>".encode()
        self.server.hits.append(self.path)
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


@contextmanager
def fixture(label):
    with ThreadingHTTPServer((HOST, 0), Fixture) as server:
        server.label, server.hits = label, []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            yield server
        finally:
            server.shutdown()


def temporary_port(kind):
    with socket.socket(socket.AF_INET, kind) as probe:
        probe.bind((HOST, 0))
        return probe.getsockname()[1]


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(8)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(8)


def write_certificate(directory, openssl):
    cert, key = directory / "cert.pem", directory / "key.pem"
    subprocess.run([openssl, "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                    "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1",
                    "-keyout", str(key), "-out", str(cert)], check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return cert, key


def sing_box(stack, binary, directory, name, config):
    path = directory / (name + ".json")
    path.write_text(json.dumps(config), encoding="utf-8")
    subprocess.run([str(binary), "check", "-c", str(path)], cwd=directory,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    process = subprocess.Popen([str(binary), "run", "-c", str(path)], cwd=directory,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    stack.callback(stop, process)
    return process


def run_servers(stack, binary, directory, cert, key, servers, credentials, target=HOST):
    ports, processes = {}, {}
    for kind in PROTOCOLS:
        ports[kind] = temporary_port(socket.SOCK_DGRAM if kind == "hysteria2" else socket.SOCK_STREAM)
        credential = "uuid" if kind == "vless" else "password"
        inbound = {"type": kind, "listen": HOST, "listen_port": ports[kind],
                   "users": [{"name": "fixture", credential: credentials[kind]}],
                   "tls": {"enabled": True, "certificate_path": str(cert), "key_path": str(key)}}
        config = {"log": {"disabled": True}, "inbounds": [inbound],
                  "outbounds": [{"type": "direct", "tag": "fixture"}],
                  "route": {"rules": [{"ip_cidr": [target + "/32"], "port": servers["direct"].server_port,
                                       "action": "route", "outbound": "fixture", "override_port": servers[kind].server_port},
                                      {"action": "reject"}]}}
        if target != HOST:
            config["route"]["rules"][0]["override_address"] = HOST
        processes[kind] = sing_box(stack, binary, directory, "server-" + kind, config)
    return ports, processes


def assert_route(servers, kind, path):
    counts = {name: server.hits.count(path) for name, server in servers.items()}
    if counts[kind] != 1 or sum(counts.values()) != 1:
        raise AssertionError(f"Expected only {kind} to receive request, observed {counts}")


def check_stun(api, session, kind):
    seen = threading.Event()
    done = threading.Event()
    cookie = 0x2112A442
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as receiver:
        receiver.bind((HOST, 0))
        receiver.settimeout(.2)

        def listen():
            while not done.is_set():
                try:
                    packet, source = receiver.recvfrom(4096)
                except socket.timeout:
                    continue
                if len(packet) < 20:
                    continue
                message, size, magic = struct.unpack_from("!HHI", packet)
                if (message, size, magic) != (1, len(packet) - 20, cookie):
                    continue
                seen.set()
                address = int.from_bytes(socket.inet_aton(source[0]), "big")
                mapped = struct.pack("!HHBBHI", 0x20, 8, 0, 1, source[1] ^ (cookie >> 16), address ^ cookie)
                receiver.sendto(struct.pack("!HHI", 0x101, len(mapped), cookie) + packet[8:20] + mapped, source)

        thread = threading.Thread(target=listen)
        thread.start()
        try:
            response = api("POST", session + "/execute/sync", {"script": """
                const url = arguments[0];
                return (async () => {
                    const pc = new RTCPeerConnection({iceServers:[{urls:url}], iceCandidatePoolSize:0});
                    try {
                        pc.createDataChannel('hutr-local-probe');
                        await pc.setLocalDescription(await pc.createOffer());
                        await new Promise(resolve => setTimeout(resolve, 3000));
                        return pc.localDescription.type;
                    } finally { pc.close(); }
                })();
            """, "args": [f"stun:{HOST}:{receiver.getsockname()[1]}"]})
            if response["value"] != "offer":
                raise AssertionError(f"{kind} did not start ICE gathering")
        finally:
            done.set()
            thread.join()
    if seen.is_set() != (kind == "direct"):
        raise AssertionError(f"{kind}: expected STUN reception only for direct, observed={seen.is_set()}")
    print(f"{kind}: loopback STUN binding request received={seen.is_set()}", flush=True)


def tunnel_children(panel_pid):
    if os.name == "nt":
        query = f'(Get-CimInstance Win32_Process -Filter "ParentProcessId = {panel_pid} AND Name = \'sing-box.exe\'").ProcessId'
        output = subprocess.check_output(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", query],
                                         timeout=12, text=True)
        return {int(word) for word in output.split()}
    children = set()
    for path in Path(f"/proc/{panel_pid}/task").glob("*/children"):
        try:
            for word in path.read_text().split():
                if Path(f"/proc/{word}/comm").read_text().strip() == "sing-box":
                    children.add(int(word))
        except FileNotFoundError:
            continue
    return children


def verify_windows_crash(panel):
    import ctypes
    from ctypes import wintypes

    pids = tunnel_children(panel.pid)
    if len(pids) != 1:
        raise AssertionError("Expected one Hutr-owned client for crash cleanup")
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel.WaitForSingleObject.restype = wintypes.DWORD
    kernel.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    handle = kernel.OpenProcess(0x00100001, False, pids.pop())
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        panel.kill()
        panel.wait(10)
        if kernel.WaitForSingleObject(handle, 7000) != 0:
            kernel.TerminateProcess(handle, 1)
            kernel.WaitForSingleObject(handle, 5000)
            raise AssertionError("Test tunnel client survived panel termination")
    finally:
        kernel.CloseHandle(handle)
    print("Windows: the owned sing-box process exited after forced termination of its panel", flush=True)


def check_servers(binary, directory, cert, servers, ports, credentials):
    for kind in PROTOCOLS:
        with ExitStack() as stack:
            port = temporary_port(socket.SOCK_STREAM)
            outbound = {"type": kind, "tag": "remote", "server": HOST, "server_port": ports[kind],
                        "tls": {"enabled": True, "server_name": "localhost", "certificate_path": str(cert)}}
            outbound["uuid" if kind == "vless" else "password"] = credentials[kind]
            config = {"log": {"disabled": True},
                      "inbounds": [{"type": "http", "listen": HOST, "listen_port": port}],
                      "outbounds": [outbound]}
            proc = sing_box(stack, binary, directory, "client-" + kind, config)
            deadline = time.monotonic() + 12
            while time.monotonic() < deadline:
                try:
                    with socket.create_connection((HOST, port), timeout=.5):
                        break
                except OSError:
                    if proc.poll() is not None:
                        raise RuntimeError(f"{kind} fixture client exited")
                    time.sleep(.1)
            path = "/control-" + uuid.uuid4().hex
            conn = http.client.HTTPConnection(HOST, port, timeout=15)
            try:
                conn.request("GET", f"http://{HOST}:{servers['direct'].server_port}{path}")
                response = conn.getresponse()
                if response.status != 200 or response.read() != f"<title>{kind}</title>".encode():
                    raise AssertionError(f"{kind} fixture control failed")
                assert_route(servers, kind, path)
            finally:
                conn.close()
        print(f"{kind}: reference client reached its own fixture", flush=True)


def check_panel(args, directory, servers, credentials, ports, processes, cert):
    env = dict(os.environ, HUTR_DATA_DIR=str(directory / "panel"), HUTR_CHROMIUM=str(args.engine.resolve()),
               HUTR_TUNNEL_CA_FILE=str(cert), HUTR_HEADLESS="1",
               HUTR_PORT="0", HUTR_MAX_PROFILES="3", TEMP=str(directory), TMP=str(directory))
    env.pop("HUTR_SING_BOX", None)
    with ExitStack() as stack:
        panel = subprocess.Popen([str(args.hutr.resolve()), "--serve-only"], env=env,
                                 stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        stack.callback(stop, panel)
        session_cleanup = stack.enter_context(ExitStack())
        line = panel.stdout.readline().strip()
        if not line.startswith("Hutr Browser: ") or "/#" not in line:
            raise RuntimeError("Hutr did not provide its API address")
        base, token = line.removeprefix("Hutr Browser: ").split("/#", 1)

        def api(method, endpoint, payload=None):
            data = None if payload is None else json.dumps(payload).encode()
            req = Request(base + endpoint, data, {"Authorization": f"Bearer {token}",
                                                  "Content-Type": "application/json"}, method=method)
            with OPENER.open(req, timeout=100) as response:
                return json.load(response)

        def rpc(method, **params):
            return api("POST", "/api/v1", {"method": method, **params})

        profiles, sessions = {}, {}
        for kind in servers:
            route = {"mode": "direct"}
            if kind in PROTOCOLS:
                tunnel = rpc("save", entity="tunnel", value={
                    "name": kind, "protocol": kind, "host": "localhost" if kind == "vless" else HOST, "serverName": "localhost",
                    "port": ports[kind], "secret": credentials[kind], "persist": False})["id"]
                route = {"mode": "tunnel", "id": tunnel}
            profile = rpc("save", entity="profile", value={
                "name": kind, "settings": {"runtime": "local", "proxy": route}})["id"]
            profiles[kind] = profile
            result = api("POST", "/webdriver/session", {"capabilities": {"alwaysMatch": {
                "browserName": "chrome", "hutr:profileId": profile}}})["value"]
            sessions[kind] = "/webdriver/session/" + result["sessionId"]
            session_cleanup.callback(api, "DELETE", sessions[kind])
        state = json.dumps(rpc("state"))
        if any(secret in state for secret in credentials.values()):
            raise AssertionError("state exposed a tunnel credential")
        origin = f"http://{HOST}:{servers['direct'].server_port}"

        def visit(kind, channel, blocked=False):
            path = "/" + channel + "-" + uuid.uuid4().hex
            url = origin + path
            try:
                if channel == "browser":
                    api("POST", sessions[kind] + "/url", {"url": url})
                    if not blocked:
                        title = api("GET", sessions[kind] + "/title")["value"]
                        if title != kind:
                            raise AssertionError(f"Unexpected {kind} document title")
                else:
                    reply = rpc("web_request", request={"profileId": profiles[kind], "url": url, "method": "GET"})
                    if not blocked and (reply["status"] != 200 or reply["body"] != f"<title>{kind}</title>"):
                        raise AssertionError(f"Unexpected {kind} editor response")
                    if blocked and reply["status"] == 200:
                        raise AssertionError("Editor unexpectedly reported success")
            except HTTPError as exc:
                exc.close()
                if not blocked or exc.code not in (400, 500):
                    raise
            if blocked:
                if any(path in server.hits for server in servers.values()):
                    raise AssertionError("Offline tunnel unexpectedly reached a fixture")
            else:
                assert_route(servers, kind, path)

        for kind in servers:
            for channel in ("browser", "editor"):
                visit(kind, channel)
        if len(tunnel_children(panel.pid)) != 2:
            raise AssertionError("Expected exactly two sing-box clients owned by Hutr")
        for kind in ("direct", *PROTOCOLS):
            check_stun(api, sessions[kind], kind)
        stop(processes["vless"])
        for channel in ("browser", "editor"):
            visit("vless", channel, blocked=True)
            visit("hysteria2", channel)
            visit("direct", channel)
        if set(rpc("state")["sessions"]) != set(profiles.values()):
            raise AssertionError("Server failure closed an unrelated session")
        session_cleanup.close()
        deadline = time.monotonic() + 10
        while tunnel_children(panel.pid):
            if time.monotonic() >= deadline:
                raise AssertionError("A sing-box client remained after all sessions closed")
            time.sleep(.2)
        print("Three concurrent profiles, browser and editor routes, independent failure, redaction and client cleanup passed")
        if os.name == "nt":
            api("POST", "/webdriver/session", {"capabilities": {"alwaysMatch": {
                "browserName": "chrome", "hutr:profileId": profiles["hysteria2"]}}})
            verify_windows_crash(panel)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--sing-box", required=True, type=Path)
    parser.add_argument("--openssl", default="openssl")
    parser.add_argument("--work-dir", type=Path, default=Path("target/tunnel-qa"))
    parser.add_argument("--hutr", type=Path)
    parser.add_argument("--engine", type=Path)
    parser.add_argument("--servers-only", action="store_true")
    args = parser.parse_args()
    if not args.servers_only and not (args.hutr and args.engine):
        parser.error("--hutr and --engine are required for API checks")
    args.work_dir.mkdir(exist_ok=True, parents=True)
    with ExitStack() as stack:
        directory = Path(stack.enter_context(tempfile.TemporaryDirectory(dir=args.work_dir.resolve())))
        cert, key = write_certificate(directory, args.openssl)
        servers = {kind: stack.enter_context(fixture(kind)) for kind in (*PROTOCOLS, "direct")}
        credentials = {"vless": str(uuid.uuid4()), "hysteria2": secrets.token_hex(24)}
        binary = args.sing_box.resolve(strict=True)
        ports, processes = run_servers(stack, binary, directory, cert, key, servers, credentials)
        check_servers(binary, directory, cert, servers, ports, credentials)
        if not args.servers_only:
            check_panel(args, directory, servers, credentials, ports, processes, cert)


if __name__ == "__main__":
    main()
