//! waveq — query VCD/FST/GHW waveform dumps from the command line.
//!
//! Entry point for both the `waveq` binary and the integration tests:
//! [`run`] parses the CLI, dispatches to a command, prints the document and
//! returns the process exit code (`0` ok, `1` divergence, `2` usage/IO error).

pub mod cli;
pub mod clock;
pub mod cmd;
pub mod config;
pub mod expect;
pub mod format;
pub mod load;
pub mod output;
pub mod resolve;
pub mod sample;
pub mod script;
pub mod sides;
pub mod vcd;

use std::process::ExitCode;

/// Parse `std::env::args` and run.
pub fn main_entry() -> ExitCode {
    let cli = <cli::Cli as clap::Parser>::parse();
    run(cli)
}

pub fn run(cli: cli::Cli) -> ExitCode {
    // a corrupt dump can make wellen panic (e.g. an out-of-bounds index in a
    // malformed VCD); the 0/1/2 exit contract must hold even then, so turn a
    // panic into the documented usage/IO error instead of exit 101
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cmd::dispatch(cli)));
    match result {
        Ok(Ok(doc)) => ExitCode::from(doc.exit),
        Ok(Err(err)) => {
            eprintln!("waveq: {err:#}");
            ExitCode::from(2)
        }
        Err(_) => {
            eprintln!(
                "waveq: internal error while reading the dump (corrupt or unsupported file?)"
            );
            ExitCode::from(2)
        }
    }
}

/// Run with an explicit argument vector (used by tests).
pub fn run_args(args: &[String]) -> ExitCode {
    match <cli::Cli as clap::Parser>::try_parse_from(args) {
        Ok(cli) => run(cli),
        Err(err) => {
            let _ = err.print();
            ExitCode::from(2)
        }
    }
}
