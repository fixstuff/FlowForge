use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::graph::{Module, NodeId, NodeKind, Schematic};
use crate::types::Value;

/// List serial ports available on the host OS (Linux `/dev/ttyUSB*`/`/dev/ttyACM*`, Windows `COM*`, macOS).
pub fn list_serial_ports() -> Vec<String> {
    let mut ports: Vec<String> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.port_name)
        .collect();
    ports.sort();
    ports
}

/// Parse hex string (spaces/colons/0x tolerated) into raw bytes.
pub fn parse_hex_bytes(s: &str) -> Result<Vec<u8>, String> {
    let clean: String = s
        .replace("0x", "")
        .replace("0X", "")
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':' && *c != '-')
        .collect();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    if clean.len() % 2 != 0 {
        return Err("Odd number of hex nibbles".into());
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        let byte = u8::from_str_radix(&clean[i..i + 2], 16)
            .map_err(|_| format!("Invalid hex byte '{}'", &clean[i..i + 2]))?;
        out.push(byte);
    }
    Ok(out)
}

/// Format bytes as compact uppercase hex string (e.g. `030300000002C5E9`).
pub fn format_hex_bytes(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{:02X}", b);
    }
    s
}

fn encode_payload(text: &str, hex_mode: bool) -> Result<Vec<u8>, String> {
    if hex_mode {
        parse_hex_bytes(text)
    } else {
        Ok(text.as_bytes().to_vec())
    }
}

fn decode_payload(bytes: &[u8], hex_mode: bool) -> String {
    if hex_mode {
        format_hex_bytes(bytes)
    } else {
        String::from_utf8_lossy(bytes)
            .trim_end_matches(['\r', '\n'])
            .to_string()
    }
}

/// Snapshot of live I/O state pushed from `IoEngine` into the schematic each tick.
#[derive(Debug, Clone, Default)]
pub struct IoNodeStatus {
    pub connected: bool,
    pub client_count: i64,
    pub last_rx: String,
    pub rx_seq: u64,
    pub last_log: String,
    pub log_seq: u64,
    pub last_error: Option<String>,
    pub tx_blink: bool,
    pub rx_blink: bool,
    // ControlForge tag readouts
    pub tag_val_f64: f64,
    pub tag_val_str: String,
    pub tag_val_bool: bool,
}

enum WorkerCmd {
    Send { data: Vec<u8>, hex_display: bool },
    CfWrite { value: serde_json::Value },
}

struct WorkerHandle {
    config_key: String,
    stop: Arc<AtomicBool>,
    tx: mpsc::Sender<WorkerCmd>,
    status: Arc<Mutex<IoNodeStatus>>,
    last_send_seq: u64,
}

impl WorkerHandle {
    fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Owns all background Serial COM, TCP Client/Server, and ControlForge Bridge worker threads.
pub struct IoEngine {
    workers: HashMap<NodeId, WorkerHandle>,
    pub available_ports: Vec<String>,
    last_port_scan: Instant,
}

impl Default for IoEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl IoEngine {
    pub fn new() -> Self {
        Self {
            workers: HashMap::new(),
            available_ports: list_serial_ports(),
            last_port_scan: Instant::now(),
        }
    }

    pub fn refresh_ports(&mut self) {
        self.available_ports = list_serial_ports();
        self.last_port_scan = Instant::now();
    }

    /// Reconcile live workers with the schematic, dispatch send triggers,
    /// and write live RX/status back into node outputs.
    pub fn sync(&mut self, schematic: &mut Schematic) {
        if self.last_port_scan.elapsed() > Duration::from_secs(3) {
            self.available_ports = list_serial_ports();
            self.last_port_scan = Instant::now();
        }
        let mut active_ids = std::collections::HashSet::new();
        self.sync_module(&mut schematic.root, &mut active_ids);
        self.workers.retain(|id, _| active_ids.contains(id));
    }

