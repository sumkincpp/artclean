use std::ffi::OsString;
use std::path::PathBuf;

pub const HELP: &str = "artclean — find and clean development artifacts

Usage: artclean <folder> [OPTIONS]

Options:
  --delete             Clean after interactive confirmation (default: dry run)
  -y, --yes            Skip confirmation; requires --delete
  --dry-run            Explicitly select dry run; conflicts with --delete
  --rules RULES        Comma-separated rule names
  --verbose            Show match explanations and exact byte counts
  --exclude PATH       Protect a name or root-relative path; repeatable
  --config FILE        Load additional declarative TOML rules
  -h, --help           Show this help
  -V, --version        Show version

Symbolic links are skipped. The supplied folder itself is never deleted.
";

#[derive(Debug)]
pub struct Options {
    pub root: PathBuf,
    pub delete: bool,
    pub yes: bool,
    pub verbose: bool,
    pub rules: Option<Vec<String>>,
    pub exclude: Vec<PathBuf>,
    pub config: Option<PathBuf>,
}

#[derive(Debug)]
pub enum Command {
    Run(Options),
    Help,
    Version,
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut args = args.into_iter();
    let mut root = None;
    let mut delete = false;
    let mut yes = false;
    let mut verbose = false;
    let mut dry_run = false;
    let mut rules = None;
    let mut exclude = Vec::new();
    let mut config = None;
    let mut positional = false;
    while let Some(arg) = args.next() {
        if !positional {
            match arg.to_str() {
                Some("-h" | "--help") => return Ok(Command::Help),
                Some("-V" | "--version") => return Ok(Command::Version),
                Some("--") => {
                    positional = true;
                    continue;
                }
                Some("--delete") => {
                    delete = true;
                    continue;
                }
                Some("-y" | "--yes") => {
                    yes = true;
                    continue;
                }
                Some("--verbose") => {
                    verbose = true;
                    continue;
                }
                Some("--dry-run") => {
                    dry_run = true;
                    continue;
                }
                Some("--rules") => {
                    if rules.is_some() {
                        return Err("--rules may only be supplied once".into());
                    }
                    let value = args.next().ok_or("--rules requires rule names")?;
                    let value = value
                        .into_string()
                        .map_err(|_| "rule names must be UTF-8")?;
                    let names: Vec<_> = value.split(',').map(str::to_owned).collect();
                    if names.iter().any(String::is_empty) {
                        return Err("--rules requires nonempty, comma-separated rule names".into());
                    }
                    rules = Some(names);
                    continue;
                }
                Some("--exclude") => {
                    let path = PathBuf::from(args.next().ok_or("--exclude requires a path")?);
                    crate::rules::validate_relative(&path)?;
                    exclude.push(path);
                    continue;
                }
                Some("--config") => {
                    if config.is_some() {
                        return Err("--config may only be supplied once".into());
                    }
                    config = Some(PathBuf::from(
                        args.next().ok_or("--config requires a file")?,
                    ));
                    continue;
                }
                Some(flag) if flag.starts_with('-') => {
                    return Err(format!(
                        "unknown option {flag:?}; use -- before a folder starting with '-'"
                    ));
                }
                _ => {}
            }
        }
        if root.replace(PathBuf::from(arg)).is_some() {
            return Err("expected exactly one folder".into());
        }
    }
    if delete && dry_run {
        return Err("--delete and --dry-run cannot be combined".into());
    }
    if yes && !delete {
        return Err("--yes requires --delete".into());
    }
    Ok(Command::Run(Options {
        root: root.ok_or("missing folder; see --help")?,
        delete,
        yes,
        verbose,
        rules,
        exclude,
        config,
    }))
}
