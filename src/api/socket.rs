//! Unix domain socket RPC server & client for antiknob-daemon.
//!
//! Serves newline-delimited JSON-RPC requests over a local Unix domain socket.
//! Hardened for DoS-resistance, panic isolation, bounded memory, and secure permissions.

use super::dispatch::{execute_command, ApiContext};
use super::types::Command;
use crate::policy::{
    LOOP_TICK_MS, SOCKET_CALL_TIMEOUT_SECS, SOCKET_CONNECT_RETRIES, SOCKET_CONNECT_RETRY_MS,
    SOCKET_FILE_MODE, SOCKET_IO_TIMEOUT_SECS, STATE_DIR_MODE,
};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Capacities, timeouts, and paths live in the policy map; the server
/// that enforces them lives here.
pub use crate::policy::{MAX_CONCURRENT_CLIENTS, MAX_REQUEST_SIZE};

/// Active concurrent clients tracking counter.
static ACTIVE_CLIENTS: AtomicUsize = AtomicUsize::new(0);

/// Connection thread names. Diagnostics only.
static CONN_IDS: AtomicUsize = AtomicUsize::new(0);

struct ConnectionGuard;
impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        ACTIVE_CLIENTS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Standard Unix socket path in the user's Application Support directory.
///
/// # Errors
///
/// Fails when `HOME` is unset or the directory cannot be created.
pub fn default_socket_path() -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME not set")?;
    let dir = PathBuf::from(home)
        .join("Library")
        .join("Application Support")
        .join("antiknob");
    std::fs::create_dir_all(&dir)?;
    // Enforce user-only permissions on the daemon state directory
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(STATE_DIR_MODE));
    Ok(dir.join("antiknob.sock"))
}

/// Spawns the Unix domain socket server on a background thread.
pub struct SocketServer {
    socket_path: PathBuf,
    running: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl SocketServer {
    /// # Errors
    ///
    /// Fails when the socket cannot be bound or its permissions cannot be set.
    pub fn start(socket_path: PathBuf, ctx: ApiContext) -> Result<Self> {
        // Clean up a stale socket file from a prior run. Only this server's
        // OWN path: the `/tmp` discovery symlink this used to manage was one
        // global path every server shared, so each test server deleted the
        // real daemon's link on start and on drop, and `install.sh`, which
        // asked the link, then reported a running daemon as not running.
        let _ = std::fs::remove_file(&socket_path);

        let listener = UnixListener::bind(&socket_path)
            .with_context(|| format!("Failed to bind Unix socket at {}", socket_path.display()))?;

        // Enforce user-only permissions on the socket file
        let _ = std::fs::set_permissions(
            &socket_path,
            std::fs::Permissions::from_mode(SOCKET_FILE_MODE),
        );

        let running = Arc::new(AtomicBool::new(true));
        let running_clone = running.clone();
        let path_clone = socket_path.clone();
        // Shared across connection threads; locked per REQUEST, never per
        // connection, so a slow RPC (a paced LED write, a table walk)
        // stalls only the requests behind its own lock acquisition, not
        // the accept loop and not other connections' fast paths.
        let shared_ctx = Arc::new(Mutex::new(ctx));

        let handle = thread::spawn(move || {
            let _ = listener.set_nonblocking(true);

            while running_clone.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let cur = ACTIVE_CLIENTS.load(Ordering::Relaxed);
                        if cur >= MAX_CONCURRENT_CLIENTS {
                            // Explicit capacity refusal without stalling accept loop
                            let refusal = json!({
                                "jsonrpc": "2.0",
                                "id": Value::Null,
                                "error": {
                                    "code": -32000,
                                    "message": "Server busy: connection capacity reached",
                                    "data": { "retry_after_ms": LOOP_TICK_MS }
                                }
                            });
                            let mut msg = serde_json::to_string(&refusal).unwrap_or_default();
                            msg.push('\n');
                            let mut s = stream;
                            let _ = s.write_all(msg.as_bytes());
                            let _ = s.flush();
                            continue;
                        }

                        ACTIVE_CLIENTS.fetch_add(1, Ordering::Relaxed);
                        let conn_ctx = Arc::clone(&shared_ctx);
                        let id = CONN_IDS.fetch_add(1, Ordering::Relaxed);
                        if thread::Builder::new()
                            .name(format!("antiknob-conn-{id}"))
                            .spawn(move || {
                                let _guard = ConnectionGuard;
                                handle_client(stream, &conn_ctx);
                            })
                            .is_err()
                        {
                            ACTIVE_CLIENTS.fetch_sub(1, Ordering::Relaxed);
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(LOOP_TICK_MS));
                    }
                    Err(_) => {
                        break;
                    }
                }
            }
            let _ = std::fs::remove_file(&path_clone);
        });

        Ok(Self {
            socket_path,
            running,
            handle: Some(handle),
        })
    }

    #[must_use]
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }
}

impl Drop for SocketServer {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

/// Reads a line bounded by `max_bytes` to prevent unbounded memory allocation `DoS`.
///
/// # Errors
///
/// Fails on an I/O error, or when a line outgrows `max_bytes`.
pub fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let mut take_reader = reader.take(max_bytes as u64 + 1);
    let n = take_reader.read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("Request line exceeds {max_bytes} bytes limit"),
        ));
    }
    while buf.ends_with(b"\n") || buf.ends_with(b"\r") {
        buf.pop();
    }
    let s = String::from_utf8(buf)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(Some(s))
}

