import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile

from package import BUNDLE, CONFIG, ROOT, windows_engine_files


PORTABLE = "Hutr-Full-Portable.exe"
SETUP = "Hutr-Full-Setup.exe"
FILES = (PORTABLE, SETUP)
PLATFORM = "windows-x86_64"
ENGINE = ROOT / "target/x86_64-pc-windows-msvc/debug/chromium"
VERSION = ROOT / "packaging/release-version.txt"
SMOKE = ROOT / "tests/smoke"
MSVC = "x86_64-pc-windows-msvc"


def select_msvc(env):
    def host():
        version = subprocess.check_output(["rustc", "-vV"], text=True, cwd=ROOT, env=env)
        return f"host: {MSVC}" in version.splitlines()

    if env.get("CARGO_BUILD_TARGET", MSVC) != MSVC:
        raise ValueError(f"Expected CARGO_BUILD_TARGET={MSVC}")
    if host():
        return
    if not env.get("RUSTUP_TOOLCHAIN") and shutil.which("rustup"):
        listing = subprocess.check_output(["rustup", "toolchain", "list"], text=True, cwd=ROOT, env=env)
        versions = [line.split()[0] for line in listing.splitlines() if line.strip()]
        choices = [name for name in versions if name.endswith("-" + MSVC)]
        if choices:
            stable = "stable-" + MSVC
            env["RUSTUP_TOOLCHAIN"] = stable if stable in choices else choices[-1]
            if host():
                print("Using Rust", env["RUSTUP_TOOLCHAIN"], "for this build only", flush=True)
                return
    raise ValueError(f"Select an installed {MSVC} toolchain with RUSTUP_TOOLCHAIN")


