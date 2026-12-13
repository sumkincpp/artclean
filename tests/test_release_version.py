from pathlib import Path
import subprocess
import tempfile
import tomllib
import unittest

from scripts.release_version import apply_version, version_key


class VersionTests(unittest.TestCase):
    def test_semver_order(self):
        versions = [
            "0.0.0-dev", "0.1.0-alpha", "0.1.0-alpha.1", "0.1.0-alpha.beta",
            "0.1.0-beta", "0.1.0-beta.2", "0.1.0-beta.11", "0.1.0-rc.1",
            "0.1.0-rc.2", "0.1.0-rc.10", "0.1.0", "0.2.0", "0.10.0", "1.0.0",
        ]
        keys = [version_key(version) for version in versions]
        for before, after in zip(keys, keys[1:]):
            self.assertLess(before, after)
        self.assertEqual(version_key("0.1.0+build.1"), version_key("0.1.0+build.2"))
        version_key("0.1.0-1a.0+001")

    def test_invalid_versions(self):
        for version in ["1", "v1.0.0", "01.0.0", "1.01.0", "1.0.01", "1.0.0-01",
                        "1.0.0-rc..1", "1.0.0+", "1.0.0+build..1", "1.0.0\n"]:
            with self.subTest(version=version), self.assertRaises(ValueError):
                version_key(version)


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.manifest = self.root / "Cargo.toml"
        self.lock = self.root / "Cargo.lock"
        self.manifest.write_text(
            '[package]\nname = "artclean"\nversion = "0.0.0-dev"\n'
            '[dependencies]\nexample = "0.0.0-dev"\n', encoding="utf-8",
        )
        self.lock.write_text(
            'version = 4\n\n[[package]]\nname = "artclean"\nversion = "0.0.0-dev"\n'
            '\n[[package]]\nname = "example"\nversion = "0.0.0-dev"\n', encoding="utf-8",
        )
        self.git("init", "-q")
        self.commit()

    def git(self, *args):
        return subprocess.check_output(
            ["git", "-c", "user.name=Release Test", "-c", "user.email=release@example.test",
             "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", *args],
            cwd=self.root, text=True, stderr=subprocess.STDOUT,
        ).strip()

    def commit(self):
        self.git("commit", "--allow-empty", "-qm", "Test")

    def assert_rejected_unchanged(self, tag, message):
        before = (self.manifest.read_bytes(), self.lock.read_bytes())
        with self.assertRaisesRegex(ValueError, message):
            apply_version(self.root, tag)
        self.assertEqual(before, (self.manifest.read_bytes(), self.lock.read_bytes()))

    def test_first_rc_updates_only_root_package(self):
        self.git("tag", "v0")
        self.git("tag", "v0.1.0-rc.1")
        self.assertEqual(apply_version(self.root, "v0.1.0-rc.1"), "0.1.0-rc.1")
        manifest = tomllib.loads(self.manifest.read_text())
        packages = tomllib.loads(self.lock.read_text())["package"]
        self.assertEqual(manifest["package"]["version"], "0.1.0-rc.1")
        self.assertEqual(manifest["dependencies"]["example"], "0.0.0-dev")
        self.assertEqual([p["version"] for p in packages], ["0.1.0-rc.1", "0.0.0-dev"])

    def test_rejects_bad_tag_or_baseline(self):
        self.assert_rejected_unchanged("0.1.0", "must start with v")
        self.assert_rejected_unchanged("v0.1", "invalid SemVer")
        self.assert_rejected_unchanged("v0.0.0-dev", "Cargo.toml version")
        self.assert_rejected_unchanged("v0.0.0-alpha", "Cargo.toml version")

    def test_rejects_regression_against_previous_tag(self):
        self.git("tag", "v0.1.0-rc.2")
        self.commit()
        self.git("tag", "v0.1.0-rc.1")
        self.assert_rejected_unchanged("v0.1.0-rc.1", "previous release v0.1.0-rc.2")
        self.assertEqual(apply_version(self.root, "v0.1.0-rc.10"), "0.1.0-rc.10")

    def test_rejects_rc_after_stable_and_metadata_only_increment(self):
        self.git("tag", "v0.1.0")
        self.commit()
        self.assert_rejected_unchanged("v0.1.0-rc.2", "previous release v0.1.0")
        self.assert_rejected_unchanged("v0.1.0+build.2", "previous release v0.1.0")
        self.assertEqual(apply_version(self.root, "v0.1.1"), "0.1.1")

    def test_rerun_older_tag_ignores_future_descendants(self):
        self.git("tag", "v0.1.0-rc.1")
        self.commit()
        self.git("tag", "v0.1.0")
        self.git("checkout", "-q", "v0.1.0-rc.1")
        self.assertEqual(apply_version(self.root, "v0.1.0-rc.1"), "0.1.0-rc.1")

    def test_bad_lockfile_leaves_manifest_unchanged(self):
        self.lock.write_text('version = 4\n', encoding="utf-8")
        self.assert_rejected_unchanged("v0.1.0-rc.1", "matching root package")


if __name__ == "__main__":
    unittest.main()
