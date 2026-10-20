//! Every ui-kit widget in one window, in either theme.
//!
//! `cargo run -p infamous-gallery [-- --light] [-- --smoke-test | --seconds N]`; `--smoke-test`
//! closes the window after two seconds so CI can run it under Xvfb.

use infamous_gallery::build_gallery;
use infamous_gallery::options::Options;
use vizia::prelude::*;

/// The exit code a bad command line or a gallery that cannot be built produces.
const FAILURE: i32 = 2;

fn main() -> Result<(), ApplicationError> {
    // The arguments after the program name: every one of them must be a flag the gallery
    // knows, so a typo is reported instead of quietly doing nothing.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match Options::parse(&args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            eprintln!("usage: infamous-gallery [--light] [--smoke-test | --seconds N]");
            std::process::exit(FAILURE);
        }
    };

    Application::new(move |cx| {
        if let Err(error) = build_gallery(cx, &options) {
            eprintln!("{error}");
            std::process::exit(FAILURE);
        }
    })
    .title("ui-kit gallery")
    .inner_size((900, 640))
    .run()
}
