// SPDX-License-Identifier: GPL-2.0-only

//! Prints a readable timeline of a session recording.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = std::io::stdout().lock();
    std::process::exit(pixelee_recorder::summary::run(&args, &mut out));
}
