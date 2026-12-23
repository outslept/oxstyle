//! Process entry point. All behavior lives in `oxstyle_cli::run` so tests and
//! embedders can pass arbitrary argument lists.

use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(oxstyle_cli::run(std::env::args_os()))
}
