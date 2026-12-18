import argparse
import ctypes as ct
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from packaged_scenarios import local_api, prepare_form, save_template, verify_group, verify_session_pages


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def inventory(root):
    return {f.relative_to(root).as_posix():digest(f) for f in root.rglob("*") if f.is_file()}


def verify_destination(package):
    msi = ct.WinDLL("msi.dll", winmode=0x800)
    def check(code):
        if code:
            raise OSError(code, ct.FormatError(code))
    handle = ct.c_uint()
    previous = msi.MsiSetInternalUI(2, None)
    try:
        check(msi.MsiOpenPackageExW(str(package), 1, ct.byref(handle)))
        for action in ("CostInitialize", "FileCost", "CostFinalize"):
            check(msi.MsiDoActionW(handle, action))
        count = ct.c_uint(32768)
        path = ct.create_unicode_buffer(count.value)
        check(msi.MsiGetTargetPathW(handle, "INSTALLDIR", path, ct.byref(count)))
        expected = Path(os.environ["LOCALAPPDATA"]) / "Programs" / "Hutr Browser Full"
        if Path(path.value) != expected:
            raise AssertionError(f"Unexpected per-user destination: {path.value}")
    finally:
        if handle.value:
            msi.MsiCloseHandle(handle)
        msi.MsiSetInternalUI(previous, None)


def smoke(setup, stage):
    root = Path(__file__).resolve().parents[2]
    with tempfile.TemporaryDirectory(dir=root / "target", prefix="verify-setup-") as work:
        work = Path(work)
        package = work / "Hutr.msi"
        subprocess.run([setup, "--extract-msi", package], check=True, timeout=90)
        original = digest(package)
        blocked = subprocess.run([setup, "--extract-msi", package], timeout=30)
        if not blocked.returncode or original != digest(package):
            raise AssertionError("Setup overwrote an existing file")
        damaged = work / "damaged.exe"
        shutil.copyfile(setup, damaged)
        with damaged.open("ab") as output:
            output.write(b"corrupt")
        invalid = work / "invalid.msi"
        failed = subprocess.run([damaged, "--extract-msi", invalid], timeout=90)
        if failed.returncode != 1 or invalid.exists():
            raise AssertionError("Invalid installer was not rejected cleanly")
        verify_destination(package)
        image = work / "admin image"
        tool = Path(os.environ["SystemRoot"]) / "System32/msiexec.exe"
        command = f'"{tool}" /a "{package}" /qn /norestart TARGETDIR="{image}"'
        subprocess.run(command, executable=str(tool), check=True, timeout=240)
        installed = image / "Programs" / "Hutr Browser Full"
        manifest = inventory(installed)
        expected = inventory(stage / "Hutr Browser")
        if not manifest or manifest != expected:
            missing = sorted(expected.keys() - manifest.keys())
            extra = sorted(manifest.keys() - expected.keys())
            changed = sorted(k for k in expected.keys() & manifest.keys() if expected[k] != manifest[k])
            raise AssertionError(f"MSI differs. Missing {missing[:8]}, extra {extra[:8]}, changed {changed[:8]}")
        if (installed / "LICENSE").read_bytes() != (root / "LICENSE").read_bytes():
            raise AssertionError("Unexpected Hutr MIT text")
        roots = {"chromium","hutr-browser.exe","LICENSE"}
        if (stage / "Hutr Browser/vm").is_dir():
            roots.add("vm")
            for name in ("vmlinuz","guest.cpio.gz","qemu-system-x86_64.exe"):
                assert (installed / "vm" / name).is_file()
        if {f.name for f in installed.iterdir()} != roots:
            raise AssertionError("Unexpected installed files")
        launcher = installed / "hutr-browser.exe"
        env = os.environ.copy()
        env.pop("HUTR_CHROMIUM", None)
        engine = subprocess.check_output([launcher,"--engine-path"],env=env,text=True,timeout=20).strip()
        if Path(engine) != installed / "chromium" / "chrome.exe":
            raise AssertionError("Unexpected Chromium binary")
        if (root / "packaging/components.txt").read_bytes() not in launcher.read_bytes():
            raise AssertionError("Missing embedded component notices")
        data = work / "Проверка установленного приложения"
        prepare_form(data)
        env.update(HUTR_PORT="0", HUTR_HEADLESS="1", HUTR_MAX_PROFILES="2", HUTR_DATA_DIR=str(data))
        with local_api(launcher, env) as rpc:
            assert not rpc("state")["config"]["profiles"]
            profiles = [rpc("save", entity="profile", value={"name": name})["id"]
                        for name in ("Первая форма", "Вторая форма")]
            verify_group(rpc, profiles, save_template(rpc))
            verify_session_pages(data, profiles)
            for profile in profiles:
                rpc("stop", id=profile)
            assert not rpc("state")["sessions"]
        print(f"Verified installer integrity, no overwrite, destination and {len(manifest)} installed files")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("setup", type=Path)
    parser.add_argument("stage", type=Path)
    args = parser.parse_args()
    smoke(args.setup.resolve(strict=True),args.stage.resolve(strict=True))
