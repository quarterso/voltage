//! `quarter-mcp`: the Quarter MCP server over stdio.
//!
//! Usage: quarter-mcp [--root DIR] [--quarter PATH] [--plans]
//!   --root DIR       only read files inside DIR (relative paths start there)
//!   --quarter PATH   the quarter CLI to run (else QUARTER_BIN, else the first quarter-cli on PATH)
//!   --plans          list the write tools too; they still only return plans

use std::io::{stdin, stdout};
use std::process::ExitCode;

use quarter_engine::process::Found;
use quarter_mcp::{engine_tools, Confine, Server};

fn main() -> ExitCode {
    let mut root = None;
    let mut program = None;
    let mut plans = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => root = args.next(),
            "--quarter" => program = args.next(),
            "--plans" => plans = true,
            "-h" | "--help" => {
                println!("usage: quarter-mcp [--root DIR] [--quarter PATH] [--plans]");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("quarter-mcp: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let confine = match root {
        Some(r) => match Confine::to(r) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("quarter-mcp: {e}");
                return ExitCode::from(2);
            }
        },
        None => Confine::default(),
    };
    let mut registry = engine_tools(Found::new(program), confine);
    if plans {
        registry.enable_writes();
    }
    let server = Server::new(registry);
    match server.serve(stdin().lock(), stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("quarter-mcp: {e}");
            ExitCode::from(2)
        }
    }
}