def check_path(path, directory=False):
    info = path.lstat()
    expected = stat.S_ISDIR if directory else stat.S_ISREG
    if not expected(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
        raise ValueError(f"Unexpected file type or link: {path}")
    return path


def directory(path):
    path.mkdir(exist_ok=True)
    return check_path(path, True)


def digest(path):
    with check_path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def inventory(folder):
    result = {}
    for name in FILES:
        path = folder / name
        if os.path.lexists(path):
            result[name] = digest(path)
    return result


def engine_digest(engine):
    check_path(engine, True)
    hashes = {name: digest(path) for path, name in windows_engine_files(engine)}
    return hashlib.sha256(json.dumps(hashes, sort_keys=True).encode()).hexdigest()


def signature(launcher, archive, engine, gui):
    files = [
        launcher, ROOT / "LICENSE", CONFIG, VERSION, ROOT / "Cargo.lock", ROOT / "Cargo.toml",
        ROOT / "apps/hutr-desktop/build.rs", ROOT / "packaging/windows_setup.rs", Path(__file__),
        ROOT / "scripts/package.py", ROOT / "scripts/windows_msi.py", ROOT / "packaging/sing-box.json",
        SMOKE / "smoke-setup.py", SMOKE / "smoke-portable.py", SMOKE / "packaged_scenarios.py",
    ]
    inputs = {path.name: digest(path) for path in files}
    inputs["gui"] = gui
    if archive:
        actual = digest(archive)
        if actual != json.loads(CONFIG.read_text(encoding="utf-8"))[PLATFORM]["sha256"]:
            raise ValueError("Chromium archive failed SHA-256 verification")
        inputs["archive"] = actual
    else:
        inputs["engine"] = engine_digest(engine)
    return inputs


def check_backup(previous):
    if not os.path.lexists(previous):
        return
    check_path(previous, True)
    record = check_path(previous / "hashes.json")
    saved = json.loads(record.read_text(encoding="utf-8"))
    if not saved or saved != inventory(previous) or {p.name for p in previous.iterdir()} != {*saved, record.name}:
        raise ValueError(f"Unmanaged or changed backup: {previous}")


def publish(dist, scratch, old, verified):
    output = scratch / "output"
    previous = scratch.parent / "previous"
    check_path(dist, True)
    check_backup(previous)
    if set(verified) != set(FILES) or inventory(output) != verified:
        raise ValueError("Build changed after verification")
    if inventory(dist) != old:
        raise ValueError("Destination changed during the build")
    if old:
        backup = directory(scratch / "backup")
        for name in old:
            shutil.copyfile(dist / name, backup / name)
        if inventory(backup) != old:
            raise ValueError("Backup verification failed")
        (backup / "hashes.json").write_text(json.dumps(old), encoding="utf-8")
        if previous.exists():
            previous.rename(scratch / "retired")
        try:
            backup.rename(previous)
        except BaseException:
            if (scratch / "retired").exists():
                (scratch / "retired").rename(previous)
            raise
    changed = []
    try:
        for name in FILES:
            target = dist / name
            if name in old:
                if digest(target) != old[name]:
                    raise ValueError(f"Changed target: {target}")
                (output / name).replace(target)
            else:
                (output / name).rename(target)
            changed.append(name)
        if inventory(dist) != verified:
            raise ValueError("Published files failed SHA-256 verification")
    except BaseException:
        for name in reversed(changed):
            if name in old:
                restore = scratch / name
                shutil.copyfile(previous / name, restore)
                restore.replace(dist / name)
            else:
                (dist / name).rename(output / name)
        if old:
            previous.rename(scratch / "backup")
            if (scratch / "retired").exists():
                (scratch / "retired").rename(previous)
        raise


def build(scratch, dist, args):
    receipt = scratch.parent / "verified.json"
    check_backup(scratch.parent / "previous")
    old = inventory(dist)
    temp = str(directory(scratch / "temp"))
    env = dict(os.environ, TEMP=temp, TMP=temp, TMPDIR=temp, PYTHONDONTWRITEBYTECODE="1",
               CARGO_NET_OFFLINE="true", RUSTUP_AUTO_INSTALL="0")
    env.pop("PYTHONOPTIMIZE", None)
    select_msvc(env)
    cargo = subprocess.run(
        ["cargo", "build", "--locked", "--offline", "--release", "--bin", "hutr-browser",
         "--message-format=json-render-diagnostics"],
        cwd=ROOT, env=env, stdout=subprocess.PIPE, check=True,
    )
    launcher, = [Path(msg["executable"]) for msg in map(json.loads, cargo.stdout.splitlines())
                 if msg.get("executable") and msg["target"]["name"] == "hutr-browser"]
    inputs = signature(launcher, args.archive, args.engine, args.gui)
    if os.path.lexists(receipt):
        check_path(receipt)
        if not args.force and set(old) == set(FILES):
            try:
                saved = json.loads(receipt.read_text(encoding="utf-8"))
            except (UnicodeError, json.JSONDecodeError):
                saved = None
            if saved == {"inputs": inputs, "outputs": old}:
                print("Verified Windows build unchanged. Reusing both EXEs in dist.")
                return

    def run(script, *params):
        subprocess.run([sys.executable, "-B", script, *params], cwd=ROOT, env=env, check=True)

    package = ROOT / "scripts/package.py"
    stage = scratch / "stage"
    output = scratch / "output"
    if args.archive:
        run(package, "stage", PLATFORM, launcher, stage, args.archive.absolute())
    else:
        run(package, "stage-local", PLATFORM, launcher, stage, args.engine.absolute())
        if engine_digest(stage / BUNDLE / "chromium") != inputs["engine"]:
            raise ValueError("Staged Chromium differs from the selected engine")
    if digest(stage / BUNDLE / "hutr-browser.exe") != inputs[launcher.name]:
        raise ValueError("Staged launcher differs from build")
    run(package, "full", PLATFORM, stage, output, VERSION.read_text(encoding="utf-8").strip())
    verified = inventory(output)
    run(SMOKE / "smoke-setup.py", output / SETUP, stage)
    run(SMOKE / "smoke-portable.py", output / PORTABLE, stage, *(["--gui"] if args.gui else []))
    if signature(launcher, args.archive, args.engine, args.gui) != inputs:
        raise ValueError("Build inputs changed during verification")
    record = scratch / "verified.json"
    record.write_text(json.dumps({"inputs": inputs, "outputs": verified}, indent=2), encoding="utf-8")
    publish(dist, scratch, old, verified)
    record.replace(receipt)
    print(f"Verified Windows build published in {dist}")


def main():
    parser = argparse.ArgumentParser(description="Build and verify Hutr Full for Windows x64")
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--archive", type=Path, help="Chromium ZIP pinned in packaging/chromium.json")
    source.add_argument("--engine", type=Path, default=ENGINE, help="Existing local Chromium directory")
    parser.add_argument("--gui", action="store_true", help="Also test the native window")
    parser.add_argument("--force", action="store_true", help="Repackage and test even if inputs match")
    args = parser.parse_args()
    if os.name != "nt":
        parser.error("Windows x64 is required")
    if not args.archive and not args.engine.is_dir():
        parser.error(f"No engine in {args.engine}. Supply --archive ZIP or --engine DIRECTORY.")
    import msvcrt
    work = directory(directory(ROOT / "target") / "windows-full")
    lock = work / "build.lock"
    if os.path.lexists(lock):
        check_path(lock)
    with lock.open("a+b") as handle:
        handle.seek(0)
        msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        with tempfile.TemporaryDirectory(prefix="build-", dir=work) as scratch:
            build(Path(scratch), directory(ROOT / "dist"), args)


if __name__ == "__main__":
    main()
