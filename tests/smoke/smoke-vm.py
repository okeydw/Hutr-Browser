import argparse
import os
import shutil
from pathlib import Path
import subprocess
import tempfile


def boot(folder):
    windows = os.name == "nt"
    exe = folder / "qemu-system-x86_64.exe" if windows else Path("/usr/bin/qemu-system-x86_64")
    cmd = [str(exe), "-name", "Hutr VM Test", "-machine", "q35", "-accel", "whpx" if windows else "kvm",
           "-nodefaults", "-no-user-config", "-no-reboot", "-monitor", "none", "-serial", "stdio",
           "-display", "none", "-vga", "std", "-kernel", "vmlinuz", "-initrd", "guest.cpio.gz",
           "-append", "console=ttyS0 quiet loglevel=3 panic=1 rdinit=/init", "-nic", "none", "-m", "4096", "-smp", "2"]
    if windows:
        cmd.extend(["-L", "share"])
    else:
        cmd.extend(["-sandbox", "on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny"])
    with tempfile.TemporaryDirectory() as work:
        log = Path(work) / "boot.log"
        with log.open("wb") as stream:
            env = {k:os.environ[k] for k in ("TEMP","TMP","SystemRoot","SystemDrive","ProgramData","WINDIR","HOME") if k in os.environ}
            proc = subprocess.Popen(cmd, cwd=folder, stdout=stream, stderr=subprocess.STDOUT,
                                    stdin=subprocess.DEVNULL, env=env)
            try:
                for _ in range(90):
                    try:
                        proc.wait(timeout=1)
                        break
                    except subprocess.TimeoutExpired:
                        if b"HUTR_CHROMIUM_READY" in log.read_bytes()[-8192:]:
                            print("Guest X server and Chromium renderer ready")
                            return
                raise RuntimeError(log.read_bytes()[-1400:])
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("vm", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as scratch:
        boot(shutil.copytree(args.vm.resolve(), Path(scratch) / "vm"))
