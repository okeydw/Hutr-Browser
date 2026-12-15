import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import uuid
from contextlib import nullcontext
from pathlib import Path


sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "packaging"))
from hutr_containerd import chromium_seccomp_options, read_content, require, rootless_peer


def verify(ctr, args):
    arch = args.name.rsplit("-", 1)[1]
    unpack = ["--snapshotter", "native"] if args.sandbox else ["--no-unpack"]
    subprocess.run([*ctr, "images", "import", *unpack, "--platform", "linux/" + arch,
                    str(args.archive.resolve(strict=True))], check=True)
    rows = subprocess.check_output([*ctr, "images", "ls"], text=True).splitlines()
    images = [row.split() for row in rows if row.split() and row.split()[0] == args.name]
    require(len(images) == 1 and images[0][2] == args.manifest, "Imported image name or manifest mismatch")
    manifest = read_content(ctr, args.manifest, metadata=True)
    require(manifest["schemaVersion"] == 2 and len(manifest["layers"]) == 1, "Expected single-layer image")
    descriptor = manifest["config"]
    config = read_content(ctr, descriptor["digest"], size=descriptor["size"], metadata=True)
    require(config["os"] == "linux" and config["architecture"] == arch, "Wrong image platform")
    require(config["config"]["User"] == "1000:1000", "Chromium must run as hutr")
    require(config["config"]["Entrypoint"] == ["/usr/bin/chromium"], "Unexpected Chromium entrypoint")
    layer = manifest["layers"][0]
    require(layer["mediaType"] == "application/vnd.oci.image.layer.v1.tar", "Expected uncompressed layer")
    require(config["rootfs"] == {"type": "layers", "diff_ids": [layer["digest"]]}, "Wrong layer diff_id")
    count = read_content(ctr, layer["digest"], size=layer["size"])
    print(f"Verified containerd import: {args.name} {args.manifest}; layer {count} bytes")
    if args.sandbox:
        verify_sandbox(ctr, args.name, args.chromium_seccomp)




def check_sandbox_page(page):
    table = re.search(r'<table\b[^>]*\bid="sandbox-status"[^>]*>(.*?)</table>', page, re.I | re.S)
    require(table, "Chromium did not return its sandbox status table")
    status = {}
    for row in re.findall(r"<tr\b[^>]*>(.*?)</tr>", table[1], re.I | re.S):
        cells = [re.sub("<[^>]+>", "", cell).strip()
                 for cell in re.findall(r"<td\b[^>]*>(.*?)</td>", row, re.I | re.S)]
        if len(cells) == 2:
            require(cells[0] not in status, f"Duplicate sandbox feature: {cells[0]}")
            status[cells[0]] = cells[1]
    if "Layer 1 Sandbox" in status:
        namespace_enabled = status["Layer 1 Sandbox"] == "Namespace"
    else:
        namespace_enabled = status.get("Namespace Sandbox") == "Yes"
    require(namespace_enabled and status.get("Seccomp-BPF sandbox") == "Yes",
            f"Chromium did not confirm namespace and renderer seccomp sandboxing: {status}")
    require(re.search(r'<(\w+)\b[^>]*\bid="evaluation"[^>]*>\s*You are adequately sandboxed\.\s*</\1>', page),
            "Chromium did not report adequate overall sandboxing")




