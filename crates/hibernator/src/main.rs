//! Command-line program for hibernator. This version only watches.

#![forbid(unsafe_code)]

use clap::Parser;

/// Watch listed apps and the memory they compete for. This version only watches.
#[derive(Parser, Debug)]
#[command(name = "hibernator", version, about, long_about = None)]
struct Cli {}

fn main() {
    let _cli = Cli::parse();
}
