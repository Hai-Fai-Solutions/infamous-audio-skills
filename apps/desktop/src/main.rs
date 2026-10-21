//! `infamous-audio-desktop`.

use std::process::ExitCode;

fn main() -> ExitCode {
    match infamous_desktop::run(std::env::args_os()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
