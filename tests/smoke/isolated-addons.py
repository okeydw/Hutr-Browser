import json
import os
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, sys.argv[1] if len(sys.argv) > 1 else str(Path(__file__).resolve().parents[2] / "packaging"))
from hutr_addons import ROOT, index_mounts, unpack
from hutr_preferences import apply


def decode(root, name, declared=2):
    data = len(name).to_bytes(4, "big") + declared.to_bytes(4, "big") + name + b"{}"
    with patch("hutr_addons.os.read", side_effect=[data[:8], name, data[-2:]]):
        return unpack(root, len(data), lambda: False)


with tempfile.TemporaryDirectory() as directory:
    root = Path(directory)
    for path in (b"../outside", b"test/../outside", b"test/.private", b"/tmp/file", b"test/a\\b", b"theme/a"):
        try:
            decode(root, path)
        except ValueError:
            continue
        raise AssertionError(path)
    try:
        decode(root, b"SearchProvider/manifest.json", 1 << 29)
    except ValueError:
        pass
    else:
        raise AssertionError("Oversized input accepted")
    assert decode(root, b"SearchProvider/manifest.json") == ["SearchProvider"]
    assert index_mounts({ROOT: root}) == []
    rules = root / "Content"
    rules.mkdir()
    (rules / "manifest.json").write_text(json.dumps({"declarative_net_request": {}}))
    flag, mount = index_mounts({ROOT: root})
    assert flag == "--mount" and mount.startswith(f"type=tmpfs,dst={ROOT}/Content/_metadata,")
    assert "nosuid:nodev:noexec" in mount and "mode=0700" in mount
    assert (rules / "_metadata").is_dir() and not (root / "SearchProvider/_metadata").exists()
    original = Path.cwd()
    os.chdir(root)
    try:
        prefs = Path("Preferences")
        initial = {"intl": {"selected_languages": "fr"}, "profile": {"default_content_setting_values": {"geolocation": 1}}}
        prefs.write_text(json.dumps(initial))
        apply({"camera", "location", "dnt"}, "de")
        assert json.loads(prefs.read_text())["profile"]["default_content_setting_values"]["geolocation"] == 2
        apply({"microphone"}, "ru")
        assert json.loads(prefs.read_text())["intl"]["selected_languages"] == "ru"
        apply(set(), "")
        assert json.loads(prefs.read_text()) == initial
        assert not Path("Hutr-Preference-Backup").exists()
        prefs.rename("original")
        prefs.symlink_to("original")
        try:
            apply({"dnt"}, "")
        except OSError:
            pass
        else:
            raise AssertionError("Followed a symlink")
        assert json.loads(Path("original").read_text()) == initial
    finally:
        os.chdir(original)
print("Session file validation, preferences rollback and symlink protection OK")
