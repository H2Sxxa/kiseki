//! Binary entry point for `kiseki-mcp` (stdio Model Context Protocol server).

fn main() {
    if let Err(err) = kiseki_mcp::run_stdio_server() {
        eprintln!("kiseki-mcp error: {err}");
        std::process::exit(1);
    }
}
