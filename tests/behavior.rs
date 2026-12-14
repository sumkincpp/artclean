use artclean::{clean, rules, scan, tools::Tools};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_artclean"));
    command.env("PATH", "");
    command
}

fn filesystem_plan(
    root: &Path,
    rules: &[rules::Rule],
    excludes: &[PathBuf],
) -> std::io::Result<scan::Plan> {
    scan::discover_with_tools(root, rules, excludes, &Tools::default())
}

static NEXT: AtomicU64 = AtomicU64::new(0);
const GO_CACHE_README: &str = concat!(
    "This directory holds cached build artifacts from the Go build system.\n",
    "Run \"go clean -cache\" if the directory is getting too large.\n",
    "Run \"go clean -fuzzcache\" to delete the fuzz cache.\n",
    "See go.dev to learn more about Go.\n",
);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "artclean-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }

    fn write(&self, path: &str, content: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn venv(&self, path: &str) {
        self.write(&format!("{path}/pyvenv.cfg"), "home = /usr/bin\n");
        self.write(&format!("{path}/bin/python"), "interpreter");
    }

    fn rust(&self, path: &str) {
        self.write(&format!("{path}/Cargo.toml"), "[workspace]\n");
        self.write(&format!("{path}/target/.rustc_info.json"), "{}");
        self.write(&format!("{path}/target/debug/program"), "artifact");
    }

    fn go_cache(&self, path: &str) {
        self.write(&format!("{path}/README"), GO_CACHE_README);
    }

    fn run(&self, args: &[&str]) -> Output {
        cli().arg(&self.0).args(args).output().unwrap()
    }

    fn plan(&self) -> scan::Plan {
        filesystem_plan(&self.0, &rules::builtins().unwrap(), &[]).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn mixed_tree_dry_run_and_explicit_deletion() {
    let f = Fixture::new();
    f.venv("python/.venv");
    f.rust("rust");
    f.go_cache("go/cache");
    f.write("go/cache/ab/cache-entry", "cached");
    f.write("go/bin/service", "user-managed output");
    f.write("source/main.rs", "fn main() {}\n");
    let before = f.plan();
    assert_eq!(before.candidates().len(), 2);
    assert!(before.errors().is_empty());
    let output = f.run(&[]);
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("No changes made"));
    assert_eq!(
        fs::read_to_string(f.0.join("source/main.rs")).unwrap(),
        "fn main() {}\n"
    );
    assert_eq!(f.plan().candidates().len(), 2);
    let output = f.run(&["--delete", "--yes"]);
    assert!(output.status.success(), "{output:?}");
    for candidate in before.candidates() {
        assert!(!candidate.path().exists());
    }
    assert!(f.0.join("source/main.rs").exists());
    assert!(f.0.join("go/cache/ab/cache-entry").exists());
    assert!(f.0.join("go/bin/service").exists());
    assert!(f.0.join("rust/Cargo.toml").exists());
    assert!(f.plan().candidates().is_empty());
}

#[test]
fn table_lists_largest_folders_first_with_path_ties_and_optional_details() {
    let f = Fixture::new();
    for path in ["a-small/.venv", "b-large/.venv", "z-large/.venv", "zero"] {
        f.venv(path);
    }
    for path in ["b-large/.venv", "z-large/.venv"] {
        f.write(&format!("{path}/payload"), &"x".repeat(2048));
    }
    // Empty marker and interpreter files produce a known size of zero bytes.
    f.write("zero/pyvenv.cfg", "");
    f.write("zero/bin/python", "");
    let output = f.run(&[]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let rows: Vec<_> = stdout
        .lines()
        .filter(|line| line.ends_with("  python"))
        .collect();
    assert_eq!(rows.len(), 4, "{stdout}");
    for (row, path) in rows
        .iter()
        .zip(["b-large/.venv", "z-large/.venv", "a-small/.venv", "zero"])
    {
        let path = path.replace('/', std::path::MAIN_SEPARATOR_STR);
        assert!(row.contains(&path), "{stdout}");
    }
    let header = stdout.lines().find(|line| line.contains("FOLDER")).unwrap();
    for row in &rows {
        assert_eq!(row.find("python"), header.find("RULE"), "{stdout}");
    }
    assert!(!stdout.contains("bytes;"));
    assert!(!stdout.contains("files:"));
    let output = f.run(&["--verbose"]);
    assert!(output.status.success(), "{output:?}");
    let verbose = String::from_utf8_lossy(&output.stdout);
    assert!(verbose.contains("bytes; files:"), "{verbose}");
    assert_eq!(f.plan().candidates().len(), 4);
}

#[test]
fn noninteractive_delete_requires_yes_even_with_a_piped_answer() {
    use std::io::Write;
    use std::process::Stdio;

    let f = Fixture::new();
    f.venv(".venv");
    let mut child = cli()
        .arg(&f.0)
        .arg("--delete")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The child may reject the pipe before this write.
    let _ = child.stdin.take().unwrap().write_all(b"yes\n");
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Cleanup plan:"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--delete --yes"));
    assert!(f.0.join(".venv").exists());

    assert!(f.run(&["--delete", "-y"]).status.success());
    assert!(!f.0.join(".venv").exists());
}