fn handle_client(mut stream: UnixStream, ctx: &Mutex<ApiContext>) {
    let timeout = Some(Duration::from_secs(SOCKET_IO_TIMEOUT_SECS));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);

    let Ok(clone_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone_stream);

    loop {
        match read_bounded_line(&mut reader, MAX_REQUEST_SIZE) {
            Ok(Some(line)) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                // Per request, never per connection: a slow RPC must not
                // hold the daemon's state hostage from its neighbors.
                // Poisoning recovers rather than wedges: the context holds
                // no invariants a panic could leave half-made (command
                // execution itself is panic-isolated per request below).
                let resp = match ctx.lock() {
                    Ok(mut guard) => process_json_rpc(&mut guard, trimmed),
                    Err(poisoned) => process_json_rpc(&mut poisoned.into_inner(), trimmed),
                };
                let mut out = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string());
                out.push('\n');
                if stream.write_all(out.as_bytes()).is_err() {
                    break;
                }
                let _ = stream.flush();
            }
            Ok(None) => break,
            Err(e) => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32600, "message": format!("Invalid Request: {}", e) }
                });
                let mut out = serde_json::to_string(&resp).unwrap_or_default();
                out.push('\n');
                let _ = stream.write_all(out.as_bytes());
                let _ = stream.flush();
                break;
            }
        }
    }
}

/// Process a single JSON-RPC line with panic isolation and generate a response.
pub fn process_json_rpc(ctx: &mut ApiContext, input: &str) -> Value {
    let req: Value = match serde_json::from_str(input) {
        Ok(v) => v,
        Err(e) => {
            return json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("Parse error: {}", e) }
            });
        }
    };

    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(json!({}));

    // Reconstruct Command enum from method and params
    let cmd_value = json!({
        "method": method,
        "params": params
    });

    let cmd: Command = match serde_json::from_value(cmd_value) {
        Ok(c) => c,
        Err(e) => {
            return json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Unknown method or bad params for '{}': {}", method, e) }
            });
        }
    };

    // Panic isolation: a failure in hardware or command execution must never crash the server
    let result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| execute_command(ctx, cmd)));

    match result {
        Ok(Ok(val)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": val
        }),
        Ok(Err(e)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32000, "message": e.to_string() }
        }),
        Err(panic_err) => {
            let msg = if let Some(s) = panic_err.downcast_ref::<&str>() {
                s.to_string()
            } else if let Some(s) = panic_err.downcast_ref::<String>() {
                s.clone()
            } else {
                "Unknown panic in dispatcher".to_string()
            };
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32603, "message": format!("Internal error: {}", msg) }
            })
        }
    }
}

/// What the daemon at `socket_path` says about its keyboard tap.
///
/// The question a shell asks after an install, answered from Rust so the
/// socket path is resolved in one place (`default_socket_path`) rather than
/// spelled again in `install.sh` -- which asked a `/tmp` symlink that was
/// routinely absent and reported a running daemon as "not running". A
/// daemon that does not answer is `answering: false` with the reason, never
/// a tap reported as off.
#[must_use]
pub fn daemon_report(socket_path: &Path) -> Value {
    match call_daemon_socket(socket_path, &Command::GetStatus {}) {
        Ok(v) => json!({
            "socket": socket_path,
            "answering": true,
            "tap_active": v.get("tap_active").cloned().unwrap_or(Value::Null),
            "tap_error": v.get("tap_error").cloned().unwrap_or(Value::Null),
            "tap_events_seen": v.get("tap_events_seen").cloned().unwrap_or(Value::Null),
            "settings_error": v.get("settings_error").cloned().unwrap_or(Value::Null),
        }),
        Err(e) => json!({
            "socket": socket_path,
            "answering": false,
            "error": e.to_string(),
            "tap_active": Value::Null,
        }),
    }
}

/// Send a command to the daemon socket and return the JSON result.
///
/// # Errors
///
/// Fails when the socket cannot be reached after the retries, or the reply is not valid JSON, or the daemon answers with an error.
pub fn call_daemon_socket(socket_path: &Path, cmd: &Command) -> Result<Value> {
    let mut last_err = None;
    let mut stream_opt = None;
    for _ in 0..SOCKET_CONNECT_RETRIES {
        match UnixStream::connect(socket_path) {
            Ok(s) => {
                stream_opt = Some(s);
                break;
            }
            Err(e) => {
                last_err = Some(e);
                thread::sleep(Duration::from_millis(SOCKET_CONNECT_RETRY_MS));
            }
        }
    }
    let Some(mut stream) = stream_opt else {
        return Err(anyhow::anyhow!(
            "Could not connect to socket at {}: {}",
            socket_path.display(),
            last_err.map(|e| e.to_string()).unwrap_or_default()
        ));
    };

    let timeout = Some(Duration::from_secs(SOCKET_CALL_TIMEOUT_SECS));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);

    let cmd_val = serde_json::to_value(cmd)?;
    let method = cmd_val.get("method").and_then(Value::as_str).unwrap_or("");
    let params = cmd_val.get("params").cloned().unwrap_or(json!({}));

    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params
    });

    let mut line = serde_json::to_string(&req)?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let Some(response_line) = read_bounded_line(&mut reader, MAX_REQUEST_SIZE)? else {
        anyhow::bail!("Daemon closed connection unexpectedly without response");
    };

    let resp: Value = serde_json::from_str(&response_line)?;
    if let Some(err) = resp.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("RPC error");
        anyhow::bail!("{msg}");
    }

    Ok(resp.get("result").cloned().unwrap_or(Value::Null))
}
