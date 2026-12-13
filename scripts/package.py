#!/usr/bin/env python3
"""Package a release binary using only Python's standard library."""

import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess
import tarfile
import tomllib
import zipfile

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
    parser.add_argument("--target", help="Rust target triple; defaults to the host")
    parser.add_argument("--tag", default="", help="Require v<Cargo.toml version>")
    args = parser.parse_args()
    with (ROOT / "Cargo.toml").open("rb") as manifest:
        version = tomllib.load(manifest)["package"]["version"]
    if args.tag and args.tag != f"v{version}":
        parser.error(f"tag {args.tag!r} does not match Cargo.toml version v{version}")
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

    windows = "windows" in target.split("-")
    binary_name = "artclean.exe" if windows else "artclean"
    build = ROOT / "target"
    if args.target:
        build /= target
    files = [build / "release" / binary_name, ROOT / "README.md", ROOT / "LICENSE"]
    changelog = ROOT / "dist" / "CHANGELOG.md"
    if args.tag and not changelog.is_file():
        parser.error("missing dist/CHANGELOG.md; generate the release changelog first")
    if changelog.is_file():
        files.append(changelog)
    for path in files:
        if not path.is_file():
            parser.error(f"missing {path}; build the release binary first")

    stem = f"artclean-{version}-{target}"
    destination = ROOT / "dist"
    destination.mkdir(exist_ok=True)
    archive = destination / (stem + (".zip" if windows else ".tar.gz"))
    if windows:
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as package:
            for path in files:
                package.write(path, f"{stem}/{path.name}")
    else:
        with tarfile.open(archive, "w:gz") as package:
            for path in files:
                info = package.gettarinfo(path, arcname=f"{stem}/{path.name}")
                info.uid = info.gid = 0
                info.uname = info.gname = ""
                info.mode = 0o755 if path.name == binary_name else 0o644
                with path.open("rb") as source:
                    package.addfile(info, source)
    artifacts = [archive]
    if target in RAW_NAMES:
        raw = destination / RAW_NAMES[target]
        shutil.copy2(files[0], raw)
        artifacts.append(raw)
    for artifact in artifacts:
        with artifact.open("rb") as source:
            digest = hashlib.file_digest(source, "sha256").hexdigest()
        checksum = artifact.with_name(artifact.name + ".sha256")
        checksum.write_text(f"{digest}  {artifact.name}\n", encoding="ascii", newline="\n")
        print(artifact)
        print(checksum)


if __name__ == "__main__":
    main()
