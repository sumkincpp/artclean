#!/usr/bin/env python3
"""Prepare a release binary or source tarball using only the standard library."""

import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess
import tarfile
import tomllib

ROOT = Path(__file__).resolve().parent.parent
RAW_NAMES = {
    "x86_64-unknown-linux-musl": "artclean-Linux-x86_64",
    "aarch64-unknown-linux-musl": "artclean-Linux-aarch64",
    "x86_64-apple-darwin": "artclean-Darwin-x86_64",
    "aarch64-apple-darwin": "artclean-Darwin-arm64",
    "x86_64-pc-windows-msvc": "artclean-Windows-x86_64.exe",
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    kind = parser.add_mutually_exclusive_group()
    kind.add_argument("--target", help="Rust target triple; defaults to the host")
    kind.add_argument("--source", action="store_true", help="Package tracked source files")
    parser.add_argument("--tag", default="", help="Require v<Cargo.toml version>")
    args = parser.parse_args()
    with (ROOT / "Cargo.toml").open("rb") as manifest:
        version = tomllib.load(manifest)["package"]["version"]
    if args.tag and args.tag != f"v{version}":
        parser.error(f"tag {args.tag!r} does not match Cargo.toml version v{version}")
    destination = ROOT / "dist"
    if args.source:
        tracked = subprocess.check_output(
            ["git", "ls-files", "-z"], cwd=ROOT, text=True,
        ).split("\0")
        files = [(ROOT / name, name) for name in tracked if name]
        changelog = destination / "CHANGELOG.md"
        if args.tag and not changelog.is_file():
            parser.error("missing dist/CHANGELOG.md; generate the release changelog first")
        if changelog.is_file():
            files.append((changelog, "CHANGELOG.md"))
        for path, _ in files:
            if not path.is_file():
                parser.error(f"missing source file {path}")
        stem = f"artclean-{version}"
        artifact = destination / f"{stem}.tar.gz"
        destination.mkdir(exist_ok=True)
        with tarfile.open(artifact, "w:gz") as package:
            for path, name in files:
                info = package.gettarinfo(path, arcname=f"{stem}/{name}")
                info.uid = info.gid = 0
                info.uname = info.gname = ""
                info.mode = 0o755 if info.mode & 0o111 else 0o644
                # Preserve file bytes, including LF or CRLF; text-mode I/O would
                # translate line endings on Windows and change archived content.
                with path.open("rb") as source:
                    package.addfile(info, source)
    else:
        target = args.target
        if target is None:
            output = subprocess.check_output(["rustc", "-vV"], text=True)
            target = next(
                line.removeprefix("host: ")
                for line in output.splitlines()
                if line.startswith("host: ")
            )
        allowed = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-"
        if not target or any(c not in allowed for c in target):
            parser.error("invalid target triple")
        suffix = ".exe" if "windows" in target.split("-") else ""
        build = ROOT / "target"
        if args.target:
            build /= target
        binary = build / "release" / f"artclean{suffix}"
        if not binary.is_file():
            parser.error(f"missing {binary}; build the release binary first")
        artifact = destination / RAW_NAMES.get(target, f"artclean-{target}{suffix}")
        destination.mkdir(exist_ok=True)
        shutil.copy2(binary, artifact)
    with artifact.open("rb") as source:
        digest = hashlib.file_digest(source, "sha256").hexdigest()
    checksum = artifact.with_name(artifact.name + ".sha256")
    checksum.write_text(f"{digest}  {artifact.name}\n", encoding="ascii", newline="\n")
    print(artifact)
    print(checksum)


if __name__ == "__main__":
    main()