#[test]
fn ordinary_directory_names_are_not_artifacts() {
    let f = Fixture::new();
    for path in [
        ".venv/code",
        "venv/notes",
        "target/design",
        "bin/script",
        "build/source",
        "dist/source",
        "pkg/source",
    ] {
        f.write(path, "keep");
    }
    f.write("Cargo.toml", "[workspace]\n");
    f.write(
        "source/pyvenv.cfg",
        "example configuration without an environment layout",
    );
    assert!(f.plan().candidates().is_empty());
    assert!(f.run(&["--delete", "--yes"]).status.success());
    assert!(f.0.join("target/design").exists());
    assert!(f.0.join("source/pyvenv.cfg").exists());
}

#[test]
fn detects_custom_environment_names_and_windows_layout() {
    let f = Fixture::new();
    f.venv("custom-environment");
    f.write("windows-env/pyvenv.cfg", "home = C:\\Python\n");
    f.write("windows-env/Scripts/python.exe", "python");
    assert_eq!(f.plan().candidates().len(), 2);
}

#[test]
fn rust_requires_project_context_and_cache_marker() {
    let f = Fixture::new();
    f.write("unrelated/target/.rustc_info.json", "{}");
    f.write("project/Cargo.toml", "[workspace]\n");
    f.write(
        "project/target/CACHEDIR.TAG",
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    );
    let plan = f.plan();
    assert_eq!(plan.candidates().len(), 1);
    assert!(plan.candidates()[0].path().ends_with("project/target"));
}

#[test]
fn nested_artifacts_are_counted_once() {
    let f = Fixture::new();
    f.venv(".venv");
    f.rust(".venv/package");
    let plan = f.plan();
    assert_eq!(plan.candidates().len(), 1);
    let expected = "home = /usr/bin\n".len()
        + "interpreter".len()
        + "[workspace]\n".len()
        + 2
        + "artifact".len();
    assert_eq!(plan.candidates()[0].bytes(), Some(expected as u64));
    assert!(clean::execute(&plan).errors.is_empty());
    assert!(!f.0.join(".venv").exists());
}

#[test]
fn wide_artifacts_have_exact_sizes_and_respect_excluded_files() {
    let f = Fixture::new();
    f.venv(".venv");
    let mut expected = "home = /usr/bin\n".len() + "interpreter".len();
    for index in 0..512 {
        let contents = format!("package {index}\n");
        f.write(&format!(".venv/package-{index}.py"), &contents);
        f.write(&format!("src/source-{index}.py"), "source");
        expected += contents.len();
    }
    let plan = f.plan();
    assert!(plan.errors().is_empty());
    assert_eq!(plan.candidates().len(), 1);
    assert_eq!(plan.candidates()[0].bytes(), Some(expected as u64));
    let output = f.run(&["--delete", "--yes", "--exclude", ".venv/package-256.py"]);
    assert!(output.status.success(), "{output:?}");
    assert!(f.0.join(".venv/package-256.py").exists());
    assert!(f.0.join(".venv/package-0.py").exists());
    assert!(f.0.join(".venv/package-511.py").exists());
    assert!(f.run(&["--delete", "--yes"]).status.success());
    assert!(!f.0.join(".venv").exists());
    assert_eq!(fs::read_dir(f.0.join("src")).unwrap().count(), 512);
}

