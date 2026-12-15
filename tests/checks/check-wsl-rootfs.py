import argparse
import configparser
import posixpath
import shlex
import sys
import tarfile
import tomllib


TOOLS = ("containerd", "containerd-shim-runc-v2", "runc", "rootlesskit", "slirp4netns", "newuidmap",
         "newgidmap", "unshare", "nsenter", "ctr", "chown", "python3", "systemctl", "dbus-daemon", "install", "rm",
         "env", "sh", "id", "awk", "true", "findmnt")
BIN_DIRS = ("usr/sbin", "usr/bin", "sbin", "bin")


class Rootfs:
    def __init__(self, archive):
        self.archive = archive
        self.members = {}
        for member in archive:
            if member.name.startswith("/") or ".." in member.name.split("/"):
                raise ValueError(f"Недопустимый путь записи tar: {member.name}")
            self.members[posixpath.normpath(member.name)] = member

    def resolve(self, path):
        pending = path.split("/")
        current = []
        hops = 0
        while pending:
            part = pending.pop(0)
            if part in ("", "."):
                continue
            if part == "..":
                if not current:
                    raise ValueError(f"Ссылка выходит за пределы образа: {path}")
                current.pop()
                continue
            member = self.members.get("/".join([*current, part]))
            if member and (member.issym() or member.islnk()):
                hops += 1
                if hops > 40:
                    raise ValueError(f"Слишком много переходов по ссылкам: {path}")
                if member.islnk() or member.linkname.startswith("/"):
                    current.clear()
                pending = member.linkname.split("/") + pending
            else:
                if pending and member and not member.isdir():
                    raise ValueError(f"Компонент пути не является каталогом: {path}")
                current.append(part)
        return self.members.get("/".join(current))

    def read(self, member, size):
        with self.archive.extractfile(member) as stream:
            return stream.read(size)

    def text(self, path):
        member = self.resolve(path)
        if not member or not member.isfile() or member.size > 1024 * 1024:
            raise ValueError(f"Ожидается небольшой обычный файл {path}")
        return self.read(member, member.size).decode("utf-8")

    def executable(self, name):
        for directory in BIN_DIRS:
            member = self.resolve(f"{directory}/{name}")
            if member and member.isfile() and member.mode & 0o111:
                return member
        raise ValueError(f"В системном PATH отсутствует исполняемый файл {name}")


def check_runtime_service(root):
    unit_file = "usr/lib/systemd/system/hutr-containerd.service"
    config_file = "etc/hutr/containerd.toml"
    for path in [unit_file, config_file, "usr/lib/hutr/start-delegated-runtime.sh"]:
        member = root.resolve(path)
        if not member or member.uid or member.mode & 0o022:
            raise ValueError(f"Файл службы должен принадлежать root и разрешать запись только владельцу: {path}")
    unit = configparser.ConfigParser(interpolation=None, strict=False)
    unit.read_string(root.text(unit_file))
    if "Service" not in unit:
        raise ValueError("Отсутствует секция [Service] в hutr-containerd.service")
    service = unit["Service"]
    if service.get("DelegateSubgroup"):
        raise ValueError("Для делегирования контроллеров служба должна стартовать в корне своего cgroup namespace")
    for key, value in {"User": "hutr", "Group": "hutr", "Delegate": "yes",
                       "ProtectControlGroups": "private", "UMask": "0077", "KillMode": "control-group"}.items():
        if service.get(key) != value:
            raise ValueError(f"В hutr-containerd.service требуется {key}={value}")
    if "Install" in unit or any(path.endswith("/hutr-containerd.service") and
                                path.split("/")[-2].endswith((".wants", ".requires")) for path in root.members):
        raise ValueError("Служба Hutr должна запускаться по запросу")
    if shlex.split(service.get("ExecStart", "")) != [
        "/bin/sh", "/usr/lib/hutr/start-delegated-runtime.sh",
        "/usr/bin/rootlesskit", "--copy-up=/run", "/usr/bin/unshare", "--net", "--",
        "/usr/bin/containerd", "--config", "/" + config_file,
    ]:
        raise ValueError("Требуется приватный runtime в отдельном сетевом пространстве имён")
    data = "/home/hutr/.local/share/hutr"
    run = "/home/hutr/.local/run/hutr"
    if f"XDG_RUNTIME_DIR={run}/xdg" not in shlex.split(service.get("Environment", "")):
        raise ValueError("Отсутствует собственный XDG_RUNTIME_DIR")
    pre = shlex.split(service.get("ExecStartPre", ""))
    if pre[:4] != ["/usr/bin/install", "-d", "-m", "0700"] or not {
        run, run + "/xdg", run + "/state", data + "/root", data + "/opt"
    }.issubset(pre[4:]):
        raise ValueError("Runtime требует приватные каталоги с режимом 0700")
    cfg = tomllib.loads(root.text(config_file))
    if (cfg.get("version") != 2 or cfg.get("root") != data + "/root" or cfg.get("state") != run + "/state"
            or cfg.get("grpc", {}).get("address") != run + "/containerd.sock"
            or "io.containerd.grpc.v1.cri" not in cfg.get("disabled_plugins", [])
            or cfg.get("plugins", {}).get("io.containerd.internal.v1.opt", {}).get("path") != data + "/opt"):
        raise ValueError("Некорректная конфигурация приватного containerd")
    init = root.resolve("sbin/init")
    if not init or not init.isfile() or not init.mode & 0o111 or init != root.resolve("usr/lib/systemd/systemd"):
        raise ValueError("Дистрибутив должен загружаться через systemd")


