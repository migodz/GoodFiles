//! Started by MCP applications.

use gf_mcp_server::{app::App, protocol};
use std::io::{self, IsTerminal};
use std::process::ExitCode;
use std::sync::Arc;

fn main() -> ExitCode {
    let input = io::stdin();
    if input.is_terminal() {
        eprintln!(
            "This program connects an MCP application to GoodFiles. Enter its path as the command \
             of an MCP server in that application."
        );
    }
    let result =
        App::installed().and_then(|app| protocol::serve(input.lock(), io::stdout(), Arc::new(app)));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("goodfiles-mcp: {error}");
            ExitCode::FAILURE
        }
    }
}
