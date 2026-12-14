# artclean

> Disclaimer: developed with AI assistance using GPT-6.1-Sol.

**Artifacts Cleaner (artclean)** is a development tool to clean build artifacts for many projects at once.
Point it at a folder containing your projects and it will list folders with reclaimable space.

Currently supported artifacts are Python virtual environments, Rust target folders, and Go build outputs.

> Note: of course this project could have been a single bash/awk/perl one liner.

## Installation

Linux and macOS, latest stable release:

```sh
curl -fL \
  "https://github.com/sumkincpp/artcleaner/releases/latest/download/artclean-$(uname -s)-$(uname -m)" \
  -o artclean

sudo mkdir -p /usr/local/bin
sudo install -m 755 artclean /usr/local/bin/artclean
```

Windows: download artclean-Windows-x86_64.exe from [Releases](https://github.com/sumkincpp/artcleaner/releases),
rename it to artclean.exe, and put it on PATH. 

## Usage

By default reclaimable space is only inspected (**dry-run** mode):

```sh
$ artclean ~/projects
Dry run: /home/user/projects

        SIZE  FOLDER          RULE
    8.00 GiB  backend/target  rust
  144.53 MiB  app/.venv2      python

2 cleanup targets · 8.14 GiB estimated
No changes made. Run with --delete to clean.
Elapsed: 661 ms
```

Add `--delete` flag for interactive cleanup.

Other options are:

```console
$ artclean --help
artclean — find and clean development artifacts

Usage: artclean <folder> [OPTIONS]

Options:
  --delete             Clean after interactive confirmation (default: dry run)
  -y, --yes            Skip confirmation; requires --delete
  --dry-run            Explicitly select dry run; conflicts with --delete
  --rules RULES        Comma-separated rule names
  --verbose            Show match explanations and exact byte counts
  --exclude PATH       Protect a name or root-relative path; repeatable
  --config FILE        Load additional declarative TOML rules
  -h, --help           Show this help
  -V, --version        Show version

Symbolic links are skipped. The supplied folder itself is never deleted.
```

- Use `--rules python,rust` to select rules and `--exclude vendor` to protect folders.
- Excluded paths are relative to the scanned folder; single names match anywhere.
- `--delete` asks for confirmation (`[y/N]`)
- use `--delete --yes` for scripts or noninteractive terminals.


## Rules

Built-in rules are bundled from [rules/builtin.toml](rules/builtin.toml).

| Rule   | Matches                                                                                                                          |
| ------ | -------------------------------------------------------------------------------------------------------------------------------- |
| python | Virual environments: any folder with pyvenv.cfg and bin/ or Scripts/.                                                            |
| rust   | target/ beside Cargo.toml, containing .rustc_info.json or CACHEDIR.TAG; uses Cargo when available, otherwise removes the folder. |
| go     | Folders with go.mod; runs go clean ./... when Go is available.                                                                   |

To load additional rules use `--config rules.toml`, see [examples/rules.toml](examples/rules.toml).

- Rules match artifact folders and optionally declare a cleanup command; see the [rule reference](rules/README.md).
- Go project cleanup has an unknown size and is skipped when Go is unavailable.

## Container images

Published releases provide images for Linux amd64 and arm64 at [ghcr.io/sumkincpp/artcleaner](https://ghcr.io/sumkincpp/artcleaner).

```sh
docker run --rm --user "$(id -u):$(id -g)" \
  -v "$PWD:/work" ghcr.io/sumkincpp/artcleaner:latest /work
```

Build locally with `make docker-build` and use `artclean:local` as the image name.

## Development

Requires Rust 1.85 or newer and make. Packaging and release tests also require Python 3.11+.

| Target               | Use                                                       |
| -------------------- | --------------------------------------------------------- |
| make help            | List available commands.                                  |
| make build           | Build the release binary.                                 |
| make dist            | Copy the host binary and checksum to dist/.                |
| make dist-source     | Archive tracked sources and checksum in dist/.             |
| make changelog       | Generate a changelog in dist/ using git-cliff.              |
| make ci              | Run all CI checks, including Rust 1.85.0 compatibility.     |
| make test            | Verify behavior after changes.                            |
| make test-versioning | Test release versioning and packaging.                     |
| make test-msrv       | Test with Rust 1.85.0 (override with MSRV=version).          |
| make check           | Check formatting and lints before committing.              |
| make fmt             | Apply code formatting.                                    |
| make docker-build    | Build the local container image.                          |
| make clean           | Remove this project's build outputs.                      |

Linux, macOS, and Windows CI all run `make ci`. Windows uses GNU Make and Git Bash,
with `PYTHON=python` to select the installed Python interpreter.
Install the minimum toolchain with `rustup toolchain install 1.85.0 --profile minimal`
before running `make ci` locally.

## LICENSE

[MIT license](LICENSE).
