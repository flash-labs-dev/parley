// Parley: several AI models chat with each other and with you.
// Rust backend: talks to each provider; the UI in ../ui only renders and decides turn order.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env,
    io::{BufRead, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::Duration,
};
use tauri::{Emitter, Manager};

struct Seat {
    id: &'static str,
    name: &'static str,
    letter: &'static str,
    color: &'static str,
    model: &'static str,
    /// OpenAI-compatible base URL; None = local CLI agent.
    base: Option<&'static str>,
}

/// API providers that speak the OpenAI chat-completions format. Keys are looked up by `id`.
struct Provider {
    id: &'static str,
    name: &'static str,
    base: &'static str,
    /// Environment variable checked when no key is saved in the app.
    env: &'static str,
    /// Has a usable free tier, so seats on it get the free turn limit by default.
    free: bool,
}

const PROVIDERS: &[Provider] = &[
    Provider { id: "openai", name: "OpenAI", base: "https://api.openai.com/v1", env: "OPENAI_API_KEY", free: false },
    Provider { id: "anthropic", name: "Anthropic", base: "https://api.anthropic.com/v1", env: "ANTHROPIC_API_KEY", free: false },
    Provider { id: "gemini", name: "Google Gemini", base: "https://generativelanguage.googleapis.com/v1beta/openai", env: "GEMINI_API_KEY", free: true },
    Provider { id: "groq", name: "Groq", base: "https://api.groq.com/openai/v1", env: "GROQ_API_KEY", free: true },
    Provider { id: "openrouter", name: "OpenRouter", base: "https://openrouter.ai/api/v1", env: "OPENROUTER_API_KEY", free: true },
    Provider { id: "deepseek", name: "DeepSeek", base: "https://api.deepseek.com/v1", env: "DEEPSEEK_API_KEY", free: false },
    Provider { id: "mistral", name: "Mistral", base: "https://api.mistral.ai/v1", env: "MISTRAL_API_KEY", free: false },
    Provider { id: "xai", name: "xAI", base: "https://api.x.ai/v1", env: "XAI_API_KEY", free: false },
    Provider { id: "together", name: "Together", base: "https://api.together.xyz/v1", env: "TOGETHER_API_KEY", free: false },
    Provider { id: "fireworks", name: "Fireworks", base: "https://api.fireworks.ai/inference/v1", env: "FIREWORKS_API_KEY", free: false },
    Provider { id: "cerebras", name: "Cerebras", base: "https://api.cerebras.ai/v1", env: "CEREBRAS_API_KEY", free: true },
    // Any other OpenAI-compatible service; its address comes from the UI.
    Provider { id: "custom", name: "Custom (OpenAI-compatible)", base: "", env: "PARLEY_CUSTOM_API_KEY", free: false },
];

fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

/// A key saved in the app (Windows Credential Manager) wins over the environment variable.
fn get_key(provider_id: &str) -> Option<String> {
    stored_key(provider_id).or_else(|| provider(provider_id).and_then(|p| env_key(p.env)))
}

#[cfg(windows)]
fn stored_key(provider_id: &str) -> Option<String> {
    keyring::Entry::new("parley", provider_id).ok()?.get_password().ok().filter(|k| !k.is_empty())
}
#[cfg(not(windows))]
fn stored_key(_: &str) -> Option<String> {
    None
}

/// A seat the user added: any provider, any model.
#[derive(Deserialize)]
struct ApiSeat {
    name: String,
    provider: String,
    model: String,
    /// Only for the custom provider.
    base: Option<String>,
}

fn base_for(provider_id: &str, custom: Option<&str>) -> Result<String, String> {
    let p = provider(provider_id).ok_or("unknown provider")?;
    if p.id != "custom" {
        return Ok(p.base.to_string());
    }
    let b = custom.unwrap_or("").trim().trim_end_matches('/');
    if b.starts_with("https://") || b.starts_with("http://localhost") || b.starts_with("http://127.0.0.1") {
        Ok(b.to_string())
    } else {
        Err("custom address must start with https:// (or http://localhost)".into())
    }
}

// Cheapest model each provider offers.
const SEATS: &[Seat] = &[
    Seat { id: "claude", name: "Claude", letter: "C", color: "#d97757", model: "haiku", base: None },
    // Codex uses whatever model its own config picks, at low reasoning effort.
    Seat { id: "codex", name: "Codex", letter: "X", color: "#e8e1d6", model: "codex (low effort)", base: None },
    Seat { id: "opencode", name: "OpenCode", letter: "O", color: "#4fc3a1", model: "deepseek-v4.1-flash-free", base: None },
    Seat { id: "gemini", name: "Gemini", letter: "G", color: "#6ea8fe", model: "gemini-flash-lite-latest",
           base: Some("https://generativelanguage.googleapis.com/v1beta/openai") },
    Seat { id: "groq", name: "Groq", letter: "Q", color: "#f0c35a", model: "openai/gpt-oss-20b",
           base: Some("https://api.groq.com/openai/v1") },
    Seat { id: "openrouter", name: "OpenRouter", letter: "R", color: "#b48cf2", model: "openrouter/free",
           base: Some("https://openrouter.ai/api/v1") },
    Seat { id: "ollama", name: "Ollama", letter: "L", color: "#ef6f8a", model: "local model",
           base: Some("http://localhost:11434/v1") },
];

// Seats that cost money (Claude runs on the paid subscription). Everyone else is a free tier or local.
const PAID: &[&str] = &["claude", "codex"];

#[derive(Serialize)]
struct SeatInfo {
    id: &'static str,
    name: &'static str,
    letter: &'static str,
    color: &'static str,
    model: &'static str,
    paid: bool,
    unavailable: Option<String>,
}

/// Delegation-chain step: the seat's role and what it has to do this step.
#[derive(Deserialize)]
struct Work {
    role: String,
    task: String,
}

#[derive(Deserialize)]
struct Msg {
    who: String,
    text: String,
}

fn env_key(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.is_empty()).or_else(|| user_env(name))
}

