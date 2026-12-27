//! Zero-dependency stdio MCP (Model Context Protocol, JSON-RPC 2.0) bridge binary (`ff-mcp`).
//!
//! Forwards newline-delimited JSON-RPC 2.0 requests from stdin to the running studio's
//! Streamable HTTP MCP endpoint (`FF_API_URL`, default `http://127.0.0.1:7420/mcp`)
//! and writes each JSON-RPC response line to stdout.

use std::io::{self, BufRead, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::{json, Value};

fn parse_http_url(url: &str) -> (String, u16, String) {
    let trimmed = url.trim().trim_start_matches("http://");
    let (host_port, path) = match trimmed.find('/') {
        Some(idx) => (&trimmed[..idx], trimmed[idx..].to_string()),
        None => (trimmed, "/mcp".to_string()),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(7420)),
        None => (host_port.to_string(), 7420),
    };
    (host, port, path)
}

fn post_json(host: &str, port: u16, path: &str, body: &str) -> Result<String, String> {
    let mut stream =
        TcpStream::connect((host, port)).map_err(|e| format!("Cannot connect to {}:{}: {}", host, port, e))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let req = format!(
        "POST {} HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        path,
        host,
        port,
        body.len(),
        body
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Write error: {}", e))?;

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("Read error: {}", e))?;

    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
        Ok(String::from_utf8_lossy(&raw[pos + 4..]).trim().to_string())
    } else {
        Err("Malformed HTTP response from studio".into())
    }
}

fn main() {
    let url = std::env::var("FF_API_URL").unwrap_or_else(|_| "http://127.0.0.1:7420/mcp".into());
    let (host, port, path) = parse_http_url(&url);

    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req_val: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Invalid JSON: {}", e) }
                });
                let _ = writeln!(stdout, "{}", err);
                let _ = stdout.flush();
                continue;
            }
        };

        // JSON-RPC notifications (no "id" field) do not require a stdout reply per MCP spec.
        let is_notification = req_val.get("id").is_none();

        match post_json(&host, port, &path, trimmed) {
            Ok(resp_body) => {
                if !is_notification && !resp_body.is_empty() {
                    // Emit compact single-line JSON per stdio MCP framing
                    let out = match serde_json::from_str::<Value>(&resp_body) {
                        Ok(v) => serde_json::to_string(&v).unwrap_or(resp_body),
                        Err(_) => resp_body,
                    };
                    let _ = writeln!(stdout, "{}", out);
                    let _ = stdout.flush();
                }
            }
            Err(e) => {
                if !is_notification {
                    let id = req_val.get("id").cloned().unwrap_or(Value::Null);
                    let err = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32000, "message": format!("Studio MCP unreachable ({}): {}", url, e) }
                    });
                    let _ = writeln!(stdout, "{}", err);
                    let _ = stdout.flush();
                }
            }
        }
    }
}
