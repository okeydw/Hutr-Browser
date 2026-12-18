import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path


PACKAGES = """
pipewire-bin pipewire-pulse wireplumber libwireplumber-0.5-0
libpipewire-0.3-0t64 libpipewire-0.3-modules libspa-0.2-modules pulseaudio-utils
gstreamer1.0-pipewire gstreamer1.0-tools gstreamer1.0-plugins-base libgstreamer1.0-0
libgstreamer-plugins-base1.0-0 python3-dbus python3-gi python3.13-minimal
libpython3.13-minimal libpython3.13-stdlib gir1.2-glib-2.0
"""


def build(destination):
    if os.getuid() or destination.exists() or not destination.is_absolute():
        raise ValueError("Expected root and a new absolute destination")
    files = subprocess.check_output(["dpkg-query", "-L", *PACKAGES.split()], text=True).splitlines()
    with tempfile.TemporaryDirectory(dir=destination.parent) as temp:
        root = Path(temp) / "layer"
        libraries = []

        def copy(source):
            target = root / source.relative_to("/")
            if target.exists():
                return
            actual = source.resolve(strict=True)
            info = actual.stat()
            if not actual.is_relative_to("/usr") or info.st_uid or info.st_mode & 0o022 or not stat.S_ISREG(info.st_mode):
                raise ValueError(f"Unexpected media asset {source}")
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(actual, target)
            target.chmod(0o755 if info.st_mode & 0o111 else 0o644)

        for path in sorted(set(files)):
            source = Path(path)
            if not path.startswith(("/usr/bin/", "/usr/lib/", "/usr/share/pipewire/", "/usr/share/wireplumber/")):
                continue
            if not source.is_file() or "__pycache__" in path or source.name == "sitecustomize.py":
                continue
            copy(source)
            if ".so" in source.name or path.startswith("/usr/bin/") or source.name == "gst-plugin-scanner":
                libraries.append(path)
        result = subprocess.run(["ldd", *libraries], stdout=subprocess.PIPE, text=True)
        if "=> not found" in result.stdout:
            raise ValueError("Missing media libraries")
        for path in set(re.findall(r"=> (/(?:usr/)?lib/[^ ]+) ", result.stdout)):
            if not re.match(r"lib(c|m|pthread|resolv|dl|rt|gcc_s|stdc\+\+|nss_\w+)\.", Path(path).name):
                copy(Path("/usr") / path[1:] if path.startswith("/lib/") else Path(path))
        for folder, _, _ in os.walk(root):
            Path(folder).chmod(0o755)
        root.rename(destination)


if __name__ == "__main__":
    build(Path(sys.argv[1]))
