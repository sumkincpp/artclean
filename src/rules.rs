//! Parse declarative rules and match directory names and real marker paths.
//!
//! Configuration is explicit, limited to 1 MiB, and rejects unknown fields.
//! Cleanup commands are trusted executables; they are not sandboxed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

const MAX_CONFIG: u64 = 1024 * 1024;

/// A trusted cleanup command, executed directly without shell interpolation.
#[derive(Clone, Debug)]
pub struct Command {
    /// Single executable name to resolve on `PATH`.
    pub binary: String,
    /// Literal arguments or whole `{path}` / `{parent}` placeholders.
    pub args: Vec<String>,
    /// Environment overrides, supporting the same whole-value placeholders.
    pub env: BTreeMap<String, String>,
}

/// All populated predicates must match. Alternatives within `any_*` use OR.
#[derive(Clone, Debug, Default)]
pub struct Rule {
    /// Unique name used by the CLI's rule filter and report.
    pub id: String,
    /// Project rules run a command in the matched folder and never remove it.
    pub project: bool,
    /// Optional cleanup command; project rules must provide one.
    pub command: Option<Command>,
    /// Allowed final directory names; empty accepts any name.
    pub directory_names: Vec<String>,
    /// Files that must all exist in the matched folder's parent.
    pub parent_markers: Vec<String>,
    /// Files that must all exist inside the matched folder.
    pub required_files: Vec<String>,
    /// Directories that must all exist inside the matched folder.
    pub required_directories: Vec<String>,
    /// At least one of these files must exist, unless the list is empty.
    pub any_files: Vec<String>,
    /// At least one of these directories must exist, unless the list is empty.
    pub any_directories: Vec<String>,
}

/// Parse the bundled rules, returning an error if their configuration is invalid.
pub fn builtins() -> Result<Vec<Rule>, String> {
    let mut rules = Vec::new();
    parse(include_str!("../rules/builtin.toml"), &mut rules)
        .map_err(|error| format!("built-in rules: {error}"))?;
    Ok(rules)
}

/// Reject empty, absolute, parent-traversing, or backslash-containing paths.
pub fn validate_relative(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty()
        || !path.components().all(|c| matches!(c, Component::Normal(_)))
        || path.to_string_lossy().contains('\\')
    {
        return Err(format!(
            "expected a relative path without '.' or '..': {}",
            path.display()
        ));
    }
    Ok(())
}

/// Inspect each component without following links, including marker ancestors.
pub(crate) fn marker(base: &Path, relative: &str, directory: bool) -> io::Result<bool> {
    let mut path = base.to_owned();
    let mut parts = Path::new(relative).components().peekable();
    while let Some(part) = parts.next() {
        path.push(part.as_os_str());
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        if metadata.file_type().is_symlink() {
            return Ok(false);
        }
        if parts.peek().is_none() {
            return Ok(if directory {
                metadata.is_dir()
            } else {
                metadata.is_file()
            });
        }
        if !metadata.is_dir() {
            return Ok(false);
        }
    }
    Ok(false)
}

