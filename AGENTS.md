# Working on artclean

- Keep changes small and use the standard library unless a dependency clearly
  reduces complexity. Preserve support for the Rust version in `Cargo.toml`.
- Preserve dry run by default, explicit deletion and confirmation, exclusion
  protection, symlink checks, and refusal to clean after incomplete discovery.
- Keep discovered plans read-only to callers. Recheck paths and exclusions before
  cleanup; command failures must never trigger fallback deletion.
- Test observable behavior and failure cases. Keep user documentation useful,
  including the README's `--help` output and Make target table.
- Before finishing, run `make test check`,
  `python3 -m unittest discover -s tests -p 'test_release_version.py'`, and
  `cargo +1.85.0 test --locked` when changing Rust code or dependencies.
