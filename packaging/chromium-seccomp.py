import argparse
import hashlib
import json
import sys


BASELINE_AMD64 = "7f0820f126acbfc2cb5026d40f16f6153cddf427a5a308aefccd01fc1e1cc47d"
NEW_USER = 0x10000000
NEW_PID = 0x20000000
NEW_NET = 0x40000000
SIGCHLD_AMD64 = 17


def chromium_profile(baseline, arch):
    serialized = json.dumps(baseline, sort_keys=True, separators=(",", ":")).encode()
    if arch != "amd64" or hashlib.sha256(serialized).hexdigest() != BASELINE_AMD64:
        raise ValueError("Unreviewed architecture or containerd baseline seccomp profile")
    rules = list(baseline["syscalls"])
    calls = [
        ("clone", NEW_USER | SIGCHLD_AMD64),
        ("clone", NEW_PID | SIGCHLD_AMD64),
        ("clone", NEW_USER | NEW_PID | NEW_NET | SIGCHLD_AMD64),
        ("unshare", NEW_USER),
    ]
    for syscall, flags in calls:
        rules.append({"names": [syscall], "action": "SCMP_ACT_ALLOW",
                      "args": [{"index": 0, "value": flags, "op": "SCMP_CMP_EQ"}]})
    return {**baseline, "architectures": ["SCMP_ARCH_X86_64"], "syscalls": rules}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Adapt the reviewed Debian containerd profile for sandboxed Chromium")
    parser.add_argument("--arch", required=True, choices=["amd64"])
    args = parser.parse_args()
    try:
        json.dump(chromium_profile(json.load(sys.stdin), args.arch), sys.stdout)
    except ValueError as error:
        parser.exit(1, f"{error}\n")
