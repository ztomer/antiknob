//! The MCP server's wire behaviour, pinned against the REAL stdio binary.
//!
//! Written before the move onto rmcp (OW.60) so the move is proven
//! behaviour-preserving rather than assumed: every test spawns
//! `antiknob mcp`, writes newline-delimited JSON-RPC to its stdin and reads
//! its stdout, exactly as an MCP host does. Nothing here reaches into the
//! library, so it survives the server being rewritten underneath it.
//!
//! No test calls a tool that writes to hardware: the tools used are the
//! ones that answer without a device (or refuse before touching one).
//!
//! What a process is needed for is the wire, the arguments each binary passes
//! on and the exit, so one session carries every check of the wire; the
//! server's decisions are `src/api/mcp_tests.rs`, in process.

use house_lib::spawn::{command, Terminal};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// A bound on every read: a hung server fails the test, it never hangs it.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Which binary hosts the server: both ship it.
#[derive(Clone, Copy)]
enum Host {
    Cli,
    Daemon,
}

struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    dir: PathBuf,
}

impl Session {
    fn start(name: &str) -> Self {
        Self::start_on(Host::Cli, name, &[])
    }

    fn start_on(host: Host, name: &str, extra: &[&str]) -> Self {
        let dir =
            std::env::temp_dir().join(format!("antiknob_mcp_stdio_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("host.json");
        // A name of its own, so a server that read any other config shows.
        let mut wire = antiknob::host::HostConfig::default_config();
        wire.layers[0].name = "Wire".to_string();
        std::fs::write(&config, wire.to_json_pretty()).unwrap();
        let (bin, lead): (&str, &[&str]) = match host {
            // spawn-ok(SP3 subject=one_session_speaks_the_whole_protocol_and_ends_at_eof): the stdio server process an MCP host starts is the subject
            Host::Cli => (env!("CARGO_BIN_EXE_antiknob"), &["mcp", "--config"]),
            Host::Daemon => (
                // spawn-ok(SP3 subject=the_daemon_binary_serves_the_same_tools): the daemon binary's own wiring of that server is the subject
                env!("CARGO_BIN_EXE_antiknob-daemon"),
                &["--mcp", "--config"],
            ),
        };
        let mut child = command(bin, Terminal::Handover)
            .expect("resolve the server binary")
            .args(lead)
            .arg(&config)
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn antiknob mcp");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
            dir,
        }
    }

    fn send_raw(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        stdin.write_all(line.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
    }

    fn send(&mut self, v: &Value) {
        self.send_raw(&v.to_string());
    }

    fn recv(&mut self) -> Value {
        let line = self
            .lines
            .recv_timeout(READ_TIMEOUT)
            .expect("the server answered within the bound");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("not JSON ({e}): {line}"))
    }

    /// Send a request and return its response.
    fn call(&mut self, id: u64, method: &str, params: Value) -> Value {
        let mut request = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        request["params"] = params;
        self.send(&request);
        self.recv()
    }

    fn initialize(&mut self, version: &str) -> Value {
        self.call(
            1,
            "initialize",
            json!({
                "protocolVersion": version,
                "capabilities": {},
                "clientInfo": { "name": "stdio-test", "version": "1.0" }
            }),
        )
    }

    fn tool(&mut self, id: u64, name: &str, arguments: Value) -> Value {
        let mut params = json!({ "name": name });
        params["arguments"] = arguments;
        self.call(id, "tools/call", params)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn text_of(resp: &Value) -> &str {
    resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no text content in {resp}"))
}

fn listed(s: &mut Session, id: u64) -> Vec<Value> {
    let r = s.call(id, "tools/list", json!({}));
    r["result"]["tools"]
        .as_array()
        .expect("tools array")
        .clone()
}

fn names(tools: &[Value]) -> Vec<String> {
    let mut v: Vec<String> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    v.sort();
    v
}

fn registry_names(destructive: bool) -> Vec<String> {
    use antiknob::api::registry::{self, Effect};
    let mut v: Vec<String> = registry::for_surface(true)
        .filter(|c| destructive || c.effect != Effect::Destructive)
        .map(|c| c.name.to_string())
        .collect();
    v.sort();
    v
}

/// One host's whole conversation. A tool is called before anything is listed,
/// and again after every refusal: a server that needs the listing first, or
/// that a refusal breaks, fails here.
#[test]
fn one_session_speaks_the_whole_protocol_and_ends_at_eof() {
    let mut s = Session::start("wire");
    let r = s.initialize("2025-06-18");
    assert_eq!(r["jsonrpc"], "2.0");
    assert_eq!(r["id"], 1);
    assert_eq!(r["result"]["serverInfo"]["name"], "antiknob");
    assert_eq!(
        r["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert!(r["result"]["capabilities"]["tools"].is_object());

    // The config named on the command line, as pretty text and as the same
    // object structured.
    let r = s.tool(2, "get_config", json!({}));
    assert_ne!(r["result"]["isError"], json!(true), "{r}");
    assert_eq!(r["result"]["content"][0]["type"], "text");
    let cfg: Value = serde_json::from_str(text_of(&r)).unwrap();
    assert_eq!(cfg["layers"][0]["name"], "Wire");
    assert_eq!(r["result"]["structuredContent"], cfg);

    // A notification gets no reply: an answer to it would arrive first.
    s.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let r = s.call(3, "ping", json!({}));
    assert_eq!(r["id"], 3);
    assert_eq!(r["result"], json!({}));

    let tools = listed(&mut s, 4);
    assert_eq!(names(&tools), registry_names(false));
    assert!(registry_names(true).len() > registry_names(false).len());

    // Refusals a model can read: an isError result with its reason.
    // "zz" is not hex: were the gate broken this fails before any device write.
    let r = s.tool(5, "send_raw", json!({ "bytes": ["zz"] }));
    assert_eq!(r["result"]["isError"], json!(true), "{r}");
    assert!(text_of(&r).contains("--allow-destructive"), "{r}");
    let r = s.tool(6, "set_layer", json!({}));
    assert!(r["error"].is_null(), "{r}");
    assert_eq!(r["result"]["isError"], json!(true), "{r}");
    assert!(text_of(&r).contains("set_layer"), "{r}");
    // Standalone, there is no running tap engine to switch layers on.
    let r = s.tool(7, "set_layer", json!({ "layer": 1 }));
    assert!(r["error"].is_null(), "{r}");
    assert_eq!(r["result"]["isError"], json!(true), "{r}");
    assert!(text_of(&r).contains("tap engine not running"), "{r}");

    // Refusals of the protocol itself, and a line that is not JSON at all.
    let r = s.tool(8, "no_such_tool", json!({}));
    let refused = r["error"].is_object() || r["result"]["isError"] == json!(true);
    assert!(refused, "{r}");
    let r = s.call(9, "no/such/method", json!({}));
    assert_eq!(r["id"], 9);
    assert_eq!(r["error"]["code"], -32601, "{r}");
    s.send_raw("this is not json");
    let r = s.tool(10, "list_commands", json!({}));
    assert_eq!(r["id"], 10);
    let parsed: Value = serde_json::from_str(text_of(&r)).unwrap();
    assert!(parsed["commands"].as_array().unwrap().len() > 10);

    // Its stdout closes when the process ends, so the wait is on the server.
    s.stdin.take();
    assert_eq!(
        s.lines.recv_timeout(READ_TIMEOUT),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "did not exit at EOF"
    );
    assert!(s.child.wait().unwrap().success());
}

/// The opt-in reaches the server from each binary's command line.
#[test]
fn both_binaries_take_the_destructive_opt_in() {
    for (host, name) in [(Host::Cli, "cli_all"), (Host::Daemon, "daemon_all")] {
        let mut s = Session::start_on(host, name, &["--allow-destructive"]);
        s.initialize("2025-06-18");
        let tools = listed(&mut s, 2);
        assert_eq!(names(&tools), registry_names(true), "{name}");
        for t in &tools {
            assert!(!t["description"].as_str().unwrap().is_empty(), "{t}");
            assert_eq!(t["inputSchema"]["type"], "object", "{t}");
            assert_eq!(t["outputSchema"]["type"], "object", "{t}");
        }
        let get = |n: &str| tools.iter().find(|t| t["name"] == n).unwrap();
        let required = get("bind_sequence")["inputSchema"]["required"]
            .as_array()
            .unwrap();
        assert!(required.iter().any(|v| v == "key"));
        assert!(required.iter().any(|v| v == "actions"));
        for (tool, read_only, destructive) in [
            ("get_config", true, false),
            ("set_led", false, false),
            ("upload_keymap", false, true),
        ] {
            let a = &get(tool)["annotations"];
            assert_eq!(a["readOnlyHint"], json!(read_only), "{tool}");
            assert_eq!(a["destructiveHint"], json!(destructive), "{tool}");
        }
    }
}

/// Without the opt-in the daemon binary withholds the same tools, and serves
/// the config it was given.
#[test]
fn the_daemon_binary_serves_the_same_tools() {
    let mut s = Session::start_on(Host::Daemon, "daemon", &[]);
    let r = s.initialize("2025-06-18");
    assert_eq!(r["result"]["serverInfo"]["name"], "antiknob");
    let r = s.tool(2, "get_config", json!({}));
    let cfg: Value = serde_json::from_str(text_of(&r)).unwrap();
    assert_eq!(cfg["layers"][0]["name"], "Wire");
    assert_eq!(names(&listed(&mut s, 3)), registry_names(false));
}

#[test]
fn initialize_echoes_every_version_that_has_a_handshake() {
    for version in ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"] {
        let mut s = Session::start("echo");
        let r = s.initialize(version);
        assert_eq!(r["result"]["protocolVersion"], version, "{r}");
    }
}

#[test]
fn initialize_with_an_unknown_version_answers_a_version_the_server_speaks() {
    let mut s = Session::start("unknown");
    let r = s.initialize("2099-01-01");
    let v = r["result"]["protocolVersion"].as_str().expect("a version");
    assert!(
        ["2025-11-25", "2026-07-28"].contains(&v),
        "an unknown version negotiates to the newest the server speaks, got {v}"
    );
}

#[test]
fn the_newest_protocol_is_spoken_per_request_with_no_handshake() {
    let mut s = Session::start("newest");
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "stdio-test", "version": "1.0" }
    });
    let d = s.call(1, "server/discover", json!({ "_meta": meta }));
    let versions = d["result"]["supportedVersions"]
        .as_array()
        .expect("versions");
    assert!(versions.iter().any(|v| v == "2026-07-28"), "{d}");
    let r = s.call(2, "tools/list", json!({ "_meta": meta }));
    assert_eq!(
        r["result"]["tools"].as_array().unwrap().len(),
        registry_names(false).len(),
        "{r}"
    );
}
