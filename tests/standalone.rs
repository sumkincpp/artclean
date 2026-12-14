// Keep this test alone in its integration test executable. Concurrent process
// launches could inherit fs::copy's writable handle and cause ETXTBSY on Linux.
use std::fs;
use std::path::PathBuf;
use std::process::Command;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("artclean-standalone-test-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }

    fn write(&self, path: &str, content: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn standalone_binary_loads_builtins_without_external_rule_files() {
    let f = Fixture::new();
    for (path, content) in [
        ("python/.venv2/pyvenv.cfg", "home = /usr/bin\n"),
        ("python/.venv2/bin/python", "interpreter"),
        ("rust/Cargo.toml", "[workspace]\n"),
        ("rust/target/.rustc_info.json", "{}"),
        ("rust/target/debug/program", "artifact"),
        (
            "go-cache/README",
            concat!(
                "This directory holds cached build artifacts from the Go build system.\n",
                "Run \"go clean -cache\" if the directory is getting too large.\n",
                "Run \"go clean -fuzzcache\" to delete the fuzz cache.\n",
                "See go.dev to learn more about Go.\n",
            ),
        ),
    ] {
        f.write(path, content);
    }
    let binary =
        f.0.join(format!("artclean{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_artclean"), &binary).unwrap();
    let output = Command::new(binary)
        .env("PATH", "")
        .current_dir(&f.0)
        .arg(".")
        .output()
        .unwrap();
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
