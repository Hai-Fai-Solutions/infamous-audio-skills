//! Workspace automation. Run with `cargo xtask <command>`.

// A command line tool reports to the terminal.
#![allow(clippy::print_stdout)]

mod arch;
mod package;

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let command = std::env::args().nth(1);
    match command.as_deref() {
        Some("arch-check") => run_arch_check(),
        Some("package-plugins") => run_package_plugins(),
        _ => {
            eprintln!("usage: cargo xtask arch-check");
            eprintln!("       cargo xtask package-plugins [--profile <name>] [--out <dir>]");
            ExitCode::from(2)
        }
    }
}

fn run_arch_check() -> ExitCode {
    match arch::load_workspace().map(|ws| arch::check(&ws)) {
        Ok(violations) if violations.is_empty() => {
            println!("arch-check: ok");
            ExitCode::SUCCESS
        }
        Ok(violations) => {
            for violation in &violations {
                eprintln!("arch-check: {violation}");
            }
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("arch-check: {error}");
            ExitCode::from(2)
        }
    }
}

fn package_options() -> Result<(String, Option<PathBuf>), String> {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let mut profile = String::from("release");
    let mut out: Option<PathBuf> = None;
    let mut rest = args.as_slice();
    while let Some((flag, tail)) = rest.split_first() {
        match flag.as_str() {
            "--profile" => {
                let (value, next) = tail
                    .split_first()
                    .ok_or_else(|| "--profile needs a value".to_owned())?;
                profile = value.clone();
                rest = next;
            }
            "--out" => {
                let (value, next) = tail
                    .split_first()
                    .ok_or_else(|| "--out needs a value".to_owned())?;
                out = Some(PathBuf::from(value));
                rest = next;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok((profile, out))
}

fn run_package_plugins() -> ExitCode {
    let (profile, out) = match package_options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("package-plugins: {error}");
            eprintln!("usage: cargo xtask package-plugins [--profile <name>] [--out <dir>]");
            return ExitCode::from(2);
        }
    };
    match package::package_plugins(&profile, out.as_deref()) {
        Ok(bundles) => {
            for bundle in &bundles {
                println!("packaged {}", bundle.display());
            }
            if let Some(dir) = bundles.first().and_then(|bundle| bundle.parent()) {
                println!("wrote {}/manifest.json", dir.display());
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("package-plugins: {error}");
            ExitCode::FAILURE
        }
    }
}