def verify_sandbox(ctr, image, chromium_seccomp=False):
    container = "chromium"
    args = ["/usr/bin/chromium", "--headless", "--no-first-run", "--disable-background-networking",
            "--allow-chrome-scheme-url", "--lang=en-US", "--user-data-dir=/home/hutr/profile",
            "--dump-dom", "chrome://sandbox/"]
    with (tempfile.TemporaryDirectory(dir=Path.home()) if chromium_seccomp else nullcontext()) as directory:
        options, policy = (chromium_seccomp_options(ctr, Path(directory), image.rsplit("-", 1)[1])
                           if chromium_seccomp else ([], None))
        subprocess.run([*ctr, "containers", "create", "--snapshotter", "native", "--seccomp", *options,
                        "--user", "1000:1000", image, container, *args], check=True)
    try:
        spec = json.loads(subprocess.check_output([*ctr, "containers", "info", "--spec", container]))
        user = spec["process"]["user"]
        require(user["uid"] == 1000 and user["gid"] == 1000, "Expected unprivileged browser")
        require(spec["process"]["args"] == args, "Unexpected browser command")
        if policy is not None:
            require(spec["linux"]["seccomp"] == policy, "The installed task filter differs from the reviewed policy")
            require(spec["process"].get("noNewPrivileges") is True
                    and not any(spec["process"]["capabilities"].values()), "Expected no privileges or capabilities")
        require(spec["linux"]["seccomp"]["defaultAction"] in ("SCMP_ACT_ERRNO", "SCMP_ACT_KILL", "SCMP_ACT_KILL_PROCESS"),
                "The task must use a restrictive seccomp profile")
        ns = {item["type"] for item in spec["linux"]["namespaces"] if not item.get("path")}
        require({"pid", "network", "mount", "ipc", "uts"}.issubset(ns), "Expected private namespaces")
        for mount in spec["mounts"]:
            require(mount["type"] in {"proc", "tmpfs", "sysfs", "cgroup", "cgroup2", "devpts", "mqueue"}
                    and not set(mount.get("options", [])) & {"bind", "rbind"}, "Unexpected host mount")
        require("CAP_SYS_ADMIN" not in spec["process"]["capabilities"].get("bounding", []), "Unexpected privileged task")
        page = subprocess.check_output([*ctr, "tasks", "start", container], timeout=90, text=True)
        check_sandbox_page(page)
        print("Chromium reported Namespace Sandbox and Seccomp-BPF sandbox enabled.")
    finally:
        tasks = subprocess.check_output([*ctr, "tasks", "ls", "-q"], text=True).splitlines()
        if container in tasks:
            subprocess.run([*ctr, "tasks", "rm", "--force", container], check=True)
        subprocess.run([*ctr, "containers", "rm", container], check=True)


def main():
    parser = argparse.ArgumentParser(description="Verify a Hutr OCI archive in a running private Linux containerd")
    parser.add_argument("--socket", type=Path, required=True)
    parser.add_argument("--ctr", default="ctr")
    parser.add_argument("--sandbox", action="store_true", help="Unpack and test headless Chromium on a private rootless daemon")
    parser.add_argument("--chromium-seccomp", action="store_true", help="Test the reviewed amd64 Chromium task filter")
    parser.add_argument("--name", required=True)
    parser.add_argument("--manifest", required=True, help="Manifest digest printed by pack-chromium-oci.py")
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    if args.chromium_seccomp and not args.sandbox:
        parser.error("--chromium-seccomp requires --sandbox")
    if not re.fullmatch(r"localhost/hutr/chromium:[0-9]{8}T[0-9]{6}Z-(amd64|arm64)", args.name):
        parser.error("expected a versioned Hutr Chromium image name")
    if not re.fullmatch(r"sha256:[0-9a-f]{64}", args.manifest):
        parser.error("expected a sha256 manifest digest")
    address = args.socket.resolve(strict=True)
    if (not address.is_socket() or address == Path("/run/containerd/containerd.sock").resolve()
            or address.stat().st_uid != os.geteuid()):
        parser.error("expected a private Unix socket owned by the caller")
    namespace = "hutr-check-" + uuid.uuid4().hex
    ctr = [args.ctr, "--address", str(address), "--namespace", namespace, "--connect-timeout", "5s", "--timeout", "10m"]
    if args.sandbox:
        peer = rootless_peer(address)
        ctr = ["nsenter", "--target", str(peer), "--user", "--mount", "--", *ctr]
    subprocess.run([*ctr, "namespaces", "create", namespace], check=True)
    try:
        verify(ctr, args)
    finally:
        names = subprocess.check_output([*ctr, "images", "ls", "-q"], text=True).splitlines()
        if names:
            subprocess.run([*ctr, "images", "rm", "--sync", "--", *names], check=True)
        subprocess.run([*ctr, "namespaces", "rm", namespace], check=True)


if __name__ == "__main__":
    main()