    fn sync_module(&mut self, module: &mut Module, active_ids: &mut std::collections::HashSet<NodeId>) {
        for node in &mut module.nodes {
            let id = node.id;
            match &mut node.kind {
                NodeKind::SubModule { module: child } => {
                    self.sync_module(child, active_ids);
                }

                NodeKind::SerialPort {
                    port_name,
                    baud_rate,
                    open,
                    hex_mode,
                    connected,
                    last_error,
                    ..
                } => {
                    active_ids.insert(id);
                    if !*open {
                        self.workers.remove(&id);
                        *connected = false;
                        *last_error = None;
                        node.output_values[0] = Value::Bool(false);
                        continue;
                    }
                    let cfg_key = format!("ser:{}:{}:{}", port_name, baud_rate, hex_mode);
                    let need_spawn = self
                        .workers
                        .get(&id)
                        .map(|w| w.config_key != cfg_key)
                        .unwrap_or(true);
                    if need_spawn {
                        self.workers.remove(&id);
                        let handle = spawn_serial_worker(
                            port_name.clone(),
                            *baud_rate,
                            *hex_mode,
                            cfg_key,
                        );
                        self.workers.insert(id, handle);
                    }

                    // Send trigger on input pin 4, data on input pin 3
                    let send_seq = node.input_values.get(4).map(|v| v.trigger_seq()).unwrap_or(0);
                    let send_data = node
                        .input_values
                        .get(3)
                        .map(|v| v.as_string())
                        .unwrap_or_default();
                    let hex = *hex_mode;
                    if let Some(w) = self.workers.get_mut(&id) {
                        if send_seq > w.last_send_seq {
                            w.last_send_seq = send_seq;
                            match encode_payload(&send_data, hex) {
                                Ok(bytes) if !bytes.is_empty() => {
                                    let _ = w.tx.send(WorkerCmd::Send {
                                        data: bytes,
                                        hex_display: hex,
                                    });
                                }
                                Err(e) => {
                                    if let Ok(mut st) = w.status.lock() {
                                        st.last_error = Some(e);
                                    }
                                }
                                _ => {}
                            }
                        }
                        if let Ok(st) = w.status.lock() {
                            *connected = st.connected;
                            *last_error = st.last_error.clone();
                            node.output_values[0] = Value::Bool(st.connected);
                            node.output_values[1] = Value::String(st.last_rx.clone());
                            node.output_values[2] = Value::Trigger(st.rx_seq);
                            node.output_values[3] = Value::String(st.last_log.clone());
                        }
                    }
                }

                NodeKind::TcpClient {
                    host,
                    port,
                    open,
                    hex_mode,
                    connected,
                    last_error,
                } => {
                    active_ids.insert(id);
                    if !*open {
                        self.workers.remove(&id);
                        *connected = false;
                        *last_error = None;
                        node.output_values[0] = Value::Bool(false);
                        continue;
                    }
                    let cfg_key = format!("tcpc:{}:{}:{}", host, port, hex_mode);
                    let need_spawn = self
                        .workers
                        .get(&id)
                        .map(|w| w.config_key != cfg_key)
                        .unwrap_or(true);
                    if need_spawn {
                        self.workers.remove(&id);
                        let handle = spawn_tcp_client_worker(
                            host.clone(),
                            *port,
                            *hex_mode,
                            cfg_key,
                        );
                        self.workers.insert(id, handle);
                    }

                    let send_seq = node.input_values.get(4).map(|v| v.trigger_seq()).unwrap_or(0);
                    let send_data = node
                        .input_values
                        .get(3)
                        .map(|v| v.as_string())
                        .unwrap_or_default();
                    let hex = *hex_mode;
                    if let Some(w) = self.workers.get_mut(&id) {
                        if send_seq > w.last_send_seq {
                            w.last_send_seq = send_seq;
                            match encode_payload(&send_data, hex) {
                                Ok(bytes) if !bytes.is_empty() => {
                                    let _ = w.tx.send(WorkerCmd::Send {
                                        data: bytes,
                                        hex_display: hex,
                                    });
                                }
                                Err(e) => {
                                    if let Ok(mut st) = w.status.lock() {
                                        st.last_error = Some(e);
                                    }
                                }
                                _ => {}
                            }
                        }
                        if let Ok(st) = w.status.lock() {
                            *connected = st.connected;
                            *last_error = st.last_error.clone();
                            node.output_values[0] = Value::Bool(st.connected);
                            node.output_values[1] = Value::String(st.last_rx.clone());
                            node.output_values[2] = Value::Trigger(st.rx_seq);
                            node.output_values[3] = Value::String(st.last_log.clone());
                        }
                    }
                }

                NodeKind::TcpServer {
                    port,
                    listening,
                    hex_mode,
                    echo_mode,
                    clients,
                    last_error,
                } => {
                    active_ids.insert(id);
                    if !*listening {
                        self.workers.remove(&id);
                        *clients = 0;
                        *last_error = None;
                        node.output_values[0] = Value::Int(0);
                        continue;
                    }
                    let cfg_key = format!("tcps:{}:{}:{}", port, hex_mode, echo_mode);
                    let need_spawn = self
                        .workers
                        .get(&id)
                        .map(|w| w.config_key != cfg_key)
                        .unwrap_or(true);
                    if need_spawn {
                        self.workers.remove(&id);
                        let handle = spawn_tcp_server_worker(
                            *port,
                            *hex_mode,
                            *echo_mode,
                            cfg_key,
                        );
                        self.workers.insert(id, handle);
                    }

                    let send_seq = node.input_values.get(3).map(|v| v.trigger_seq()).unwrap_or(0);
                    let send_data = node
                        .input_values
                        .get(2)
                        .map(|v| v.as_string())
                        .unwrap_or_default();
                    let hex = *hex_mode;
                    if let Some(w) = self.workers.get_mut(&id) {
                        if send_seq > w.last_send_seq {
                            w.last_send_seq = send_seq;
                            if let Ok(bytes) = encode_payload(&send_data, hex) {
                                if !bytes.is_empty() {
                                    let _ = w.tx.send(WorkerCmd::Send {
                                        data: bytes,
                                        hex_display: hex,
                                    });
                                }
                            }
                        }
                        if let Ok(st) = w.status.lock() {
                            *clients = st.client_count;
                            *last_error = st.last_error.clone();
                            node.output_values[0] = Value::Int(st.client_count);
                            node.output_values[1] = Value::String(st.last_rx.clone());
                            node.output_values[2] = Value::Trigger(st.rx_seq);
                            node.output_values[3] = Value::String(st.last_log.clone());
                        }
                    }
                }

                NodeKind::ControlForgeTag {
                    host,
                    tag,
                    poll_ms,
                    enabled,
                    online,
                    last_value,
                    last_error,
                } => {
                    active_ids.insert(id);
                    if !*enabled || host.trim().is_empty() || tag.trim().is_empty() {
                        self.workers.remove(&id);
                        *online = false;
                        *last_error = None;
                        node.output_values[3] = Value::Bool(false);
                        continue;
                    }
                    let cfg_key = format!("cf:{}:{}:{}", host.trim(), tag.trim(), poll_ms);
                    let need_spawn = self
                        .workers
                        .get(&id)
                        .map(|w| w.config_key != cfg_key)
                        .unwrap_or(true);
                    if need_spawn {
                        self.workers.remove(&id);
                        let handle = spawn_controlforge_worker(
                            host.trim().to_string(),
                            tag.trim().to_string(),
                            (*poll_ms).clamp(50, 30_000),
                            cfg_key,
                        );
                        self.workers.insert(id, handle);
                    }

                    let write_seq = node.input_values.get(3).map(|v| v.trigger_seq()).unwrap_or(0);
                    let write_val = node.input_values.get(2).cloned().unwrap_or(Value::Float(0.0));
                    if let Some(w) = self.workers.get_mut(&id) {
                        if write_seq > w.last_send_seq {
                            w.last_send_seq = write_seq;
                            let jv = match write_val {
                                Value::Float(f) => serde_json::json!(f),
                                Value::Int(n) => serde_json::json!(n),
                                Value::Bool(b) => serde_json::json!(b),
                                Value::String(s) => serde_json::json!(s),
                                _ => serde_json::json!(0),
                            };
                            let _ = w.tx.send(WorkerCmd::CfWrite { value: jv });
                        }
                        if let Ok(st) = w.status.lock() {
                            *online = st.connected;
                            *last_value = st.tag_val_str.clone();
                            *last_error = st.last_error.clone();
                            node.output_values[0] = Value::Float(st.tag_val_f64);
                            node.output_values[1] = Value::String(st.tag_val_str.clone());
                            node.output_values[2] = Value::Bool(st.tag_val_bool);
                            node.output_values[3] = Value::Bool(st.connected);
                            node.output_values[4] = Value::Trigger(st.rx_seq);
                        }
                    }
                }

                _ => {}
            }
        }
    }
}

fn spawn_serial_worker(
    port_name: String,
    baud: u32,
    hex_mode: bool,
    config_key: String,
) -> WorkerHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = stop.clone();
    let status = Arc::new(Mutex::new(IoNodeStatus::default()));
    let status_c = status.clone();
    let (tx, rx) = mpsc::channel::<WorkerCmd>();

