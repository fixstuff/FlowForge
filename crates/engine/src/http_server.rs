//! Built-in zero-dependency HTTP/1.1 server providing:
//! - Huma-style REST JSON API (`/api/*`)
//! - Self-describing OpenAPI 3.1 spec (`/openapi.json`)
//! - Streamable HTTP MCP Server (`POST /mcp`, JSON-RPC 2.0)
//! - Built-in Docusaurus-style Docs Portal (`GET /docs`) — ONLY when supplied by `ff-studio`
//!   (standalone `ff-runner` binaries omit docs completely!).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use serde_json::{json, Value as JsonValue};

use crate::api_ops::{build_openapi_spec, operation_registry, OpResponse};

/// Request forwarded from the HTTP worker thread to the live Studio UI loop.
pub struct ApiCall {
    pub kind: ApiCallKind,
    pub reply: mpsc::SyncSender<OpResponse>,
}

pub enum ApiCallKind {
    Operation { tool: String, args: JsonValue },
    McpJsonRpc { req: JsonValue },
}

pub struct ApiServer {
    pub port: u16,
    pub base_url: String,
    pub rx: mpsc::Receiver<ApiCall>,
}

impl ApiServer {
    /// Start listening on `127.0.0.1:<preferred_port>` (falling back to nearby ports if busy).
    /// Pass `docs_html: Some(...)` in Studio; standalone binaries pass `None` so docs are excluded.
    /// Optional `wake` callback is invoked on every API/MCP call to immediately wake the GUI loop.
    pub fn start(
        preferred_port: u16,
        docs_html: Option<Arc<String>>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        let mut listener = None;
        let mut bound_port = preferred_port;
        for offset in 0..20u16 {
            let p = preferred_port.saturating_add(offset);
            if let Ok(l) = TcpListener::bind(("127.0.0.1", p)) {
                bound_port = p;
                listener = Some(l);
                break;
            }
        }
        let listener = listener
            .ok_or_else(|| format!("Could not bind API server near port {}", preferred_port))?;
        let base_url = format!("http://127.0.0.1:{}", bound_port);
        let (tx, rx) = mpsc::channel::<ApiCall>();

        let url_c = base_url.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let tx_c = tx.clone();
                let docs_c = docs_html.clone();
                let wake_c = wake.clone();
                let url_req = url_c.clone();
                std::thread::spawn(move || {
                    handle_http_client(stream, tx_c, docs_c, wake_c, &url_req);
                });
            }
        });

        Ok(Self {
            port: bound_port,
            base_url,
            rx,
        })
    }
}

fn handle_http_client(
    mut stream: TcpStream,
    tx: mpsc::Sender<ApiCall>,
    docs_html: Option<Arc<String>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    base_url: &str,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

    let Some((method, raw_path, body_bytes)) = read_http_request(&mut stream) else {
        return;
    };
    let path = raw_path.split('?').next().unwrap_or(&raw_path);

    // CORS preflight
    if method == "OPTIONS" {
        write_http_response(&mut stream, 204, "text/plain", b"");
        return;
    }

    // OpenAPI 3.1 spec (Huma-style)
    if method == "GET" && (path == "/openapi.json" || path == "/api/openapi.json") {
        let spec = build_openapi_spec(base_url);
        let payload = serde_json::to_vec_pretty(&spec).unwrap_or_default();
        write_http_response(&mut stream, 200, "application/json; charset=utf-8", &payload);
        return;
    }

    // Built-in Docusaurus-style Docs Portal (only when enabled in Studio)
    if method == "GET" && (path == "/" || path == "/docs" || path == "/docs/") {
        if let Some(html) = docs_html {
            write_http_response(&mut stream, 200, "text/html; charset=utf-8", html.as_bytes());
        } else {
            let msg = br#"{"message":"Standalone runtime - docs omitted"}"#;
            write_http_response(&mut stream, 200, "application/json", msg);
        }
        return;
    }

    // Streamable HTTP MCP endpoint (JSON-RPC 2.0)
    if method == "POST" && path == "/mcp" {
        let req_json: JsonValue = match serde_json::from_slice(&body_bytes) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {}", e) }
                });
                let payload = serde_json::to_vec(&err).unwrap_or_default();
                write_http_response(&mut stream, 400, "application/json", &payload);
                return;
            }
        };
        let (rtx, rrx) = mpsc::sync_channel(1);
        if tx
            .send(ApiCall {
                kind: ApiCallKind::McpJsonRpc { req: req_json },
                reply: rtx,
            })
            .is_err()
        {
            write_http_response(&mut stream, 503, "application/json", br#"{"error":"Studio closing"}"#);
            return;
        }
        if let Some(w) = &wake {
            w();
        }
        match rrx.recv_timeout(Duration::from_secs(5)) {
            Ok(resp) => {
                let payload = serde_json::to_vec_pretty(&resp.body).unwrap_or_default();
                write_http_response(&mut stream, resp.status, "application/json; charset=utf-8", &payload);
            }
            Err(_) => {
                write_http_response(&mut stream, 504, "application/json", br#"{"error":"Studio timeout"}"#);
            }
        }
        return;
    }

    // Match against unified operation_registry()
    let matched_tool = operation_registry()
        .into_iter()
        .find(|op| op.method.eq_ignore_ascii_case(&method) && op.path == path)
        .map(|op| op.tool_name.to_string());

    let Some(tool) = matched_tool else {
        let err = json!({
            "error": format!("Route not found: {} {}", method, path),
            "hint": "Inspect /openapi.json or /docs for all available operations"
        });
        let payload = serde_json::to_vec_pretty(&err).unwrap_or_default();
        write_http_response(&mut stream, 404, "application/json; charset=utf-8", &payload);
        return;
    };

    let args: JsonValue = if body_bytes.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&body_bytes) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({ "error": format!("Invalid JSON body: {}", e) });
                let payload = serde_json::to_vec(&err).unwrap_or_default();
                write_http_response(&mut stream, 400, "application/json", &payload);
                return;
            }
        }
    };

    let (rtx, rrx) = mpsc::sync_channel(1);
    if tx
        .send(ApiCall {
            kind: ApiCallKind::Operation { tool, args },
            reply: rtx,
        })
        .is_err()
    {
        write_http_response(&mut stream, 503, "application/json", br#"{"error":"Studio closing"}"#);
        return;
    }
    if let Some(w) = &wake {
        w();
    }

    match rrx.recv_timeout(Duration::from_secs(5)) {
        Ok(resp) => {
            let payload = serde_json::to_vec_pretty(&resp.body).unwrap_or_default();
            write_http_response(&mut stream, resp.status, "application/json; charset=utf-8", &payload);
        }
        Err(_) => {
            write_http_response(&mut stream, 504, "application/json", br#"{"error":"Studio timeout"}"#);
        }
    }
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
    }

    let hdr_text = String::from_utf8_lossy(&buf[..header_end - 4]);
    let mut lines = hdr_text.lines();
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }
    let content_len = content_len.min(8 * 1024 * 1024);

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_len);
    Some((method, path, body))
}

fn write_http_response(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, PUT, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nConnection: close\r\n\r\n",
        status,
        reason,
        content_type,
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    if !body.is_empty() {
        let _ = stream.write_all(body);
    }
}