// A key saved as a user env var only reaches processes started after it was set.
#[cfg(windows)]
fn user_env(name: &str) -> Option<String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    RegKey::predef(HKEY_CURRENT_USER).open_subkey("Environment").ok()?.get_value(name).ok()
}
#[cfg(not(windows))]
fn user_env(_: &str) -> Option<String> {
    None
}

fn which(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path).find_map(|dir| {
        ["exe", "cmd", ""].iter().map(|ext| {
            if ext.is_empty() { dir.join(name) } else { dir.join(format!("{name}.{ext}")) }
        }).find(|p| p.is_file())
    })
}

/// None if the seat can talk, else a short reason for the UI.
// ---- Project workspace. Models never touch disk themselves: they ask, Parley does it inside the
// chosen project folder, and edits and commands only happen after the user approves them in the chat.

/// Resolve `rel` inside `folder`, refusing absolute paths, `..` and symlinks that lead outside.
fn confined(folder: &str, rel: &str) -> Result<PathBuf, String> {
    use std::path::{Component, Path};
    let outside = || "that path is outside the project folder".to_string();
    let root = std::fs::canonicalize(folder).map_err(|_| "project folder not found".to_string())?;
    let rel = Path::new(rel.trim());
    if rel.as_os_str().is_empty() || rel.is_absolute() || rel.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(outside());
    }
    // Windows quietly drops trailing dots and spaces, follows "name:stream" and expands short names like
    // SECRET~1, so any of those could reach a file the checks below think is something else.
    for c in rel.components() {
        let part = c.as_os_str().to_string_lossy();
        if part == "." {
            continue;
        }
        let tilde_digit = part.split('~').skip(1).any(|t| t.starts_with(|ch: char| ch.is_ascii_digit()));
        if part.starts_with([' ', '.']) || part.ends_with([' ', '.']) || part.contains(':') || tilde_digit {
            return Err(format!("{} isn't an allowed file name", rel.display()));
        }
    }
    // Checked on the path as it will be used, after trimming.
    let parts: Vec<String> = rel.components().filter(|c| matches!(c, Component::Normal(_)))
        .map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    if is_secret(&parts.join("/")) {
        return Err(format!("{} looks private (hidden or a key file), so it isn't shared or changed", rel.display()));
    }
    // Refuse any symlink or junction along the way, even a dangling one: writing through it could
    // land outside the folder.
    let mut cur = root.clone();
    for comp in rel.components() {
        cur.push(comp);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => return Err(outside()),
            Ok(_) => {}
            Err(_) => break, // doesn't exist yet, so nothing below it does either
        }
    }
    let full = root.join(rel);
    let mut probe = full.clone();
    while !probe.exists() {
        if !probe.pop() {
            return Err(outside());
        }
    }
    if !std::fs::canonicalize(&probe).map_err(|e| e.to_string())?.starts_with(&root) {
        return Err(outside());
    }
    Ok(full)
}

const SKIP_DIRS: &[&str] = &["node_modules", "target", "dist", "build", "__pycache__", "venv", ".venv"];

