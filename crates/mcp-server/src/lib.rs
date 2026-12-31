//! `goodfiles-mcp.exe`: MCP over standard input and output on one side, the running
//! application on the other.

pub mod app;
pub mod installation;
mod launch;
pub mod pipe;
pub mod protocol;
pub mod tools;
pub mod wire;