    std::thread::spawn(move || {
        while !stop_c.load(Ordering::Relaxed) {
            let opened = serialport::new(&port_name, baud)
                .timeout(Duration::from_millis(25))
                .open();
            let mut port = match opened {
                Ok(p) => {
                    if let Ok(mut st) = status_c.lock() {
                        st.connected = true;
                        st.last_error = None;
                        st.log_seq += 1;
                        st.last_log = format!("OPEN {} @ {}", port_name, baud);
                    }
                    p
                }
                Err(e) => {
                    if let Ok(mut st) = status_c.lock() {
                        st.connected = false;
                        st.last_error = Some(format!("Open {}: {}", port_name, e));
                    }
                    std::thread::sleep(Duration::from_millis(800));
                    continue;
                }
            };

            let mut buf = [0u8; 512];
            while !stop_c.load(Ordering::Relaxed) {
                while let Ok(cmd) = rx.try_recv() {
                    if let WorkerCmd::Send { data, hex_display } = cmd {
                        match port.write_all(&data) {
                            Ok(()) => {
                                let _ = port.flush();
                                if let Ok(mut st) = status_c.lock() {
                                    st.log_seq += 1;
                                    st.last_log =
                                        format!("TX >> {}", decode_payload(&data, hex_display));
                                }
                            }
                            Err(e) => {
                                if let Ok(mut st) = status_c.lock() {
                                    st.connected = false;
                                    st.last_error = Some(e.to_string());
                                }
                                break;
                            }
                        }
                    }
                }

                match port.read(&mut buf) {
                    Ok(n) if n > 0 => {
                        let txt = decode_payload(&buf[..n], hex_mode);
                        if let Ok(mut st) = status_c.lock() {
                            st.rx_seq += 1;
                            st.log_seq += 1;
                            st.last_rx = txt.clone();
                            st.last_log = format!("RX << {}", txt);
                        }
                    }
                    Ok(_) => {}
                    Err(ref e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(e) => {
                        if let Ok(mut st) = status_c.lock() {
                            st.connected = false;
                            st.last_error = Some(e.to_string());
                        }
                        break;
                    }
                }
            }
        }
    });

    WorkerHandle {
        config_key,
        stop,
        tx,
        status,
        last_send_seq: 0,
    }
}

fn spawn_tcp_client_worker(
    host: String,
    port: u16,
    hex_mode: bool,
    config_key: String,
) -> WorkerHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = stop.clone();
    let status = Arc::new(Mutex::new(IoNodeStatus::default()));
    let status_c = status.clone();
    let (tx, rx) = mpsc::channel::<WorkerCmd>();