#[test]
fn exclusion_added_inside_artifact_after_discovery_blocks_deletion() {
    let f = Fixture::new();
    f.venv(".venv");
    fs::create_dir(f.0.join(".venv/deep")).unwrap();
    let plan = filesystem_plan(
        &f.0,
        &rules::builtins().unwrap(),
        &[PathBuf::from("keep.txt")],
    )
    .unwrap();
    assert!(plan.errors().is_empty());
    assert_eq!(plan.candidates().len(), 1);
    // Adding a file below `deep` leaves the artifact root's metadata unchanged.
    f.write(".venv/deep/keep.txt", "keep");
    let outcome = clean::execute(&plan);
    assert_eq!(outcome.errors.len(), 1);
    assert!(outcome.errors[0].contains("excluded path"));
    assert!(f.0.join(".venv/deep/keep.txt").exists());
    assert!(f.0.join(".venv/pyvenv.cfg").exists());
}

#[test]
fn exclusions_protect_names_and_relative_subtrees() {
    let f = Fixture::new();
    f.venv("vendor/.venv");
    f.venv("apps/keep/.venv");
    f.venv("apps/clean/.venv");
    let output = f.run(&[
        "--delete",
        "--yes",
        "--exclude",
        "vendor",
        "--exclude",
        "apps/keep",
    ]);
    assert!(output.status.success(), "{output:?}");
    assert!(f.0.join("vendor/.venv").exists());
    assert!(f.0.join("apps/keep/.venv").exists());
    assert!(!f.0.join("apps/clean/.venv").exists());
}

#[test]
fn exclusion_inside_an_artifact_protects_the_whole_artifact() {
    let f = Fixture::new();
    f.venv(".venv");
    f.write(".venv/precious/notes", "keep");
    let output = f.run(&["--delete", "--yes", "--exclude", ".venv/precious"]);
    assert!(output.status.success(), "{output:?}");
    assert!(f.0.join(".venv/precious/notes").exists());
    assert!(String::from_utf8_lossy(&output.stderr).contains("protected"));
    assert!(
        f.run(&["--delete", "--yes", "--exclude", "precious"])
            .status
            .success()
    );
    assert!(f.0.join(".venv/precious/notes").exists());
}

#[test]
fn version_control_metadata_is_protected_even_inside_an_artifact() {
    let f = Fixture::new();
    f.venv(".git/fixture-env");
    f.venv(".venv");
    f.write(".venv/.git/HEAD", "keep");
    let plan = f.plan();
    assert!(plan.candidates().is_empty());
    assert_eq!(plan.protected().len(), 1);
    assert!(f.run(&["--delete", "--yes"]).status.success());
    assert!(f.0.join(".git/fixture-env").exists());
    assert!(f.0.join(".venv/.git/HEAD").exists());
}

#[test]
fn root_is_never_a_candidate() {
    let f = Fixture::new();
    f.write("pyvenv.cfg", "home = /usr/bin\n");
    f.write("bin/python", "interpreter");
    assert!(f.plan().candidates().is_empty());
    assert!(f.run(&["--delete", "--yes"]).status.success());
    assert!(f.0.join("pyvenv.cfg").exists());
}

