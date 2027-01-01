import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import time
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen
from zipfile import ZipFile
import zlib
import struct


ROOT = Path(__file__).resolve().parents[1]
CONFIG = ROOT / "packaging" / "chromium.json"
BUNDLE = "Hutr Browser"


def download(asset, destination):
    for attempt in range(3):
        try:
            digest = hashlib.sha256()
            count = 0
            request = Request(asset["url"], headers={"User-Agent": "Hutr-Browser-Release"})
            with urlopen(request, timeout=90) as response, destination.open("wb") as output:
                while chunk := response.read(1024 * 1024):
                    count += len(chunk)
                    if count > asset["size"]:
                        raise ValueError("Download is larger than the pinned asset")
                    digest.update(chunk)
                    output.write(chunk)
            if count != asset["size"] or digest.hexdigest() != asset["sha256"]:
                raise ValueError("Download failed SHA-256 verification")
            return
        except (URLError, TimeoutError) as error:
            retryable = not isinstance(error, HTTPError) or error.code in {408, 429, 500, 502, 503, 504}
            if attempt == 2 or not retryable:
                raise
            time.sleep(2 ** attempt)


def extract(archive, output, windows):
    if not windows:
        with tarfile.open(archive, "r:xz") as source:
            source.extractall(output, filter="data")
        return

    with ZipFile(archive) as source:
        for entry in source.infolist():
            path = PurePosixPath(entry.filename)
            if (path.is_absolute() or not path.parts or ".." in path.parts
                    or "\\" in entry.filename or any(":" in part for part in path.parts)
                    or stat.S_ISLNK(entry.external_attr >> 16)):
                raise ValueError("Unsafe entry in Chromium ZIP")
        source.extractall(output)


def prepare_engine(platform, destination, local_archive=None):
    metadata = json.loads(CONFIG.read_text(encoding="utf-8"))
    asset = metadata[platform]
    windows = platform == "windows-x86_64"
    engine = "chrome.exe" if windows else "chrome"
    if destination.exists() or destination.is_symlink():
        raise FileExistsError(f"Chromium destination already exists: {destination}")
    destination.parent.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(prefix="hutr-chromium-", dir=destination.parent) as scratch:
        scratch = Path(scratch)
        archive = scratch / "chromium"
        extracted = scratch / "extracted"
        if local_archive is None:
            download(asset, archive)
        else:
            if local_archive.stat().st_size != asset["size"]:
                raise ValueError("Unexpected Chromium archive size")
            shutil.copyfile(local_archive, archive)
            with archive.open("rb") as source:
                if hashlib.file_digest(source, "sha256").hexdigest() != asset["sha256"]:
                    raise ValueError("Chromium archive failed SHA-256 verification")
        extract(archive, extracted, windows)
        roots = [
            candidate.parent for candidate in extracted.rglob(engine)
            if candidate.is_file() and (candidate.parent / "resources.pak").is_file()
        ]
        if len(roots) != 1:
            raise ValueError(f"Expected one complete Chromium directory, found {len(roots)}")
        root = roots[0].resolve()
        for entry in root.rglob("*"):
            if entry.is_symlink() and not entry.resolve().is_relative_to(root):
                raise ValueError(f"Chromium link points outside the bundle: {entry.relative_to(root)}")
        if not windows and not os.access(root / engine, os.X_OK):
            raise ValueError("Chromium executable bit missing from upstream archive")
        if not root.is_relative_to(extracted.resolve()):
            raise ValueError("Chromium directory outside the extracted archive")
        root.rename(destination)
    print(f"Prepared Chromium {metadata['version']} at {destination}")