    std::thread::spawn(move || {
        let addr = format!("{}:{}", host, port);
        while !stop_c.load(Ordering::Relaxed) {
            let stream = match TcpStream::connect(&addr) {
                Ok(s) => {
                    let _ = s.set_read_timeout(Some(Duration::from_millis(25)));
                    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
                    if let Ok(mut st) = status_c.lock() {
                        st.connected = true;
                        st.last_error = None;
                        st.log_seq += 1;
                        st.last_log = format!("CONNECTED {}", addr);
                    }
                    s
                }
                Err(e) => {
                    if let Ok(mut st) = status_c.lock() {
                        st.connected = false;
                        st.last_error = Some(e.to_string());
                    }
                    std::thread::sleep(Duration::from_millis(600));
                    continue;
                }
            };

            let mut stream = stream;
            let mut buf = [0u8; 1024];
            while !stop_c.load(Ordering::Relaxed) {
                let mut broken = false;
                while let Ok(cmd) = rx.try_recv() {
                    if let WorkerCmd::Send { data, hex_display } = cmd {
                        match stream.write_all(&data) {
                            Ok(()) => {
                                if let Ok(mut st) = status_c.lock() {
                                    st.log_seq += 1;
                                    st.last_log =
                                        format!("TX >> {}", decode_payload(&data, hex_display));
                                }
                            }
                            Err(e) => {
                                if let Ok(mut st) = status_c.lock() {
                                    st.connected = false;
                                    st.last_error = Some(e.to_string());
                                }
                                broken = true;
                                break;
                            }
                        }
                    }
                }
                if broken {
                    break;
                }

                match stream.read(&mut buf) {
                    Ok(0) => {
                        if let Ok(mut st) = status_c.lock() {
                            st.connected = false;
                            st.log_seq += 1;
                            st.last_log = "DISCONNECTED".into();
                        }
                        break;
                    }
                    Ok(n) => {
                        let txt = decode_payload(&buf[..n], hex_mode);
                        if let Ok(mut st) = status_c.lock() {
                            st.rx_seq += 1;
                            st.log_seq += 1;
                            st.last_rx = txt.clone();
                            st.last_log = format!("RX << {}", txt);
                        }
                    }
                    Err(ref e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(e) => {
                        if let Ok(mut st) = status_c.lock() {
                            st.connected = false;
                            st.last_error = Some(e.to_string());
                        }
                        break;
                    }
                }
            }
        }
    });

    WorkerHandle {
        config_key,
        stop,
        tx,
        status,
        last_send_seq: 0,
    }
}

fn spawn_tcp_server_worker(
    port: u16,
    hex_mode: bool,
    echo_mode: bool,
    config_key: String,
) -> WorkerHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = stop.clone();
    let status = Arc::new(Mutex::new(IoNodeStatus::default()));
    let status_c = status.clone();
    let (tx, rx) = mpsc::channel::<WorkerCmd>();

