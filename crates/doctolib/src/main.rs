//! `doctolib`: CLI and MCP server for Doctolib.
//!
//! Unofficial, not affiliated with Doctolib.

use clap::Parser;

/// CLI and MCP server for Doctolib (unofficial).
#[derive(Debug, Parser)]
#[command(name = "doctolib", version, about)]
struct Cli {}

fn main() {
    let _cli = Cli::parse();
}
