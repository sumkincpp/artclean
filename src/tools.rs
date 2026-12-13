//! Resolve cleanup executables once per scan and run them without a shell.

use crate::rules::{Command as CommandRule, Rule};
use crate::scan::Identity;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Available cleanup executables; the default contains no tools.
#[derive(Debug, Default)]
pub struct Tools {
    programs: BTreeMap<String, PathBuf>,
}

impl Tools {
    /// Find each rule's executable on `PATH`, omitting unavailable tools.
    pub fn discover(rules: &[Rule]) -> Self {
        let mut tools = Self::default();
        for name in rules
            .iter()
            .filter_map(|rule| rule.command.as_ref().map(|command| &command.binary))
            .collect::<BTreeSet<_>>()
        {
            if let Some(path) = find_program(name) {
                tools.programs.insert(name.clone(), path);
            }
        }
        tools
    }

    pub(crate) fn invocation(
        &self,
        rule: &Rule,
        path: &Path,
    ) -> Result<Option<Invocation>, String> {
        let Some(config) = &rule.command else {
            return Ok(None);
        };
        self.programs
            .get(&config.binary)
            .map(|program| Invocation::new(program, path, config, rule.project))
            .transpose()
    }
}

fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let cwd = std::env::current_dir().ok()?;
    for directory in std::env::split_paths(&path).filter(|path| !path.as_os_str().is_empty()) {
        let path = cwd.join(directory).join(name);
        #[cfg(windows)]
        let path = if path.extension().is_none() {
            path.with_extension("exe")
        } else {
            path
        };
        if let Ok(metadata) = fs::metadata(&path) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if metadata.permissions().mode() & 0o111 == 0 {
                    continue;
                }
            }
            if metadata.is_file() {
                // Keep proxy executable names: resolving symlinks can change argv[0].
                return Some(path);
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
pub(crate) struct Invocation {
    program: PathBuf,
    args: Vec<OsString>,
    cwd: PathBuf,
    env: Vec<(OsString, OsString)>,
    identity: Identity,
    cwd_identity: Identity,
}

impl Invocation {
    fn new(
        program: &Path,
        path: &Path,
        config: &CommandRule,
        project: bool,
    ) -> Result<Self, String> {
        let parent = path
            .parent()
            .ok_or("matched folder has no parent directory")?;
        let cwd = if project { path } else { parent };
        let argument = |value: &str| match value {
            "{path}" => path.as_os_str().to_owned(),
            "{parent}" => parent.as_os_str().to_owned(),
            value => OsString::from(value),
        };
        Ok(Self {
            program: program.into(),
            args: config.args.iter().map(|arg| argument(arg)).collect(),
            cwd: cwd.into(),
            env: config
                .env
                .iter()
                .map(|(key, value)| (key.into(), argument(value)))
                .collect(),
            identity: Identity::new(&fs::metadata(program).map_err(|error| error.to_string())?),
            cwd_identity: Identity::new(
                &fs::symlink_metadata(cwd).map_err(|error| error.to_string())?,
            ),
        })
    }

    pub(crate) fn run(&self) -> Result<(), String> {
        let metadata = fs::metadata(&self.program).map_err(|error| error.to_string())?;
        if Identity::new(&metadata) != self.identity {
            return Err("tool executable changed since discovery".into());
        }
        let cwd = fs::symlink_metadata(&self.cwd).map_err(|error| error.to_string())?;
        if !cwd.is_dir() || cwd.file_type().is_symlink() || !self.cwd_identity.same_object(&cwd) {
            return Err("command working directory changed since discovery".into());
        }
        let output = Command::new(&self.program)
            .args(&self.args)
            .current_dir(&self.cwd)
            .envs(self.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .output()
            .map_err(|error| format!("{}: {error}", self.program.display()))?;
        if !output.status.success() {
            return Err(format!(
                "{} exited with {}: {}",
                self.program.display(),
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(())
    }

    pub fn description(&self) -> String {
        format!("{:?} {:?} (in {:?})", self.program, self.args, self.cwd)
    }
}