    std::thread::spawn(move || {
        let listener = match TcpListener::bind(("0.0.0.0", port)) {
            Ok(l) => {
                let _ = l.set_nonblocking(true);
                if let Ok(mut st) = status_c.lock() {
                    st.connected = true;
                    st.last_error = None;
                    st.log_seq += 1;
                    st.last_log = format!("LISTEN :{}", port);
                }
                l
            }
            Err(e) => {
                if let Ok(mut st) = status_c.lock() {
                    st.connected = false;
                    st.last_error = Some(e.to_string());
                }
                return;
            }
        };

        let mut clients: Vec<TcpStream> = Vec::new();
        let mut buf = [0u8; 1024];

        while !stop_c.load(Ordering::Relaxed) {
            // Accept new connections non-blockingly
            while let Ok((stream, _addr)) = listener.accept() {
                let _ = stream.set_nonblocking(true);
                clients.push(stream);
            }

            // Broadcast any outbound Send commands to connected clients
            while let Ok(cmd) = rx.try_recv() {
                if let WorkerCmd::Send { data, hex_display } = cmd {
                    clients.retain_mut(|c| c.write_all(&data).is_ok());
                    if let Ok(mut st) = status_c.lock() {
                        st.log_seq += 1;
                        st.last_log = format!("SRV TX >> {}", decode_payload(&data, hex_display));
                    }
                }
            }

            // Read from all clients
            let mut received_packets: Vec<Vec<u8>> = Vec::new();
            clients.retain_mut(|c| match c.read(&mut buf) {
                Ok(0) => false,
                Ok(n) => {
                    let pkt = buf[..n].to_vec();
                    if echo_mode {
                        let _ = c.write_all(&pkt);
                    }
                    received_packets.push(pkt);
                    true
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => true,
                Err(_) => false,
            });

            if let Ok(mut st) = status_c.lock() {
                st.client_count = clients.len() as i64;
                for pkt in received_packets {
                    let txt = decode_payload(&pkt, hex_mode);
                    st.rx_seq += 1;
                    st.log_seq += 1;
                    st.last_rx = txt.clone();
                    st.last_log = format!("SRV RX << {}", txt);
                }
            }

            std::thread::sleep(Duration::from_millis(15));
        }
    });

    WorkerHandle {
        config_key,
        stop,
        tx,
        status,
        last_send_seq: 0,
    }
}

/// Minimal zero-dependency HTTP/1.1 request over `std::net::TcpStream` for ControlForge REST API.
fn http_json_request(
    host_port: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, String), String> {
    let addr = if host_port.contains(':') {
        host_port.to_string()
    } else {
        format!("{}:8080", host_port)
    };
    let mut stream = TcpStream::connect(&addr).map_err(|e| format!("Connect {}: {}", addr, e))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let body_str = body.unwrap_or("");
    let req = if body.is_some() {
        format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            method,
            path,
            addr,
            body_str.len(),
            body_str
        )
    } else {
        format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
            method, path, addr
        )
    };
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;

    let mut resp = Vec::new();
    let _ = stream.read_to_end(&mut resp);
    let text = String::from_utf8_lossy(&resp).to_string();
    let (headers, resp_body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| "Malformed HTTP response".to_string())?;
    let status = headers
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    Ok((status, resp_body.trim().to_string()))
}

