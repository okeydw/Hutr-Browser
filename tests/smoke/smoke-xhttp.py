import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import runpy
import secrets
import socket
import subprocess
import sys
import tempfile
import time
from unittest import skip
from urllib.parse import urlencode
from urllib.error import HTTPError
from urllib.request import Request, urlopen
import uuid


SKIP_REASON = "XHTTP import requires the removed Hutr web panel."


@skip(SKIP_REASON)
def verify_import():
    helpers = runpy.run_path(str(Path(__file__).with_name("smoke-profile-tunnels.py")))
    parser = argparse.ArgumentParser()
    parser.add_argument("--hutr", required=True, type=Path)
    parser.add_argument("--xray", required=True, type=Path)
    parser.add_argument("--engine", required=True, type=Path)
    args = parser.parse_args()
    with ExitStack() as stack:
        directory = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        origin = stack.enter_context(helpers["fixture"]("xhttp"))
        tls_port, tunnel_port = (helpers["temporary_port"](socket.SOCK_STREAM) for _ in range(2))
        cert, key = helpers["write_certificate"](directory, "openssl")
        tls = subprocess.Popen(["openssl","s_server","-accept",f"127.0.0.1:{tls_port}","-cert",cert,"-key",key,
                                "-tls1_3","-alpn","h2","-www"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        stack.callback(helpers["stop"], tls)
        material = subprocess.check_output([args.xray,"x25519"], text=True).splitlines()
        private, public = (line.split(": ",1)[1] for line in material[:2])
        user, sid = str(uuid.uuid4()), secrets.token_hex(4)
        server_config = {"log":{"loglevel":"warning"},"inbounds":[{"listen":"127.0.0.1","port":tunnel_port,
            "protocol":"vless","settings":{"clients":[{"id":user}],"decryption":"none"},
            "streamSettings":{"network":"xhttp","security":"reality","xhttpSettings":{"path":"/","mode":"auto"},
            "realitySettings":{"target":f"127.0.0.1:{tls_port}","serverNames":["localhost"],"privateKey":private,
                              "shortIds":[sid]}}}],"outbounds":[{"protocol":"freedom",
            "settings":{"redirect":f"127.0.0.1:{origin.server_port}"}}]}
        server_file = directory / "server.json"
        server_file.write_text(json.dumps(server_config), encoding="utf-8")
        server = subprocess.Popen([args.xray,"run","-c",server_file], stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        stack.callback(helpers["stop"], server)
        query = urlencode({"type":"xhttp","security":"reality","sni":"localhost","pbk":public,"sid":sid,
            "fp":"firefox","spx":"/test","support-x25519mlkem768":"true","extra":json.dumps({"mode":"auto","xPaddingBytes":"100-1000"}),
            "mode":"auto","x_padding_bytes":"100-1000","host":"","path":"/","encryption":"none"})
        link = f"vless://{user}@127.0.0.1:{tunnel_port}?{query}#Fixture"
        env = dict(os.environ, HUTR_DATA_DIR=str(directory/"panel"), HUTR_XRAY=str(args.xray.resolve()),
                   HUTR_CHROMIUM=str(args.engine.resolve()), HUTR_PORT="0", HUTR_HEADLESS="1")
        panel = subprocess.Popen([args.hutr,"--serve-only"], env=env, stdout=subprocess.PIPE, text=True)
        stack.callback(helpers["stop"], panel)
        address = panel.stdout.readline().strip().removeprefix("Hutr Browser: ")
        base, token = address.split("/#",1)
        def rpc(method, **params):
            req = Request(base+"/api/v1",json.dumps({"method":method,**params}).encode(),
                {"Authorization":"Bearer "+token,"Content-Type":"application/json"})
            with urlopen(req, timeout=30) as reply:
                return json.load(reply)
        state = rpc("state")
        assert user not in json.dumps(state) and link not in json.dumps(state)
        tunnel, = state["config"]["tunnels"]
        record = state["config"]["tunnels"][tunnel]
        for bad in (link.replace("encryption=none","encryption=unsupported"),
                    link.replace("mode=auto","mode=invalid"),link.replace("type=xhttp","type=xhttp&type=xhttp"),
                    link.replace("sni=localhost","sni=wrong.example"),link.replace("spx=","unknown=")):
            try:
                rpc("save", entity="tunnel", value={**record,"secret":bad})
            except HTTPError as error:
                assert error.code == 400
                assert user not in error.read().decode()
            else:
                raise AssertionError("Invalid tunnel accepted")
        for path in (directory/"panel").glob("*.db*"):
            assert user.encode() not in path.read_bytes()
        profile = rpc("save", entity="profile", value={"name":"Test","settings":{"proxy":{"mode":"tunnel","id":tunnel}}})["id"]
        rpc("start", id=profile, headless=True)
        stack.callback(rpc, "stop", id=profile)
        nonce = "/local-xhttp-" + uuid.uuid4().hex
        unused_port = helpers["temporary_port"](socket.SOCK_STREAM)
        test_url = f"http://127.0.0.1:{unused_port}" + nonce
        rpc("execute", id=profile, step={"action":"open","url":test_url})
        for _ in range(40):
            if nonce in origin.hits: break
            time.sleep(.1)
        assert nonce in origin.hits, "Profile did not reach its XHTTP server"
        reply = rpc("web_request", request={"profileId":profile,"url":test_url+"-editor","method":"GET"})
        assert reply["status"] == 200 and nonce+"-editor" in origin.hits


if __name__ == "__main__":
    print("SKIP:", SKIP_REASON, file=sys.stderr)
    sys.exit(77)
