import argparse
import hashlib
import json
import stat
import sys
from pathlib import Path


BASELINE_AMD64 = "7f0820f126acbfc2cb5026d40f16f6153cddf427a5a308aefccd01fc1e1cc47d"
ARM64_PIN_PATH = Path("/etc/hutr/seccomp-baseline-arm64.sha256")
NEW_USER = 0x10000000
NEW_PID = 0x20000000
NEW_NET = 0x40000000
SIGCHLD = 17


def chromium_profile(baseline, arch):
    serialized = json.dumps(baseline, sort_keys=True, separators=(",", ":")).encode()
    digest = hashlib.sha256(serialized).hexdigest()
    if arch == "amd64":
        if digest != BASELINE_AMD64:
            raise ValueError("Unreviewed architecture or containerd baseline seccomp profile")
        target_arch = "SCMP_ARCH_X86_64"
    elif arch == "arm64":
        if ARM64_PIN_PATH.is_file():
            info = ARM64_PIN_PATH.lstat()
            if not (stat.S_ISREG(info.st_mode) and info.st_uid == 0 and not (info.st_mode & 0o022)):
                raise ValueError("Invalid arm64 seccomp baseline pin file")
            pinned = ARM64_PIN_PATH.read_text(encoding="ascii").strip()
            if digest != pinned:
                raise ValueError("Containerd baseline seccomp profile does not match arm64 pin")
        if baseline.get("defaultAction") not in ("SCMP_ACT_ERRNO", "SCMP_ACT_KILL", "SCMP_ACT_KILL_PROCESS"):
            raise ValueError("Baseline arm64 seccomp profile must have a restrictive defaultAction")
        if "SCMP_ARCH_AARCH64" not in baseline.get("architectures", []):
            raise ValueError("Baseline arm64 seccomp profile must include SCMP_ARCH_AARCH64")
        if not isinstance(baseline.get("syscalls"), list) or not baseline["syscalls"]:
            raise ValueError("Baseline arm64 seccomp profile must define syscalls")
        target_arch = "SCMP_ARCH_AARCH64"
    else:
        raise ValueError("Unreviewed architecture or containerd baseline seccomp profile")
    rules = list(baseline["syscalls"])
    calls = [
        ("clone", NEW_USER | SIGCHLD),
        ("clone", NEW_PID | SIGCHLD),
        ("clone", NEW_USER | NEW_PID | NEW_NET | SIGCHLD),
        ("unshare", NEW_USER),
    ]
    for syscall, flags in calls:
        rules.append({"names": [syscall], "action": "SCMP_ACT_ALLOW",
                      "args": [{"index": 0, "value": flags, "op": "SCMP_CMP_EQ"}]})
    return {**baseline, "architectures": [target_arch], "syscalls": rules}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Adapt the reviewed Debian containerd profile for sandboxed Chromium")
    parser.add_argument("--arch", required=True, choices=["amd64", "arm64"])
    args = parser.parse_args()
    try:
        json.dump(chromium_profile(json.load(sys.stdin), args.arch), sys.stdout)
    except ValueError as error:
        parser.exit(1, f"{error}\n")
