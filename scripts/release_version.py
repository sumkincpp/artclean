#!/usr/bin/env python3
"""Validate a release tag and apply its version to the Cargo manifests."""

import argparse
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parent.parent
SEMVER = re.compile(
    r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)"
    r"(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?"
    r"(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?"
)


def version_key(version):
    match = SEMVER.fullmatch(version)
    if not match:
        raise ValueError(f"invalid SemVer version: {version!r}")
    major, minor, patch, prerelease = match.groups()
    identifiers = prerelease.split(".") if prerelease else []
    if any(part.isdigit() and len(part) > 1 and part.startswith("0") for part in identifiers):
        raise ValueError(f"numeric prerelease identifiers cannot have leading zeros: {version!r}")
    return (
        int(major), int(minor), int(patch), prerelease is None,
        tuple((0, int(part)) if part.isdigit() else (1, part) for part in identifiers),
    )


def apply_version(root, tag):
    if not tag.startswith("v"):
        raise ValueError("release tags must start with v (for example v0.1.0-rc.1)")
    version = tag[1:]
    key = version_key(version)
    manifest_path = root / "Cargo.toml"
    lock_path = root / "Cargo.lock"
    manifest = manifest_path.read_text(encoding="utf-8")
    lock = lock_path.read_text(encoding="utf-8")
    package = tomllib.loads(manifest)["package"]
    baseline = package["version"]
    if key <= version_key(baseline):
        raise ValueError(f"{tag} must be newer than Cargo.toml version {baseline}")

    tags = subprocess.check_output(
        ["git", "tag", "--merged", "HEAD", "--list", "v*"], cwd=root, text=True,
    ).splitlines()
    for previous in tags:
        if previous == tag:
            continue
        try:
            previous_key = version_key(previous[1:])
        except ValueError:
            continue
        if key <= previous_key:
            raise ValueError(f"{tag} must be newer than previous release {previous}")

    old = f'version = "{baseline}"'
    updated_manifest = manifest.replace(old, f'version = "{version}"', 1)
    if tomllib.loads(updated_manifest)["package"]["version"] != version:
        raise ValueError("could not locate the package version in Cargo.toml")
    old_package = f'[[package]]\nname = "{package["name"]}"\n{old}'
    new_package = f'[[package]]\nname = "{package["name"]}"\nversion = "{version}"'
    if lock.count(old_package) != 1:
        raise ValueError("Cargo.lock must contain exactly one matching root package")
    updated_lock = lock.replace(old_package, new_package, 1)
    tomllib.loads(updated_lock)
    manifest_path.write_text(updated_manifest, encoding="utf-8", newline="\n")
    lock_path.write_text(updated_lock, encoding="utf-8", newline="\n")
    return version


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True)
    args = parser.parse_args()
    try:
        version = apply_version(ROOT, args.tag)
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    print(f"Release version: {version}")


if __name__ == "__main__":
    main()
