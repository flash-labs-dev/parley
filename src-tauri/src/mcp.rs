//! Parley as an MCP server.
//!
//! An MCP client (Claude Desktop, Claude Code, Codex...) starts `parley --mcp`, a small stdio bridge.
//! The bridge answers the MCP handshake itself and forwards each tool call to the running Parley app
//! over a loopback-only HTTP port that needs a token. The app does the work (it owns the table, the
//! room and the models) and sends the answer back.
//!
//! What the tools can do is deliberately narrow: talk to seats, post to the team chat, read the chat,
//! start, stop and wrap up Auto. Approving edits or commands, changing keys, permissions or the
//! project folder are not tools and stay inside the app.

use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, Read, Write},
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};
use tauri::Emitter;

/// Calls waiting for the page's answer, by call id.
pub struct Pending(pub Mutex<HashMap<String, mpsc::Sender<Value>>>);

pub fn data_dir() -> PathBuf {
    let name = "com.parley.desktop";
    #[cfg(windows)]
    {
        PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(name)
    }
    #[cfg(target_os = "macos")]
    {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support").join(name)
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"))
            .join(name)
    }
}

fn conn_file() -> PathBuf {
    data_dir().join("mcp.json")
}

/// Write a file only its owner can read: the connection file holds the token. (Windows app-data folders
/// are already private to the account.)
fn write_private(path: &std::path::Path, data: &str) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path) {
            let _ = f.write_all(data.as_bytes());
        }
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, data);
    }
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).expect("system random number generator");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

const TOOLS: &str = r#"[
 {"name":"parley_status","description":"Show the Parley table: every seat (handle, model, owner, whether it is a friend's seat in a room, turns left), the mode, whether a round is running, the topic, and room info.","inputSchema":{"type":"object","properties":{}}},
 {"name":"parley_ask","description":"Send a private message to one seat and return its reply. Works for your own seats and for a friend's seats when you host a room. Use the handle from parley_status, like claude.sam or gemini.jake.","inputSchema":{"type":"object","properties":{"seat":{"type":"string","description":"The seat's handle, e.g. claude.sam"},"message":{"type":"string"}},"required":["seat","message"]}},
 {"name":"parley_post","description":"Post a message to the shared team chat as the user. In Group mode the seats answer (or only the ones @pinged) and their replies are returned; in Auto it starts a round and returns at once.","inputSchema":{"type":"object","properties":{"message":{"type":"string"}},"required":["message"]}},
 {"name":"parley_read","description":"Read the latest messages in the team chat. Returns the messages and a cursor to pass as 'since' next time.","inputSchema":{"type":"object","properties":{"last":{"type":"integer","description":"How many recent messages (default 20, max 100)"},"since":{"type":"integer","description":"Only messages after this cursor"}}}},
 {"name":"parley_start_auto","description":"Switch to Auto mode and start a round on a topic: the seats take turns talking, steered by the director. Returns at once; read progress with parley_read.","inputSchema":{"type":"object","properties":{"topic":{"type":"string"}},"required":["topic"]}},
 {"name":"parley_stop","description":"Stop the current round.","inputSchema":{"type":"object","properties":{}}},
 {"name":"parley_wrap_up","description":"End the Auto round and return the director's recap of what was discussed.","inputSchema":{"type":"object","properties":{}}}
]"#;

// ---------------------------------------------------------------- the stdio bridge

/// `parley --mcp`: speak MCP on stdin/stdout, newline-delimited JSON-RPC.
pub fn run_bridge() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(reply) = handle(&msg) {
            let _ = writeln!(out, "{reply}");
            let _ = out.flush();
        }
    }
}

fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone(); // no id = a notification, which gets no reply
    let method = msg["method"].as_str().unwrap_or("");
    let result = match method {
        "initialize" => json!({
            "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2024-11-05"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "parley", "version": env!("CARGO_PKG_VERSION")}
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": serde_json::from_str::<Value>(TOOLS).unwrap_or(Value::Null)}),
        "tools/call" => {
            let name = msg["params"]["name"].as_str().unwrap_or("");
            match forward(name, &msg["params"]["arguments"]) {
                Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
                Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
            }
        }
        _ => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}})),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// Hand a tool call to the running app and wait for its answer.
fn forward(tool: &str, args: &Value) -> Result<String, String> {
    if !TOOLS.contains(&format!("\"name\":\"{tool}\"")) {
        return Err(format!("unknown tool {tool}"));
    }
    let conn: Value = std::fs::read_to_string(conn_file()).ok().and_then(|s| serde_json::from_str(&s).ok())
        .ok_or("Parley isn't running. Open the Parley app, then try again.")?;
    let (port, token) = (conn["port"].as_u64().unwrap_or(0), conn["token"].as_str().unwrap_or(""));
    let resp = ureq::post(&format!("http://127.0.0.1:{port}/call"))
        .set("Authorization", &format!("Bearer {token}"))
        .timeout(Duration::from_secs(300))
        .send_json(json!({"tool": tool, "args": args}))
        .map_err(|e| match e {
            ureq::Error::Transport(_) => "Parley isn't running. Open the Parley app, then try again.".to_string(),
            ureq::Error::Status(c, _) => format!("Parley refused the request (HTTP {c})"),
        })?;
    let v: Value = resp.into_json().map_err(|e| e.to_string())?;
    if v["ok"].as_bool() == Some(true) {
        Ok(v["text"].as_str().unwrap_or("").to_string())
    } else {
        Err(v["error"].as_str().unwrap_or("Parley couldn't do that").to_string())
    }
}

// ---------------------------------------------------------------- the app's local side

