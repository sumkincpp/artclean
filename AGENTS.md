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

## Commits

- Every new commit and squash merge title must use
  `<type>[(scope)][!]: <short summary>`. The type is required; the scope is optional.
  git-cliff derives the changelog section from the type:

  | Changelog section | Allowed types |
  | --- | --- |
  | Core functionality | `feat` (new behavior), `fix` (bug fix), `perf` (performance) |
  | Documentation | `docs` |
  | Testing | `test` |
  | CI | `ci` |
  | Build and packaging | `build` |
  | Maintenance | `refactor`, `style`, `chore`, `revert` |

- Choose the type by intent. Use `build` for dependencies, compilation, and
  packaging; use `ci` for workflow automation. Use `chore` for other upkeep.
- Use a scope when it adds useful context, for example
  `fix(scan): preserve excluded files`, `test(standalone): isolate binary launch`,
  or `ci(release): upload source archive`.
- Keep each commit focused on one logical change. Review the full worktree,
  stage only the intended changes, and keep relevant tests with their change.
- Mark breaking changes with `!` before the colon or a `BREAKING CHANGE:` footer,
  and explain the incompatible behavior in the commit description or body.
- Use `docs` and `test` for new commits. git-cliff accepts historical `doc` and
  `tests` aliases and retains unrecognized or older commits in Other changes.
- Keep `cliff.toml` aligned with this mapping. Core functionality entries retain
  Feature, Fix, or Performance labels; breaking changes are explicitly marked.
  Each entry credits the Git author by name.
