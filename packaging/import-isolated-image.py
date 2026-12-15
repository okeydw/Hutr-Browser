import argparse
import fcntl
import hashlib
import os
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

from hutr_containerd import ARCHIVE_SHA256, ARCHIVE_SIZE, IMAGE, MANIFEST, NAMESPACE, SNAPSHOTTER, require, rootless_peer


def verify_archive(source, destination):
    remaining = ARCHIVE_SIZE
    digest = hashlib.sha256()
    while remaining:
        block = source.read(min(1024 * 1024, remaining))
        require(block, f"Truncated Chromium archive; expected {ARCHIVE_SIZE} bytes")
        destination.write(block)
        digest.update(block)
        remaining -= len(block)
    require(not source.read(1), f"Chromium archive exceeds {ARCHIVE_SIZE} bytes")
    require(digest.hexdigest() == ARCHIVE_SHA256, "Chromium OCI archive SHA-256 mismatch")
    destination.seek(0)


def image_digest(ctr):
    rows = subprocess.check_output([*ctr, "images", "ls"], text=True).splitlines()
    images = [fields for row in rows if (fields := row.split()) and fields[0] == IMAGE]
    require(len(images) <= 1 and all(len(fields) >= 3 for fields in images), "Unexpected ctr image listing")
    return images[0][2] if images else None


def install(args, source):
    require(os.geteuid() != 0, "Run the importer as the ordinary user who owns the rootless runtime")
    require(os.uname().machine == "x86_64", "The pinned Chromium image requires amd64")
    with tempfile.TemporaryFile(dir=Path.home()) as archive:
        verify_archive(source, archive)
        address = args.socket.resolve(strict=True)
        require(address.is_socket() and address.stat().st_uid == os.geteuid() and
                address != Path("/run/containerd/containerd.sock"), "Expected the owner's private containerd socket")
        directory = os.open(address.parent, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
        try:
            info = os.fstat(directory)
            require(info.st_uid == os.geteuid() and not stat.S_IMODE(info.st_mode) & 0o077,
                    "The socket directory must be private to the runtime owner")
            fcntl.flock(directory, fcntl.LOCK_EX)
            peer = rootless_peer(address)
            ctr = ["/usr/bin/nsenter", "--target", str(peer), "--user", "--mount", "--",
                   str(args.ctr.resolve(strict=True)), "--address", str(address), "--namespace", NAMESPACE,
                   "--connect-timeout", "5s", "--timeout", "10m"]
            require(image_digest(ctr) in (None, MANIFEST), "A different image already owns the Hutr release tag")
            subprocess.run([*ctr, "images", "import", "--snapshotter", SNAPSHOTTER, "--platform", "linux/amd64",
                            "/proc/self/fd/0"], stdin=archive, stdout=subprocess.DEVNULL, check=True)
            require(image_digest(ctr) == MANIFEST, "Imported image name or manifest mismatch")
        finally:
            os.close(directory)


def main():
    parser = argparse.ArgumentParser(description="Import the pinned Hutr Chromium OCI archive from standard input")
    parser.add_argument("--socket", type=Path, default=Path.home() / ".local/run/hutr/containerd.sock")
    parser.add_argument("--ctr", type=Path, default=Path("/usr/bin/ctr"))
    args = parser.parse_args()
    os.umask(0o077)
    try:
        install(args, sys.stdin.buffer)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"Hutr image import: {error}", file=sys.stderr)
        return 1
    print(f"Installed {IMAGE} {MANIFEST}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
