import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from packaged_scenarios import local_api, prepare_form, save_template, verify_group, verify_session_pages


def check_gui_subsystem(path):
    import ctypes
    dll = ctypes.WinDLL("kernel32", use_last_error=True)
    dll.LoadLibraryExW.restype = ctypes.c_void_p
    dll.FindResourceW.restype = ctypes.c_void_p
    handle = ctypes.c_void_p(dll.LoadLibraryExW(str(path.resolve()), None, 0x22))
    assert handle.value
    try:
        assert not dll.FindResourceW(handle, "HUTR_VM", ctypes.c_void_p(10)), "VM must be installed separately"
    finally:
        dll.FreeLibrary(handle)
    with path.open("rb") as stream:
        assert stream.read(2) == b"MZ", path
        stream.seek(0x3c)
        header = int.from_bytes(stream.read(4), "little")
        stream.seek(header)
        assert stream.read(4) == b"PE\0\0", path
        stream.seek(header + 24 + 68)
        subsystem = int.from_bytes(stream.read(2), "little")
        assert subsystem == 2, f"{path.name} requires Windows GUI subsystem, got {subsystem}"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def run_profile(folder, env, expected, profile=None):
    executable = folder / "Hutr-Full-Portable.exe"
    before = set(Path(env["TEMP"]).iterdir())
    moved = profile is not None

    def runtimes():
        return set(Path(env["TEMP"]).glob("Hutr-*")) - before

    with local_api(executable, env) as rpc:
        assert (folder / "Data" / "hutr.db").is_file()
        assert not runtimes()
        state = rpc("state")["config"]
        profiles = state["profiles"]
        if profile is None:
            assert not profiles
            profile = rpc("save", entity="profile", value={
                "name": "Проверка переноса", "settings": {
                    "windowSize": [1100, 780],
                    "emulation": {"timezone": "Asia/Omsk", "clockFormat": "24h"}
                }
            })["id"]
            copied = rpc("copy_profile", id=profile, options={
                "name": "Проверка копии", "runtime": "local", "windowSize": True
            })["id"]
            assert copied != profile
            archived = rpc("save", entity="profile", value={
                "name": "В архиве", "organization": {"tags": ["Перенос"], "pinned": True},
                "settings": {"emulation": {"timezone": "America/New_York", "clockFormat": "12h"}}
            })["id"]
            assert rpc("archive_profiles", ids=[archived])["updated"] == 1
            other = copied
            template = save_template(rpc)
            scenario = rpc("save", entity="scenario", value={
                "name":"Страница", "steps":[{"action":"read", "selector":"h1"}]
            })["id"]
        else:
            profile, archived, copied, template, scenario = profile
            history = rpc("journal", filter={"profileId":profile})
            assert not history["incomplete"]
            assert [e["type"] for e in history["events"]] == ["profile.started", "profile.stopped"]
            assert all(not e["currentInstance"] for e in history["events"])
            assert not rpc("journal", filter={"currentOnly":True})["events"]
            assert not rpc("state")["sessions"]
            print("Verified history after relocating Portable with Data")
            assert profiles[profile]["name"] == "Проверка переноса"
            assert profiles[copied]["name"] == "Проверка копии"
            assert profiles[copied]["settings"]["windowSize"] == [1100, 780]
            assert archived not in profiles
            assert state["archivedProfiles"][archived]["organization"]["tags"] == ["Перенос"]
            assert rpc("restore_profiles", ids=[archived])["updated"] == 1
            assert rpc("state")["config"]["profiles"][archived]["organization"]["pinned"]
            other = archived
        assert not runtimes()
        if moved:
            verify_group(rpc, [profile, other], template)
        else:
            with ThreadPoolExecutor(max_workers=2) as workers:
                launches = [workers.submit(rpc, "start", id=key) for key in (profile, other)]
                assert all(task.result()["state"] == "running" for task in launches)
        try:
            sessions = rpc("state")["sessions"]
            assert all(sessions[key]["tabs"] for key in (profile, other))
            verify_session_pages(folder / "Data", [profile, other])
            def clock_for(key):
                path = folder / "Data" / "profiles" / key / "hutr-extensions" / "SearchProvider" / "profile.json"
                return json.loads(path.read_text(encoding="utf-8"))["clock"]
            primary = clock_for(profile)
            assert primary["zone"] == "Asia/Omsk" and primary["twelve"] is False
            if moved:
                secondary = clock_for(other)
                assert secondary["zone"] == "America/New_York" and secondary["twelve"] is True
                print("Verified independent clocks after relocating Portable")
            runtime, = runtimes()
            files = {f.relative_to(runtime): f for f in runtime.rglob("*") if f.is_file()}
            assert files.keys() == expected.keys()
            for name, file in files.items():
                assert digest(file) == expected[name], name
            client = runtime / "clients" / "sing-box.exe"
            version = json.loads(client.with_suffix(".json").read_text(encoding="utf-8"))["version"]
            output = subprocess.check_output([client, "version"], text=True, timeout=15, env=env)
            assert f"sing-box version {version}" in output
            title = rpc("execute", id=profile, step={"action":"read", "selector":"h1"})
            assert title == "Перенос страницы"
            run = rpc("run", id=other, scenario=scenario)["id"]
            result = rpc("get_run", id=run, waitMs=5000)
            assert result["state"] == "completed" and result["results"] == [title]
        finally:
            rpc("stop", id=profile)
            rpc("stop", id=other)
        assert runtimes() == {runtime}
    assert not runtime.exists()
    return profile, archived, copied, template, scenario