def windows_engine_files(engine):
    metadata = json.loads(CONFIG.read_text(encoding="utf-8"))
    version = metadata["version"]
    root_files = {
        f"{version}.manifest", "chrome.exe", "chrome.dll", "chrome_elf.dll", "chrome_100_percent.pak",
        "chrome_200_percent.pak", "chrome_proxy.exe", "chrome_pwa_launcher.exe", "chrome_wer.dll",
        "d3dcompiler_47.dll", "dxcompiler.dll", "elevated_tracing_service.exe",
        "elevation_service.exe", "First Run", "icudtl.dat", "libEGL.dll", "libGLESv2.dll",
        "notification_helper.exe", "resources.pak", "v8_context_snapshot.bin",
        "vk_swiftshader_icd.json", "vk_swiftshader.dll", "vulkan-1.dll",
    }
    source = engine.resolve(strict=True)
    missing = root_files - {item.name for item in source.iterdir()}
    if missing:
        raise ValueError(f"Incomplete Chromium {version} directory, missing {sorted(missing)}")
    for item in sorted(source.rglob("*")):
        name = item.relative_to(source).as_posix()
        if item.is_symlink() or getattr(item.stat(follow_symlinks=False), "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError(f"Unexpected link in Chromium: {name}")
        if item.is_dir() and name in {"locales", "IwaKeyDistribution"}:
            continue
        if name == "debug.log" and item.is_file():
            continue
        if not item.is_file() or not (name in root_files or re.fullmatch(r"locales/[A-Za-z0-9_-]+[.]pak", name)
                or name in {"IwaKeyDistribution/manifest.json", "IwaKeyDistribution/iwa-key-distribution.pb"}):
            raise ValueError(f"Unexpected Chromium bundle entry: {name}")
        yield item, name


def stage(platform, executable, output, local_archive=None, engine=None):
    bundle = output / BUNDLE
    output.mkdir(parents=True, exist_ok=True)
    if bundle.exists():
        raise FileExistsError(bundle)
    application = "hutr-browser.exe" if platform == "windows-x86_64" else "hutr-browser"
    with tempfile.TemporaryDirectory(prefix="stage-", dir=output) as scratch:
        temp = Path(scratch) / BUNDLE
        temp.mkdir()
        if engine is None:
            if platform == "macos-aarch64":
                (temp / "chromium").mkdir()
            else:
                prepare_engine(platform, temp / "chromium", local_archive)
        else:
            if platform != "windows-x86_64" or os.name != "nt":
                raise ValueError("Local engine staging requires Windows")
            for item, name in windows_engine_files(engine):
                dest = temp / "chromium" / name
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(item, dest)
            actual = subprocess.check_output(
                [str(Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"), "-NoProfile", "-NonInteractive", "-Command",
                 "(Get-Item -LiteralPath 'chromium/chrome.exe').VersionInfo.FileVersion"],
                cwd=temp, text=True, timeout=30,
            ).strip()
            if actual != json.loads(CONFIG.read_text(encoding="utf-8"))["version"]:
                raise ValueError("Local Chromium version mismatch")
        shutil.copy2(executable, temp / application)
        if platform.startswith(("linux-", "macos-")):
            doc = temp / "share" / "doc" / "hutr"
            doc.mkdir(parents=True)
            shutil.copyfile(ROOT / "packaging/components.txt", doc / "components.txt")
        shutil.copyfile(ROOT / "LICENSE", temp / "LICENSE")
        temp.rename(bundle)
    print(f"Staged {platform} in {bundle}")


def embed_engine(path, payload, resource="HUTR_CHROMIUM"):
    import ctypes as c
    from ctypes import wintypes as w
    kernel = c.WinDLL("kernel32", use_last_error=True)
    begin = kernel.BeginUpdateResourceW
    begin.argtypes = [w.LPCWSTR, w.BOOL]
    begin.restype = w.HANDLE
    update = kernel.UpdateResourceW
    update.argtypes = [w.HANDLE, w.LPVOID, w.LPCWSTR, w.WORD, w.LPVOID, w.DWORD]
    update.restype = w.BOOL
    end = kernel.EndUpdateResourceW
    end.argtypes = [w.HANDLE, w.BOOL]
    end.restype = w.BOOL
    handle = begin(str(path.resolve()), False)
    if not handle:
        raise c.WinError(c.get_last_error())
    try:
        if not update(handle, 10, resource, 0, (c.c_char * len(payload)).from_buffer(payload), len(payload)):
            raise c.WinError(c.get_last_error())
    except BaseException:
        end(handle, True)
        raise
    if not end(handle, False):
        raise c.WinError(c.get_last_error())


def portable_client_files(scratch):
    manifest = ROOT / "packaging/sing-box.json"
    asset = json.loads(manifest.read_text(encoding="utf-8"))
    archive = scratch / asset["file"]
    cached = ROOT / "target" / asset["file"]
    if cached.is_file():
        shutil.copyfile(cached, archive)
    else:
        download(asset, archive)
    with archive.open("rb") as stream:
        if archive.stat().st_size != asset["size"] or hashlib.file_digest(stream, "sha256").hexdigest() != asset["sha256"]:
            raise ValueError("sing-box archive failed SHA-256 verification")
    with ZipFile(archive) as source:
        for name in ("sing-box.exe", "libcronet.dll", "LICENSE"):
            item = scratch / name
            with source.open(f"{archive.stem}/{name}") as data, item.open("xb") as out:
                shutil.copyfileobj(data, out)
            with item.open("rb") as data:
                if hashlib.file_digest(data, "sha256").hexdigest() != asset["files"][name]:
                    raise ValueError(f"sing-box SHA-256 mismatch for {name}")
            yield item, f"clients/{name}"
    yield manifest, "clients/sing-box.json"


def portable(stage_dir, output):
    bundle = stage_dir / BUNDLE
    entries = {"hutr-browser.exe", "LICENSE", "chromium"}
    if {item.name for item in bundle.iterdir()} != entries:
        raise ValueError("Portable requires a clean stage without user data")
    for item in [bundle, *(bundle / name for name in entries)]:
        if item.is_symlink() or getattr(item.lstat(), "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError("Unexpected link in portable stage")
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="portable-", dir=output) as temp:
        path = Path(temp) / "Hutr-Full-Portable.exe"
        shutil.copyfile(bundle / "hutr-browser.exe", path)
        entries = list(windows_engine_files(bundle / "chromium"))
        entries.extend(portable_client_files(Path(temp)))
        pack_resource(path, entries, "HUTR_CHROMIUM")
        with path.open("rb") as binary:
            digest = hashlib.file_digest(binary, "sha256").hexdigest()
        path.replace(output / path.name)
        print(f"{path.name} SHA-256 {digest}")


def pack_resource(path, entries, resource):
    compressor = zlib.compressobj(5)
    payload = bytearray(32)
    size = 0
    for count, (item, name) in enumerate(entries, 1):
        encoded = name.encode("ascii")
        size += item.stat().st_size
        if size > 1 << 30 or count > 512 or len(encoded) >= 256:
            raise ValueError(f"Portable resource too large: {resource}")
        payload.extend(compressor.compress(struct.pack("<H", len(encoded)) + encoded + struct.pack("<Q", item.stat().st_size)))
        with item.open("rb") as file:
            while block := file.read(1024 * 1024):
                payload.extend(compressor.compress(block))
    payload.extend(compressor.compress(b"\0\0"))
    payload.extend(compressor.flush())
    payload[:32] = hashlib.sha256(memoryview(payload)[32:]).digest()
    embed_engine(path, payload, resource)


def installer_path(platform, output):
    suffix = ".exe" if platform == "windows-x86_64" else ".run"
    return output / f"hutr-browser-{platform}{suffix}"


def build_installer(platform, source, output, version):
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?", version):
        raise ValueError(f"Invalid release version: {version}")
    output.mkdir(parents=True, exist_ok=True)
    target = installer_path(platform, output)
    bundle = source / BUNDLE
    if platform == "windows-x86_64":
        import windows_msi
        program_files = os.environ.get("ProgramFiles(x86)", "C:/Program Files (x86)")
        compiler = shutil.which("ISCC") or str(Path(program_files) / "Inno Setup 6" / "ISCC.exe")
        with tempfile.TemporaryDirectory(prefix="inno-icon-", dir=output) as temp:
            icon_path = Path(temp) / "HutrIcon.ico"
            windows_msi.write_icon(icon_path)
            subprocess.run([
                compiler,
                f"/DReleaseVersion={version[1:]}",
                f"/DRuntimeDir={bundle.resolve()}",
                f"/DPackageOutput={output.resolve()}",
                f"/DSetupIcon={icon_path.resolve()}",
                str(ROOT / "packaging" / "windows.iss"),
            ], check=True)
    else:
        launch = (ROOT / "packaging" / "linux.run.sh").read_text(encoding="utf-8")
        with target.open("wb") as binary:
            binary.write(launch.replace("@RELEASE_VERSION@", version).encode("utf-8"))
            with tarfile.open(fileobj=binary, mode="w|gz", compresslevel=5) as archive:
                for entry in sorted(bundle.iterdir()):
                    archive.add(entry, arcname=entry.name)
        target.chmod(0o755)
    if not target.is_file() or target.stat().st_size == 0:
        raise ValueError(f"Installer was not created: {target}")
    print(f"Built {target.name}")


def smoke_installer(platform, source, output):
    installer = installer_path(platform, source).resolve()
    output = output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    if platform == "windows-x86_64":
        installed = output / BUNDLE
        subprocess.run([
            str(installer), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", f"/DIR={installed}",
        ], check=True, timeout=240)
    else:
        env = os.environ.copy()
        env["XDG_DATA_HOME"] = str(output)
        installed = Path(subprocess.check_output(
            [str(installer), "--install-only"], env=env, text=True, timeout=240,
        ).strip())
    if {entry.name for entry in installed.iterdir()} & {"README.md", "docs", "src", "Cargo.toml", "packaging"}:
        raise ValueError("Installer contains project files")
    if (installed / "LICENSE").read_bytes() != (ROOT / "LICENSE").read_bytes() or (installed / "licenses").exists():
        raise ValueError("Expected a single Hutr LICENSE file")
    source = installed / ("hutr-browser.exe" if platform == "windows-x86_64" else "share/doc/hutr/components.txt")
    if (ROOT / "packaging/components.txt").read_bytes() not in source.read_bytes():
        raise ValueError("Missing component notices")
    subprocess.run([sys.executable, str(ROOT / "tests" / "smoke" / "smoke-package.py"), str(installed)], check=True)


def main():
    action, platform, source, *args = sys.argv[1:]
    if platform not in {"windows-x86_64", "linux-x86_64", "linux-aarch64", "macos-aarch64"}:
        raise ValueError(f"Unsupported release platform: {platform}")
    if action == "engine":
        executable = Path(source).resolve(strict=True)
        if not executable.is_file() or len(args) > 1:
            raise ValueError("Usage: package.py engine PLATFORM HUTR_EXECUTABLE [CHROMIUM_ARCHIVE]")
        prepare_engine(platform, executable.parent / "chromium", Path(args[0]) if args else None)
        return
    destination, *extra = args
    if action == "stage":
        if len(extra) > 1:
            raise ValueError("Only one Chromium archive may be supplied")
        stage(platform, Path(source), Path(destination), Path(extra[0]) if extra else None)
    elif action == "stage-local":
        engine, = extra
        stage(platform, Path(source), Path(destination), engine=Path(engine))
    elif action == "portable" and platform == "windows-x86_64" and not extra:
        portable(Path(source), Path(destination))
    elif action == "full" and platform == "windows-x86_64":
        import windows_msi
        version, = extra
        work = Path(source)
        output = Path(destination)
        with tempfile.TemporaryDirectory(prefix="full-", dir=work) as scratch:
            windows_msi.build(work, Path(scratch), version)
            windows_msi.bootstrap(Path(scratch) / "Hutr.msi", output)
        portable(work, output)
    elif action == "setup" and platform == "windows-x86_64":
        import windows_msi
        windows_msi.bootstrap(Path(source),Path(destination))
    elif action == "msi" and platform == "windows-x86_64":
        import windows_msi
        version, = extra
        windows_msi.build(Path(source), Path(destination), version)
    elif action == "build":
        version, = extra
        build_installer(platform, Path(source), Path(destination), version)
    elif action == "smoke":
        smoke_installer(platform, Path(source), Path(destination))
    else:
        raise ValueError(f"Unsupported package action: {action}")


if __name__ == "__main__":
    main()