/// Up to 400 file paths in the project, relative and with forward slashes, for the models' file list.
#[tauri::command]
fn list_files(folder: String) -> Result<Vec<String>, String> {
    let root = std::fs::canonicalize(&folder).map_err(|_| "project folder not found".to_string())?;
    let mut out = Vec::new();
    let mut stack = vec![(root.clone(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) || is_secret(&name) {
                continue;
            }
            let path = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() && depth < 6 {
                stack.push((path, depth + 1));
            } else if ft.is_file() {
                if let Ok(rel) = path.strip_prefix(&root) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
            if out.len() >= 400 {
                out.sort();
                return Ok(out);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Files a model may never read: anything hidden (.env, .git, .ssh ...) and common key files.
fn is_secret(rel: &str) -> bool {
    let lower = rel.to_lowercase().replace('\\', "/");
    lower.split('/').any(|part| part.starts_with('.'))
        || [".pem", ".key", ".pfx", ".p12", ".keystore", ".kdbx"].iter().any(|ext| lower.ends_with(ext))
        || lower.rsplit('/').next().is_some_and(|name| name.starts_with("id_rsa") || name.starts_with("id_ed25519") || name.contains("credentials") || name.contains("secret"))
}

#[tauri::command]
fn read_file(folder: String, path: String) -> Result<String, String> {
    let full = confined(&folder, &path)?;
    // "Doesn't exist" is told apart from other failures, so a proposed edit isn't shown as a new file by mistake.
    let bytes = std::fs::read(&full).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{path} doesn't exist"),
        _ => format!("can't read {path}"),
    })?;
    if bytes.len() > 200_000 {
        return Err(format!("{path} is too big to share (over 200 KB)"));
    }
    if bytes.contains(&0) {
        return Err(format!("{path} is not a text file"));
    }
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

/// Called only after the user approved the edit in the chat.
#[tauri::command]
fn write_file(folder: String, path: String, content: String) -> Result<(), String> {
    if content.len() > 1_000_000 {
        return Err("edit is too big (over 1 MB)".into());
    }
    let full = confined(&folder, &path)?;
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&full, content).map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct RunResult {
    code: Option<i32>,
    output: String,
}

/// Called only after the user approved the command in the chat. Runs in the project folder,
/// without our API keys, for at most two minutes.
#[tauri::command]
async fn run_command(folder: String, command: String) -> Result<RunResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::fs::canonicalize(&folder).map_err(|_| "project folder not found".to_string())?;
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let mut c = Command::new("cmd");
            c.raw_arg(format!("/C {command}")).creation_flags(0x0800_0000);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("sh");
            c.arg("-c").arg(&command);
            c
        };
        cmd.current_dir(&root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for (k, _) in env::vars_os() {
            let name = k.to_string_lossy().to_uppercase();
            if ["KEY", "TOKEN", "SECRET", "PASSWORD"].iter().any(|w| name.contains(w)) {
                cmd.env_remove(&k);
            }
        }
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let t_out = std::thread::spawn(move || { let mut s = Vec::new(); let _ = std::io::Read::read_to_end(&mut out, &mut s); s });
        let t_err = std::thread::spawn(move || { let mut s = Vec::new(); let _ = std::io::Read::read_to_end(&mut err, &mut s); s });
        let start = std::time::Instant::now();
        let code = loop {
            if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
                break st.code();
            }
            if start.elapsed() > Duration::from_secs(120) {
                let _ = child.kill();
                break None;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let mut text = String::from_utf8_lossy(&t_out.join().unwrap_or_default()).to_string();
        text.push_str(&String::from_utf8_lossy(&t_err.join().unwrap_or_default()));
        let text = strip_ansi(&text);
        let tail: String = text.chars().rev().take(6000).collect::<Vec<_>>().into_iter().rev().collect();
        Ok(RunResult { code, output: if code.is_none() { format!("{tail}\n(stopped after 2 minutes)") } else { tail } })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
struct Found {
    /// A built-in seat id (claude, codex, ...) or, for kind "provider", a provider id.
    id: &'static str,
    kind: &'static str,
    name: &'static str,
    /// How it was found, shown in the connect prompt.
    how: String,
}

/// What AI tools this PC already has: command-line agents, Ollama, and API keys
/// (saved in the app or set as environment variables).
#[tauri::command]
async fn detect() -> Vec<Found> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut out = Vec::new();
        for (id, bin, name) in [("claude", "claude", "Claude Code"), ("codex", "codex", "Codex"), ("opencode", "opencode", "OpenCode")] {
            if which(bin).is_some() {
                out.push(Found { id, kind: "seat", name, how: format!("{bin} is installed") });
            }
        }
        let running = ureq::get("http://localhost:11434/api/tags").timeout(Duration::from_secs(1)).call().is_ok();
        if running || which("ollama").is_some() {
            let how = if running { "Ollama is running" } else { "Ollama is installed (start it to use it)" };
            out.push(Found { id: "ollama", kind: "seat", name: "Ollama", how: how.into() });
        }
        for p in PROVIDERS.iter().filter(|p| p.id != "custom") {
            if get_key(p.id).is_none() {
                continue;
            }
            let how = if stored_key(p.id).is_some() { "key saved in Parley".to_string() } else { format!("{} is set", p.env) };
            // Gemini, Groq and OpenRouter already have seats; the rest get a new seat when connected.
            let kind = if SEATS.iter().any(|s| s.id == p.id) { "seat" } else { "provider" };
            out.push(Found { id: p.id, kind, name: p.name, how });
        }
        out
    })
    .await
    .unwrap_or_default()
}

fn availability(s: &Seat) -> Option<String> {
    match s.id {
        "claude" => return which("claude").is_none().then(|| "claude CLI missing".into()),
        "codex" => return which("codex").is_none().then(|| "codex CLI missing".into()),
        "opencode" => return which("opencode").is_none().then(|| "opencode missing".into()),
        _ => {}
    }
    if s.base.is_some() && s.id != "ollama" && get_key(s.id).is_none() {
        return Some("no key (add one in Keys)".into());
    }
    if s.id == "ollama"
        && ureq::get("http://localhost:11434/api/tags").timeout(Duration::from_secs(1)).call().is_err()
    {
        return Some("Ollama not running".into());
    }
    None
}

fn add_brief(system: &mut String, brief: &str) {
    if !brief.is_empty() {
        system.push_str("\n\nProject brief (everyone on the team has read this; keep your work grounded in it):\n");
        system.push_str(brief);
    }
}

fn build_prompt(name: &str, topic: &str, brief: &str, history: &[Msg], others: &[String], work: Option<&Work>) -> (String, String) {
    if let Some(w) = work {
        let mut system = format!(
            "You are {name}, the {role} on a small AI team: one director, a few managers, and workers under them. \
             Plain text only: no markdown headings, no bold. Be concrete and stick to what you were asked.",
            role = w.role
        );
        add_brief(&mut system, brief);
        return (system, w.task.clone());
    }
    let mut system = format!(
        "You are {name}, one of several AIs in a casual roundtable chat. The others are: {others}, plus a human shown as 'You'. \
         Reply with 1-3 short sentences, under 50 words, plain text: no markdown, no lists, no name prefix. \
         Have real opinions. Disagree when you actually disagree, ask a pointed question now and then, \
         and never just agree or summarize what others said. You can address someone as @Name. \
         If the human pings you with @, answer them directly.",
        others = others.join(", ")
    );
    add_brief(&mut system, brief);
    let topic = if topic.is_empty() { "(no topic, pick something fun)" } else { topic };
    let start = history.len().saturating_sub(30);
    let lines: Vec<String> = history[start..].iter().map(|m| format!("{}: {}", m.who, m.text)).collect();
    let chat = if lines.is_empty() { "(nobody has spoken yet, you open)".to_string() } else { lines.join("\n") };
    let user = format!("Topic: {topic}\n\nChat so far:\n{chat}\n\nYour turn, {name}. Write only your message.");
    (system, user)
}

/// PARLEY_OLLAMA_MODEL if set, else the first model Ollama has installed.
fn ollama_model() -> String {
    if let Some(m) = env_key("PARLEY_OLLAMA_MODEL") {
        return m;
    }
    ureq::get("http://localhost:11434/api/tags")
        .timeout(Duration::from_secs(2))
        .call()
        .ok()
        .and_then(|r| r.into_json::<serde_json::Value>().ok())
        .and_then(|v| v["models"][0]["name"].as_str().map(String::from))
        .unwrap_or_else(|| "llama3.2".into())
}

fn api_request(method: &str, url: &str, provider_id: &str, key: Option<&str>, secs: u64) -> ureq::Request {
    let mut req = ureq::request(method, url)
        .timeout(Duration::from_secs(secs))
        // Groq's Cloudflare front rejects some default library user agents (error 1010).
        .set("User-Agent", "parley/0.1");
    if let Some(k) = key {
        req = req.set("Authorization", &format!("Bearer {k}"));
        if provider_id == "anthropic" {
            req = req.set("x-api-key", k).set("anthropic-version", "2023-06-01");
        }
    }
    if provider_id == "openrouter" {
        req = req.set("X-Title", "parley");
    }
    req
}

fn status_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, r) => {
            let text: String = r.into_string().unwrap_or_default().chars().take(200).collect();
            format!("HTTP {code}: {text}")
        }
        e => e.to_string(),
    }
}

