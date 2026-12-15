import argparse
import fcntl
import json
import os
import select
import signal
import stat
import subprocess
import sys
import tempfile
import uuid
from contextlib import contextmanager
from pathlib import Path

from hutr_containerd import IMAGE, MANIFEST, NAMESPACE, SNAPSHOTTER, chromium_seccomp_options, read_content, require, rootless_peer


GUEST_DATA = "/home/hutr/profile"
MEMORY_BYTES = 2 * 1024**3
CPU_PERIOD_US = 100_000
CPU_QUOTA_US = 2 * CPU_PERIOD_US
MAX_TASKS = 512
MEDIA_LIMIT = 2 * 1024**3
COMMAND = ["/bin/sh", "-c", 'exec "$@" 3<&0 4>&1 </dev/null 1>&2', "hutr",
           "/usr/bin/chromium", "--headless", "--no-first-run", "--no-default-browser-check",
           "--disable-background-networking", "--no-startup-window", "--remote-debugging-pipe",
           "--user-data-dir=" + GUEST_DATA]


def private_directory(path):
    require(path.is_absolute() and path.resolve() == path, "Expected an absolute directory without symbolic links")
    for ancestor in reversed(path.parents):
        if ancestor.exists():
            info = ancestor.stat()
            require(info.st_uid in (0, os.getuid()) and (not info.st_mode & 0o022 or
                    (info.st_uid == 0 and info.st_mode & stat.S_ISVTX)), "Unsafe profile storage ancestor")
    path.mkdir(mode=0o700, parents=True, exist_ok=True)
    info = path.stat()
    require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.getuid() and not info.st_mode & 0o077,
            f"Expected a private owner-only directory: {path}")


def mapped_id(pid, table, inner):
    for line in Path(f"/proc/{pid}/{table}").read_text().splitlines():
        start, outer, length = map(int, line.split())
        if start <= inner < start + length:
            return outer + inner - start
    raise ValueError(f"{table} has no mapping for container ID {inner}")


