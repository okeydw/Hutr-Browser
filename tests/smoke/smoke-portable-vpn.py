from contextlib import ExitStack
import os
from pathlib import Path
import runpy
import secrets
import shutil
import sys
import tempfile
import uuid

from packaged_scenarios import local_api

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from package import portable_client_files


def main(portable):
    fixtures = runpy.run_path(str(Path(__file__).with_name("smoke-profile-tunnels.py")))
    with tempfile.TemporaryDirectory() as temp, ExitStack() as stack:
        root = Path(temp).resolve()
        app = root / "standalone"
        app.mkdir()
        binary = app / portable.name
        shutil.copyfile(portable, binary)
        files = {name: path for path, name in portable_client_files(root)}
        box = files["clients/sing-box.exe"]
        cert, key = fixtures["write_certificate"](root, "openssl")
        kinds = fixtures["PROTOCOLS"]
        servers = {kind: stack.enter_context(fixtures["fixture"](kind)) for kind in (*kinds, "direct")}
        auth = {"vless": str(uuid.uuid4()), "hysteria2": secrets.token_hex(24)}
        ports, processes = fixtures["run_servers"](stack, box, root, cert, key, servers, auth)
        fixtures["check_servers"](box, root, cert, servers, ports, auth)
        env = dict(os.environ, HUTR_PORT="0", HUTR_HEADLESS="1", TEMP=temp, TMP=temp, HUTR_TUNNEL_CA_FILE=str(cert))
        for key in ["HUTR_DATA_DIR", "HUTR_CHROMIUM", "HUTR_SING_BOX"]:
            env.pop(key, None)
        with local_api(binary, env) as rpc:
            for kind in kinds:
                path = "/" + kind
                url = f"http://127.0.0.1:{servers['direct'].server_port}{path}"
                rpc("set_probes", probes=[{"url": url, "status": 200}])
                endpoint = dict(name=kind, protocol=kind, host="127.0.0.1", port=ports[kind],
                                serverName="localhost", secret=auth[kind], persist=False)
                saved = rpc("save", entity="tunnel", value=endpoint)["id"]
                result = rpc("check_proxy", id=saved)
                assert result["status"] == "healthy" and isinstance(result["latencyMs"], int), result
                assert rpc("state")["health"][saved] == result
                fixtures["assert_route"](servers, kind, path)
                print(kind, "healthy", result["latencyMs"], "ms", flush=True)
                rpc("save", entity="tunnel", id=saved, value=endpoint)
                assert saved not in rpc("state")["health"]
                fixtures["stop"](processes[kind])
                failed = rpc("check_proxy", id=saved)
                assert failed["status"] == "degraded" and failed["latencyMs"] is None, failed
                assert not rpc("state")["checking"]
                fixtures["assert_route"](servers, kind, path)
                print(kind, "detected server shutdown", flush=True)
        assert not list(root.glob("Hutr-*"))


if __name__ == "__main__":
    main(Path(sys.argv[1]))
