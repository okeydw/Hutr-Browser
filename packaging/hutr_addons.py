import json
import os
import re
import secrets
import tempfile
from contextlib import contextmanager
from pathlib import Path

from hutr_containerd import require


ROOT = "/home/hutr/session"
LIMIT = 128 * 1024 * 1024
THEME = {
    "manifest_version": 3, "name": "Hutr Midnight", "version": "1.0",
    "theme": {"colors": {
        "frame": [21, 20, 33], "frame_inactive": [33, 32, 45],
        "toolbar": [43, 41, 62], "tab_text": [246, 244, 255],
        "tab_background_text": [198, 195, 220], "bookmark_text": [222, 219, 240],
        "omnibox_background": [26, 25, 40], "omnibox_text": [241, 238, 255],
        "toolbar_button_icon": [201, 188, 255], "button_background": [157, 127, 239],
        "ntp_background": [21, 20, 33], "ntp_text": [235, 231, 251], "ntp_link": [189, 166, 255]
    }}
}


def receive(length, stopping):
    while length:
        require(not stopping(), "Session transfer stopped")
        block = os.read(0, min(length, 256 * 1024))
        require(block, "Incomplete session data")
        length -= len(block)
        yield block


def unpack(root, size, stopping):
    require(0 < size <= LIMIT, "Session data too large")
    remaining = size
    names = set()
    for _ in range(8192):
        require(remaining >= 8, "Missing file header")
        header = b"".join(receive(8, stopping))
        length = int.from_bytes(header[:4], "big")
        count = int.from_bytes(header[4:], "big")
        remaining -= 8 + length + count
        require(1 <= length <= 1024 and remaining >= 0, "Invalid file size")
        path = b"".join(receive(length, stopping)).decode("utf-8")
        parts = path.split("/")
        require(2 <= len(parts) <= 32 and re.fullmatch(r"[a-zA-Z0-9_-]{1,80}", parts[0])
                and parts[0] != "theme" and all(p and not p.startswith(".") and "\\" not in p
                and ":" not in p and p.isprintable() for p in parts), "Invalid session file name")
        dest = root.joinpath(*parts)
        dest.parent.mkdir(parents=True, exist_ok=True)
        with dest.open("xb") as file:
            for block in receive(count, stopping):
                file.write(block)
        if parts[0] == "home":
            require(parts == ["home", "index.html"], "Unexpected start page asset")
        else:
            names.add(parts[0])
        if remaining == 0:
            break
    require(remaining == 0 and len(names) <= 128 and "SearchProvider" in names, "Invalid session bundle")
    for name in names:
        require((root / name / "manifest.json").is_file(), "Missing extension manifest")
    return sorted(names)


def index_mounts(resources):
    root = resources.get(ROOT)
    if not root:
        return []
    mounts = []
    for folder in root.iterdir():
        manifest = folder / "manifest.json"
        if not manifest.is_file():
            continue
        require(manifest.stat().st_size <= 1024 * 1024, "Extension manifest too large")
        try:
            data = json.loads(manifest.read_text(encoding="utf-8-sig"))
        except (ValueError, RecursionError) as error:
            raise ValueError(f"Invalid extension manifest: {folder.name}") from error
        require(isinstance(data, dict), "Invalid extension manifest")
        if "declarative_net_request" in data:
            (folder / "_metadata").mkdir()
            mounts.extend(["--mount", f"type=tmpfs,dst={ROOT}/{folder.name}/_metadata,"
                           "options=nosuid:nodev:noexec:uid=1000:gid=1000:mode=0700:size=32m"])
    return mounts


@contextmanager
def addons(args, parent, command, stopping):
    if not args.chromium_window and args.session_bytes is None:
        yield {}
        return
    with tempfile.TemporaryDirectory(dir="/dev/shm" if args.keeper_port or args.virtual_media else parent, prefix="addons-") as directory:
        root = Path(directory) / "contents"
        root.mkdir()
        names = unpack(root, args.session_bytes, stopping) if args.session_bytes is not None else []
        require((root / "SearchProvider/keeper.json").exists() == bool(args.keeper_port), "Invalid KeePass configuration")
        endpoint = root / "SearchProvider/media.json"
        require(not endpoint.exists(), "Reserved media configuration")
        if args.virtual_media and args.camera_bytes is None and args.microphone_bytes is None and names:
            port = secrets.choice([p for p in range(22000, 30000) if p not in (args.gateway_port, args.keeper_port)])
            endpoint.write_text(json.dumps({"port": port, "token": secrets.token_hex(32)}))
            profile = endpoint.with_name("profile.json")
            data = json.loads(profile.read_text())
            data["liveInputs"] = True
            profile.write_text(json.dumps(data))
        if args.chromium_window:
            (root / "theme").mkdir()
            (root / "theme/manifest.json").write_text(json.dumps(THEME))
            names.append("theme")
        for folder, _, files in os.walk(root):
            Path(folder).chmod(0o755)
            for name in files:
                (Path(folder) / name).chmod(0o444)
        command.append("--load-extension=" + ",".join(ROOT + "/" + name for name in names))
        yield {ROOT: root}
