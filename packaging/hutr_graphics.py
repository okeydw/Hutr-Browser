import os
import re
import subprocess
import tempfile
import time
from contextlib import contextmanager, ExitStack
from pathlib import Path

from hutr_containerd import require
from hutr_network import DNS, close_process


@contextmanager
def desktop(socket, stopping, gpu):
    require(Path("/usr/bin/waypipe").is_file(), "Для отдельного окна установите Waypipe в Hutr-Runtime")
    with ExitStack() as stack:
        directory = stack.enter_context(tempfile.TemporaryDirectory(prefix="hutr-window-", dir="/tmp"))
        env = {"HOME": directory, "PATH": "/usr/bin:/bin", "XDG_RUNTIME_DIR": directory,
               "LANG": "C.UTF-8", "WAYLAND_DISPLAY": str(socket)}
        bridge = Path(directory) / "bridge"
        local = Path(directory) / "wayland-hutr"
        base = ["/usr/bin/waypipe", "--socket", str(bridge), "--compress", "none", "--threads", "2"]
        if not gpu or Path("/dev/dxg").is_char_device():
            base.append("--no-gpu")
        workers = []

        def ended():
            return stopping() or any(p.poll() is not None for p in workers)

        for path, tail in [(bridge, ["client"]), (local, ["--display", local.name, "server", "--", "/bin/cat"])]:
            worker = stack.enter_context(subprocess.Popen(
                [*base, *tail], env=env, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL))
            workers.append(worker)
            stack.callback(close_process, worker)
            deadline = time.monotonic() + 8
            while not path.is_socket():
                require(not ended() and time.monotonic() < deadline, "Не удалось открыть сеанс Waypipe")
                time.sleep(0.04)
        local.chmod(0o666)
        yield local, ended


def gpu_files():
    gnu_dir = "aarch64-linux-gnu" if os.uname().machine == "aarch64" else "x86_64-linux-gnu"
    lib = Path(f"/usr/lib/{gnu_dir}")
    wsl = Path("/dev/dxg").is_char_device()
    files = [lib / name for name in ("libEGL.so.1", "libEGL_mesa.so.0", "libGL.so.1", "libGLESv2.so.2",
                                      "libGLX.so.0", "libGLdispatch.so.0", "libgbm.so.1")]
    files.append(Path("/usr/share/glvnd/egl_vendor.d/50_mesa.json"))
    if wsl:
        device = Path("/dev/dxg")
        files.append(lib / "dri/d3d12_dri.so")
        libraries = Path("/usr/lib/wsl/lib")
        files.extend(libraries / n for n in ("libd3d12.so", "libd3d12core.so", "libdxcore.so"))
        if (libraries / "libnvidia-gpucomp.so").is_file():
            files.append(libraries / "libnvidia-gpucomp.so")
        for path in Path("/usr/lib/wsl/drivers").glob("*.inf_amd64_*/*.so"):
            if re.fullmatch(r"(libnvwgf2umx|libigd12umd64|libamddx12um64|libigdgmm64|libigc)\.so", path.name):
                files.append(path)
    else:
        device = Path("/dev/dri/renderD128")
        require(device.is_char_device(), "Нет доступного устройства DRM для GPU")
        files.extend((lib / "dri").glob("*_dri.so"))
    require(all(p.is_file() for p in files), "Нет компонентов ускорения Mesa. Проверьте драйверы или отключите GPU")
    deps = subprocess.check_output(["/usr/bin/ldd", *[str(p) for p in files if p.is_relative_to(lib)]], text=True)
    for name in re.findall(rf"=> /(?:usr/)?lib/{re.escape(gnu_dir)}/([\w.+-]+) ", deps):
        if not name.startswith(("libc.", "libpthread.", "libm.", "libdl.", "librt.", "ld-linux")):
            files.append(lib / name)
    return device, sorted(set(files))


def gpu_environment():
    if Path("/dev/dxg").is_char_device():
        return ["GALLIUM_DRIVER=d3d12", "MESA_LOADER_DRIVER_OVERRIDE=d3d12", "LD_LIBRARY_PATH=/usr/lib/wsl/lib"]
    return []


@contextmanager
def runtime_layer(enter, image, temporary, online, gpu, live=False):
    if not online and not gpu and not live:
        yield image, {}
        return
    require(not any(c in str(temporary) for c in ",:\\\n"), "Неподдерживаемый путь к каталогу профиля")
    layer = temporary / "files"
    root = temporary / "view"
    layer.mkdir()
    root.mkdir()
    mounts = {}
    if online:
        (layer / "etc").mkdir()
        (layer / "etc/resolv.conf").write_text(f"nameserver {DNS}\noptions timeout:2 attempts:2\n")
    if gpu:
        device, files = gpu_files()
        mounts[str(device)] = (device, "bind:rw:nosuid:noexec")
        for destination in files:
            source = destination.resolve(strict=True)
            require(source.is_relative_to("/usr/lib") or source.is_relative_to("/usr/share/glvnd"),
                    "Недопустимый путь к драйверу")
            require(source.is_file() and source.stat().st_uid == 0 and not source.stat().st_mode & 0o022,
                    f"Ненадёжный файл драйвера {source.name}")
            target = layer / destination.relative_to("/")
            target.parent.mkdir(parents=True, exist_ok=True)
            target.touch()
            mounts[str(destination)] = (source, "bind:ro:nosuid:nodev")
    for parent, _, names in os.walk(layer):
        Path(parent).chmod(0o755)
        for name in names:
            (Path(parent) / name).chmod(0o644)
    layers = f"{layer}:{image}"
    if live:
        extra = Path("/usr/lib/hutr/media-layer")
        require((extra / "usr/bin/pipewire").is_file() and extra.stat().st_uid == 0
                and not extra.stat().st_mode & 0o022, "Установите медиамодуль Hutr-Runtime")
        layers += ":" + str(extra)
    subprocess.run([*enter, "/usr/bin/mount", "-t", "overlay", "overlay", "-o",
                    f"lowerdir={layers},ro,nodev", str(root)], check=True)
    try:
        yield root, mounts
    finally:
        subprocess.run([*enter, "/usr/bin/umount", str(root)], check=True)
