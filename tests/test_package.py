import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import unittest


class PackageTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.script = self.root / "scripts/package.py"
        self.script.parent.mkdir()
        shutil.copyfile(Path(__file__).resolve().parents[1] / "scripts/package.py", self.script)
        for name, content in {
            "Cargo.toml": '[package]\nname = "artclean"\nversion = "1.2.3"\n',
            "Cargo.lock": 'version = 4\n[[package]]\nname = "artclean"\nversion = "1.2.3"\n',
            "README.md": "Build with make build.\n",
            "LICENSE": "MIT\n",
            "src/main.rs": "fn main() {}\n",
            "rules/builtin.toml": "rules = []\n",
            "examples/rules.toml": "rules = []\n",
        }.items():
            self.write(name, content)
        self.git("init", "-q")
        self.git("add", ".")
        self.write("dist/CHANGELOG.md", "# Changelog\n")

    def write(self, name, content):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        # Byte-sensitive fixtures must choose EOLs explicitly: the Windows default
        # translates LF to CRLF.
        path.write_text(content, encoding="utf-8", newline="\n")
        return path

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root)

    def package(self, *args):
        return subprocess.run(
            [sys.executable, str(self.script), *args], cwd=self.root,
            capture_output=True, text=True,
        )

    def assert_checksum(self, artifact):
        digest = hashlib.sha256(artifact.read_bytes()).hexdigest()
        self.assertEqual(
            artifact.with_name(artifact.name + ".sha256").read_bytes(),
            f"{digest}  {artifact.name}\n".encode("ascii"),
        )

    def test_platform_binaries_keep_download_names_without_binary_archives(self):
        for target, name in [
            ("x86_64-unknown-linux-musl", "artclean-Linux-x86_64"),
            ("aarch64-unknown-linux-musl", "artclean-Linux-aarch64"),
            ("x86_64-apple-darwin", "artclean-Darwin-x86_64"),
            ("aarch64-apple-darwin", "artclean-Darwin-arm64"),
            ("x86_64-pc-windows-msvc", "artclean-Windows-x86_64.exe"),
            ("x86_64-unknown-linux-gnu", "artclean-x86_64-unknown-linux-gnu"),
        ]:
            with self.subTest(target=target):
                binary = "artclean.exe" if "windows" in target else "artclean"
                source = self.write(f"target/{target}/release/{binary}", target)
                source.chmod(0o755)
                result = self.package("--target", target, "--tag", "v1.2.3")
                self.assertEqual(result.returncode, 0, result.stderr)
                artifact = self.root / "dist" / name
                self.assertEqual(artifact.read_bytes(), source.read_bytes())
                if os.name != "nt":
                    self.assertEqual(artifact.stat().st_mode & 0o777, 0o755)
                self.assert_checksum(artifact)
        self.assertFalse(list((self.root / "dist").glob("*.tar.gz")))
        self.assertFalse(list((self.root / "dist").glob("*.zip")))

    def test_source_includes_updated_manifests_rules_and_changelog_only(self):
        for name in ["Cargo.toml", "Cargo.lock"]:
            path = self.root / name
            self.write(name, path.read_text(encoding="utf-8").replace("1.2.3", "1.2.4"))
        self.write("target/release/artclean", "binary")
        self.write("dist/old-release.tar.gz", "old package")
        self.write("untracked.txt", "local file")
        result = self.package("--source", "--tag", "v1.2.4")
        self.assertEqual(result.returncode, 0, result.stderr)
        artifact = self.root / "dist/artclean-1.2.4.tar.gz"
        with tarfile.open(artifact) as archive:
            prefix = "artclean-1.2.4/"
            tracked = self.git("ls-files", "-z").decode().split("\0")
            self.assertEqual(
                set(archive.getnames()),
                {prefix + name for name in tracked if name} | {prefix + "CHANGELOG.md"},
            )
            manifest = tomllib.loads(archive.extractfile(prefix + "Cargo.toml").read().decode())
            lock = tomllib.loads(archive.extractfile(prefix + "Cargo.lock").read().decode())
            self.assertEqual(manifest["package"]["version"], "1.2.4")
            self.assertEqual(lock["package"][0]["version"], "1.2.4")
            self.assertEqual(
                archive.extractfile(prefix + "CHANGELOG.md").read(),
                (self.root / "dist/CHANGELOG.md").read_bytes(),
            )
            self.assertEqual(archive.getmember(prefix + "src/main.rs").mode, 0o644)
        self.assert_checksum(artifact)

    def test_mismatched_tag_is_rejected_before_packaging(self):
        for args in [("--source",), ("--target", "x86_64-unknown-linux-musl")]:
            with self.subTest(args=args):
                result = self.package(*args, "--tag", "v9.0.0")
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("does not match", result.stderr)
        self.assertEqual([p.name for p in (self.root / "dist").iterdir()], ["CHANGELOG.md"])

    def test_missing_binary_is_rejected(self):
        result = self.package("--target", "x86_64-unknown-linux-musl")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("build the release binary first", result.stderr)

    def test_tagged_source_requires_changelog(self):
        (self.root / "dist/CHANGELOG.md").unlink()
        result = self.package("--source", "--tag", "v1.2.3")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("generate the release changelog first", result.stderr)
        self.assertFalse(list((self.root / "dist").iterdir()))

    def test_missing_tracked_file_is_rejected(self):
        (self.root / "src/main.rs").unlink()
        result = self.package("--source")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing source file", result.stderr)

    def test_source_and_target_are_mutually_exclusive(self):
        result = self.package("--source", "--target", "x86_64-unknown-linux-musl")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not allowed with argument", result.stderr)

    def test_invalid_target_cannot_escape_build_directory(self):
        result = self.package("--target", "../release")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("invalid target triple", result.stderr)


if __name__ == "__main__":
    unittest.main()
