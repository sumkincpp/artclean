# Writing rules

Built-in and --config rules use the same schema; see [builtin.toml](builtin.toml)
and [examples](../examples/rules.toml). Predicates combine with AND; alternatives
in any_files or any_directories combine with OR.

A rule identifies an artifact folder by its name and marker files:

```toml
[[rules]]
id = "my-build"
directory_names = ["build"]
parent_markers = ["project.toml"]
required_files = ["CACHEDIR.TAG"]
```

The matched folder is removed with --delete. An optional command can clean it
instead:

```toml
[rules.command]
binary = "project-clean"
args = ["--output", "{path}"]
```

Command fields are binary, args, and an optional env table.
The binary is found on PATH once per scan. Commands run from the matched folder's
parent. The only placeholders are {path} (the absolute artifact folder) and
{parent}, each used as a whole argument or environment value. Arguments go directly
to the executable, without a shell or output parsing.

Dry runs launch no commands. If the binary is absent, artclean removes the matched
folder directly. A failed command is reported and never triggers fallback deletion.
Exclusions protect the entire artifact. Commands are trusted and must limit cleanup
to the matched folder; child processes are not sandboxed.

Set project = true on a rule to match a project rather than an artifact folder.
Project rules require a command, run it inside the matched project (including the
supplied folder), and never remove the folder. Missing tools cause these rules to
be skipped. Their output sizes are unknown, and an explicit exclusion inside a
project protects the whole project. Scanning continues into projects to find
nested projects and artifact folders. Project commands must preserve version-control
metadata. See the Go rule in [builtin.toml](builtin.toml).

Custom Cargo output locations require explicit rules. Built-in rules never clean
global caches or module downloads.