def profile_data(parent, peer, enter):
    path = parent / "user-data"
    require("," not in str(path), "A comma in the profile storage path is not supported by ctr")
    try:
        path.mkdir(mode=0o700)
    except FileExistsError:
        pass
    info = path.lstat()
    require(stat.S_ISDIR(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o700, "Unexpected profile storage entry")
    if info.st_uid == os.getuid():
        require(not any(path.iterdir()), "Uninitialized profile directory contains unexpected files")
        subprocess.run([*enter, "/usr/bin/chown", "--no-dereference", "1000:1000", str(path)], check=True)
        info = path.lstat()
    require((info.st_uid, info.st_gid) == (mapped_id(peer, "uid_map", 1000), mapped_id(peer, "gid_map", 1000)),
            "The profile storage belongs to a different runtime mapping")
    return path


def verify_image(ctr):
    rows = subprocess.check_output([*ctr, "images", "ls"], text=True).splitlines()
    image = [row.split() for row in rows if row.split() and row.split()[0] == IMAGE]
    require(len(image) == 1 and image[0][2] == MANIFEST, "Install the pinned Hutr Chromium image in hutr-isolated")
    manifest = read_content(ctr, MANIFEST, metadata=True)
    config = manifest["config"]
    metadata = read_content(ctr, config["digest"], size=config["size"], metadata=True)
    require(metadata["architecture"] == "amd64" and metadata["os"] == "linux"
            and metadata["config"]["User"] == "1000:1000"
            and metadata["config"]["Entrypoint"] == ["/usr/bin/chromium"], "Unexpected Chromium image configuration")
    layer, = manifest["layers"]
    require(metadata["rootfs"]["diff_ids"] == [layer["digest"]], "Unexpected Chromium root filesystem")
    return layer["digest"]


def remove_container(ctr, name):
    tasks = subprocess.check_output([*ctr, "tasks", "ls", "-q"], text=True).splitlines()
    if name in tasks:
        subprocess.run([*ctr, "tasks", "rm", "--force", name], check=True, stdout=subprocess.DEVNULL)
    subprocess.run([*ctr, "containers", "rm", name], check=True, stdout=subprocess.DEVNULL)


def installation_id(state):
    path = state / "instance"
    with os.fdopen(os.open(path, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600), "r+") as identity:
        fcntl.flock(identity, fcntl.LOCK_EX)
        value = identity.read(38)
        if not value:
            value = str(uuid.uuid4())
            identity.write(value)
            identity.flush()
            os.fsync(identity.fileno())
        require(value == str(uuid.UUID(value)), "Invalid Hutr installation identity")
        return value


def recover_profile(ctr, name, labels):
    existing = subprocess.check_output([*ctr, "containers", "ls", "-q"], text=True).splitlines()
    if name in existing:
        record = json.loads(subprocess.check_output([*ctr, "containers", "info", name]))
        saved = record.get("Labels", record.get("labels", {}))
        require(all(saved.get(key) == value for key, value in labels.items()),
                "The existing container is not owned by this profile and installation")
        require(str(uuid.UUID(saved["io.hutr.run"])) == saved["io.hutr.run"], "Invalid session ownership label")
        remove_container(ctr, name)


@contextmanager
def session_media(args, parent, stopping):
    root = parent / "session-media"
    tracks = (("camera.y4m", args.camera_bytes), ("microphone.wav", args.microphone_bytes))
    if not root.exists() and all(length is None for _, length in tracks):
        yield {}
        return
    private_directory(root)
    paths = {}
    try:
        for name, _ in tracks:
            (root / name).unlink(missing_ok=True)
        for name, length in tracks:
            if length is None:
                continue
            require(1 <= length <= MEDIA_LIMIT, "Expected between 1 byte and 2 GiB per media track")
            source = root / name
            with source.open("xb+") as stream:
                remaining = length
                while remaining:
                    require(not stopping(), "Media transfer stopped")
                    block = os.read(0, min(1024 * 1024, remaining))
                    require(block, "Incomplete media input")
                    stream.write(block)
                    remaining -= len(block)
                stream.seek(0)
                header = stream.read(12)
                valid = header.startswith(b"YUV4MPEG2 ") if name.endswith(".y4m") else (
                    header.startswith(b"RIFF") and header[8:] == b"WAVE")
                require(valid, f"Unexpected format for {name}")
                os.fchmod(stream.fileno(), 0o444)
            paths["/home/hutr/" + name] = source
        yield paths
    finally:
        for name, _ in tracks:
            (root / name).unlink(missing_ok=True)
        root.rmdir()


def check_task(spec, policy, source, command, name, image_root, media):
    require(spec["root"]["path"] == str(image_root) and spec["root"].get("readonly") is True,
            "The container must use the read-only Chromium image")
    process = spec["process"]
    require(process["args"] == command and process["user"]["uid"] == 1000 and process["user"]["gid"] == 1000
            and process.get("noNewPrivileges") is True and not any(process["capabilities"].values()),
            "Unexpected Chromium command or task privileges")
    linux = spec["linux"]
    require(linux["cgroupsPath"] == f"/{NAMESPACE}/{name}", "Unexpected profile cgroup path")
    cpu = linux["resources"]["cpu"]
    require(cpu["quota"] == CPU_QUOTA_US and cpu["period"] == CPU_PERIOD_US, "Unexpected profile CPU quota")
    require(linux.get("resources", {}).get("memory", {}).get("limit") == MEMORY_BYTES,
            "The task does not have the 2 GiB memory limit")
    require(linux["seccomp"] == policy, "The task does not use the reviewed Chromium seccomp policy")
    namespaces = {entry["type"] for entry in linux["namespaces"] if not entry.get("path")}
    require({"mount", "network", "pid", "ipc", "uts"}.issubset(namespaces), "Expected private namespaces")
    count = 0
    remaining_media = dict(media)
    for mount in spec["mounts"]:
        options = set(mount.get("options", []))
        if mount["destination"] == GUEST_DATA:
            require(mount["type"] == "bind" and mount["source"] == str(source) and
                    {"bind", "rw", "nosuid", "nodev", "noexec"}.issubset(options)
                    and not options & {"rbind", "shared", "rshared"}, "Unexpected profile mount")
            count += 1
        elif mount["destination"] in remaining_media:
            expected = remaining_media.pop(mount["destination"])
            require(mount["type"] == "bind" and mount["source"] == str(expected)
                    and options == {"bind", "ro", "nosuid", "nodev", "noexec"}, "Unexpected media mount")
        else:
            require(mount["type"] in {"proc", "tmpfs", "sysfs", "cgroup", "cgroup2", "devpts", "mqueue"}
                    and not options & {"bind", "rbind"}, "Unexpected host mount")
    require(count == 1 and not remaining_media, "Missing private profile storage or media mount")


@contextmanager
def limited_cgroup(peer, name):
    hierarchy = Path(f"/proc/{peer}/cgroup").read_text().splitlines()
    require(len(hierarchy) == 1 and hierarchy[0].startswith("0::/"), "Expected a unified cgroup hierarchy")
    supervisor = Path(hierarchy[0][3:])
    require(supervisor.name == "supervisor" and ".." not in supervisor.parts, "Expected the delegated Hutr supervisor")
    group = Path("/sys/fs/cgroup") / supervisor.parent.relative_to("/") / NAMESPACE / name
    group.mkdir(exist_ok=True)
    require(group.stat().st_uid == os.getuid() and "populated 0" in (group / "cgroup.events").read_text().splitlines(),
            "The profile cgroup must be empty and owned by the runtime user")
    try:
        limits = {"cpu.max": f"{CPU_QUOTA_US} {CPU_PERIOD_US}", "memory.max": str(MEMORY_BYTES), "pids.max": str(MAX_TASKS)}
        for key, value in limits.items():
            path = group / key
            path.write_text(value)
            require(path.read_text().strip() == value, f"The runtime could not apply {key}")
        yield
    finally:
        try:
            group.rmdir()
        except FileNotFoundError:
            pass


@contextmanager
def shared_image(ctr, enter, root, layer):
    target = str(root)
    snapshots = [*ctr, "snapshots", "--snapshotter", SNAPSHOTTER]
    images = [*ctr, "images"]
    options = ["--snapshotter", SNAPSHOTTER]

    def mount_options():
        result = subprocess.run([*enter, "/usr/bin/findmnt", "-rn", "-M", target, "-o", "VFS-OPTIONS"],
                                stdout=subprocess.PIPE, text=True)
        require(result.returncode in (0, 1), "Could not inspect the image mount")
        return result.stdout.strip().split(",") if result.returncode == 0 else []

    def check_view():
        view = json.loads(subprocess.check_output([*snapshots, "info", target]))
        require(view["Kind"] == "View" and view["Name"] == target and view["Parent"] == layer,
                "Expected a read-only view of the pinned image layer")

    def release():
        rows = subprocess.check_output([*snapshots, "ls"], text=True).splitlines()
        exists = any(row.strip().rsplit(None, 2)[:1] == [target] for row in rows)
        mounted = mount_options()
        if exists:
            check_view()
            if mounted:
                require("ro" in mounted, "Unexpected writable mount at the profile image root")
                subprocess.run([*images, "unmount", *options, "--rm", target], check=True, stdout=subprocess.DEVNULL)
            else:
                subprocess.run([*snapshots, "rm", target], check=True, stdout=subprocess.DEVNULL)
        else:
            require(not mounted, "Unexpected mount without a Hutr image view")

    release()
    private_directory(root)
    try:
        subprocess.run([*images, "mount", *options, IMAGE, target], check=True, stdout=subprocess.DEVNULL)
        check_view()
        require("ro" in mount_options(), "The image mount must be read-only")
        yield
    finally:
        release()


def stream_task(ctr, name, stopping):
    with subprocess.Popen([*ctr, "tasks", "start", name], stdin=subprocess.PIPE, bufsize=0) as client:
        try:
            pending = b""
            poll = select.poll()
            pipe_fd = client.stdin.fileno()
            os.set_blocking(pipe_fd, False)
            poll.register(0, select.POLLIN)
            while not stopping() and client.poll() is None:
                for fd, events in poll.poll(250):
                    if fd == 0:
                        if events & (select.POLLHUP | select.POLLERR | select.POLLNVAL):
                            return
                        pending = os.read(0, 65536)
                        if not pending:
                            return
                        poll.modify(0, 0)
                        poll.register(pipe_fd, select.POLLOUT)
                    else:
                        try:
                            pending = pending[os.write(fd, pending):]
                        except BlockingIOError:
                            continue
                        if not pending:
                            poll.unregister(pipe_fd)
                            poll.modify(0, select.POLLIN)
            if client.poll() not in (0, None):
                raise ValueError(f"Chromium task exited with code {client.returncode}")
        finally:
            client.stdin.close()
            if client.poll() is None:
                try:
                    client.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    subprocess.run([*ctr, "tasks", "kill", "--signal", "SIGTERM", name], stdout=subprocess.DEVNULL)
                    try:
                        client.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        client.kill()


def session(args, stopping):
    require(os.uname().machine == "x86_64", "The reviewed isolated runtime requires amd64")
    command = list(COMMAND)
    if args.window_size:
        width, height = args.window_size
        require(200 <= width <= 8192 and 200 <= height <= 8192, "Window dimensions must be between 200 and 8192")
        command.append(f"--window-size={width},{height}")
    address = args.socket.resolve(strict=True)
    require(address.is_socket() and address.stat().st_uid == os.getuid() and address != Path("/run/containerd/containerd.sock"),
            "Expected the owner's private containerd socket")
    protected_parent = any(parent.stat().st_uid == os.getuid() and not parent.stat().st_mode & 0o011
                           for parent in address.parents)
    require(protected_parent or not address.stat().st_mode & 0o022, "Other users can reach the runtime socket")
    peer = rootless_peer(address)
    enter = ["/usr/bin/nsenter", "--target", str(peer), "--user", "--mount", "--"]
    ctr = [*enter, str(args.ctr.resolve(strict=True)), "--address", str(address), "--namespace", NAMESPACE,
           "--connect-timeout", "5s", "--timeout", "2m"]
    private_directory(args.state)
    runtime = args.state / "ctr-runtime"
    private_directory(runtime)
    os.environ["XDG_RUNTIME_DIR"] = str(runtime)
    parent = args.state / str(args.profile)
    private_directory(parent)
    with os.fdopen(os.open(parent / "session.lock", os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600), "r+") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as error:
            raise ValueError("This profile is already running") from error
        layer = verify_image(ctr)
        name = "hutr-" + str(args.profile)
        labels = {"io.hutr.instance": installation_id(args.state), "io.hutr.profile": str(args.profile)}
        recover_profile(ctr, name, labels)
        labels["io.hutr.run"] = str(uuid.uuid4())
        label_args = [arg for key, value in labels.items() for arg in ("--label", f"{key}={value}")]
        data = profile_data(parent, peer, enter)
        image_root = parent / "image-root"
        with session_media(args, parent, stopping) as media, shared_image(ctr, enter, image_root, layer), limited_cgroup(peer, name), tempfile.TemporaryDirectory(dir=parent) as temporary:
            options, policy = chromium_seccomp_options(ctr, Path(temporary), "amd64")
            if stopping():
                return
            mount = f"type=bind,src={data},dst={GUEST_DATA},options=bind:rw:nosuid:nodev:noexec"
            media_mounts = []
            if media:
                command.append("--use-fake-device-for-media-stream")
            for dest, source in media.items():
                media_mounts.extend(["--mount", f"type=bind,src={source},dst={dest},options=bind:ro:nosuid:nodev:noexec"])
                kind = "video" if dest.endswith(".y4m") else "audio"
                command.append(f"--use-file-for-fake-{kind}-capture={dest}")
            subprocess.run([*ctr, "containers", "create", "--rootfs", "--read-only", "--seccomp", *options, *label_args,
                            "--memory-limit", str(MEMORY_BYTES), "--cpu-quota", str(CPU_QUOTA_US),
                            "--cpu-period", str(CPU_PERIOD_US), "--user", "1000:1000", "--cwd", "/home/hutr",
                            "--mount", "type=tmpfs,dst=/home/hutr,options=nosuid:nodev:noexec:uid=1000:gid=1000:mode=0700:size=64m",
                            "--mount", mount, *media_mounts,
                            "--mount", "type=tmpfs,dst=/tmp,options=nosuid:nodev:noexec:mode=1777:size=256m",
                            "--env", "HOME=/home/hutr", "--env", "PATH=/usr/local/bin:/usr/bin:/bin",
                            str(image_root), name, *command],
                           check=True, stdout=subprocess.DEVNULL)
            try:
                spec = json.loads(subprocess.check_output([*ctr, "containers", "info", "--spec", name]))
                check_task(spec, policy, data, command, name, image_root, media)
                if not stopping():
                    stream_task(ctr, name, stopping)
            finally:
                remove_container(ctr, name)


def main():
    parser = argparse.ArgumentParser(description="Run a sandboxed Hutr Chromium with CDP on standard I/O")
    parser.add_argument("--profile", type=uuid.UUID, required=True)
    parser.add_argument("--socket", type=Path, default=Path.home() / ".local/run/hutr/containerd.sock")
    parser.add_argument("--ctr", type=Path, default=Path("/usr/bin/ctr"))
    parser.add_argument("--state", type=Path, default=Path.home() / ".local/share/hutr/sessions")
    parser.add_argument("--window-size", type=int, nargs=2, metavar=("WIDTH", "HEIGHT"))
    parser.add_argument("--camera-bytes", type=int)
    parser.add_argument("--microphone-bytes", type=int)
    args = parser.parse_args()
    os.umask(0o077)
    stop = []
    for sig in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(sig, lambda number, frame: stop.append(number))
    try:
        session(args, lambda: bool(stop))
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        print(f"Hutr isolated session: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