#[derive(Serialize, Default, Debug, PartialEq)]
struct Usage {
    prompt: u64,
    completion: u64,
    /// Only when the provider reports it (OpenRouter does).
    cost: Option<f64>,
}

#[derive(Serialize, Default, Debug)]
struct Reply {
    text: String,
    usage: Option<Usage>,
    /// The user pressed Stop; `text` is what arrived before that.
    stopped: bool,
    /// The provider refused the images, so the seat answered from the text alone.
    images_dropped: bool,
}

fn usage_of(v: &Value) -> Option<Usage> {
    // Groq puts it under x_groq in the last stream chunk.
    let u = [&v["usage"], &v["x_groq"]["usage"]].into_iter().find(|u| u.is_object())?;
    Some(Usage {
        prompt: u["prompt_tokens"].as_u64().unwrap_or(0),
        completion: u["completion_tokens"].as_u64().unwrap_or(0),
        cost: u["cost"].as_f64(),
    })
}

/// Live streaming: the stream id the page listens for, and where each new piece of text goes.
type Live<'a> = Option<(&'a str, &'a dyn Fn(&str))>;

// Stream ids the user pressed Stop on.
static STOPPED: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn is_stopped(id: &str) -> bool {
    STOPPED.lock().map(|v| v.iter().any(|x| x == id)).unwrap_or(false)
}

#[tauri::command]
fn stop_stream(id: String) {
    if let Ok(mut v) = STOPPED.lock() {
        v.push(id);
        if v.len() > 200 {
            v.drain(..100);
        }
    }
}

