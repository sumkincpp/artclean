use artclean::{clean, cli, rules, scan};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("artclean: {error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<u8, String> {
    let options = match cli::parse(std::env::args_os().skip(1))? {
        cli::Command::Help => {
            print!("{}", cli::HELP);
            return Ok(0);
        }
        cli::Command::Version => {
            println!("artclean {}", env!("CARGO_PKG_VERSION"));
            return Ok(0);
        }
        cli::Command::Run(options) => options,
    };
    let started = Instant::now();
    let code = execute(options)?;
    writeln!(
        io::stdout().lock(),
        "Elapsed: {} ms",
        started.elapsed().as_millis()
    )
    .map_err(|error| error.to_string())?;
    Ok(code)
}

fn execute(options: cli::Options) -> Result<u8, String> {
    let mut rules = rules::builtins()?;
    if let Some(config) = &options.config {
        rules::load(config, &mut rules)?;
    }
    rules::select(&mut rules, options.rules.as_deref())?;
    let plan = match scan::discover(&options.root, &rules, &options.exclude) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("artclean: {}: {error}", options.root.display());
            return Ok(1);
        }
    };
    // Finish and flush the report before any deletion. Broken output aborts cleanup.
    {
        let mut out = io::stdout().lock();
        write_report(&mut out, &plan, &options).map_err(|error| error.to_string())?;
        out.flush().map_err(|error| error.to_string())?;
    }
    for path in plan.protected() {
        eprintln!("artclean: protected {:?}: contains an excluded path", path);
    }
    for note in plan.notes() {
        eprintln!("artclean: {note}");
    }
    for error in plan.errors() {
        eprintln!("artclean: {error}");
    }
    if options.delete {
        if !plan.errors().is_empty() {
            eprintln!("artclean: cleanup refused because discovery was incomplete");
            return Ok(1);
        }
        if !plan.candidates().is_empty() && !options.yes {
            let stdin = io::stdin();
            if !stdin.is_terminal() {
                return Err("--delete requires an interactive terminal; use --delete --yes to skip confirmation".into());
            }
            if !confirm(
                &mut stdin.lock(),
                &mut io::stdout().lock(),
                plan.candidates().len(),
            )
            .map_err(|error| error.to_string())?
            {
                println!("Cancelled; no changes made.");
                return Ok(0);
            }
        }
        let outcome = clean::execute(&plan);
        for path in &outcome.cleaned {
            println!("Cleaned {}", relative_path(plan.root(), path));
        }
        println!(
            "Cleaned {} cleanup target{} · {}",
            outcome.cleaned.len(),
            if outcome.cleaned.len() == 1 { "" } else { "s" },
            total_size(u128::from(outcome.bytes), outcome.unknown_sizes, "observed")
        );
        for error in &outcome.errors {
            eprintln!("artclean: {error}");
        }
        Ok(u8::from(!outcome.errors.is_empty()))
    } else {
        Ok(u8::from(!plan.errors().is_empty()))
    }
}

fn write_report(out: &mut impl Write, plan: &scan::Plan, options: &cli::Options) -> io::Result<()> {
    writeln!(
        out,
        "{}: {}\n",
        if options.delete {
            "Cleanup plan"
        } else {
            "Dry run"
        },
        display_path(plan.root())
    )?;
    let rows: Vec<_> = plan
        .candidates()
        .iter()
        .map(|candidate| {
            (
                candidate
                    .bytes()
                    .map(|bytes| format_size(u128::from(bytes)))
                    .unwrap_or_else(|| "unknown".into()),
                relative_path(plan.root(), candidate.path()),
                candidate,
            )
        })
        .collect();
    let size_width = rows
        .iter()
        .map(|(size, _, _)| size.len())
        .max()
        .unwrap_or(0)
        .max(4);
    let path_width = rows
        .iter()
        .map(|(_, path, _)| path.chars().count())
        .max()
        .unwrap_or(0)
        .max(6);
    if !rows.is_empty() {
        writeln!(
            out,
            "  {:>size_width$}  {:path_width$}  RULE",
            "SIZE", "FOLDER"
        )?;
        for (size, path, candidate) in &rows {
            writeln!(
                out,
                "  {size:>size_width$}  {path:path_width$}  {}",
                candidate.rule().id
            )?;
            if options.verbose {
                write!(out, "    ")?;
                if let Some(bytes) = candidate.bytes() {
                    write!(out, "{bytes} bytes; ")?;
                }
                writeln!(out, "{}", candidate.reason())?;
            }
        }
        writeln!(out)?;
    }
    let bytes = plan
        .candidates()
        .iter()
        .filter_map(|candidate| candidate.bytes().map(u128::from))
        .sum();
    let unknown = plan
        .candidates()
        .iter()
        .filter(|candidate| candidate.bytes().is_none())
        .count();
    writeln!(
        out,
        "{} cleanup target{} · {}",
        rows.len(),
        if rows.len() == 1 { "" } else { "s" },
        total_size(bytes, unknown, "estimated")
    )?;
    if !options.delete {
        writeln!(out, "No changes made. Run with --delete to clean.")?;
    }
    Ok(())
}

fn confirm(input: &mut impl BufRead, out: &mut impl Write, count: usize) -> io::Result<bool> {
    write!(
        out,
        "Clean {}? [y/N] ",
        if count == 1 {
            "this 1 target".into()
        } else {
            format!("these {count} targets")
        }
    )?;
    out.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    let answer = answer.trim();
    Ok(answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes"))
}

fn relative_path(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    display_path(if relative.as_os_str().is_empty() {
        Path::new(".")
    } else {
        relative
    })
}

fn display_path(path: &Path) -> String {
    match path.to_str() {
        Some(path) if !path.chars().any(char::is_control) => path.to_owned(),
        _ => format!("{path:?}"),
    }
}

fn total_size(bytes: u128, unknown: usize, label: &str) -> String {
    if unknown == 0 {
        return format!("{} {label}", format_size(bytes));
    }
    format!(
        "{} {label} + {unknown} unknown size{}",
        format_size(bytes),
        if unknown == 1 { "" } else { "s" }
    )
}

fn format_size(bytes: u128) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB", "ZiB", "YiB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < units.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    format!("{size:.2} {}", units[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_requires_an_explicit_yes() {
        for (answer, expected) in [
            ("y\n", true),
            ("YES\r\n", true),
            (" yes \n", true),
            ("\n", false),
            ("n\n", false),
            ("anything\n", false),
            ("", false),
        ] {
            let mut output = Vec::new();
            assert_eq!(
                confirm(&mut answer.as_bytes(), &mut output, 4).unwrap(),
                expected
            );
            assert_eq!(
                String::from_utf8(output).unwrap(),
                "Clean these 4 targets? [y/N] "
            );
        }
    }

    #[test]
    fn failed_prompt_flush_does_not_read_confirmation() {
        struct BrokenOutput;
        impl Write for BrokenOutput {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                Ok(data.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(io::Error::from(io::ErrorKind::BrokenPipe))
            }
        }
        let mut input = io::Cursor::new(b"yes\n");
        assert!(confirm(&mut input, &mut BrokenOutput, 1).is_err());
        assert_eq!(input.position(), 0);
    }
}
