#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "artclean simple tools-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("bin")).unwrap();
        Self(root.canonicalize().unwrap())
    }

    fn write(&self, path: &str, data: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn artifact(&self, path: &str) {
        self.write(&format!("{path}/artifact.marker"), "marker");
        self.write(&format!("{path}/payload"), "artifact");
    }

    fn rule(&self, command: &str) {
        self.write("rules.toml", &format!(
            "[[rules]]\nid = 'custom'\nrequired_files = ['artifact.marker']\n[rules.command]\n{command}"
        ));
    }

    fn program(&self, name: &str, script: &str) {
        self.write(&format!("bin/{name}"), script);
        fs::set_permissions(
            self.0.join("bin").join(name),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_artclean"));
        command
            .arg(&self.0)
            .env("PATH", self.0.join("bin"))
            .env("TEST_LOG", self.0.join("calls"))
            .env("TEST_PARENT", &self.0);
        command
    }

    fn custom(&self) -> Command {
        let mut command = self.command();
        command.args([
            "--config",
            self.0.join("rules.toml").to_str().unwrap(),
            "--rules",
            "custom",
        ]);
        command
    }

    fn module(&self, path: &str) {
        self.write(
            &format!("{path}/go.mod"),
            "module example.test/app\ngo 1.24\n",
        );
        self.write(&format!("{path}/main.go"), "package main\nfunc main() {}\n");
        self.write(&format!("{path}/app"), "binary");
        self.write(&format!("{path}/build.out"), "build output");
    }

    fn go(&self) {
        self.program(
            "go",
            r#"#!/bin/sh
printf '%s\n' "$*" >> "$TEST_LOG"
printf 'cwd:%s\n' "$PWD" >> "$TEST_LOG"
test "$#" = 2 && test "$1" = clean && test "$2" = './...' || exit 3
test -f go.mod || exit 4
test "$GOTOOLCHAIN" = local && test "$GOFLAGS" = '-mod=readonly' || exit 5
test "$GO111MODULE" = on && test "$GOWORK" = off && test "$GOPROXY" = off || exit 6
if test "$TEST_GO_FAIL" = 1; then printf 'intentional Go failure\n' >&2; exit 7; fi
/bin/rm -f -- app build.out test.out
"#,
        );
    }

    fn log(&self) -> String {
        fs::read_to_string(self.0.join("calls")).unwrap_or_default()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn success(output: &Output) {
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn commands_run_only_on_delete_with_literal_paths_and_parent_context() {
    let f = Fixture::new();
    let folder = "build $(touch injected) with \"quotes\" {braces}";
    f.artifact(folder);
    f.artifact(".");
    f.write("source", "keep");
    f.rule("binary = 'builder'\nargs = ['purge', '{path}', '{parent}']\nenv = { MODE = 'local', CLEAN_FOLDER = '{path}', CLEAN_PARENT = '{parent}' }");
    f.program(
        "builder",
        r#"#!/bin/sh
printf 'called\n' >> "$TEST_LOG"
test "$#" = 3 && test "$1" = purge || exit 3
test "$2" = "$CLEAN_FOLDER" && test "$3" = "$CLEAN_PARENT" || exit 4
test "$PWD" = "$TEST_PARENT" && test "$PWD" = "$3" && test "$MODE" = local || exit 5
/bin/rm -rf -- "$2"
"#,
    );
    let output = f.custom().arg("--verbose").output().unwrap();
    success(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("builder"));
    assert!(f.log().is_empty());
    assert!(f.0.join(folder).join("payload").exists());
    success(&f.custom().args(["--delete", "--yes"]).output().unwrap());
    assert_eq!(f.log(), "called\n");
    assert!(!f.0.join(folder).exists());
    assert!(f.0.join("source").exists());
    assert!(f.0.join("payload").exists());
    assert!(!f.0.join("injected").exists());
}

#[test]
fn missing_or_nonexecutable_binary_removes_only_the_validated_folder() {
    for nonexecutable in [false, true] {
        let f = Fixture::new();
        f.artifact("build");
        f.write("source", "keep");
        f.rule("binary = 'builder'\nargs = ['purge', '{path}']");
        if nonexecutable {
            f.write("bin/builder", "not executable");
        }
        let output = f
            .custom()
            .args(["--delete", "--yes", "--verbose"])
            .output()
            .unwrap();
        success(&output);
        assert!(String::from_utf8_lossy(&output.stdout).contains("builder unavailable"));
        assert!(!f.0.join("build").exists());
        assert!(f.0.join("source").exists());
    }
}

#[test]
fn command_failure_does_not_fall_back_to_directory_removal() {
    let f = Fixture::new();
    f.artifact("build");
    f.rule("binary = 'builder'\nargs = ['purge', '{path}']");
    f.program(
        "builder",
        "#!/bin/sh\nprintf 'intentional failure\\n' >&2\nexit 7\n",
    );
    let output = f.custom().args(["--delete", "--yes"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("intentional failure"));
    assert!(f.0.join("build/payload").exists());
}

#[test]
fn exclusions_inside_an_artifact_block_the_command() {
    let f = Fixture::new();
    f.artifact("build");
    f.rule("binary = 'builder'\nargs = ['purge', '{path}']");
    f.program(
        "builder",
        "#!/bin/sh\nprintf 'called\\n' >> \"$TEST_LOG\"\n/bin/rm -rf -- \"$2\"\n",
    );
    for exclusion in ["build", "build/payload"] {
        success(
            &f.custom()
                .args(["--exclude", exclusion, "--delete", "--yes"])
                .output()
                .unwrap(),
        );
        assert!(f.0.join("build/payload").exists());
    }
    assert!(f.log().is_empty());
}

#[test]
fn partial_cleanup_reports_only_bytes_actually_removed() {
    let f = Fixture::new();
    f.artifact("build");
    f.rule("binary = 'builder'\nargs = ['purge', '{path}']");
    f.program("builder", "#!/bin/sh\n/bin/rm -- \"$2/payload\"\n");
    let output = f.custom().args(["--delete", "--yes"]).output().unwrap();
    success(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("8 B observed"));
    assert!(f.0.join("build/artifact.marker").exists());
    assert!(!f.0.join("build/payload").exists());
}

#[test]
fn rust_command_uses_matched_output_folder_without_metadata_queries() {
    let f = Fixture::new();
    f.write("Cargo.toml", "[workspace]\n");
    f.write("target/.rustc_info.json", "{}");
    f.write("target/output", "artifact");
    f.write("src/main.rs", "source");
    f.write(".venv/pyvenv.cfg", "python");
    f.write(".venv/bin/python", "interpreter");
    f.program(
        "cargo",
        r#"#!/bin/sh
printf 'called\n' >> "$TEST_LOG"
test "$#" = 4 && test "$1" = clean && test "$2" = --offline && test "$3" = --target-dir || exit 3
test "$4" = "$PWD/target" && test "$CARGO_BUILD_BUILD_DIR" = "$4" || exit 4
test "$CARGO_NET_OFFLINE" = true && test "$RUSTUP_AUTO_INSTALL" = 0 || exit 5
/bin/rm -rf -- "$4"
"#,
    );
    success(&f.command().output().unwrap());
    assert!(f.log().is_empty());
    success(&f.command().args(["--delete", "--yes"]).output().unwrap());
    assert_eq!(f.log(), "called\n");
    assert!(!f.0.join("target").exists());
    assert!(!f.0.join(".venv").exists());
    assert!(f.0.join("src/main.rs").exists());
    assert!(f.0.join("Cargo.toml").exists());
}

#[test]
fn go_project_cleanup_is_dry_by_default_and_preserves_sources_and_caches() {
    let f = Fixture::new();
    f.module(".");
    f.go();
    f.write(".git/HEAD", "keep metadata");
    f.write("cache/ab/output", "cached");
    f.write("downloads/module/source.go", "keep module");
    let output = f.command().args(["--rules", "go"]).output().unwrap();
    success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("  go"));
    assert!(stdout.contains("unknown size"));
    assert!(stdout.contains("No changes made"));
    assert!(f.log().is_empty());
    assert!(f.0.join("app").exists());
    let output = f
        .command()
        .args(["--rules", "go", "--delete", "--yes"])
        .env("GOCACHE", f.0.join("cache"))
        .env("GOMODCACHE", f.0.join("downloads"))
        .env("GOFLAGS", "-mod=mod")
        .output()
        .unwrap();
    success(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("unknown size"));
    assert_eq!(
        f.log()
            .lines()
            .filter(|line| *line == "clean ./...")
            .count(),
        1
    );
    assert!(f.log().contains(&format!("cwd:{}", f.0.display())));
    assert!(!f.0.join("app").exists());
    assert!(!f.0.join("build.out").exists());
    for path in [
        "go.mod",
        "main.go",
        ".git/HEAD",
        "cache/ab/output",
        "downloads/module/source.go",
    ] {
        assert!(f.0.join(path).exists());
    }
}

#[test]
fn missing_or_nonexecutable_go_never_falls_back_to_deleting_the_project() {
    for nonexecutable in [false, true] {
        let f = Fixture::new();
        f.module("project");
        if nonexecutable {
            f.write("bin/go", "not executable");
        }
        let output = f
            .command()
            .args(["--rules", "go", "--delete", "--yes"])
            .output()
            .unwrap();
        success(&output);
        assert!(String::from_utf8_lossy(&output.stderr).contains("project skipped"));
        assert!(f.0.join("project/go.mod").exists());
        assert!(f.0.join("project/main.go").exists());
        assert!(f.0.join("project/app").exists());
        assert!(f.log().is_empty());
    }
}

#[test]
fn go_failure_never_falls_back_to_project_removal() {
    let f = Fixture::new();
    f.module(".");
    f.go();
    let output = f
        .command()
        .args(["--rules", "go", "--delete", "--yes"])
        .env("TEST_GO_FAIL", "1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("intentional Go failure"));
    assert!(f.0.join("go.mod").exists());
    assert!(f.0.join("main.go").exists());
    assert!(f.0.join("app").exists());
}

#[test]
fn go_exclusions_block_project_commands_but_git_metadata_does_not() {
    let f = Fixture::new();
    f.module(".");
    f.module("nested");
    f.go();
    f.write(".git/HEAD", "keep");
    for exclusion in ["app", "main.go", "nested", "nested/app"] {
        let output = f
            .command()
            .args(["--rules", "go", "--exclude", exclusion, "--delete", "--yes"])
            .output()
            .unwrap();
        success(&output);
        assert!(String::from_utf8_lossy(&output.stderr).contains("protected"));
        assert!(f.0.join("app").exists());
        assert!(f.0.join("nested/app").exists());
    }
    assert!(f.log().is_empty());
    success(
        &f.command()
            .args([
                "--rules",
                "go",
                "--exclude",
                "nonexistent",
                "--delete",
                "--yes",
            ])
            .output()
            .unwrap(),
    );
    assert!(!f.0.join("app").exists());
    assert!(!f.0.join("nested/app").exists());
    assert!(f.0.join(".git/HEAD").exists());
}

#[test]
fn project_matching_continues_into_nested_modules_and_artifact_folders() {
    let f = Fixture::new();
    f.module(".");
    f.module("nested");
    f.write("tools/.venv/pyvenv.cfg", "python");
    f.write("tools/.venv/bin/python", "interpreter");
    f.go();
    let output = f.command().args(["--delete", "--yes"]).output().unwrap();
    success(&output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("  python"));
    assert!(stdout.contains("2 unknown sizes"));
    let rows: Vec<_> = stdout
        .lines()
        .filter(|line| line.ends_with("  python") || line.ends_with("  go"))
        .collect();
    assert_eq!(rows.len(), 3, "{stdout}");
    assert!(rows[0].contains("tools/.venv"), "{stdout}");
    assert_eq!(
        rows[1].split_whitespace().collect::<Vec<_>>(),
        ["unknown", ".", "go"]
    );
    assert_eq!(
        rows[2].split_whitespace().collect::<Vec<_>>(),
        ["unknown", "nested", "go"]
    );
    assert_eq!(
        f.log()
            .lines()
            .filter(|line| *line == "clean ./...")
            .count(),
        2
    );
    assert!(!f.0.join("tools/.venv").exists());
    assert!(!f.0.join("app").exists());
    assert!(!f.0.join("nested/app").exists());
    assert!(f.0.join("main.go").exists());
    assert!(f.0.join("nested/main.go").exists());
}

#[test]
fn go_requires_a_real_project_marker_and_skips_symlinked_modules() {
    let f = Fixture::new();
    let outside = Fixture::new();
    outside.module(".");
    f.go();
    f.write("notes/main.go", "source");
    fs::create_dir(f.0.join("fake")).unwrap();
    std::os::unix::fs::symlink(outside.0.join("go.mod"), f.0.join("fake/go.mod")).unwrap();
    std::os::unix::fs::symlink(&outside.0, f.0.join("linked-project")).unwrap();
    success(
        &f.command()
            .args(["--rules", "go", "--delete", "--yes"])
            .output()
            .unwrap(),
    );
    assert!(f.log().is_empty());
    assert!(outside.0.join("app").exists());
}

#[test]
fn project_command_mode_also_works_for_custom_binaries() {
    let f = Fixture::new();
    f.write("project.marker", "keep");
    f.write("build.out", "artifact");
    f.write(
        "rules.toml",
        r#"
[[rules]]
id = 'custom'
project = true
required_files = ['project.marker']
[rules.command]
binary = 'project-clean'
args = ['--local']
"#,
    );
    f.program(
        "project-clean",
        "#!/bin/sh\ntest \"$PWD\" = \"$TEST_PARENT\" || exit 3\n/bin/rm -- build.out\n",
    );
    success(&f.custom().args(["--delete", "--yes"]).output().unwrap());
    assert!(!f.0.join("build.out").exists());
    assert!(f.0.join("project.marker").exists());
    fs::remove_file(f.0.join("bin/project-clean")).unwrap();
    f.write("build.out", "keep");
    success(&f.custom().args(["--delete", "--yes"]).output().unwrap());
    assert!(f.0.join("build.out").exists());
    assert!(f.0.join("project.marker").exists());
}

#[test]
fn invalid_commands_are_rejected_before_deletion() {
    let f = Fixture::new();
    f.artifact("build");
    f.program(
        "builder",
        "#!/bin/sh\nprintf 'called\\n' >> \"$TEST_LOG\"\nexit 0\n",
    );
    let valid = "binary = 'builder'\nargs = ['purge', '{path}']\n";
    for settings in [
        "binary = '/bin/builder'\nargs = []".into(),
        "binary = 'builder'".into(),
        "binary = 'builder'\nargs = 'purge'".into(),
        "binary = 'builder'\nargs = [7]".into(),
        "binary = 'builder'\nargs = ['{missing}']".into(),
        "binary = 'builder'\nargs = ['{path}/payload']".into(),
        format!("{valid}typo = true"),
        format!("{valid}env = {{ 'BAD=NAME' = 'value' }}"),
        format!("{valid}env = {{ TOKEN = 7 }}"),
        format!("{valid}env = {{ TOKEN = '{{unknown}}' }}"),
    ] {
        f.rule(&settings);
        let output = f.custom().args(["--delete", "--yes"]).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{settings}: {output:?}");
        assert!(f.log().is_empty());
        assert!(f.0.join("build/payload").exists());
    }
}

#[test]
fn project_markers_and_exclusions_are_rechecked_before_command_execution() {
    use artclean::{clean, rules, scan};
    use std::collections::BTreeMap;
    for change in ["marker", "exclusion"] {
        let f = Fixture::new();
        f.module(".");
        let rule = rules::Rule {
            id: "custom-project".into(),
            project: true,
            required_files: vec!["go.mod".into()],
            command: Some(rules::Command {
                binary: "sh".into(),
                args: vec!["-c".into(), ":".into()],
                env: BTreeMap::new(),
            }),
            ..rules::Rule::default()
        };
        let plan = scan::discover(&f.0, &[rule], &[PathBuf::from("keep")]).unwrap();
        assert_eq!(plan.candidates().len(), 1);
        assert_eq!(plan.candidates()[0].bytes(), None);
        if change == "marker" {
            fs::remove_file(f.0.join("go.mod")).unwrap();
        } else {
            f.write("keep", "protected");
        }
        let outcome = clean::execute(&plan);
        assert_eq!(outcome.errors.len(), 1);
        assert!(outcome.cleaned.is_empty());
        assert!(f.0.join("main.go").exists());
        assert!(f.0.join("app").exists());
    }
}