/// Read an OpenAI-style server-sent-events body. Falls back to a plain JSON reply for providers
/// that ignore `stream`. Returns (text, usage, stopped).
fn read_sse(r: impl BufRead, on_chunk: &dyn Fn(&str), stop: &dyn Fn() -> bool) -> Result<(String, Option<Usage>, bool), String> {
    let (mut text, mut usage, mut raw, mut err) = (String::new(), None, String::new(), None);
    for line in r.lines() {
        if stop() {
            return Ok((text, usage, true));
        }
        let Ok(line) = line else { break };
        let Some(data) = line.strip_prefix("data:") else {
            if !line.starts_with(':') && !line.starts_with("event:") {
                raw.push_str(&line);
            }
            continue;
        };
        let data = data.trim();
        if data == "[DONE]" {
            break;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
        if let Some(e) = v["error"]["message"].as_str() {
            err = Some(e.chars().take(200).collect::<String>());
        }
        if let Some(u) = usage_of(&v) {
            usage = Some(u);
        }
        if let Some(d) = v["choices"][0]["delta"]["content"].as_str().filter(|d| !d.is_empty()) {
            text.push_str(d);
            on_chunk(d);
        }
    }
    if text.is_empty() && !raw.trim().is_empty() {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            text = v["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string();
            usage = usage_of(&v);
            err = err.or_else(|| v["error"]["message"].as_str().map(String::from));
        }
    }
    match err {
        Some(e) if text.is_empty() => Err(e),
        _ => Ok((text, usage, false)),
    }
}

const NO_IMAGES: &str = "\n\n(The human attached an image, but you can't see images. Say so if it matters.)";

/// One chat-completions call. `provider_id` picks the key and any provider-specific headers.
/// `images` are data: URLs sent as OpenAI-style image_url parts.
fn call_api(provider_id: &str, base: &str, model: &str, system: &str, user: &str, images: &[String], live: Live) -> Result<Reply, String> {
    let key = if provider_id == "ollama" { None } else { Some(get_key(provider_id).ok_or("no key (add one in Keys)")?) };
    let secs = if provider_id == "ollama" { 180 } else { 120 };
    let (mut imgs, mut usage_opt) = (images, live.is_some());
    let resp = loop {
        let content = if imgs.len() < images.len() {
            json!(format!("{user}{NO_IMAGES}"))
        } else if imgs.is_empty() {
            json!(user)
        } else {
            let mut parts = vec![json!({"type": "text", "text": user})];
            parts.extend(imgs.iter().map(|u| json!({"type": "image_url", "image_url": {"url": u}})));
            json!(parts)
        };
        let mut body = json!({
            "model": model, "max_tokens": 4096, // free reasoning models burn tokens thinking first
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": content}]
        });
        if live.is_some() {
            body["stream"] = json!(true);
            if usage_opt {
                body["stream_options"] = json!({"include_usage": true});
            }
        }
        let req = api_request("POST", &format!("{base}/chat/completions"), provider_id, key.as_deref(), secs);
        match req.send_json(body) {
            Ok(r) => break r,
            // A provider that rejects the request shape: first drop stream_options, then the images.
            Err(ureq::Error::Status(400 | 415 | 422, _)) if usage_opt => usage_opt = false,
            Err(ureq::Error::Status(400 | 415 | 422, _)) if !imgs.is_empty() => {
                imgs = &[];
                usage_opt = live.is_some();
            }
            Err(e) => return Err(status_error(e)),
        }
    };
    let images_dropped = imgs.len() < images.len();
    let (text, usage, stopped) = match live {
        Some((id, emit)) => read_sse(std::io::BufReader::new(resp.into_reader()), emit, &|| is_stopped(id))?,
        None => {
            let v: Value = resp.into_json().map_err(|e| e.to_string())?;
            (v["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string(), usage_of(&v), false)
        }
    };
    Ok(Reply { text, usage, stopped, images_dropped })
}

// OpenCode config for chat seats: no shell, edits, web or search, no sub-agents, and no reads outside its own
// empty folder. (A blanket "*": "deny" stops it from answering at all, so the risky tools are listed one by one.)
const OPENCODE_LOCKDOWN: &str =
    r#"{"permission":{"bash":"deny","edit":"deny","webfetch":"deny","websearch":"deny","codesearch":"deny","task":"deny","external_directory":"deny"}}"#;

// No timeout on CLI agents yet; add a kill timer if one ever hangs.
fn call_cli(s: &Seat, system: &str, user: &str) -> Result<String, String> {
    // A brand-new empty folder for every call, removed afterwards, so the agent has no project to
    // read and nothing is shared between calls. create_dir (not _all) fails if the name already exists.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let scratch = env::temp_dir().join(format!("parley-{}-{stamp}", std::process::id()));
    std::fs::create_dir(&scratch).map_err(|e| e.to_string())?;
    let result = run_cli(s, system, user, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

fn run_cli(s: &Seat, system: &str, user: &str, scratch: &std::path::Path) -> Result<String, String> {
    let last_file = scratch.join("codex-last-message.txt");
    let (mut cmd, input) = if s.id == "claude" {
        let mut c = Command::new(which("claude").ok_or("claude CLI missing")?);
        // No tools, MCP, hooks or settings: just the model talking.
        c.args(["-p", "--model", s.model, "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--system-prompt", system]);
        (c, user.to_string())
    } else if s.id == "codex" {
        // Read-only sandbox, no saved session; the final message lands in a file, free of its logs.
        let mut c = Command::new(which("codex").ok_or("codex CLI missing")?);
        // Shell tool off and a read-only sandbox (no writes, no network). Codex can still read files,
        // so it is told not to; the README says so too.
        c.args(["exec", "--skip-git-repo-check", "--ephemeral", "-s", "read-only", "--color", "never",
                "-c", "model_reasoning_effort=low", "-c", "features.shell_tool=false", "-o"]).arg(&last_file).arg("-");
        (c, format!("{system}\n\nDo not read files or run commands. Answer only from the text below.\n\n{user}"))
    } else {
        let mut c = Command::new(which("opencode").ok_or("opencode missing")?);
        c.args(["run", "-m", &format!("opencode/{}", s.model)])
            .env("OPENCODE_DISABLE_CLAUDE_CODE", "1")
            .env("OPENCODE_CONFIG_CONTENT", OPENCODE_LOCKDOWN);
        let input = format!(
            "Ignore any global rules, skills, memory tools and scoring footers. Do not call any tools.\n\n{system}\n\n{user}"
        );
        (c, input)
    };
    cmd.current_dir(scratch).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // The CLIs sign in with their own saved logins; they never need the API keys in our environment.
    for (k, _) in env::vars_os() {
        let name = k.to_string_lossy().to_uppercase();
        if ["KEY", "TOKEN", "SECRET", "PASSWORD"].iter().any(|w| name.contains(w)) {
            cmd.env_remove(&k);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashing up per turn
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().unwrap();
    std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if s.id == "codex" {
        let text = std::fs::read_to_string(&last_file).unwrap_or_default();
        let _ = std::fs::remove_file(&last_file);
        if !text.trim().is_empty() {
            return Ok(text);
        }
    }
    let text: String = strip_ansi(&String::from_utf8_lossy(&out.stdout))
        .lines()
        .filter(|l| !l.starts_with("> build"))
        .collect::<Vec<_>>()
        .join("\n");
    if !out.status.success() && text.trim().is_empty() {
        let err = strip_ansi(&String::from_utf8_lossy(&out.stderr));
        let tail: String = err.trim().chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(if tail.is_empty() { format!("exited with {}", out.status) } else { tail });
    }
    Ok(text)
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // skip CSI: ESC [ params final-byte
            if chars.next() == Some('[') {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

fn clean(text: &str, name: &str) -> String {
    let mut t = text.to_string();
    while let (Some(a), Some(b)) = (t.find("<think>"), t.find("</think>")) {
        if b < a { break; }
        t.replace_range(a..b + "</think>".len(), "");
    }
    let mut t = t.trim();
    // Models love opening with "Name:" or "**Name**:".
    for prefix in [format!("**{name}**:"), format!("**{name}:**"), format!("{name}:")] {
        if let Some(rest) = t.strip_prefix(prefix.as_str()) {
            t = rest.trim_start();
            break;
        }
    }
    t.trim().to_string()
}

fn say_blocking(seat: &str, topic: &str, brief: &str, history: &[Msg], others: &[String], work: Option<&Work>,
                api: Option<&ApiSeat>, as_name: Option<&str>, images: &[String], live: Live) -> Result<Reply, String> {
    let topic: String = topic.chars().take(500).collect();
    let brief: String = brief.trim().chars().take(4000).collect();
    // Images come from the page as data: URLs; anything else is dropped.
    let images: Vec<String> = images.iter().filter(|u| u.starts_with("data:image/") && u.len() <= 8_000_000).take(4).cloned().collect();
    let tidy = |mut r: Reply, name: &str| {
        r.text = clean(&r.text, name);
        if r.text.is_empty() && !r.stopped {
            r.text = "(said nothing)".into();
        }
        r
    };
    if let Some(a) = api {
        let base = base_for(&a.provider, a.base.as_deref())?;
        let name: String = a.name.chars().take(40).collect();
        let (system, user) = build_prompt(&name, &topic, &brief, history, others, work);
        return Ok(tidy(call_api(&a.provider, &base, &a.model, &system, &user, &images, live)?, &name));
    }
    let s = SEATS.iter().find(|s| s.id == seat).ok_or("unknown seat")?;
    if let Some(reason) = availability(s) {
        return Err(reason);
    }
    // In a room, a friend's seat is called e.g. "Claude_Ben"; it should know that name is its own.
    let name: String = as_name.map(|n| n.chars().filter(|c| c.is_alphanumeric() || *c == '_' || *c == '.').take(40).collect())
        .filter(|n: &String| !n.is_empty()).unwrap_or_else(|| s.name.to_string());
    let (system, user) = build_prompt(&name, &topic, &brief, history, others, work);
    let reply = match s.base {
        Some(base) => {
            let model = if s.id == "ollama" { ollama_model() } else { s.model.to_string() };
            call_api(s.id, base, &model, &system, &user, &images, live)?
        }
        // Command-line seats answer in one piece and can't see images.
        None => {
            let user = if images.is_empty() { user } else { format!("{user}{NO_IMAGES}") };
            Reply { text: call_cli(s, &system, &user)?, images_dropped: !images.is_empty(), ..Default::default() }
        }
    };
    Ok(tidy(reply, &name))
}

#[derive(Serialize)]
struct ProviderInfo {
    id: &'static str,
    name: &'static str,
    env: &'static str,
    free: bool,
    has_key: bool,
}

#[tauri::command]
fn providers() -> Vec<ProviderInfo> {
    PROVIDERS.iter().map(|p| ProviderInfo { id: p.id, name: p.name, env: p.env, free: p.free, has_key: get_key(p.id).is_some() }).collect()
}

/// Save (or, with an empty key, forget) a provider's key in Windows Credential Manager.
/// The key itself never goes back to the page.
#[tauri::command]
fn set_key(provider_id: String, key: String) -> Result<(), String> {
    provider(&provider_id).ok_or("unknown provider")?;
    let key = key.trim();
    #[cfg(windows)]
    {
        let entry = keyring::Entry::new("parley", &provider_id).map_err(|e| e.to_string())?;
        if key.is_empty() {
            let _ = entry.delete_credential();
            Ok(())
        } else {
            entry.set_password(key).map_err(|e| e.to_string())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = key;
        Err("saving keys in the app is Windows-only for now; set the environment variable instead".into())
    }
}

/// Model ids the provider offers for this key, for the seat picker.
#[tauri::command]
async fn list_models(provider_id: String, base: Option<String>) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let base = base_for(&provider_id, base.as_deref())?;
        let key = get_key(&provider_id).ok_or("no key saved for this provider")?;
        let resp = api_request("GET", &format!("{base}/models"), &provider_id, Some(&key), 20).call().map_err(status_error)?;
        let v: serde_json::Value = resp.into_json().map_err(|e| e.to_string())?;
        let list = v["data"].as_array().or_else(|| v["models"].as_array()).cloned().unwrap_or_default();
        let mut ids: Vec<String> = list.iter()
            .filter_map(|m| m["id"].as_str().or_else(|| m["name"].as_str()))
            .map(|id| id.trim_start_matches("models/").to_string())
            .collect();
        ids.sort();
        ids.dedup();
        Ok(ids)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn seats() -> Vec<SeatInfo> {
    tauri::async_runtime::spawn_blocking(|| {
        SEATS.iter().map(|s| SeatInfo {
            id: s.id, name: s.name, letter: s.letter, color: s.color, model: s.model, paid: PAID.contains(&s.id),
            unavailable: availability(s),
        }).collect()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn say(app: tauri::AppHandle, seat: String, topic: String, brief: String, history: Vec<Msg>, others: Vec<String>,
             work: Option<Work>, api: Option<ApiSeat>, as_name: Option<String>, images: Option<Vec<String>>,
             stream: Option<String>) -> Result<Reply, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // With a stream id, API seats send their reply to the page piece by piece as "parley-chunk" events.
        let emit = |t: &str| {
            if let Some(id) = &stream {
                let _ = app.emit("parley-chunk", json!({"id": id, "text": t}));
            }
        };
        let live: Live = stream.as_deref().map(|id| (id, &emit as &dyn Fn(&str)));
        let r = say_blocking(&seat, &topic, &brief, &history, &others, work.as_ref(), api.as_ref(), as_name.as_deref(),
                             images.as_deref().unwrap_or(&[]), live);
        if let (Some(id), Ok(mut v)) = (&stream, STOPPED.lock()) {
            v.retain(|x| x != id);
        }
        r
    })
        .await
        .map_err(|e| e.to_string())?
}

// ---- Saved sessions: one JSON file per session in the app's data folder.
// The page owns the format ({id, title, created, updated, team: [msg], dms: {seat: [msg]}, ...});
// Rust only checks it is JSON, lists it and searches the message text.

fn sessions_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    // PARLEY_DATA_DIR keeps test runs away from a real install's sessions.
    let base = match env::var_os("PARLEY_DATA_DIR") {
        Some(d) => PathBuf::from(d),
        None => app.path().app_data_dir().map_err(|e| e.to_string())?,
    };
    let dir = base.join("sessions");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn session_file(dir: &Path, id: &str) -> Result<PathBuf, String> {
    if id.is_empty() || id.len() > 40 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("bad session id".into());
    }
    Ok(dir.join(format!("{id}.json")))
}

#[derive(Serialize)]
struct SessionInfo {
    id: String,
    title: String,
    updated: f64,
    messages: usize,
    /// Matching lines, when searching.
    hits: Vec<String>,
}

fn write_session(dir: &Path, id: &str, data: &str) -> Result<(), String> {
    if data.len() > 20_000_000 {
        return Err("session is too big to save".into());
    }
    if !serde_json::from_str::<Value>(data).map_err(|e| e.to_string())?.is_object() {
        return Err("session must be a JSON object".into());
    }
    let path = session_file(dir, id)?;
    // Write then rename, so a crash mid-save never leaves half a file.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

fn snippet(who: &str, text: &str, q: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let at = lower[..lower.find(q)?].chars().count();
    let chars: Vec<char> = text.chars().collect();
    let start = at.saturating_sub(40).min(chars.len());
    let end = (at + q.chars().count() + 60).min(chars.len());
    let mid: String = chars[start..end].iter().collect::<String>().replace('\n', " ");
    Some(format!("{who}: {}{mid}{}", if start > 0 { "…" } else { "" }, if end < chars.len() { "…" } else { "" }))
}

/// Every saved session, newest first. With a query, only those whose title or messages contain it.
fn list_sessions(dir: &Path, query: &str) -> Vec<SessionInfo> {
    let q = query.trim().to_lowercase();
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Some(v) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { continue };
        let mut msgs: Vec<&Value> = v["team"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
        if let Some(d) = v["dms"].as_object() {
            msgs.extend(d.values().filter_map(|l| l.as_array()).flatten());
        }
        let title = v["title"].as_str().unwrap_or("Untitled").chars().take(80).collect::<String>();
        let mut hits = Vec::new();
        if !q.is_empty() {
            hits = msgs.iter().filter_map(|m| snippet(m["who"].as_str().unwrap_or(""), m["text"].as_str()?, &q)).take(3).collect();
            if hits.is_empty() && !title.to_lowercase().contains(&q) {
                continue;
            }
        }
        let id = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        out.push(SessionInfo { id, title, updated: v["updated"].as_f64().unwrap_or(0.0), messages: msgs.len(), hits });
    }
    out.sort_by(|a, b| b.updated.total_cmp(&a.updated));
    out
}

#[tauri::command]
fn session_save(app: tauri::AppHandle, id: String, data: String) -> Result<(), String> {
    write_session(&sessions_dir(&app)?, &id, &data)
}

#[tauri::command]
fn sessions(app: tauri::AppHandle, query: String) -> Result<Vec<SessionInfo>, String> {
    Ok(list_sessions(&sessions_dir(&app)?, &query))
}

#[tauri::command]
fn session_load(app: tauri::AppHandle, id: String) -> Result<String, String> {
    std::fs::read_to_string(session_file(&sessions_dir(&app)?, &id)?).map_err(|_| "that session is gone".into())
}

#[tauri::command]
fn save(md: String) -> Result<String, String> {
    let home = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")).ok_or("no home folder")?;
    let dir = PathBuf::from(home).join("Downloads");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let path = dir.join(format!("parley-{stamp}.md"));
    std::fs::write(&path, md).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

mod mcp;

fn main() {
    // `parley --api <provider> <model>` lists the provider's models and asks one question through it.
    let args: Vec<String> = env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--api") {
        let (provider_id, model) = (args.get(i + 1).cloned().unwrap_or_default(), args.get(i + 2).cloned().unwrap_or_default());
        let models = tauri::async_runtime::block_on(list_models(provider_id.clone(), None));
        println!("models: {:?}", models.map(|m| format!("{} found, e.g. {:?}", m.len(), m.iter().take(3).collect::<Vec<_>>())));
        let seat = ApiSeat { name: "Tester".into(), provider: provider_id, model, base: None };
        // PARLEY_BRIEF / PARLEY_ASK let a test send the same workspace rules the app adds.
        let brief = env::var("PARLEY_BRIEF").unwrap_or_default();
        let ask = env::var("PARLEY_ASK").unwrap_or_else(|_| "thoughts?".into());
        let history = vec![Msg { who: "You".into(), text: ask }];
        // PARLEY_IMAGE_URL (a data: URL) tests image input; the reply streams to stdout as it arrives.
        let images: Vec<String> = env::var("PARLEY_IMAGE_URL").into_iter().collect();
        let print = |t: &str| { print!("{t}"); let _ = std::io::stdout().flush(); };
        let r = say_blocking("", "pineapple on pizza", &brief, &history, &["Claude".into()], None, Some(&seat), None, &images, Some(("cli", &print)));
        println!("\nreply: {r:?}");
        return;
    }
    // `parley --selftest` asks every available seat one question and prints the replies.
    if env::args().any(|a| a == "--selftest") {
        let history = vec![Msg { who: "You".into(), text: "thoughts?".into() }];
        let others = vec!["Claude".to_string(), "Gemini".to_string()];
        let handles: Vec<_> = SEATS.iter().map(|s| {
            let history = vec![Msg { who: history[0].who.clone(), text: history[0].text.clone() }];
            let others = others.clone();
            std::thread::spawn(move || {
                let t = std::time::Instant::now();
                // With --work, test the delegation format instead of casual chat.
                let work = env::args().any(|a| a == "--work").then(|| Work {
                    role: "director".into(),
                    task: "The human gave the team this task:\nName the shop and plan its opening week.\n\nYour managers: Gemini, Groq. \
                           Split the task into one clear assignment per manager. Reply ONLY with one line per manager, like:\n@Gemini: their assignment".into(),
                });
                let r = say_blocking(s.id, "what should we call it?", "We are opening a pizza shop that sells only pineapple pizza.", &history, &others, work.as_ref(), None, None, &[], None);
                println!("{:<10} {:>5.1}s  {:?}", s.id, t.elapsed().as_secs_f32(), r.map(|r| r.text.chars().take(120).collect::<String>()));
            })
        }).collect();
        handles.into_iter().for_each(|h| { let _ = h.join(); });
        return;
    }
    // `parley --mcp` is the stdio bridge an MCP client (Claude Desktop...) launches; it never opens the app.
    if env::args().any(|a| a == "--mcp") {
        mcp::run_bridge();
        return;
    }
    let pending = std::sync::Arc::new(mcp::Pending(Default::default()));
    tauri::Builder::default()
        .manage(pending.clone())
        .setup(move |app| {
            mcp::start_server(app.handle().clone(), pending.clone());
            // PARLEY_POS=x,y places the window at a fixed spot (handy on multi-monitor setups).
            if let Some((x, y)) = env::var("PARLEY_POS").ok().and_then(|p| {
                let (x, y) = p.split_once(',')?;
                Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?))
            }) {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
                }
            }
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            seats, say, save, providers, set_key, list_models, detect, list_files, read_file, write_file, run_command,
            stop_stream, session_save, sessions, session_load, mcp::mcp_reply, mcp::mcp_info, mcp::mcp_install_desktop
        ])
        .run(tauri::generate_context!())
        .expect("error while running Parley");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_model_noise() {
        assert_eq!(strip_ansi("\x1b[0m\r\nhi\x1b[1;32m there"), "\nhi there");
        assert_eq!(clean("<think>hmm</think>  **Groq**: nope", "Groq"), "nope");
        assert_eq!(clean("Claude: sure", "Claude"), "sure");
        assert_eq!(clean("Claudette: hi", "Claude"), "Claudette: hi");
    }

    #[test]
    fn custom_address_must_be_https_or_local() {
        assert!(base_for("custom", Some("https://example.com/v1/")).unwrap() == "https://example.com/v1");
        assert!(base_for("custom", Some("http://localhost:8080/v1")).is_ok());
        assert!(base_for("custom", Some("http://example.com/v1")).is_err());
        assert!(base_for("custom", Some("file:///etc/passwd")).is_err());
        assert_eq!(base_for("groq", Some("https://evil.example")).unwrap(), "https://api.groq.com/openai/v1");
    }

    #[test]
    fn workspace_paths_stay_inside_the_folder() {
        let dir = env::temp_dir().join(format!("parley-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let root = dir.to_string_lossy().to_string();
        assert!(confined(&root, "src/main.rs").is_ok());
        assert!(confined(&root, "new/file.txt").is_ok());
        assert!(confined(&root, "../escape.txt").is_err());
        assert!(confined(&root, "src/../../escape.txt").is_err());
        assert!(confined(&root, "C:/Windows/win.ini").is_err());
        assert!(confined(&root, "/etc/passwd").is_err());
        assert!(confined(&root, "").is_err());
        // Names Windows would quietly change or follow somewhere else.
        for bad in [" .env", ".env ", "config/.env", "src/main.rs.", "src /main.rs", "src/main.rs ./x", "notes.txt:hidden",
                    "SECRET~1.TXT", "src/..hidden", "./.git/config", "certs/server.pem", "aws_credentials.json"] {
            assert!(confined(&root, bad).is_err(), "{bad:?}");
            assert!(write_file(root.clone(), bad.into(), "x".into()).is_err(), "{bad:?}");
            assert!(read_file(root.clone(), bad.into()).is_err(), "{bad:?}");
        }
        assert!(confined(&root, " src/main.rs ").is_ok());  // whitespace around the whole path is just trimmed
        assert!(confined(&root, "./src/x~y.txt").is_ok());
        assert!(read_file(root.clone(), "src/missing.txt".into()).unwrap_err().contains("doesn't exist"));
        write_file(root.clone(), "src/a.txt".into(), "hi".into()).unwrap();
        assert_eq!(read_file(root.clone(), "src/a.txt".into()).unwrap(), "hi");
        assert_eq!(list_files(root.clone()).unwrap(), vec!["src/a.txt".to_string()]);
        let r = tauri::async_runtime::block_on(run_command(root.clone(), "echo parley-ok".into())).unwrap();
        assert!(r.output.contains("parley-ok") && r.code == Some(0));
        for secret in [".env", "config/.env.local", "certs/server.pem", "id_rsa", "aws_credentials.json", ".git/config"] {
            assert!(is_secret(secret), "{secret}");
        }
        assert!(!is_secret("src/main.rs") && !is_secret("README.md"));
        // A dangling link inside the folder that points outside must be refused.
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(env::temp_dir().join("parley-outside.txt"), dir.join("link.txt")).is_ok();
        #[cfg(not(windows))]
        let linked = std::os::unix::fs::symlink(env::temp_dir().join("parley-outside.txt"), dir.join("link.txt")).is_ok();
        if linked {
            assert!(confined(&root, "link.txt").is_err());
            assert!(write_file(root.clone(), "link.txt".into(), "x".into()).is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_streamed_replies() {
        use std::cell::RefCell;
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}

: keep-alive
data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}

data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":3,\"cost\":0.0001}}

data: [DONE]
";
        let got = RefCell::new(String::new());
        let (text, usage, stopped) = read_sse(sse.as_bytes(), &|t| got.borrow_mut().push_str(t), &|| false).unwrap();
        assert_eq!((text.as_str(), got.into_inner().as_str(), stopped), ("Hello", "Hello", false));
        assert_eq!(usage, Some(Usage { prompt: 12, completion: 3, cost: Some(0.0001) }));
        // Groq's usage lives under x_groq; a provider that ignores `stream` sends plain JSON.
        let groq = "data: {\"choices\":[{\"delta\":{}}],\"x_groq\":{\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":1}}}
";
        assert_eq!(read_sse(groq.as_bytes(), &|_| {}, &|| false).unwrap().1.unwrap().prompt, 5);
        let plain = "{\"choices\":[{\"message\":{\"content\":\"hi\"}}]}";
        assert_eq!(read_sse(plain.as_bytes(), &|_| {}, &|| false).unwrap().0, "hi");
        assert!(read_sse("data: {\"error\":{\"message\":\"bad model\"}}
".as_bytes(), &|_| {}, &|| false).is_err());
        // Stop ends the read and keeps what arrived.
        assert!(read_sse(sse.as_bytes(), &|_| {}, &|| true).unwrap().2);
    }

    #[test]
    fn sessions_save_list_and_search() {
        let dir = env::temp_dir().join(format!("parley-sessions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = json!({"title": "Pizza names", "updated": 2.0,
            "team": [{"who": "You", "text": "name the shop"}, {"who": "gemini.me", "text": "Call it Pineapple Express"}],
            "dms": {"groq": [{"who": "groq.me", "text": "Ödd unicode first, then the word Pineapple"}]}});
        write_session(&dir, "s1", &a.to_string()).unwrap();
        write_session(&dir, "s2", &json!({"title": "Other", "updated": 3.0, "team": []}).to_string()).unwrap();
        assert!(write_session(&dir, "../evil", "{}").is_err());
        assert!(write_session(&dir, "s3", "not json").is_err());
        let all = list_sessions(&dir, "");
        assert_eq!(all.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s2", "s1"]);
        assert_eq!(all[1].messages, 3);
        let hits = list_sessions(&dir, "PINEAPPLE");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].hits.len(), 2);
        assert!(hits[0].hits[0].starts_with("gemini.me: Call it Pineapple"));
        assert_eq!(list_sessions(&dir, "pizza").len(), 1);  // title match
        assert!(list_sessions(&dir, "nothing like this").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn saved_key_round_trip() {
        // Uses the real Credential Manager under the "custom" slot, then removes it.
        let before = stored_key("custom");
        set_key("custom".into(), "test-key-123".into()).unwrap();
        assert_eq!(get_key("custom").as_deref(), Some("test-key-123"));
        set_key("custom".into(), String::new()).unwrap();
        assert_eq!(stored_key("custom"), None);
        if let Some(k) = before {
            set_key("custom".into(), k).unwrap();
        }
    }
}
