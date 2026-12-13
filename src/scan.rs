use crate::rules::{Rule, is_excluded};
use crate::tools::{Invocation, Tools};
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
}

impl Identity {
    pub(crate) fn new(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
        }
    }

    pub(crate) fn same_object(&self, metadata: &Metadata) -> bool {
        let current = Self::new(metadata);
        #[cfg(unix)]
        {
            self.device == current.device && self.inode == current.inode
        }
        #[cfg(not(unix))]
        {
            self.created == current.created
        }
    }
}

#[derive(Debug)]
pub struct Candidate {
    pub path: PathBuf,
    /// Unknown for project commands, which do not enumerate build outputs.
    pub bytes: Option<u64>,
    pub rule: Rule,
    pub command: Option<Invocation>,
    pub(crate) identity: Identity,
}

impl Candidate {
    pub fn reason(&self) -> String {
        let reason = self.rule.reason();
        match (&self.command, &self.rule.command) {
            (Some(command), _) => format!("{reason}; command: {}", command.description()),
            (None, Some(config)) => {
                format!("{reason}; {} unavailable; remove directory", config.binary)
            }
            _ => reason,
        }
    }
}

#[derive(Debug)]
pub struct Plan {
    pub root: PathBuf,
    pub candidates: Vec<Candidate>,
    pub errors: Vec<String>,
    pub protected: Vec<PathBuf>,
    pub notes: Vec<String>,
    pub(crate) excludes: Vec<PathBuf>,
    pub(crate) root_identity: Identity,
}

pub fn discover(root: &Path, rules: &[Rule], excludes: &[PathBuf]) -> io::Result<Plan> {
    discover_with_tools(root, rules, excludes, &Tools::discover(rules))
}

pub fn discover_with_tools(
    root: &Path,
    rules: &[Rule],
    excludes: &[PathBuf],
    tools: &Tools,
) -> io::Result<Plan> {
    // Drop trailing separators / `.` before lstat: `link/` otherwise follows a
    // directory symlink on Unix even when using symlink_metadata.
    let root: PathBuf = root.components().collect();
    let metadata = fs::symlink_metadata(&root)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(io::Error::other(
            "the supplied folder must be a directory, not a symlink",
        ));
    }
    let root = root.canonicalize()?;
    let mut plan = Plan {
        root: root.clone(),
        candidates: Vec::new(),
        errors: Vec::new(),
        protected: Vec::new(),
        notes: Vec::new(),
        excludes: excludes.to_vec(),
        root_identity: Identity::new(&metadata),
    };
    let mut pending = vec![root.clone()];
    while let Some(path) = pending.pop() {
        if path != root && is_excluded(&root, &path, excludes) {
            continue;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                plan.errors.push(format!("{}: {error}", path.display()));
                continue;
            }
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            continue;
        }
        let mut matched = false;
        for rule in rules {
            if path == root && !rule.project {
                continue;
            }
            match rule.matches(&path) {
                Ok(false) => continue,
                Ok(true) => {
                    if rule.project {
                        if let Err(error) =
                            prepare_project(&mut plan, rule, &path, &metadata, tools)
                        {
                            plan.errors.push(format!("{}: {error}", path.display()));
                        }
                        // Project commands may contain other projects or artifact folders.
                        continue;
                    }
                    matched = true;
                    match measure(&root, &path, excludes) {
                        Ok(Some(bytes)) => {
                            let command = match tools.invocation(rule, &path) {
                                Ok(command) => command,
                                Err(error) => {
                                    plan.errors.push(format!("{}: {error}", path.display()));
                                    break;
                                }
                            };
                            plan.candidates.push(Candidate {
                                path: path.clone(),
                                bytes: Some(bytes),
                                rule: rule.clone(),
                                command,
                                identity: Identity::new(&metadata),
                            });
                        }
                        Ok(None) => plan.protected.push(path.clone()),
                        Err(error) => plan.errors.push(format!("{}: {error}", path.display())),
                    }
                    break;
                }
                Err(error) => {
                    plan.errors
                        .push(format!("{} (rule {}): {error}", path.display(), rule.id));
                    matched = true;
                    break;
                }
            }
        }
        // A matched artifact owns its entire subtree; never emit nested candidates.
        if !matched {
            if let Err(error) = queue_directories(&root, &path, excludes, &mut pending) {
                plan.errors.push(format!("{}: {error}", path.display()));
            }
        }
    }
    plan.candidates
        .sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    plan.protected.sort();
    plan.errors.sort();
    plan.notes.sort();
    Ok(plan)
}

