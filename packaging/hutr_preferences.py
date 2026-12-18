import json
import os
import stat
import sys


def read(name, limit):
    try:
        fd = os.open(name, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    except FileNotFoundError:
        return {}
    with os.fdopen(fd, "rb") as source:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > limit:
            raise ValueError("Invalid preferences file")
        value = json.loads(source.read(limit + 1))
        if not isinstance(value, dict):
            raise ValueError("Invalid preferences")
        return value


def write(name, value):
    path = ".hutr-" + os.urandom(16).hex()
    with open(path, "xb") as target:
        try:
            target.write(json.dumps(value, separators=(",", ":"), allow_nan=False).encode())
            target.flush()
            os.fsync(target.fileno())
            os.replace(path, name)
        finally:
            if os.path.exists(path):
                os.unlink(path)


def apply(flags, language):
    managed = {
        "profile.name": ("hide-name", "Hutr"),
        "enable_do_not_track": ("dnt", True),
        "profile.cookie_controls_mode": ("third-party", 1),
        "profile.default_content_setting_values.geolocation": ("location", 2),
        "profile.default_content_setting_values.media_stream_camera": ("camera", 2),
        "profile.default_content_setting_values.media_stream_mic": ("microphone", 2),
        "enable_referrers": ("referrer", False),
        "intl.selected_languages": ("language", language),
        "intl.accept_languages": ("language", language),
    }
    if language:
        flags.add("language")
    backup = "Hutr-Preference-Backup"
    saved = read(backup, 65536)
    if not flags and not saved:
        return
    prefs = read("Preferences", 32 * 1024 * 1024)
    keep = {}
    for path, (flag, value) in managed.items():
        if path not in saved and flag not in flags:
            continue
        obj = prefs
        *parents, key = path.split(".")
        for parent in parents:
            obj = obj.setdefault(parent, {})
            if not isinstance(obj, dict):
                raise ValueError("Invalid preference group")
        original = saved.get(path, obj.get(key))
        if original is not None and type(original) not in (int, str, bool):
            raise ValueError("Invalid preference type")
        if flag in flags:
            keep[path] = original
            obj[key] = value
        elif original is None:
            obj.pop(key, None)
        else:
            obj[key] = original
    write(backup, saved | keep)
    write("Preferences", prefs)
    if keep:
        write(backup, keep)
    else:
        os.unlink(backup)


def main():
    os.umask(0o077)
    directory = os.O_DIRECTORY | os.O_NOFOLLOW | os.O_RDONLY
    root = os.open(sys.argv[1], directory)
    if os.fstat(root).st_uid != 1000:
        raise ValueError("Invalid profile owner")
    os.setgid(1000)
    os.setuid(1000)
    os.fchdir(root)
    os.close(root)
    try:
        os.mkdir("Default", 0o700)
    except FileExistsError:
        pass
    profile = os.open("Default", directory)
    os.fchdir(profile)
    os.close(profile)
    apply(set(sys.argv[3:]), sys.argv[2])


if __name__ == "__main__":
    main()