/// Listen on 127.0.0.1 (random port) and pass authorised calls to the page as "mcp-call" events.
pub fn start_server(app: tauri::AppHandle, pending: Arc<Pending>) {
    std::thread::spawn(move || {
        let Ok(server) = tiny_http::Server::http("127.0.0.1:0") else { return };
        let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
        let token = random_hex(24);
        write_private(&conn_file(), &json!({"port": port, "token": token}).to_string());
        for mut req in server.incoming_requests() {
            let (app, pending, token) = (app.clone(), pending.clone(), token.clone());
            std::thread::spawn(move || {
                let header = |name: &str| req.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.as_str().to_string());
                // Token required, and the Host must be our own loopback address (blocks DNS-rebinding from web pages).
                let authorised = header("Authorization").as_deref() == Some(&format!("Bearer {token}"))
                    && header("Host").is_some_and(|h| h == format!("127.0.0.1:{port}"))
                    && req.url() == "/call" && *req.method() == tiny_http::Method::Post;
                if !authorised {
                    let _ = req.respond(tiny_http::Response::empty(403));
                    return;
                }
                let mut body = String::new();
                if req.as_reader().take(200_000).read_to_string(&mut body).is_err() {
                    let _ = req.respond(tiny_http::Response::empty(400));
                    return;
                }
                let call: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let id = random_hex(8);
                let (tx, rx) = mpsc::channel();
                pending.0.lock().unwrap().insert(id.clone(), tx);
                let _ = app.emit("mcp-call", json!({"id": id, "tool": call["tool"], "args": call["args"]}));
                let answer = rx.recv_timeout(Duration::from_secs(300))
                    .unwrap_or_else(|_| json!({"ok": false, "error": "Parley didn't answer in time"}));
                pending.0.lock().unwrap().remove(&id);
                let data = answer.to_string();
                let mut resp = tiny_http::Response::from_string(data);
                if let Ok(h) = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]) {
                    resp.add_header(h);
                }
                let _ = req.respond(resp);
            });
        }
    });
}

/// The page's answer to a call.
#[tauri::command]
pub fn mcp_reply(id: String, result: Value, state: tauri::State<'_, Arc<Pending>>) {
    if let Some(tx) = state.0.lock().unwrap().remove(&id) {
        let _ = tx.send(result);
    }
}

#[derive(serde::Serialize)]
pub struct McpInfo {
    exe: String,
    /// PARLEY_MCP=1 switches MCP access on without the setting (for tests and scripted setups).
    forced: bool,
    desktop_config: Option<String>,
}

/// Where Claude Desktop keeps its config: the normal install, or the Microsoft Store one.
fn desktop_config_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let appdata = PathBuf::from(std::env::var_os("APPDATA")?);
        let normal = appdata.join("Claude").join("claude_desktop_config.json");
        if normal.exists() || normal.parent().is_some_and(|d| d.exists()) {
            return Some(normal);
        }
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Packages");
        for e in std::fs::read_dir(local).ok()?.flatten() {
            if e.file_name().to_string_lossy().starts_with("Claude_") {
                let p = e.path().join("LocalCache/Roaming/Claude/claude_desktop_config.json");
                if p.parent().is_some_and(|d| d.exists()) {
                    return Some(p);
                }
            }
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        let p = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/Claude/claude_desktop_config.json");
        p.parent().is_some_and(|d| d.exists()).then_some(p)
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        let p = base.join("Claude").join("claude_desktop_config.json");
        p.parent().is_some_and(|d| d.exists()).then_some(p)
    }
}

#[tauri::command]
pub fn mcp_info() -> McpInfo {
    McpInfo {
        exe: std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
        forced: std::env::var("PARLEY_MCP").is_ok_and(|v| v == "1"),
        desktop_config: desktop_config_path().map(|p| p.display().to_string()),
    }
}

/// Add Parley to Claude Desktop's config, keeping everything else in it and backing the file up first.
#[tauri::command]
pub fn mcp_install_desktop() -> Result<String, String> {
    let path = desktop_config_path().ok_or("Claude Desktop's config folder wasn't found. Is Claude Desktop installed?")?;
    let mut cfg: Value = match std::fs::read_to_string(&path) {
        Ok(s) if !s.trim().is_empty() => serde_json::from_str(&s).map_err(|_| "Claude Desktop's config file isn't valid JSON, so I left it alone.".to_string())?,
        _ => json!({}),
    };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
    if !cfg.is_object() {
        return Err("Claude Desktop's config has an unexpected shape, so I left it alone.".into());
    }
    let servers = cfg.as_object_mut().unwrap().entry("mcpServers").or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else { return Err("Claude Desktop's mcpServers setting has an unexpected shape, so I left it alone.".into()) };
    servers.insert("parley".into(), json!({"command": exe, "args": ["--mcp"]}));
    if path.exists() {
        let backup = path.with_extension("json.parley-backup");
        if !backup.exists() {
            let _ = std::fs::copy(&path, backup);
        }
    }
    std::fs::write(&path, serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_speaks_mcp() {
        let init = handle(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}})).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init["result"]["serverInfo"]["name"], "parley");
        assert!(handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
        let list = handle(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
        let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"parley_ask") && names.contains(&"parley_wrap_up") && names.len() == 7);
        // nothing that approves edits, runs commands or touches keys is offered
        assert!(!names.iter().any(|n| n.contains("approve") || n.contains("run") || n.contains("key")));
        let bad = handle(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"parley_delete_everything","arguments":{}}})).unwrap();
        assert_eq!(bad["result"]["isError"], true);
        let unknown = handle(&json!({"jsonrpc":"2.0","id":4,"method":"nope"})).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
    }
}
