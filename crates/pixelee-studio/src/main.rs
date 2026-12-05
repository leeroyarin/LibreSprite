// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    match pixelee_studio::run(std::env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pixelee-studio: {error}");
            ExitCode::FAILURE
        }
    }
}