def check_window(executable, env):
    import ctypes as c
    from ctypes import wintypes as w
    user = c.WinDLL("user32", use_last_error=True)
    callback = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    user.EnumWindows.argtypes = [callback, w.LPARAM]
    user.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
    user.GetWindowTextW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
    user.IsWindowVisible.argtypes = [w.HWND]
    user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
    root = Path(env["TEMP"])
    windows = []
    with subprocess.Popen([executable], env=dict(env, HUTR_HEADLESS="0"),
                          stdout=subprocess.DEVNULL) as proc:
        @callback
        def find_window(hwnd, _):
            pid = w.DWORD()
            user.GetWindowThreadProcessId(hwnd, c.byref(pid))
            if pid.value == proc.pid and user.IsWindowVisible(hwnd):
                title = c.create_unicode_buffer(64)
                user.GetWindowTextW(hwnd, title, len(title))
                if title.value == "Hutr":
                    windows.append(hwnd)
            return True

        try:
            for _ in range(300):
                assert proc.poll() is None
                user.EnumWindows(find_window, 0)
                if windows:
                    break
                time.sleep(.1)
            assert windows
            assert not list(root.glob("Hutr-*"))
            assert user.PostMessageW(windows[0], 0x0010, 0, 0)
            assert proc.wait(12) == 0
            print("Verified default Full GUI startup without console suppression")
            assert not list(root.glob("Hutr-*"))
        finally:
            if proc.poll() is None:
                proc.terminate()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("portable", type=Path)
    parser.add_argument("stage", type=Path)
    parser.add_argument("--gui", action="store_true")
    args = parser.parse_args()
    portable, stage = args.portable, args.stage
    check_gui_subsystem(portable)
    check_gui_subsystem(stage / "Hutr Browser" / "hutr-browser.exe")
    bundle = stage / "Hutr Browser" / "chromium"
    files = {p.relative_to(bundle): digest(p) for p in bundle.rglob("*") if p.is_file()}
    manifest = Path(__file__).resolve().parents[2] / "packaging/sing-box.json"
    files[Path("clients/sing-box.json")] = digest(manifest)
    for name, sha in json.loads(manifest.read_text(encoding="utf-8"))["files"].items():
        files[Path("clients") / name] = bytes.fromhex(sha)
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary).resolve()
        folder = root / "Тест Portable"
        folder.mkdir()
        executable = folder / "Hutr-Full-Portable.exe"
        shutil.copyfile(portable, executable)
        assert list(folder.iterdir()) == [executable]
        env = dict(os.environ, HUTR_PORT="0", HUTR_HEADLESS="1", HUTR_MAX_PROFILES="2", TEMP=str(root), TMP=str(root))
        for key in ["HUTR_DATA_DIR", "HUTR_CHROMIUM", "HUTR_SING_BOX"]:
            env.pop(key, None)
        sdk = root / "hutr.py"
        subprocess.run([executable, "--export-python-sdk", sdk], env=env, check=True, timeout=30)
        assert digest(sdk) == digest(Path(__file__).resolve().parents[2] / "sdk" / "python" / "hutr.py")
        assert not list(root.glob("Hutr-*")) and not (folder / "Data").exists()
        engine = subprocess.check_output([executable, "--engine-path"], env=env, encoding="utf-8", timeout=40)
        path = Path(engine.strip())
        assert path.parent.parent == root and path.name == "chrome.exe" and not path.parent.exists()
        if args.gui:
            check_window(executable, env)
        prepare_form(folder / "Data")
        profile = run_profile(folder, env, files)
        assert {file.name for file in folder.iterdir()} == {executable.name, "Data"}
        moved_target = root / "Hutr moved"
        for attempt in range(20):
            try:
                moved = folder.rename(moved_target)
                break
            except PermissionError:
                if attempt == 19:
                    raise
                time.sleep(0.25)
        run_profile(moved, env, files, profile)
    print(f"Portable passed: {len(files)} embedded files, Chromium launch, cleanup, active, copied and archived profiles after relocation")


if __name__ == "__main__":
    main()
