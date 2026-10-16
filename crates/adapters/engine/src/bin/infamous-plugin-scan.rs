//! Helper process that reads the plugin descriptors of one CLAP bundle.
//!
//! `infamous-plugin-scan <bundle>` prints a `ScanReport` as one line of JSON and exits 0, or
//! prints the reason on stderr and exits 1. Some plugins crash when loaded; running the scan in
//! its own process keeps the application alive when that happens.

// A command line tool reports to the terminal.
#![allow(clippy::print_stdout)]

use std::path::Path;
use std::process::ExitCode;

use infamous_adapter_engine::scan_bundle;

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("usage: infamous-plugin-scan <bundle>");
        return ExitCode::from(2);
    };
    match scan_bundle(Path::new(&path)) {
        Ok(report) => match serde_json::to_string(&report) {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("cannot encode the report: {error}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
