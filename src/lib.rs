//! Discover development artifacts and explicitly execute a reviewed cleanup plan.
//!
//! Discovery never runs cleanup commands or deletes files. The caller decides
//! whether to pass the plan to [`clean::execute`]; the CLI defaults to dry run.
//!
//! ```no_run
//! use std::path::Path;
//! use artclean::{rules, scan};
//!
//! let rules = rules::builtins()?;
//! let plan = scan::discover(Path::new("projects"), &rules, &[])?;
//! for candidate in plan.candidates() {
//!     println!("{}: {:?} bytes", candidate.path().display(), candidate.bytes());
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![warn(missing_docs)]

pub mod clean;
pub mod cli;
pub mod rules;
pub mod scan;
pub mod tools;
