# Working on artclean

- Keep changes small and use the standard library unless a dependency clearly
  reduces complexity. Preserve support for the Rust version in `Cargo.toml`.
- Preserve dry run by default, explicit deletion and confirmation, exclusion
  protection, symlink checks, and refusal to clean after incomplete discovery.
- Keep discovered plans read-only to callers. Recheck paths and exclusions before
  cleanup; command failures must never trigger fallback deletion.
- Test observable behavior and failure cases. Keep user documentation useful,
  including the README's `--help` output and Make target table.
- Before finishing, run `make ci` for Rust tests, formatting, Clippy, release
  versioning tests, and minimum Rust compatibility. Install the Rust 1.85.0
  toolchain first; use `MSRV=version` to override the minimum toolchain.
