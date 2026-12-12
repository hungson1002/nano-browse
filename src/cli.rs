use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use serde_json::{Value, json};

use crate::bench;
use crate::engine::{BrowserEngine, EngineConfig};
use crate::gui;
use crate::mcp;
use crate::server;
use crate::snapshot::SnapshotMode;

#[derive(Parser)]
#[command(
    name = "nano-browse",
    version,
    about = "Ultra-low-RAM headless browser for AI agents (Rust + QuickJS + html5ever)"
)]
pub struct Cli {
    /// Port for the local stateful HTTP micro-daemon
    #[arg(long, global = true, default_value_t = 9333)]
    pub port: u16,

    /// Optional tab ID (e.g. t1, t2)
    #[arg(long, global = true)]
    pub tab: Option<String>,

    /// Private tab for one agent: created on first use, reused after (`sessions close NAME` closes it)
    #[arg(long, global = true)]
    pub session: Option<String>,

    /// Run command in-process without starting/connecting to a background daemon
    #[arg(long, global = true)]
    pub oneshot: bool,

    /// Print structured JSON output
    #[arg(long, global = true)]
    pub json: bool,

    /// Disable inline JavaScript execution on page load
    #[arg(long, global = true)]
    pub no_js: bool,

    /// Use the lightweight QuickJS engine instead of auto-starting the real (hidden WebView2) browser
    #[arg(long, global = true)]
    pub headless: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Launch the Native Win32 Desktop Browser Window + HTTP Agent Daemon
    Gui {
        #[arg(long)]
        url: Option<String>,
        /// Run the full browser with no visible window (agent mode)
        #[arg(long)]
        hidden: bool,
    },
    /// Attach local file(s) of any size to an <input type=file> (@eN ref or CSS selector) via CDP
    Upload {
        target: String,
        #[arg(required = true, num_args = 1..)]
        files: Vec<String>,
    },
    /// Show, hide or query the browser window: status | show | hide
    Window {
        #[arg(default_value = "status")]
        action: String,
    },
    /// Quit the live browser process
    Quit,
    /// Agent sessions (private tabs): list | close NAME
    Sessions {
        #[arg(default_value = "list")]
        action: String,
        name: Option<String>,
    },
    /// List recent downloads (file path, state, size)
    Downloads {
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Hidden mode answers alert/confirm/prompt automatically: log | accept [--text T] | dismiss
    Dialogs {
        #[arg(default_value = "log")]
        action: String,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        clear: bool,
    },
    /// Navigate to a URL and print an AI-ready snapshot with @eN refs
    Open { url: String },
    /// Print the current page snapshot
    Snapshot {
        #[arg(long, default_value = "compact")]
        mode: String,
        #[arg(long)]
        max_elements: Option<usize>,
    },
    /// Click an element by @eN ref or CSS selector
    Click { target: String },
    /// Fill an input, textarea, or select by @eN ref or CSS selector
    Fill { target: String, value: String },
    /// Submit a form (defaults to first <form> on page)
    Submit { target: Option<String> },
    /// Execute sandboxed QuickJS JavaScript against the live page DOM
    Eval { script: String },
    /// Extract clean Markdown from the current page (or pass --url in oneshot mode)
    Markdown {
        #[arg(long)]
        url: Option<String>,
        #[arg(long, default_value_t = true)]
        main_only: bool,
        #[arg(long, default_value_t = 16000)]
        max_chars: usize,
    },
    /// Extract structured JSON records using CSS selector and field specs (key=subselector@attr)
    Extract {
        selector: String,
        #[arg(short = 'f', long = "field")]
        fields: Vec<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Navigate back in tab history
    Back,
    /// Capture screenshot of the live NanoBrowse window (supports --full-page and --annotate)
    Screenshot {
        #[arg(long)]
        full_page: bool,
        #[arg(long)]
        annotate: bool,
        #[arg(long)]
        out: Option<String>,
    },
    /// Hover pointer over an element by @eN ref or CSS selector
    Hover { target: String },
    /// Type text character-by-character into an input or focused element
    Type {
        target: Option<String>,
        text: String,
        #[arg(long)]
        clear: bool,
    },
    /// Send a keyboard key (Enter, Escape, Tab, ArrowDown, etc.)
    Key {
        key: String,
        #[arg(long)]
        target: Option<String>,
    },
    /// Scroll viewport or element (up, down, left, right, top, bottom)
    Scroll {
        #[arg(default_value = "down")]
        direction: String,
        #[arg(long, default_value_t = 520)]
        amount: i64,
        #[arg(long)]
        target: Option<String>,
    },
    /// Select an option in a <select> dropdown by value or visible label
    Select { target: String, value: String },
    /// Wait for selector, text, or URL substring (survives navigation)
    Wait {
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        url_contains: Option<String>,
        #[arg(long, default_value_t = 5000)]
        timeout_ms: u64,
    },
    /// Navigate forward in tab history
    Forward,
    /// Reload current tab
    Reload,
    /// Read recent console logs from the live tab
    Console {
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Read recent fetch/XHR network requests from the live tab
    Network {
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Print native Chrome DevTools Protocol (CDP) & Agent endpoints
    Cdp,
    /// Manage browser tabs: list | new | switch <id> | close [id]
    Tabs {
        #[arg(default_value = "list")]
        action: String,
        id: Option<String>,
    },
    /// Clear bounded tab history/console and trim OS working set
    Compact,
    /// Show exact OS RAM usage (Working Set RSS & Private MB)
    Memory,
    /// Start the HTTP micro-daemon and live Agent Inspector UI
    Serve,
    /// Start the MCP (Model Context Protocol) JSON-RPC 2.0 stdio server
    Mcp,
    /// Run built-in autonomous agent self-test and OS RAM benchmark
    Bench,
    /// Stop the running background daemon on --port
    Stop,
}

fn daemon_base(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn daemon_alive(port: u16) -> bool {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(400)))
        .build()
        .new_agent();
    agent
        .get(&format!("{}/v1/health", daemon_base(port)))
        .call()
        .is_ok()
}

fn ensure_daemon(port: u16) -> Result<(), String> {
    if daemon_alive(port) {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.args(["serve", "--port", &port.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x00000008;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
    }

    cmd.spawn()
        .map_err(|e| format!("Failed to spawn background daemon: {e}"))?;

    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        if daemon_alive(port) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(40));
    }
    Err(format!("Timed out waiting for daemon on port {port}"))
}

static CLI_SESSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn daemon_call(port: u16, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let body = body.map(|mut b| {
        if method == "POST" {
            if let Some(s) = CLI_SESSION.get() {
                let has_tab = b["tab"].as_str().is_some_and(|t| !t.is_empty());
                let global = ["window", "quit", "dialogs", "tabs", "sessions"].iter().any(|a| b["action"] == *a);
                if b.is_object() && !has_tab && !global && b["session"].is_null() {
                    b["session"] = Value::String(s.clone());
                }
            }
        }
        b
    });
    let url = format!("{}{}", daemon_base(port), path);
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(25)))
        .build()
        .new_agent();

    let mut resp = match method {
        "GET" => agent
            .get(&url)
            .call()
            .map_err(|e| format!("Daemon GET {path} failed: {e}"))?,
        "DELETE" => agent
            .delete(&url)
            .call()
            .map_err(|e| format!("Daemon DELETE {path} failed: {e}"))?,
        _ => {
            let payload = body.unwrap_or_else(|| json!({})).to_string();
            agent
                .post(&url)
                .header("Content-Type", "application/json")
                .send(payload.as_bytes())
                .map_err(|e| format!("Daemon POST {path} failed: {e}"))?
        }
    };

    let status = resp.status().as_u16();
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Failed reading daemon response: {e}"))?;
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid JSON from daemon ({status}): {e} — {text}"))?;

    if status >= 400 {
        let err_msg = val["error"]
            .as_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|| text);
        return Err(err_msg);
    }
    Ok(val)
}