fn prepare_project(
    plan: &mut Plan,
    rule: &Rule,
    path: &Path,
    metadata: &Metadata,
    tools: &Tools,
) -> io::Result<()> {
    let Some(command) = tools.invocation(rule, path).map_err(io::Error::other)? else {
        plan.notes.push(format!(
            "{} in {path:?}: cleanup tool unavailable; project skipped",
            rule.id
        ));
        return Ok(());
    };
    if project_protected(&plan.root, path, &plan.excludes)? {
        plan.protected.push(path.to_owned());
    } else {
        plan.candidates.push(Candidate {
            path: path.to_owned(),
            bytes: None,
            rule: rule.clone(),
            command: Some(command),
            identity: Identity::new(metadata),
        });
    }
    Ok(())
}

/// A project command cannot selectively preserve excluded outputs. Protect the
/// whole project if an explicit exclusion occurs inside it. VCS directories are
/// skipped: project commands must preserve their metadata themselves.
pub(crate) fn project_protected(
    root: &Path,
    project: &Path,
    excludes: &[PathBuf],
) -> io::Result<bool> {
    if is_excluded(root, project, excludes) {
        return Ok(true);
    }
    if excludes.is_empty() {
        return Ok(false);
    }
    let mut pending = vec![project.to_owned()];
    while let Some(path) = pending.pop() {
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if !metadata.is_dir() {
            return Err(io::Error::other(
                "project directory changed during exclusion check",
            ));
        }
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let path = entry.path();
            if is_excluded(root, &path, &[]) {
                continue;
            }
            if is_excluded(root, &path, excludes) {
                return Ok(true);
            }
            if entry.file_type()?.is_dir() {
                pending.push(path);
            }
        }
    }
    Ok(false)
}

fn queue_directories(
    root: &Path,
    path: &Path,
    excludes: &[PathBuf],
    pending: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        // file_type does not follow links and usually needs no metadata syscall.
        // Only directories can match a rule; ordinary files need no path buffer.
        if entry.file_type()?.is_dir() {
            let path = entry.path();
            if !is_excluded(root, &path, excludes) {
                pending.push(path);
            }
        }
    }
    Ok(())
}

/// None means the whole candidate is protected by a descendant exclusion.
pub(crate) fn measure(
    root: &Path,
    artifact: &Path,
    excludes: &[PathBuf],
) -> io::Result<Option<u64>> {
    let mut bytes = 0_u64;
    let mut pending = vec![artifact.to_owned()];
    while let Some(path) = pending.pop() {
        if is_excluded(root, &path, excludes) {
            return Ok(None);
        }
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            for entry in fs::read_dir(&path)? {
                let entry = entry?;
                let path = entry.path();
                // Excluded files and links also protect the entire artifact.
                if is_excluded(root, &path, excludes) {
                    return Ok(None);
                }
                let file_type = entry.file_type()?;
                if file_type.is_dir() {
                    // Recheck metadata when visiting the queued directory.
                    pending.push(path);
                } else if file_type.is_file() {
                    let metadata = entry.metadata()?;
                    if metadata.is_file() {
                        bytes = add_size(bytes, metadata.len())?;
                    } else if metadata.is_dir() {
                        // The file became a directory after reading its type.
                        pending.push(path);
                    }
                }
            }
        } else if metadata.is_file() {
            bytes = add_size(bytes, metadata.len())?;
        }
    }
    Ok(Some(bytes))
}

fn add_size(bytes: u64, size: u64) -> io::Result<u64> {
    bytes
        .checked_add(size)
        .ok_or_else(|| io::Error::other("size overflow"))
}
