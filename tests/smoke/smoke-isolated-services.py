import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import runpy
import secrets
import subprocess
import tempfile
import uuid


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tests", type=Path, required=True)
    parser.add_argument("--sing-box", type=Path, required=True)
    parser.add_argument("--openssl", default="openssl")
    args = parser.parse_args()
    tools = runpy.run_path(str(Path(__file__).with_name("smoke-profile-tunnels.py")))
    binary = args.sing_box.resolve(strict=True)
    target = "192.0.2.1"
    with ExitStack() as stack:
        directory = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        cert, key = tools["write_certificate"](directory, args.openssl)
        servers = {k: stack.enter_context(tools["fixture"](k)) for k in (*tools["PROTOCOLS"], "direct")}
        keys = {"vless": str(uuid.uuid4()), "hysteria2": secrets.token_hex(24)}
        ports, _ = tools["run_servers"](stack, binary, directory, cert, key, servers, keys, target)
        fixture = directory / "fixture.json"
        fixture.write_text(json.dumps({"keys": keys, "ports": ports,
                                       "url": f"http://{target}:{servers['direct'].server_port}"}), encoding="utf-8")
        env = dict(os.environ, HUTR_TEST_FIXTURE=str(fixture), HUTR_SING_BOX=str(binary),
                   HUTR_TUNNEL_CA_FILE=str(cert))
        subprocess.run([str(args.tests.resolve(strict=True)), "isolated_tunnel_routes", "--ignored", "--nocapture"],
                       env=env, check=True, timeout=320)
        for kind in tools["PROTOCOLS"]:
            tools["assert_route"](servers, kind, "/" + kind)
        if any("/blocked" in server.hits for server in servers.values()):
            raise AssertionError("Traffic reached a fixture after tunnel shutdown")
        print("VLESS and Hysteria2 reached only their own loopback fixtures")


if __name__ == "__main__":
    main()