fn parse_field_specs(specs: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::with_capacity(specs.len());
    for s in specs {
        let (k, v) = s
            .split_once('=')
            .ok_or_else(|| format!("Invalid field spec '{s}'. Expected key=selector[@attr]"))?;
        out.push((k.trim().to_string(), v.trim().to_string()));
    }
    Ok(out)
}

fn print_val(val: &Value, json_mode: bool) {
    if json_mode {
        println!("{}", serde_json::to_string_pretty(val).unwrap_or_default());
        return;
    }
    if let Some(text) = val["snapshot"]["text"].as_str() {
        println!("{text}");
        if let Some(rss) = val["memory"]["working_set_mb"].as_f64() {
            println!("\n[RAM: {rss:.2} MB RSS]");
        }
    } else if let Some(text) = val["text"].as_str() {
        println!("{text}");
    } else if let Some(md) = val["markdown"].as_str() {
        println!("{md}");
    } else {
        println!("{}", serde_json::to_string_pretty(val).unwrap_or_default());
    }
}

pub fn run_from_env() -> Result<(), String> {
    let cli = Cli::parse();
    let mut cfg = EngineConfig::default();
    if cli.no_js {
        cfg.enable_js_on_load = false;
    }

    let cmd = match cli.command {
        None => return gui::run_gui(cli.port, cfg, None),
        Some(Commands::Gui { url, hidden }) => {
            if hidden || cfg!(windows) {
                crate::live::spawn_gui(hidden, url.as_deref())?;
                if hidden {
                    crate::live::ensure_live(cli.port)?;
                    println!("{}", json!({ "ok": true, "live_gui": true, "hidden": true, "port": cli.port }));
                }
                return Ok(());
            }
            return gui::run_gui(cli.port, cfg, url);
        }
        Some(c) => c,
    };

    match cmd {
        Commands::Serve => server::run_http_daemon(cli.port, cfg),
        Commands::Mcp => mcp::serve_stdio(cfg).map_err(|e| format!("MCP I/O error: {e}")),
        Commands::Bench => {
            let rep = bench::run_benchmark()?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
            } else {
                bench::print_bench_report(&rep);
            }
            Ok(())
        }
        Commands::Stop => {
            if !daemon_alive(cli.port) {
                if cli.json {
                    println!("{}", json!({ "ok": true, "running": false }));
                } else {
                    println!("No daemon running on port {}", cli.port);
                }
                Ok(())
            } else {
                let res = daemon_call(cli.port, "POST", "/v1/shutdown", Some(json!({})))?;
                print_val(&res, cli.json);
                Ok(())
            }
        }
        cmd if cli.oneshot => {
            let mut engine = BrowserEngine::new(cfg);
            let tab = cli.tab.as_deref();
            match cmd {
                Commands::Open { url } => {
                    let rep = engine.open_url(tab, &url, None)?;
                    print_val(&serde_json::to_value(rep).unwrap(), cli.json);
                    Ok(())
                }
                Commands::Markdown {
                    url,
                    main_only,
                    max_chars,
                } => {
                    if let Some(u) = url {
                        engine.open_url(tab, &u, None)?;
                    }
                    let md = engine.markdown(tab, main_only, max_chars)?;
                    print_val(&json!({ "markdown": md }), cli.json);
                    Ok(())
                }
                Commands::Memory => {
                    let rep = engine.memory_report();
                    print_val(&serde_json::to_value(rep).unwrap(), cli.json);
                    Ok(())
                }
                Commands::Upload { .. } | Commands::Window { .. } | Commands::Quit | Commands::Dialogs { .. } | Commands::Downloads { .. } | Commands::Sessions { .. } => {
                    Err("upload/window/quit need the live browser; drop --oneshot".into())
                }
                Commands::Eval { script } => {
                    let rep = engine.eval_js(tab, &script)?;
                    print_val(&serde_json::to_value(rep).unwrap(), cli.json);
                    Ok(())
                }
                _ => Err("Use stateful daemon mode (omit --oneshot) for multi-step commands like click/fill/submit/snapshot/back.".into()),
            }
        }
        cmd => {
            if cli.headless || crate::live::autolive_disabled() {
                ensure_daemon(cli.port)?;
            } else {
                crate::live::ensure_live(cli.port)?;
            }
            let tab_val = cli.tab.clone();
            if let Some(s) = cli.session.clone().or_else(|| std::env::var("NANOBROWSE_SESSION").ok()).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("off")) {
                let _ = CLI_SESSION.set(s);
            }
            match cmd {
                Commands::Open { url } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/open",
                        Some(json!({ "url": url, "tab": tab_val, "run_js": !cli.no_js })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Snapshot { mode, max_elements } => {
                    let m = SnapshotMode::parse(&mode);
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/snapshot",
                        Some(json!({ "tab": tab_val, "mode": m, "max_elements": max_elements })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Click { target } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/click",
                        Some(json!({ "tab": tab_val, "target": target })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Fill { target, value } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/fill",
                        Some(json!({ "tab": tab_val, "target": target, "value": value })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Submit { target } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/submit",
                        Some(json!({ "tab": tab_val, "target": target })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Eval { script } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/eval",
                        Some(json!({ "tab": tab_val, "script": script })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Markdown {
                    url,
                    main_only,
                    max_chars,
                } => {
                    if let Some(u) = url {
                        let _ = daemon_call(
                            cli.port,
                            "POST",
                            "/v1/open",
                            Some(json!({ "url": u, "tab": tab_val, "run_js": !cli.no_js })),
                        )?;
                    }
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/markdown",
                        Some(json!({ "tab": tab_val, "main_only": main_only, "max_chars": max_chars })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Extract {
                    selector,
                    fields,
                    limit,
                } => {
                    let parsed = parse_field_specs(&fields)?;
                    let mut map = serde_json::Map::new();
                    for (k, v) in parsed {
                        map.insert(k, Value::String(v));
                    }
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/extract",
                        Some(json!({
                            "tab": tab_val,
                            "selector": selector,
                            "fields": Value::Object(map),
                            "limit": limit
                        })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Back => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/back",
                        Some(json!({ "tab": tab_val })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Screenshot {
                    full_page,
                    annotate,
                    out,
                } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/live/exec",
                        Some(json!({
                            "action": "screenshot",
                            "full_page": full_page,
                            "annotate": annotate,
                            "save_path": out,
                        })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Hover { target } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/hover",
                        Some(json!({ "tab": tab_val, "target": target })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Type {
                    target,
                    text,
                    clear,
                } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/type",
                        Some(json!({ "tab": tab_val, "target": target, "text": text, "clear": clear })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Key { key, target } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/press_key",
                        Some(json!({ "tab": tab_val, "key": key, "target": target })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Scroll {
                    direction,
                    amount,
                    target,
                } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/scroll",
                        Some(json!({ "tab": tab_val, "direction": direction, "amount": amount, "target": target })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Select { target, value } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/select",
                        Some(json!({ "tab": tab_val, "target": target, "value": value })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Wait {
                    target,
                    text,
                    url_contains,
                    timeout_ms,
                } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/wait_for",
                        Some(json!({
                            "tab": tab_val,
                            "target": target,
                            "text": text,
                            "url_contains": url_contains,
                            "timeout_ms": timeout_ms
                        })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Forward => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/forward",
                        Some(json!({ "tab": tab_val })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Reload => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/reload",
                        Some(json!({ "tab": tab_val })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Console { limit } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/console",
                        Some(json!({ "tab": tab_val, "limit": limit })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Network { limit } => {
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/network",
                        Some(json!({ "tab": tab_val, "limit": limit })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Cdp => {
                    let res = daemon_call(cli.port, "GET", "/v1/agent/spec", None)?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Tabs { action, id } => {
                    let res = match action.as_str() {
                        "new" => daemon_call(cli.port, "POST", "/v1/tabs", Some(json!({})))?,
                        "switch" => daemon_call(
                            cli.port,
                            "POST",
                            "/v1/tabs/switch",
                            Some(json!({ "tab": id.or(tab_val) })),
                        )?,
                        "close" => daemon_call(
                            cli.port,
                            "POST",
                            "/v1/tabs/close",
                            Some(json!({ "tab": id.or(tab_val) })),
                        )?,
                        _ => daemon_call(cli.port, "GET", "/v1/tabs", None)?,
                    };
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Compact => {
                    let res = daemon_call(cli.port, "POST", "/v1/compact", Some(json!({})))?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Memory => {
                    let res = daemon_call(cli.port, "GET", "/v1/memory", None)?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Gui { .. } | Commands::Serve | Commands::Mcp | Commands::Bench | Commands::Stop => unreachable!(),
                Commands::Upload { target, files } => {
                    let abs: Vec<String> = files
                        .iter()
                        .map(|f| std::fs::canonicalize(f).map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_string()).unwrap_or_else(|_| f.clone()))
                        .collect();
                    let res = daemon_call(
                        cli.port,
                        "POST",
                        "/v1/live/exec",
                        Some(json!({ "action": "upload", "target": target, "files": abs, "tab": tab_val })),
                    )?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Window { action } => {
                    let res = daemon_call(cli.port, "POST", "/v1/live/exec", Some(json!({ "action": "window", "sub": action })))?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Sessions { action, name } => {
                    let res = daemon_call(cli.port, "POST", "/v1/live/exec",
                        Some(json!({ "action": "sessions", "sub": action, "name": name.or(cli.session.clone()) })))?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Downloads { limit } => {
                    let st = daemon_call(cli.port, "GET", "/v1/browser/state", None)?;
                    let list: Vec<Value> = st["downloads"].as_array().cloned().unwrap_or_default().into_iter().take(limit).collect();
                    print_val(&json!({ "downloads": list }), cli.json);
                    Ok(())
                }
                Commands::Dialogs { action, text, clear } => {
                    let res = daemon_call(cli.port, "POST", "/v1/live/exec",
                        Some(json!({ "action": "dialogs", "sub": action, "text": text, "clear": clear })))?;
                    print_val(&res, cli.json);
                    Ok(())
                }
                Commands::Quit => {
                    let res = daemon_call(cli.port, "POST", "/v1/live/exec", Some(json!({ "action": "quit" })))
                        .unwrap_or_else(|_| json!({ "ok": true, "quitting": true }));
                    print_val(&res, cli.json);
                    Ok(())
                }
            }
        }
    }
}
