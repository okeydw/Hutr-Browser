import hashlib
import json
import os
import re
import socket
import struct
import subprocess
import sys
import uuid
from pathlib import Path


NAMESPACE = "hutr-isolated"
SNAPSHOTTER = "native"
IMAGE = "localhost/hutr/chromium:20261201T000000Z-amd64"
MANIFEST = "sha256:eeea08b7646d570c229886d2e1337387bba81bc4b13135564eb8fcead0ce170e"
ARCHIVE_SHA256 = "a9db0345e1cadd15fcec04ca4c96e4b01a518a37079e91853945a5d0d6dc9693"
ARCHIVE_SIZE = 902533120


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_content(ctr, digest, *, metadata=False, size=None):
    require(re.fullmatch(r"sha256:[0-9a-f]{64}", digest), "Invalid content digest")
    hasher = hashlib.sha256()
    document = bytearray()
    count = 0
    with subprocess.Popen([*ctr, "content", "get", digest], stdout=subprocess.PIPE) as process:
        try:
            for block in iter(lambda: process.stdout.read(1024 * 1024), b""):
                count += len(block)
                hasher.update(block)
                if metadata:
                    require(count <= 1024 * 1024, "Oversized image metadata")
                    document.extend(block)
            require(process.wait() == 0, f"Could not read {digest} from containerd")
        finally:
            if process.poll() is None:
                process.kill()
    require("sha256:" + hasher.hexdigest() == digest, f"Wrong content for {digest}")
    require(size is None or size == count, f"Wrong size for {digest}")
    return json.loads(document) if metadata else count


def rootless_peer(address):
    require(os.geteuid() != 0, "Run this check as the ordinary user who owns the rootless runtime")
    with socket.socket(socket.AF_UNIX) as connection:
        connection.connect(str(address))
        pid, uid, _ = struct.unpack("3i", connection.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
    require(uid == os.geteuid(), "Unexpected containerd peer UID")
    mappings = [line.split() for line in Path(f"/proc/{pid}/uid_map").read_text().splitlines()]
    require(any(int(inner) == 0 and int(outer) == uid for inner, outer, _ in mappings),
            "The daemon must run in a user namespace mapping its root to the calling user")
    return pid


def chromium_seccomp_options(ctr, directory, arch):
    baseline = "baseline-" + uuid.uuid4().hex
    subprocess.run([*ctr, "containers", "create", "--rootfs", "--seccomp", "--user", "1000:1000",
                    str(directory), baseline, "/usr/bin/true"], check=True, stdout=subprocess.DEVNULL)
    try:
        spec = json.loads(subprocess.check_output([*ctr, "containers", "info", "--spec", baseline]))
    finally:
        subprocess.run([*ctr, "containers", "rm", baseline], check=True, stdout=subprocess.DEVNULL)
    helper = Path(__file__).with_name("chromium-seccomp.py")
    data = subprocess.check_output([sys.executable, str(helper), "--arch", arch],
                                   input=json.dumps(spec["linux"]["seccomp"]).encode())
    policy_path = directory / "seccomp.json"
    policy_path.write_bytes(data)
    caps = sorted({cap for capability_set in spec["process"]["capabilities"].values() for cap in capability_set})
    options = [word for cap in caps for word in ("--cap-drop", cap)]
    return [*options, "--seccomp-profile", str(policy_path)], json.loads(data)
