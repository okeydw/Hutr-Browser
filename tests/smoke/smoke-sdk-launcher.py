import argparse
import ctypes
from ctypes import wintypes
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from uuid import uuid4


def window_visible(title):
    user = ctypes.WinDLL("user32")
    user.FindWindowW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
    user.FindWindowW.restype = wintypes.HWND
    user.IsWindowVisible.argtypes = [wintypes.HWND]
    user.IsWindowVisible.restype = wintypes.BOOL
    handle = user.FindWindowW(None, title)
    return bool(handle and user.IsWindowVisible(handle))


def wait_visible(title, expected):
    end = time.monotonic() + 15
    while window_visible(title) != expected:
        if time.monotonic() > end:
            raise AssertionError(f"Window {title} visibility did not reach {expected}")
        time.sleep(0.1)


def rejects(error, callback):
    try:
        callback()
    except error:
        return
    raise AssertionError(f"Expected {error.__name__}")


def run(binary, root):
    subprocess.run([binary, "--export-python-sdk", root / "hutr.py"], timeout=20, check=True)
    sys.path.insert(0, str(root))
    from hutr import Hutr, HutrError
    data = root / "launcher"
    name = f"Isolated {uuid4().hex[:12]}"
    title = name + " · Hutr · Офлайн"
    rejects(ValueError, lambda: Hutr.launch(binary, data_dir=data, launcher=True, headless=True).__enter__())
    with Hutr.launch(binary, data_dir=data) as app:
        rejects(ValueError, lambda: app.create_profile("local", isolated_window=True))
        rejects(TypeError, lambda: app.create_profile("bad", runtime="isolated", isolated_window=1))
        guest = app.create_profile(name, runtime="isolated", isolated_window=True)
        other = app.create_profile("Other", runtime="isolated")
        local = app.create_profile("Local")
        assert app.profile_startup(guest).isolated_window
        assert app.profile_catalog(query=name)[0].isolated_window
        rejects(TypeError, lambda: app.update_startup(guest, isolated_window=None))
        rejects(HutrError, lambda: app.update_startup([guest, local], isolated_window=False))
        assert app.profile_startup(guest).isolated_window
        assert app.update_startup([guest, other], isolated_window=True) == 2
        with app.driver(guest):
            assert app._rpc("state")["sessions"][guest]["isolatedWindow"] is False
            assert not window_visible(title)
            existing = app.start_profile(guest)
            assert existing.already_running and existing.webdriver and not existing.instance_id
            assert app.stop_profile(existing) == "skipped"
            rejects(HutrError, lambda: app._rpc("stop", id=guest))
            assert app._rpc("state")["sessions"][guest]["webdriver"]
    with Hutr.launch(binary, data_dir=data, launcher=True) as app:
        profiles = {p.id: p for p in app.list_profiles()}
        assert profiles[guest].isolated_window and profiles[other].isolated_window
        assert not profiles[local].isolated_window
        with app.open_profile(guest) as started:
            assert started.instance_id and started.headless is False
            wait_visible(title, True)
        wait_visible(title, False)
        with app.open_profile(guest, headless=True) as started:
            assert started.headless and not window_visible(title)
        with app.driver(guest) as driver:
            wait_visible(title, True)
            assert app._rpc("state")["sessions"][guest]["isolatedWindow"] is True
            driver.switch_to.new_window("tab")
            driver.execute_script("document.title='Selenium QA'")
            assert driver.title == "Selenium QA"
            assert app.update_startup(guest, isolated_window=False) == 1
            assert not app.profile_startup(guest).isolated_window
            assert window_visible(title)
        wait_visible(title, False)
        with app.open_profile(guest) as started:
            assert started.headless and not window_visible(title)
        with app.driver(guest) as driver:
            assert app._rpc("state")["sessions"][guest]["isolatedWindow"] is False
            assert driver.window_handles
            assert not window_visible(title)
    with Hutr.launch(binary, data_dir=data) as app:
        assert all(not p.open for p in app.list_profiles())
        assert not app.profile_startup(guest).isolated_window
    print("OK: SDK window settings, headless override, native launcher, Selenium tabs, quit, persistence")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as work:
        run(args.binary.resolve(strict=True), Path(work))