def check(archive, expected_arch):
    root = Rootfs(archive)
    helpers = root.members.get("usr/lib/hutr")
    if not helpers or not helpers.isdir() or helpers.uid or helpers.mode & 0o022:
        raise ValueError("Для инструментов Hutr требуется каталог /usr/lib/hutr, доступный для записи только root")
    for name in ("isolated-session.py", "hutr_containerd.py", "chromium-seccomp.py", "import-isolated-image.py"):
        path = "usr/lib/hutr/" + name
        member = root.members.get(path)
        if not member or not member.isfile() or not member.size or member.uid or member.mode & 0o022 or not member.mode & 0o004:
            raise ValueError(f"В runtime требуется читаемый скрипт root: {path}")
        compile(root.text(path), path, "exec")
    packages = root.text("var/lib/dpkg/status").split("\n\n")
    installed = {box[0].removeprefix("Package: ") for paragraph in packages if (box := paragraph.splitlines())
                 and "Status: install ok installed" in box}
    if not {"python3-minimal", "python3", "libpython3-stdlib"}.issubset(installed):
        raise ValueError("Для помощников Hutr нужен Python 3 с полной стандартной библиотекой Debian")
    if not {"libpam-systemd", "dbus-user-session"}.issubset(installed):
        raise ValueError("Для входа WSL нужны модули сеансов PAM/systemd и пользовательский D-Bus")
    wsl = configparser.ConfigParser(interpolation=None)
    wsl.read_string(root.text("etc/wsl.conf"))
    for section, key, value in (("automount", "enabled", "false"), ("automount", "mountFsTab", "false"),
                                ("interop", "enabled", "false"), ("interop", "appendWindowsPath", "false"),
                                ("boot", "systemd", "true"), ("user", "default", "hutr")):
        if wsl.get(section, key, fallback=None) != value:
            raise ValueError(f"Ожидается [{section}] {key}={value} в /etc/wsl.conf")
    mask = root.members.get("etc/systemd/system/containerd.service")
    if not mask or not mask.issym() or posixpath.normpath(
            posixpath.join("/etc/systemd/system", mask.linkname)) != "/dev/null":
        raise ValueError("Ожидается маска системной службы containerd.service на /dev/null")
    check_runtime_service(root)

    users = [line.split(":") for line in root.text("etc/passwd").splitlines() if line.startswith("hutr:")]
    if len(users) != 1 or len(users[0]) != 7:
        raise ValueError("Ожидается одна запись hutr в /etc/passwd")
    uid, gid = map(int, users[0][2:4])
    if min(uid, gid) <= 0 or users[0][5] != "/home/hutr":
        raise ValueError("Для hutr нужны непривилегированные UID/GID и домашний каталог /home/hutr")
    home = root.resolve("home/hutr")
    if not home or not home.isdir() or home.uid != uid or home.mode & 0o777 != 0o700:
        raise ValueError("Требуется приватный /home/hutr с режимом 0700")
    for file, own in (("etc/subuid", uid), ("etc/subgid", gid)):
        ranges = [line.split(":") for line in root.text(file).splitlines()
                  if line.strip() and not line.lstrip().startswith("#")]
        blocks = [(int(start), int(count)) for user, start, count in ranges
                  if user in ("hutr", str(uid))]
        if not any(start > 0 and count >= 65536 and start + count <= 2**32 - 1
                   and not start <= own < start + count for start, count in blocks):
            raise ValueError(f"В /{file} нужен подчинённый диапазон из 65536 ID для hutr")

    release = dict(line.split("=", 1) for line in root.text("etc/os-release").splitlines()
                   if "=" in line and not line.startswith("#"))
    if release.get("ID", "").strip('"') != "debian":
        raise ValueError("Образ должен содержать Debian")
    version = release.get("VERSION_ID", "").strip('"')
    if not version:
        raise ValueError("Отсутствует VERSION_ID в os-release")
    binaries = {name: root.executable(name) for name in TOOLS}
    for name in ("containerd", "runc"):
        header = root.read(binaries[name], 20)
        if len(header) != 20 or header[:6] != b"\x7fELF\x02\x01":
            raise ValueError(f"Для {name} ожидается 64-битный little-endian ELF")
        machine = int.from_bytes(header[18:20], "little")
        arch = {62: "amd64", 183: "arm64"}.get(machine)
        if not arch or (expected_arch and expected_arch != arch):
            raise ValueError(f"Неожиданная архитектура {name}: ELF e_machine={machine}, ожидается {expected_arch or 'amd64/arm64'}")
        expected_arch = arch
    return version, expected_arch


def main():
    parser = argparse.ArgumentParser(description="Проверяет состав доверенного архива Hutr-Runtime без распаковки.")
    parser.add_argument("archive")
    parser.add_argument("--arch", choices=("amd64", "arm64"))
    args = parser.parse_args()
    try:
        with tarfile.open(args.archive, "r:*") as archive:
            version, arch = check(archive, args.arch)
    except (OSError, EOFError, ValueError, SyntaxError, tarfile.TarError, configparser.Error) as error:
        print(f"Ошибка образа: {error}", file=sys.stderr)
        return 1
    print(f"Hutr-Runtime: Debian {version}, {arch}. Состав и настройки образа проверены.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
