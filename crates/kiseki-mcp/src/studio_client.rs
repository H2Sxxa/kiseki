//! Minimal stdlib-only HTTP/1.1 loopback client for Kiseki Studio's live bridge.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::Value;

/// Default loopback address where Kiseki Studio's live control bridge listens.
pub const DEFAULT_STUDIO_BRIDGE_ADDR: &str = "127.0.0.1:47321";

const CONNECT_TIMEOUT: Duration = Duration::from_millis(600);
const IO_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_RESPONSE_BYTES: usize = 512 * 1024;

/// Resolves the target Studio bridge address from `KISEKI_STUDIO_BRIDGE_ADDR` or the default.
pub fn studio_bridge_addr() -> String {
    std::env::var("KISEKI_STUDIO_BRIDGE_ADDR")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_STUDIO_BRIDGE_ADDR.to_owned())
}

/// Sends a `GET` request to Kiseki Studio's loopback bridge and parses the JSON body.
pub fn get_json(addr: &str, path: &str) -> Result<Value, String> {
    request_json(addr, "GET", path, None)
}

/// Sends a `POST` request with a JSON body to Kiseki Studio's loopback bridge and parses the JSON response.
pub fn post_json(addr: &str, path: &str, body: &Value) -> Result<Value, String> {
    let payload = serde_json::to_string(body)
        .map_err(|err| format!("failed to serialize Studio request body: {err}"))?;
    request_json(addr, "POST", path, Some(&payload))
}

fn request_json(
    addr: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<Value, String> {
    let socket_addr: SocketAddr = addr
        .parse()
        .map_err(|err| format!("invalid Studio bridge address '{addr}': {err}"))?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, CONNECT_TIMEOUT).map_err(|err| {
        format!(
            "Kiseki Studio live bridge is not reachable at {addr} ({err}). \
             Launch Kiseki Studio (or set KISEKI_STUDIO_BRIDGE_ADDR) to use live Studio tools."
        )
    })?;
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    let body_bytes = body.map_or(&[][..], str::as_bytes);
    let header = format!(
        "{method} {path} HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body_bytes.len()
    );
    let mut wire = Vec::with_capacity(header.len() + body_bytes.len());
    wire.extend_from_slice(header.as_bytes());
    wire.extend_from_slice(body_bytes);

    stream
        .write_all(&wire)
        .and_then(|()| stream.flush())
        .map_err(|err| format!("failed to write request to Kiseki Studio ({addr}): {err}"))?;

    let mut raw = Vec::new();
    stream
        .take(MAX_RESPONSE_BYTES as u64)
        .read_to_end(&mut raw)
        .map_err(|err| format!("failed to read response from Kiseki Studio ({addr}): {err}"))?;

    let split_idx = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "malformed HTTP response from Kiseki Studio".to_owned())?;
    let header_text = std::str::from_utf8(&raw[..split_idx])
        .map_err(|_| "non-UTF-8 HTTP header from Kiseki Studio".to_owned())?;
    let status_code = parse_status_code(header_text)?;
    let body_slice = &raw[split_idx + 4..];

    let json: Value = serde_json::from_slice(body_slice).map_err(|err| {
        let preview = String::from_utf8_lossy(body_slice);
        format!("invalid JSON from Kiseki Studio (HTTP {status_code}): {err} ({preview})")
    })?;

    if status_code >= 400 {
        let msg = json
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("request failed");
        return Err(format!("Kiseki Studio returned HTTP {status_code}: {msg}"));
    }

    Ok(json)
}

fn parse_status_code(header_text: &str) -> Result<u16, String> {
    let status_line = header_text
        .lines()
        .next()
        .ok_or_else(|| "empty HTTP status line from Kiseki Studio".to_owned())?;
    let code_str = status_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| format!("malformed HTTP status line: '{status_line}'"))?;
    code_str
        .parse::<u16>()
        .map_err(|_| format!("invalid HTTP status code: '{code_str}'"))
}
