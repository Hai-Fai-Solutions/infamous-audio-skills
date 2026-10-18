//! Workspace automation. Run with `cargo xtask <command>`.

// A command line tool reports to the terminal.
#![allow(clippy::print_stdout)]

mod arch;
mod lints;
mod package;

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let command = std::env::args().nth(1);
    match command.as_deref() {
        Some("arch-check") => run_arch_check(),
        Some("package-plugins") => run_package_plugins(),
        Some("dist") => run_dist(),
        _ => {
            eprintln!("usage: cargo xtask arch-check");
            eprintln!(
                "       cargo xtask package-plugins [--profile <name>] [--out <dir>] \
                 [--include-test-fixtures]"
            );
            eprintln!("       cargo xtask dist [--profile <name>]");
            ExitCode::from(2)
        }
    }
}

/// `cargo xtask dist [--profile <name>]`: the shippable plugins plus the scan helper and the CLI,
/// all in `target/<profile>/`, so `target/<profile>/infamous-audio plugin list` works.
fn run_dist() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let profile = match args.as_slice() {
        [] => "release".to_owned(),
        [flag, value] if flag == "--profile" => value.clone(),
        _ => {
            eprintln!("usage: cargo xtask dist [--profile <name>]");
            return ExitCode::from(2);
        }
    };
    let result = package::package_plugins(&profile, None, false)
        .and_then(|bundles| package::build_tools(&profile).map(|()| bundles));
    match result {
        Ok(bundles) => {
            for bundle in &bundles {
                println!("packaged {}", bundle.display());
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("dist: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_arch_check() -> ExitCode {
    let workspace = match arch::load_workspace() {
        Ok(workspace) => workspace,
        Err(error) => {
            eprintln!("arch-check: {error}");
            return ExitCode::from(2);
        }
    };
    let mut problems: Vec<String> = arch::check(&workspace)
        .iter()
        .map(ToString::to_string)
        .collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    match lints::check(&root, &workspace) {
        Ok(found) => problems.extend(found),
        Err(error) => {
            eprintln!("arch-check: {error}");
            return ExitCode::from(2);
        }
    }
    if problems.is_empty() {
        println!("arch-check: ok");
        ExitCode::SUCCESS
    } else {
        for problem in &problems {
            eprintln!("arch-check: {problem}");
        }
        ExitCode::FAILURE
    }
}

/// The parsed `package-plugins` options: profile, output folder, and whether the test
/// fixtures may be packaged at all (they never are by default — tests are not shipped).
fn package_options() -> Result<(String, Option<PathBuf>, bool), String> {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let mut profile = String::from("release");
    let mut out: Option<PathBuf> = None;
    let mut include_test_fixtures = false;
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
            "--include-test-fixtures" => {
                include_test_fixtures = true;
                rest = tail;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok((profile, out, include_test_fixtures))
}

fn run_package_plugins() -> ExitCode {
    let (profile, out, include_test_fixtures) = match package_options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("package-plugins: {error}");
            eprintln!(
                "usage: cargo xtask package-plugins [--profile <name>] [--out <dir>] \
                 [--include-test-fixtures]"
            );
            return ExitCode::from(2);
        }
    };
    match package::package_plugins(&profile, out.as_deref(), include_test_fixtures) {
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
