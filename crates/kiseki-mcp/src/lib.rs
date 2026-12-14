//! Model Context Protocol (MCP) server for Kiseki spell, world, shader authoring,
//! deterministic headless inspection, and live Kiseki Studio control.

pub mod guides;
pub mod inspect;
pub mod protocol;
pub mod studio_client;

use std::io::{self, BufRead, Write};

use thiserror::Error;

pub use guides::{GuideDoc, GuideTopic, all_guides, find_guide};
pub use inspect::{
    SpellInspectionReport, TimeSampleReport, ValidationDiagnostic, ValidationReport,
    WorkspaceAssetsReport, inspect_spell_simulation, list_workspace_assets, validate_dmk_source,
    validate_world_source,
};
pub use protocol::{HttpMcpResponse, HttpStudioBackend, MCP_PROTOCOL_VERSION, McpServer, StudioBackend};
pub use studio_client::{DEFAULT_STUDIO_BRIDGE_ADDR, studio_bridge_addr};

/// Errors returned by the `kiseki-mcp` stdio loop.
#[derive(Debug, Error)]
pub enum McpError {
    /// Failed reading from stdin or writing to stdout.
    #[error("MCP stdio I/O error: {0}")]
    Io(#[from] io::Error),
}

/// Runs the line-delimited JSON-RPC 2.0 MCP server on standard input/output until EOF.
pub fn run_stdio_server() -> Result<(), McpError> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    run_io_server(&McpServer::new(), stdin.lock(), stdout.lock())
}

/// Runs the line-delimited JSON-RPC 2.0 MCP server over arbitrary reader/writer streams.
pub fn run_io_server<B: StudioBackend, R: BufRead, W: Write>(
    server: &McpServer<B>,
    mut reader: R,
    mut writer: W,
) -> Result<(), McpError> {
    let mut line = String::new();
    loop {
        line.clear();
        let bytes = reader.read_line(&mut line)?;
        if bytes == 0 {
            break;
        }
        if let Some(response) = server.handle_line(&line) {
            writer.write_all(response.as_bytes())?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}