fn all_markers(base: &Path, paths: &[String], directory: bool) -> io::Result<bool> {
    for path in paths {
        if !marker(base, path, directory)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn any_marker(base: &Path, paths: &[String], directory: bool) -> io::Result<bool> {
    if paths.is_empty() {
        return Ok(true);
    }
    for path in paths {
        if marker(base, path, directory)? {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Rule {
    /// Test every populated predicate without following marker symlinks.
    ///
    /// Returns an error on filesystem inspection failures other than absence.
    pub fn matches(&self, path: &Path) -> io::Result<bool> {
        if !self.directory_names.is_empty()
            && !self
                .directory_names
                .iter()
                .any(|name| path.file_name() == Some(name.as_ref()))
        {
            return Ok(false);
        }
        Ok(
            all_markers(path.parent().unwrap_or(path), &self.parent_markers, false)?
                && all_markers(path, &self.required_files, false)?
                && any_marker(path, &self.any_files, false)?
                && all_markers(path, &self.required_directories, true)?
                && any_marker(path, &self.any_directories, true)?,
        )
    }

    /// Describe the predicates used to identify a matching folder.
    pub fn reason(&self) -> String {
        let mut reasons = Vec::new();
        if !self.directory_names.is_empty() {
            reasons.push(format!("directory name in {:?}", self.directory_names));
        }
        for (label, values) in [
            ("parent files", &self.parent_markers),
            ("files", &self.required_files),
            ("directories", &self.required_directories),
            ("any file", &self.any_files),
            ("any directory", &self.any_directories),
        ] {
            if !values.is_empty() {
                if values.len() > 8 {
                    reasons.push(format!("{label}: {} entries", values.len()));
                } else {
                    reasons.push(format!("{label}: {values:?}"));
                }
            }
        }
        reasons.join("; ")
    }
}

/// Append rules from a UTF-8 TOML file, leaving `rules` unchanged on failure.
///
/// Returns an error for unreadable files, invalid rules, duplicate IDs, or input
/// exceeding 1 MiB. Commands in the file must be trusted by the caller.
pub fn load(path: &Path, rules: &mut Vec<Rule>) -> Result<(), String> {
    let mut contents = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_CONFIG + 1).read_to_string(&mut contents))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    parse(&contents, rules)
}

fn parse(contents: &str, rules: &mut Vec<Rule>) -> Result<(), String> {
    if contents.len() as u64 > MAX_CONFIG {
        return Err("configuration exceeds 1 MiB".into());
    }
    let value: toml::Table = contents
        .parse()
        .map_err(|error| format!("invalid TOML: {error}"))?;
    parse_config(value, rules)
}

fn strings(table: &toml::Table, key: &str) -> Result<Vec<String>, String> {
    let Some(value) = table.get(key) else {
        return Ok(Vec::new());
    };
    let array = value
        .as_array()
        .ok_or_else(|| format!("{key} must be an array of strings"))?;
    array
        .iter()
        .map(|value| {
            let value = value
                .as_str()
                .ok_or_else(|| format!("{key} must contain only strings"))?;
            validate_relative(Path::new(value))?;
            if key == "directory_names"
                && (value.contains('/') || Path::new(value).components().count() != 1)
            {
                return Err("directory_names must contain single directory names".into());
            }
            Ok(value.to_owned())
        })
        .collect()
}

fn parse_config(table: toml::Table, rules: &mut Vec<Rule>) -> Result<(), String> {
    if table.keys().any(|key| key != "rules") {
        return Err("unknown configuration field; expected [[rules]]".into());
    }
    let entries = table
        .get("rules")
        .and_then(toml::Value::as_array)
        .ok_or("configuration must contain [[rules]]")?;
    let mut ids: BTreeSet<_> = rules.iter().map(|rule| rule.id.as_str()).collect();
    let mut additional = Vec::new();
    for entry in entries {
        let entry = entry.as_table().ok_or("each rule must be a table")?;
        for key in entry.keys() {
            if ![
                "id",
                "project",
                "command",
                "directory_names",
                "parent_markers",
                "required_files",
                "required_directories",
                "any_files",
                "any_directories",
            ]
            .contains(&key.as_str())
            {
                return Err(format!("unknown rule field: {key}"));
            }
        }
        let id = entry
            .get("id")
            .and_then(toml::Value::as_str)
            .ok_or("rule requires a string id")?;
        if id.is_empty()
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err(format!("invalid rule id: {id:?}"));
        }
        if !ids.insert(id) {
            return Err(format!("duplicate rule id: {id}"));
        }
        let rule = Rule {
            id: id.into(),
            project: entry.get("project").map_or(Ok(false), |value| {
                value.as_bool().ok_or("project must be a boolean")
            })?,
            command: entry.get("command").map(parse_command).transpose()?,
            directory_names: strings(entry, "directory_names")?,
            parent_markers: strings(entry, "parent_markers")?,
            required_files: strings(entry, "required_files")?,
            required_directories: strings(entry, "required_directories")?,
            any_files: strings(entry, "any_files")?,
            any_directories: strings(entry, "any_directories")?,
        };
        if rule.project && rule.command.is_none() {
            return Err("project rules require a command".into());
        }
        let has_internal_marker = !rule.required_files.is_empty()
            || !rule.required_directories.is_empty()
            || !rule.any_files.is_empty()
            || !rule.any_directories.is_empty();
        if !has_internal_marker
            && (rule.directory_names.is_empty() || rule.parent_markers.is_empty())
        {
            return Err(format!(
                "rule {id:?} needs an internal marker or directory_names together with parent_markers"
            ));
        }
        additional.push(rule);
    }
    rules.extend(additional);
    Ok(())
}

fn command_value(value: &toml::Value) -> Result<String, String> {
    let value = value
        .as_str()
        .ok_or("command arguments and environment values must be strings")?;
    if value.contains('\0') {
        return Err("command values cannot contain NUL".into());
    }
    if value.contains(['{', '}']) && !matches!(value, "{path}" | "{parent}") {
        return Err("commands support only whole {path} and {parent} placeholders".into());
    }
    Ok(value.to_owned())
}

fn parse_command(value: &toml::Value) -> Result<Command, String> {
    let table = value.as_table().ok_or("command must be a table")?;
    if let Some(key) = table
        .keys()
        .find(|key| !["binary", "args", "env"].contains(&key.as_str()))
    {
        return Err(format!("unknown command field: {key}"));
    }
    let binary = table
        .get("binary")
        .and_then(toml::Value::as_str)
        .ok_or("command requires binary")?;
    if binary.is_empty() || binary == "." || binary == ".." || binary.contains(['/', '\\', '\0']) {
        return Err("command binary must be a single executable name on PATH".into());
    }
    let args = table
        .get("args")
        .and_then(toml::Value::as_array)
        .ok_or("command requires an args array")?
        .iter()
        .map(command_value)
        .collect::<Result<_, _>>()?;
    let mut env = BTreeMap::new();
    if let Some(value) = table.get("env") {
        for (key, value) in value.as_table().ok_or("command env must be a table")? {
            if key.is_empty() || key.contains(['=', '\0']) {
                return Err("invalid command environment name".into());
            }
            env.insert(key.clone(), command_value(value)?);
        }
    }
    Ok(Command {
        binary: binary.to_owned(),
        args,
        env,
    })
}

/// Keep only the requested IDs, or all rules when `only` is absent.
///
/// Unknown IDs return an error before changing the rule list.
pub fn select(rules: &mut Vec<Rule>, only: Option<&[String]>) -> Result<(), String> {
    if let Some(ids) = only {
        for id in ids {
            if !rules.iter().any(|rule| &rule.id == id) {
                return Err(format!("unknown rule ID: {id}"));
            }
        }
        rules.retain(|rule| ids.contains(&rule.id));
    }
    Ok(())
}

/// Match VCS metadata, excluded names, or root-relative excluded subtrees.
pub fn is_excluded(root: &Path, path: &Path, excludes: &[PathBuf]) -> bool {
    let relative = path.strip_prefix(root).unwrap_or(path);
    path.file_name()
        .is_some_and(|name| [".git", ".hg", ".svn"].iter().any(|v| name == *v))
        || excludes.iter().any(|exclude| {
            if exclude.components().count() == 1 {
                path.file_name() == exclude.file_name()
            } else {
                relative.starts_with(exclude)
            }
        })
}