fn percent_encode_tag(tag: &str) -> String {
    let mut out = String::with_capacity(tag.len());
    for b in tag.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{:02X}", b);
        }
    }
    out
}

fn spawn_controlforge_worker(
    host: String,
    tag: String,
    poll_ms: u64,
    config_key: String,
) -> WorkerHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = stop.clone();
    let status = Arc::new(Mutex::new(IoNodeStatus::default()));
    let status_c = status.clone();
    let (tx, rx) = mpsc::channel::<WorkerCmd>();

    std::thread::spawn(move || {
        let encoded_tag = percent_encode_tag(&tag);
        let get_path = format!("/api/variables/{}", encoded_tag);
        let mut next_poll = Instant::now();

        while !stop_c.load(Ordering::Relaxed) {
            // Handle any pending tag writes immediately
            while let Ok(cmd) = rx.try_recv() {
                if let WorkerCmd::CfWrite { value } = cmd {
                    let body = serde_json::json!({ "value": value }).to_string();
                    match http_json_request(&host, "PUT", &get_path, Some(&body)) {
                        Ok((code, _)) if (200..300).contains(&code) => {
                            next_poll = Instant::now(); // immediate readback
                        }
                        Ok((code, b)) => {
                            if let Ok(mut st) = status_c.lock() {
                                st.last_error = Some(format!("PUT HTTP {}: {}", code, b));
                            }
                        }
                        Err(e) => {
                            if let Ok(mut st) = status_c.lock() {
                                st.connected = false;
                                st.last_error = Some(e);
                            }
                        }
                    }
                }
            }

            if Instant::now() >= next_poll {
                next_poll = Instant::now() + Duration::from_millis(poll_ms);
                match http_json_request(&host, "GET", &get_path, None) {
                    Ok((code, body)) if (200..300).contains(&code) => {
                        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) {
                            let v = json.get("value").unwrap_or(&json);
                            let (f_val, s_val, b_val) = match v {
                                serde_json::Value::Number(n) => {
                                    let f = n.as_f64().unwrap_or(0.0);
                                    (f, format!("{:.3}", f), f.abs() > f64::EPSILON)
                                }
                                serde_json::Value::Bool(b) => {
                                    (if *b { 1.0 } else { 0.0 }, b.to_string(), *b)
                                }
                                serde_json::Value::String(s) => (
                                    s.trim().parse::<f64>().unwrap_or(0.0),
                                    s.clone(),
                                    !s.is_empty(),
                                ),
                                other => (0.0, other.to_string(), false),
                            };
                            if let Ok(mut st) = status_c.lock() {
                                st.connected = true;
                                st.last_error = None;
                                st.tag_val_f64 = f_val;
                                st.tag_val_str = s_val;
                                st.tag_val_bool = b_val;
                                st.rx_seq += 1;
                            }
                        }
                    }
                    Ok((code, _)) => {
                        if let Ok(mut st) = status_c.lock() {
                            st.connected = false;
                            st.last_error = Some(format!("HTTP {}", code));
                        }
                    }
                    Err(e) => {
                        if let Ok(mut st) = status_c.lock() {
                            st.connected = false;
                            st.last_error = Some(e);
                        }
                    }
                }
            }

            std::thread::sleep(Duration::from_millis(20));
        }
    });

    WorkerHandle {
        config_key,
        stop,
        tx,
        status,
        last_send_seq: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip_parses_modbus_rtu_frame() {
        let bytes = parse_hex_bytes("03 03 00 00 00 02 C5 E9").unwrap();
        assert_eq!(bytes, vec![0x03, 0x03, 0x00, 0x00, 0x00, 0x02, 0xC5, 0xE9]);
        assert_eq!(format_hex_bytes(&bytes), "030300000002C5E9");
    }

    #[test]
    fn tcp_server_and_client_loopback_hex_frame() {
        // Bind ephemeral port first to get a guaranteed free port, then release for server test
        let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);

        let srv = spawn_tcp_server_worker(port, true, true, "test_srv".into());
        std::thread::sleep(Duration::from_millis(80));
        let cli = spawn_tcp_client_worker("127.0.0.1".into(), port, true, "test_cli".into());

        // Wait for connection
        let mut connected = false;
        for _ in 0..30 {
            if cli.status.lock().unwrap().connected {
                connected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(connected, "TCP client should connect to local TCP server");

        let frame = parse_hex_bytes("030300000002C5E9").unwrap();
        cli.tx
            .send(WorkerCmd::Send {
                data: frame,
                hex_display: true,
            })
            .unwrap();

        let mut echoed = String::new();
        for _ in 0..30 {
            let st = cli.status.lock().unwrap();
            if !st.last_rx.is_empty() {
                echoed = st.last_rx.clone();
                break;
            }
            drop(st);
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(echoed, "030300000002C5E9");
        drop(cli);
        drop(srv);
    }

    #[test]
    fn controlforge_http_bridge_reads_and_writes_tag() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let val_store = Arc::new(Mutex::new(42.5_f64));
        let store_c = val_store.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_c = stop.clone();

        let _ = listener.set_nonblocking(true);
        let server_thr = std::thread::spawn(move || {
            while !stop_c.load(Ordering::Relaxed) {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 2048];
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                    if let Ok(n) = stream.read(&mut buf) {
                        let req = String::from_utf8_lossy(&buf[..n]);
                        if req.starts_with("PUT ") {
                            if let Some((_, body)) = req.split_once("\r\n\r\n") {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
                                    if let Some(f) = v.get("value").and_then(|x| x.as_f64()) {
                                        *store_c.lock().unwrap() = f;
                                    }
                                }
                            }
                            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"ok\":true}";
                            let _ = stream.write_all(resp.as_bytes());
                        } else {
                            let cur = *store_c.lock().unwrap();
                            let body = format!("{{\"name\":\"Main.Angle\",\"value\":{}}}", cur);
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });

        let cf = spawn_controlforge_worker(
            format!("127.0.0.1:{}", port),
            "Main.Angle".into(),
            60,
            "test_cf".into(),
        );

        let mut got_initial = false;
        for _ in 0..30 {
            let st = cf.status.lock().unwrap();
            if st.connected && (st.tag_val_f64 - 42.5).abs() < 0.01 {
                got_initial = true;
                break;
            }
            drop(st);
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(got_initial, "ControlForge bridge should read live tag value");

        cf.tx
            .send(WorkerCmd::CfWrite {
                value: serde_json::json!(99.25),
            })
            .unwrap();
        let mut got_updated = false;
        for _ in 0..30 {
            let st = cf.status.lock().unwrap();
            if (st.tag_val_f64 - 99.25).abs() < 0.01 {
                got_updated = true;
                break;
            }
            drop(st);
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(got_updated, "ControlForge bridge should write and read back updated tag");

        drop(cf);
        stop.store(true, Ordering::Relaxed);
        let _ = server_thr.join();
    }
}