#[test]
fn rules_filters_builtin_and_custom_rules() {
    let f = Fixture::new();
    f.venv(".venv");
    f.rust("rust");
    assert!(
        f.run(&["--rules", "rust", "--delete", "--yes"])
            .status
            .success()
    );
    assert!(f.0.join(".venv").exists());
    assert!(!f.0.join("rust/target").exists());
    let output = f.run(&["--rules", "typo", "--delete", "--yes"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(f.0.join(".venv").exists());
}

#[test]
fn custom_config_adds_rules_without_automatic_project_loading() {
    let f = Fixture::new();
    f.write("project/go.mod", "module example.test/app\n");
    f.write("project/.go-build/output", "artifact");
    f.write("rules.toml", "[[rules]]\nid = 'go-local-build'\ndirectory_names = ['.go-build']\nparent_markers = ['go.mod']\n");
    assert!(f.plan().candidates().is_empty());
    let output = cli()
        .arg(&f.0)
        .args(["--config"])
        .arg(f.0.join("rules.toml"))
        .args(["--rules", "go-local-build", "--delete", "--yes"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(!f.0.join("project/.go-build").exists());
    assert!(f.0.join("project/go.mod").exists());
}

#[test]
fn parent_markers_alone_are_rejected_before_deleting_anything() {
    let f = Fixture::new();
    f.venv(".venv");
    f.write("project/go.mod", "module example.test/app\n");
    f.write("project/src/main.go", "package main\n");
    for directory_names in ["", "directory_names = []\n"] {
        f.write(
            "rules.toml",
            &format!("[[rules]]\nid = 'go-output'\n{directory_names}parent_markers = ['go.mod']\n"),
        );
        let output = cli()
            .arg(&f.0)
            .arg("--config")
            .arg(f.0.join("rules.toml"))
            .args(["--delete", "--yes"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("internal marker or directory_names")
        );
        assert!(f.0.join("project/src/main.go").exists());
        assert!(f.0.join(".venv").exists());
    }
}

#[test]
fn directory_names_reject_separators_instead_of_silently_missing_matches() {
    let f = Fixture::new();
    f.rust("project");
    f.write("project/src/main.rs", "fn main() {}\n");
    for name in [
        "target/",
        "target//",
        "target/.",
        "./target",
        "target/nested",
        "target\\",
        "target\\nested",
    ] {
        f.write("rules.toml", &format!("[[rules]]\nid = 'custom-target'\ndirectory_names = ['{name}']\nparent_markers = ['Cargo.toml']\n"));
        let output = cli()
            .arg(&f.0)
            .arg("--config")
            .arg(f.0.join("rules.toml"))
            .args(["--delete", "--yes"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{name}: {output:?}");
        assert!(f.0.join("project/target").exists());
    }
    // The corresponding literal name still works with a parent marker.
    f.write("rules.toml", "[[rules]]\nid = 'custom-target'\ndirectory_names = ['target']\nparent_markers = ['Cargo.toml']\n");
    let output = cli()
        .arg(&f.0)
        .arg("--config")
        .arg(f.0.join("rules.toml"))
        .args(["--rules", "custom-target", "--delete", "--yes"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(!f.0.join("project/target").exists());
    assert!(f.0.join("project/src/main.rs").exists());
}

#[test]
fn invalid_configuration_is_rejected_before_deletion() {
    let f = Fixture::new();
    f.venv(".venv");
    for config in [
        "bad = true",
        "[[rules]]\nid = 'custom'\nproject = true\nrequired_files = ['marker']",
        "[[rules]]\nid = 'custom'\nproject = 'yes'\nrequired_files = ['marker']",
        "[[rules]]\nid = 'custom'\ndirectory_names = ['build']",
        "[[rules]]\nid = 'python'\nrequired_files = ['marker']",
        "[[rules]]\nid = 'custom'\nrequired_files = ['../marker']",
        "[[rules]]\nid = 'custom'\nrequired_files = ['/etc/passwd']",
        "[[rules]]\nid = 'custom'\nrequired_files = ['marker']\ntypo = true",
        "[[rules]]\nid = 'custom'\nrequired_files = 7",
        "[[rules]]\nid = 'custom'\nrequired_files = ['README']\nfile_contains = { README = 'cache' }",
        "[[rules]]\nid = 'custom'\nrequired_files = ['README']\nfile_starts_with = { README = 'cache' }",
        "not valid TOML = [",
    ] {
        f.write("rules.toml", config);
        let output = cli()
            .arg(&f.0)
            .arg("--config")
            .arg(f.0.join("rules.toml"))
            .args(["--delete", "--yes"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{config}: {output:?}");
        assert!(f.0.join(".venv").exists());
    }
}

#[test]
fn cli_rejects_conflicting_or_missing_options() {
    let f = Fixture::new();
    f.venv(".venv");
    for args in [
        vec!["--delete", "--yes", "--dry-run"],
        vec!["--delete", "--yes", "--unknown"],
        vec!["--exclude", "../outside"],
        vec!["--exclude", "/"],
        vec!["--rules", ""],
        vec!["--rules", "python,,rust"],
        vec!["--rules", "python", "--rules", "rust"],
        vec!["--yes"],
        vec!["-y"],
        vec!["--dry-run", "--yes"],
        vec!["--config"],
        vec!["--rules"],
        vec!["--exclude"],
        vec!["another-folder"],
    ] {
        assert_eq!(f.run(&args).status.code(), Some(2), "{args:?}");
        assert!(f.0.join(".venv").exists());
    }
    assert!(f.run(&["--help"]).status.success());
    assert!(f.run(&["--version"]).status.success());
    assert_eq!(cli().output().unwrap().status.code(), Some(2));
}

#[test]
fn missing_root_is_an_operational_error() {
    let f = Fixture::new();
    let output = cli().arg(f.0.join("missing")).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn artifact_replaced_since_discovery_is_preserved() {
    let f = Fixture::new();
    f.venv(".venv");
    let plan = f.plan();
    fs::rename(f.0.join(".venv"), f.0.join("original")).unwrap();
    f.venv(".venv");
    let outcome = clean::execute(&plan);
    assert_eq!(outcome.errors.len(), 1);
    assert!(f.0.join(".venv").exists());
    assert!(f.0.join("original").exists());
}

#[test]
fn changed_markers_abort_candidate_deletion() {
    let f = Fixture::new();
    f.write("cache/markers/artifact.marker", "marker");
    f.write("cache/payload", "artifact");
    let rules = vec![rules::Rule {
        id: "custom-cache".into(),
        required_files: vec!["markers/artifact.marker".into()],
        ..rules::Rule::default()
    }];
    let plan = filesystem_plan(&f.0, &rules, &[]).unwrap();
    assert_eq!(plan.candidates().len(), 1);
    // Removing a nested marker leaves the candidate directory's identity unchanged.
    fs::remove_file(f.0.join("cache/markers/artifact.marker")).unwrap();
    let outcome = clean::execute(&plan);
    assert_eq!(outcome.errors.len(), 1);
    assert!(outcome.errors[0].contains("artifact markers changed since discovery"));
    assert!(f.0.join("cache/payload").exists());
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn symlinks_are_never_followed_or_counted() {
        let f = Fixture::new();
        let outside = Fixture::new();
        outside.venv("external-env");
        outside.write("data", "external contents");
        symlink(outside.0.join("external-env"), f.0.join("linked-env")).unwrap();
        f.venv(".venv");
        symlink(outside.0.join("data"), f.0.join(".venv/external-file")).unwrap();
        symlink(&outside.0, f.0.join(".venv/external-folder")).unwrap();
        let plan = f.plan();
        assert_eq!(plan.candidates().len(), 1);
        assert_eq!(
            plan.candidates()[0].bytes(),
            Some(("home = /usr/bin\n".len() + "interpreter".len()) as u64)
        );
        assert!(clean::execute(&plan).errors.is_empty());
        assert!(outside.0.join("external-env").exists());
        assert!(outside.0.join("data").exists());
        assert!(fs::symlink_metadata(f.0.join("linked-env")).is_ok());
    }

    #[test]
    fn symlinked_markers_and_marker_ancestors_do_not_match() {
        let f = Fixture::new();
        let outside = Fixture::new();
        outside.write("pyvenv.cfg", "home = /usr/bin\n");
        f.write("fake/bin/python", "python");
        symlink(outside.0.join("pyvenv.cfg"), f.0.join("fake/pyvenv.cfg")).unwrap();
        f.write("other/pyvenv.cfg", "home = /usr/bin\n");
        symlink(&outside.0, f.0.join("other/bin")).unwrap();
        assert!(f.plan().candidates().is_empty());
        assert!(filesystem_plan(&f.0.join("other/bin"), &rules::builtins().unwrap(), &[]).is_err());
        // A trailing slash must not turn a symlink root into an accepted root.
        let trailing = format!("{}/", f.0.join("other/bin").display());
        assert!(filesystem_plan(Path::new(&trailing), &rules::builtins().unwrap(), &[]).is_err());
    }

    #[test]
    fn swapped_ancestor_symlink_prevents_deletion() {
        let f = Fixture::new();
        let outside = Fixture::new();
        f.venv("project/.venv");
        outside.venv(".venv");
        let plan = f.plan();
        fs::rename(f.0.join("project"), f.0.join("original")).unwrap();
        symlink(&outside.0, f.0.join("project")).unwrap();
        assert_eq!(clean::execute(&plan).errors.len(), 1);
        assert!(outside.0.join(".venv").exists());
        assert!(f.0.join("original/.venv").exists());
    }

    #[test]
    fn replacing_scan_root_with_symlink_prevents_deletion() {
        let f = Fixture::new();
        let outside = Fixture::new();
        f.venv("project/.venv");
        outside.venv(".venv");
        let plan = filesystem_plan(&f.0.join("project"), &rules::builtins().unwrap(), &[]).unwrap();
        fs::rename(f.0.join("project"), f.0.join("original")).unwrap();
        symlink(&outside.0, f.0.join("project")).unwrap();
        assert_eq!(clean::execute(&plan).errors.len(), 1);
        assert!(outside.0.join(".venv").exists());
        assert!(f.0.join("original/.venv").exists());
    }

    #[test]
    fn unreadable_directories_block_all_deletion() {
        for path in ["unreadable", "bad-env/private"] {
            let f = Fixture::new();
            f.venv("good-env");
            f.venv("bad-env");
            f.write(&format!("{path}/notes"), "keep");
            let unreadable = f.0.join(path);
            fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
            // Root may bypass permissions; this environment cannot exercise this case.
            if fs::read_dir(&unreadable).is_ok() {
                fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o700)).unwrap();
                return;
            }
            let output = f.run(&["--delete", "--yes"]);
            fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(output.status.code(), Some(1), "{path}: {output:?}");
            assert!(f.0.join("good-env").exists());
            assert!(f.0.join("bad-env/pyvenv.cfg").exists());
            assert!(f.0.join(path).join("notes").exists());
            assert!(String::from_utf8_lossy(&output.stderr).contains("discovery was incomplete"));
        }
    }

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "APFS requires valid UTF-8 filenames")]
    fn non_utf8_paths_are_supported() {
        use std::os::unix::ffi::OsStringExt;
        let f = Fixture::new();
        let root = f.0.join(std::ffi::OsString::from_vec(vec![b'p', 0xff]));
        fs::create_dir_all(root.join("env/bin")).unwrap();
        fs::write(root.join("env/pyvenv.cfg"), "home = /usr/bin\n").unwrap();
        let output = cli()
            .arg(&root)
            .args(["--delete", "--yes"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(!root.join("env").exists());
        assert!(root.exists());
    }
}

#[test]
fn standalone_binary_loads_builtins_without_external_rule_files() {
    let f = Fixture::new();
    f.venv("python/.venv2");
    f.rust("rust");
    f.go_cache("go-cache");
    let binary =
        f.0.join(format!("artclean{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_artclean"), &binary).unwrap();
    let mut command = Command::new(binary);
    command.env("PATH", "").current_dir(&f.0).arg(".");
    // A concurrent test can fork while fs::copy holds the destination open for
    // writing. Linux rejects execution until that child's exec closes the handle.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let output = loop {
        match command.output() {
            Ok(output) => break output,
            Err(error)
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => panic!("failed to run standalone binary: {error}"),
        }
    };
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for id in ["python", "rust"] {
        assert!(stdout.contains(&format!("  {id}")), "{stdout}");
    }
    assert!(stdout.contains("2 cleanup targets"), "{stdout}");
    assert!(f.0.join("python/.venv2").exists());
    assert!(f.0.join("rust/target").exists());
    assert!(f.0.join("go-cache").exists());
}

#[test]
fn example_configuration_loads() {
    let mut rules = rules::builtins().unwrap();
    rules::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/rules.toml"),
        &mut rules,
    )
    .unwrap();
    assert_eq!(rules.len(), 5);
}
