from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
import build_windows as full


class ToolchainTests(unittest.TestCase):
    @patch("build_windows.shutil.which", return_value="rustup")
    @patch("build_windows.subprocess.check_output")
    def test_selects_installed_msvc_only_for_child_processes(self, output, _):
        output.side_effect = [
            "host: x86_64-pc-windows-gnu\n",
            "stable-x86_64-pc-windows-gnu (default)\n1.99.1-x86_64-pc-windows-msvc\n",
            "host: x86_64-pc-windows-msvc\n",
        ]
        env = {}
        full.select_msvc(env)
        self.assertEqual(env["RUSTUP_TOOLCHAIN"], "1.99.1-x86_64-pc-windows-msvc")

    @patch("build_windows.subprocess.check_output", return_value="host: x86_64-pc-windows-gnu\n")
    def test_does_not_override_explicit_toolchain(self, output):
        env = {"RUSTUP_TOOLCHAIN": "stable-x86_64-pc-windows-gnu"}
        with self.assertRaises(ValueError):
            full.select_msvc(env)
        self.assertEqual(output.call_count, 1)


class PublishTests(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.work = Path(root.name)
        self.dist = full.directory(self.work / "dist")
        self.previous = self.work / "previous"

    def prepare(self, version):
        self.scratch = full.directory(self.work / version)
        self.output = full.directory(self.scratch / "output")
        for name in full.FILES:
            (self.output / name).write_bytes((version + name).encode())
        self.old = full.inventory(self.dist)
        self.verified = full.inventory(self.output)
        return self.verified

    def publish(self):
        full.publish(self.dist, self.scratch, self.old, self.verified)

    def test_retains_one_verified_pair_and_preserves_data(self):
        data = full.directory(self.dist / "Data") / "profiles"
        data.write_bytes(b"untouched")
        first = self.prepare("one")
        self.publish()
        self.assertFalse(self.previous.exists())
        second = self.prepare("two")
        self.publish()
        self.assertEqual(full.inventory(self.previous), first)
        third = self.prepare("three")
        self.publish()
        full.check_backup(self.previous)
        self.assertEqual(full.inventory(self.dist), third)
        self.assertEqual(full.inventory(self.previous), second)
        self.assertEqual(data.read_bytes(), b"untouched")

    def test_rolls_back_both_generations_on_locked_installer(self):
        first = self.prepare("one")
        self.publish()
        second = self.prepare("two")
        self.publish()
        self.prepare("three")
        replace = Path.replace

        def locked(source, target):
            if source == self.output / full.SETUP:
                raise PermissionError("locked")
            return replace(source, target)

        with patch.object(Path, "replace", locked), self.assertRaises(PermissionError):
            self.publish()
        self.assertEqual(full.inventory(self.dist), second)
        self.assertEqual(full.inventory(self.previous), first)

    def test_rejects_changes_before_publication(self):
        first = self.prepare("one")
        self.publish()
        self.prepare("two")
        (self.output / full.SETUP).write_bytes(b"unexpected change")
        with self.assertRaises(ValueError):
            self.publish()
        self.assertEqual(full.inventory(self.dist), first)
        self.prepare("three")
        (self.dist / full.SETUP).write_bytes(b"other build")
        with self.assertRaises(ValueError):
            self.publish()
        self.assertEqual((self.dist / full.SETUP).read_bytes(), b"other build")
        self.assertFalse(self.previous.exists())

    def test_never_rotates_unmanaged_backup(self):
        first = self.prepare("one")
        self.publish()
        self.prepare("two")
        self.publish()
        data = self.previous / "unexpected.txt"
        data.write_text("user", encoding="utf-8")
        self.prepare("three")
        with self.assertRaises(ValueError):
            self.publish()
        self.assertEqual(full.inventory(self.dist), self.old)
        self.assertEqual(full.inventory(self.previous), first)
        self.assertEqual(data.read_text(encoding="utf-8"), "user")
        data.unlink()
        (self.previous / full.PORTABLE).write_bytes(b"changed")
        with self.assertRaises(ValueError):
            self.publish()
        self.assertEqual(full.inventory(self.dist), self.old)


if __name__ == "__main__":
    unittest.main()
