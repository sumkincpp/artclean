//! Execute discovered cleanup actions after rechecking paths and exclusions.

use crate::scan::{Candidate, Identity, Plan, measure, project_protected};
use std::fs;
use std::io;
use std::path::{Component, PathBuf};

/// Successful cleanup targets, observed sizes, and failures from execution.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Absolute paths whose cleanup action completed successfully.
    pub cleaned: Vec<PathBuf>,
    /// Logical bytes removed, measured before and after each cleanup.
    pub bytes: u64,
    /// Successful project commands whose removed size cannot be measured.
    pub unknown_sizes: usize,
    /// Failures encountered while validating or cleaning targets.
    pub errors: Vec<String>,
}

/// Execute a plan, potentially deleting artifacts or running trusted commands.
///
/// The caller must obtain any required user confirmation. Discovery errors block
/// the whole plan; failures during cleanup are collected in [`Outcome::errors`]
/// while remaining candidates are attempted. Paths, markers, and exclusions are
/// rechecked before each action, but callers should pause concurrent builds.
pub fn execute(plan: &Plan) -> Outcome {
    let mut outcome = Outcome::default();
    if !plan.errors.is_empty() {
        outcome
            .errors
            .push("cleanup refused because discovery was incomplete".into());
        return outcome;
    }
    for candidate in &plan.candidates {
        match clean(plan, candidate) {
            Ok(bytes) => {
                outcome.cleaned.push(candidate.path.clone());
                match bytes {
                    Some(bytes) => outcome.bytes = outcome.bytes.saturating_add(bytes),
                    None => outcome.unknown_sizes += 1,
                }
            }
            Err(error) => outcome
                .errors
                .push(format!("{}: {error}", candidate.path.display())),
        }
    }
    outcome
}

fn validate(plan: &Plan, candidate: &Candidate) -> io::Result<()> {
    let root_metadata = fs::symlink_metadata(&plan.root)?;
    if !root_metadata.is_dir()
        || root_metadata.file_type().is_symlink()
        || !plan.root_identity.same_object(&root_metadata)
    {
        return Err(io::Error::other("scan root changed since discovery"));
    }
    let relative = candidate
        .path
        .strip_prefix(&plan.root)
        .map_err(|_| io::Error::other("candidate is outside the scan root"))?;
    if relative.as_os_str().is_empty() && !candidate.rule.project {
        return Err(io::Error::other("refusing to delete the scan root"));
    }
    let mut path = plan.root.clone();
    for component in relative.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(io::Error::other("invalid candidate path"));
        }
        path.push(component);
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(io::Error::other(
                "candidate or ancestor is no longer a real directory",
            ));
        }
    }
    let metadata = fs::symlink_metadata(&candidate.path)?;
    let unchanged = if candidate.rule.project {
        candidate.identity.same_object(&metadata)
    } else {
        Identity::new(&metadata) == candidate.identity
    };
    if !unchanged {
        return Err(io::Error::other(
            "candidate changed since discovery; scan again",
        ));
    }
    if !candidate.rule.matches(&candidate.path)? {
        return Err(io::Error::other("artifact markers changed since discovery"));
    }
    Ok(())
}

fn clean(plan: &Plan, candidate: &Candidate) -> io::Result<Option<u64>> {
    validate(plan, candidate)?;
    if candidate.rule.project {
        if project_protected(&plan.root, &candidate.path, &plan.excludes)? {
            return Err(io::Error::other("project contains an excluded path"));
        }
        validate(plan, candidate)?;
        candidate
            .command
            .as_ref()
            .ok_or_else(|| io::Error::other("project cleanup command unavailable"))?
            .run()
            .map_err(io::Error::other)?;
        return Ok(None);
    }
    // Recheck exclusions, including ones added inside an artifact since discovery.
    let bytes = measure(&plan.root, &candidate.path, &plan.excludes)?
        .ok_or_else(|| io::Error::other("candidate contains an excluded path"))?;
    validate(plan, candidate)?;
    if let Some(command) = &candidate.command {
        command.run().map_err(io::Error::other)?;
        let after = match fs::symlink_metadata(&candidate.path) {
            Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
                measure(&plan.root, &candidate.path, &plan.excludes)?
                    .ok_or_else(|| io::Error::other("candidate contains an excluded path"))?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
            Err(error) => return Err(error),
            _ => {
                return Err(io::Error::other(
                    "command replaced the artifact with a non-directory",
                ));
            }
        };
        Ok(Some(bytes.saturating_sub(after)))
    } else {
        fs::remove_dir_all(&candidate.path)?;
        Ok(Some(bytes))
    }
}
