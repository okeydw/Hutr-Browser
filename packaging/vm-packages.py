import argparse
import hashlib
import json
import re
import stat
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo


HERE = Path(__file__).resolve().parent
CATALOG = HERE / "vm-packages.json"
GUEST = {"guest.cpio.gz", "vmlinuz", "SHA256SUMS"}
QEMU = {"COPYING", "COPYING.LIB", "qemu-system-x86_64.exe",
        "share/bios-256k.bin", "share/bios.bin", "share/vgabios-stdvga.bin", "share/linuxboot_dma.bin",
        "share/kvmvapic.bin", "share/efi-virtio.rom", "share/pxe-virtio.rom"}


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def pack(source, output, name, files):
    dest = output / (name + ".zip")
    entries = {}
    with ZipFile(dest, "x") as archive:
        for relative in sorted(files):
            path = source / relative
            info = path.lstat()
            if (not stat.S_ISREG(info.st_mode) or path.resolve() != path or
                    getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT):
                raise ValueError(f"Unexpected link or file: {relative}")
            entry = ZipInfo(relative)
            entry.compress_type = ZIP_STORED if relative in GUEST else ZIP_DEFLATED
            entry.create_system = 3
            entry.external_attr = 0o100644 << 16
            digest = hashlib.sha256()
            with path.open("rb") as src, archive.open(entry, "w") as dst:
                while data := src.read(1048576):
                    digest.update(data)
                    dst.write(data)
            entries[relative] = [entry.file_size, digest.hexdigest()]
    return {"name": name, "size": dest.stat().st_size, "sha256": sha(dest), "files": entries}


def build(source, output, guest_arm64=None):
    source = source.resolve(strict=True)
    output.mkdir(exist_ok=True, parents=True)
    checks = (source / "SHA256SUMS").read_text(encoding="ascii").splitlines()
    for name in GUEST - {"SHA256SUMS"}:
        if f"{sha(source / name)}  {name}" not in checks:
            raise ValueError(f"Invalid guest file: {name}")
    dlls = {p.name for p in source.glob("*.dll") if re.fullmatch(r"[a-zA-Z0-9_+.-]+[.]dll", p.name)}
    if not dlls:
        raise ValueError("Missing QEMU libraries")
    data = {"version": (HERE / "release-version.txt").read_text().strip(),
            "guest": pack(source, output, "hutr-vm-guest-amd64", GUEST),
            "windows": pack(source, output, "hutr-vm-qemu-windows-amd64", QEMU | dlls)}
    if guest_arm64 is not None:
        arm_source = guest_arm64.resolve(strict=True)
        arm_checks = (arm_source / "SHA256SUMS").read_text(encoding="ascii").splitlines()
        for name in GUEST - {"SHA256SUMS"}:
            if f"{sha(arm_source / name)}  {name}" not in arm_checks:
                raise ValueError(f"Invalid arm64 guest file: {name}")
        data["guest_arm64"] = pack(arm_source, output, "hutr-vm-guest-arm64", GUEST)
    (output / CATALOG.name).write_text(json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    for item in [data["guest"], data["windows"], *([data["guest_arm64"]] if "guest_arm64" in data else [])]:
        print(item["name"], item["size"], item["sha256"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("--build", type=Path, required=True)
    parser.add_argument("--guest-arm64", type=Path)
    args = parser.parse_args()
    build(args.build, args.output, args.guest_arm64)
