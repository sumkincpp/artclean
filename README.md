# artclean

> Disclaimer: developed with AI assistance using GPT-6.1-Sol (high).

**Artifacts Cleaner (artclean)** is a development tool to clean build artifacts for many projects at once.
Point it at a folder containing your projects and it will list folders with reclaimable space.

Currently supported artifacts are Python virtual environments, Rust target folders, and Go build outputs.

**Dry run by default; add --delete to clean.**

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

Windows: download artclean-Windows-x86_64.exe from
[Releases](https://github.com/sumkincpp/artcleaner/releases), rename it to
artclean.exe, and put it on PATH. Archives and pre-releases are also available there.
No Rust installation is needed.

## Usage

```sh
artclean ~/projects
```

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
- An exclusion inside an artifact protects the whole artifact.

Example output:

```text
Dry run: /home/user/projects

        SIZE  FOLDER          RULE
    8.00 GiB  backend/target  rust
  144.53 MiB  app/.venv2      python

2 cleanup targets · 8.14 GiB estimated
No changes made. Run with --delete to clean.
Elapsed: 661 ms
```

Largest folders appear first; unknown sizes appear last. `--delete` asks for
confirmation (`[y/N]`); use `--delete --yes` for scripts or noninteractive terminals.

## Rules

Built-in rules are bundled from [rules/builtin.toml](rules/builtin.toml).

| Rule   | Matches                                                                                                                          |
| ------ | -------------------------------------------------------------------------------------------------------------------------------- |
| python | Any folder with pyvenv.cfg and bin/ or Scripts/.                                                                                 |
| rust   | target/ beside Cargo.toml, containing .rustc_info.json or CACHEDIR.TAG; uses Cargo when available, otherwise removes the folder. |
| go     | Folders with go.mod; runs go clean ./... when Go is available.                                                                   |

Load additional rules with `--config rules.toml`; see [examples/rules.toml](examples/rules.toml).

Rules match artifact folders and optionally declare a cleanup command; see the
[rule reference](rules/README.md). Dry runs launch no commands.
Go project cleanup has an unknown size and is skipped when Go is unavailable.
An excluded path inside a Go project protects the whole project. Custom Cargo
output locations need explicit rules. Global Go caches and module downloads are left alone.

Symlinks and version-control metadata are skipped. The supplied folder is never
deleted. Pause builds while cleaning. Reported sizes may differ from reclaimed space.

## Docker

```sh
make docker-build
docker run --rm --user "$(id -u):$(id -g)" \
  -v "$PWD:/work" artclean:local /work
```

Non-root scratch image. Add `--delete --yes` to clean. Without installed cleanup tools,
matched artifact folders are removed directly and project commands are skipped.

## Development

Requires Rust 1.85 or newer and make.

| Target            | Use                                                        |
| ----------------- | ---------------------------------------------------------- |
| make help         | List available commands.                                   |
| make build        | Build the release binary.                                  |
| make dist         | Create a local binary archive and checksum (Python 3.11+). |
| make changelog    | Generate a changelog in dist/ using git-cliff.             |
| make test         | Verify behavior after changes.                             |
| make check        | Check formatting and lints before committing.              |
| make fmt          | Apply code formatting.                                     |
| make docker-build | Build the local container image.                           |
| make clean        | Remove this project's build outputs.                       |

Pull request checks run Rust tests, formatting, Clippy, release-version tests,
and Rust 1.85 compatibility. To require maintainer approval for external PRs,
set **Settings → Actions → General → Approval for running fork pull request
workflows from contributors → Require approval for all external contributors**.
This is a repository setting, not a workflow permission. Manual runs require
repository write access.

## LICENSE

[MIT license](LICENSE).
