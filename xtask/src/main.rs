//! Workspace automation. Run with `cargo xtask <command>`.

// A command line tool reports to the terminal.
#![allow(clippy::print_stdout)]

mod arch;

use std::process::ExitCode;

fn main() -> ExitCode {
    let command = std::env::args().nth(1);
    match command.as_deref() {
        Some("arch-check") => run_arch_check(),
        _ => {
            eprintln!("usage: cargo xtask arch-check");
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
