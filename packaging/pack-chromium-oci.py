import argparse
import datetime
import hashlib
import io
import json
import os
import tarfile
import tempfile
from pathlib import Path


OCI = "application/vnd.oci.image."


def json_bytes(value):
    return json.dumps(value, separators=(",", ":"), sort_keys=True).encode("utf-8")


def add_entry(archive, name, size, stream):
    info = tarfile.TarInfo(name)
    info.size = size
    info.mode = 0o644
    archive.addfile(info, stream)


def add_blob(archive, media_type, digest, size, stream):
    add_entry(archive, "blobs/sha256/" + digest, size, stream)
    return {"mediaType": OCI + media_type, "digest": "sha256:" + digest, "size": size}


def add_json_blob(archive, media_type, value):
    data = json_bytes(value)
    return add_blob(archive, media_type, hashlib.sha256(data).hexdigest(), len(data), io.BytesIO(data))


def write_layout(archive, rootfs, arch, reference):
    with rootfs.open("rb") as stream:
        hasher = hashlib.sha256()
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            hasher.update(chunk)
        size = stream.tell()
        stream.seek(0)
        layer = add_blob(archive, "layer.v1.tar", hasher.hexdigest(), size, stream)
    config = add_json_blob(archive, "config.v1+json", {
        "architecture": arch, "os": "linux",
        "config": {
            "User": "1000:1000", "WorkingDir": "/home/hutr",
            "Env": ["HOME=/home/hutr", "PATH=/usr/local/bin:/usr/bin:/bin"],
            "Entrypoint": ["/usr/bin/chromium"],
            "Cmd": ["--user-data-dir=/home/hutr/profile"],
        },
        "rootfs": {"type": "layers", "diff_ids": [layer["digest"]]},
    })
    manifest = add_json_blob(archive, "manifest.v1+json", {
        "schemaVersion": 2, "mediaType": OCI + "manifest.v1+json", "config": config, "layers": [layer],
    })
    manifest["annotations"] = {"org.opencontainers.image.ref.name": reference, "io.containerd.image.name": reference}
    manifest["platform"] = {"architecture": arch, "os": "linux"}
    index = json_bytes({"schemaVersion": 2, "mediaType": OCI + "index.v1+json", "manifests": [manifest]})
    layout = json_bytes({"imageLayoutVersion": "1.0.0"})
    add_entry(archive, "index.json", len(index), io.BytesIO(index))
    add_entry(archive, "oci-layout", len(layout), io.BytesIO(layout))
    return manifest["digest"]


def main():
    parser = argparse.ArgumentParser(description="Pack the Hutr Chromium root filesystem as an OCI image archive")
    parser.add_argument("rootfs", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("arch", choices=("amd64", "arm64"))
    parser.add_argument("snapshot")
    args = parser.parse_args()
    if os.path.lexists(args.output):
        parser.error("output already exists")
    try:
        stamp = datetime.datetime.strptime(args.snapshot, "%Y%m%dT%H%M%SZ")
        if stamp.strftime("%Y%m%dT%H%M%SZ") != args.snapshot:
            raise ValueError
    except ValueError:
        parser.error("expected a UTC snapshot timestamp such as 20261201T000000Z")
    with tarfile.open(args.rootfs, mode="r:") as layer:
        if layer.next() is None:
            parser.error("empty root filesystem")
    reference = f"localhost/hutr/chromium:{args.snapshot}-{args.arch}"
    with tempfile.TemporaryDirectory(dir=args.output.parent) as temp:
        partial = Path(temp, "image.tar")
        with tarfile.open(partial, mode="w", format=tarfile.USTAR_FORMAT) as archive:
            digest = write_layout(archive, args.rootfs, args.arch, reference)
        os.link(partial, args.output)
    print(reference, digest)


if __name__ == "__main__":
    main()
