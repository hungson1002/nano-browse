use std::io::{self, BufRead, BufReader, Read, Write};
use std::time::Duration;

use serde_json::{Value, json};

use crate::engine::{BrowserEngine, EngineConfig};
use crate::snapshot::SnapshotMode;

fn mcp_tools_schema() -> Value {
    json!([
        {
            "name": "browse_open",
            "description": "Navigate to an HTTP/HTTPS URL and return a compact AI-ready snapshot with @eN interactive element refs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "Target HTTP or HTTPS URL" },
                    "tab": { "type": "string", "description": "Optional tab ID (default: active tab)" },
                    "run_js": { "type": "boolean", "description": "Execute inline scripts on load (default: true)" }
                },
                "required": ["url"]
            }
        },
        {
            "name": "browse_snapshot",
            "description": "Return the current page snapshot with @eN interactive refs without re-fetching.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tab": { "type": "string" },
                    "mode": { "type": "string", "enum": ["compact", "interactive", "full"] },
                    "max_elements": { "type": "integer" }
                }
            }
        },
        {
            "name": "browse_click",
            "description": "Click an interactive element by @eN ref, CSS selector, visible 'text=...' label, or {x, y} coordinates.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "@e1 ref, CSS selector, or text=Label" },
                    "x": { "type": "number", "description": "Optional viewport X coordinate" },
                    "y": { "type": "number", "description": "Optional viewport Y coordinate" },
                    "tab": { "type": "string" }
                }
            }
        },
        {
            "name": "browse_hover",
            "description": "Move pointer over an element (@eN ref, CSS selector, text=..., or coordinates) to trigger hover menus and tooltips.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "tab": { "type": "string" }
                }
            }
        },
        {
            "name": "browse_fill",
            "description": "Fill an input, textarea, or select element by @eN ref or CSS selector.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string" },
                    "value": { "type": "string" },
                    "tab": { "type": "string" }
                },
                "required": ["target", "value"]
            }
        },
        {
            "name": "browse_window",
            "description": "The real browser runs hidden in the background (auto-started by any tool). Use action 'show' when a human must log in or solve something, 'hide' to send it back to the background, 'status' to check, 'quit' to close it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["status", "show", "hide", "quit"] }
                }
            }
        },
        {
            "name": "browse_downloads",
            "description": "List recent downloads of the hidden browser (saved file path, state, bytes). Files go to the user's Downloads folder.",
            "inputSchema": { "type": "object", "properties": { "limit": { "type": "integer" } } }
        },
        {
            "name": "browse_dialogs",
            "description": "alert/confirm/prompt are answered automatically in the hidden browser (default: accept). action 'log' returns what dialogs appeared (message, kind, answer); 'accept' (optional text = prompt() answer) or 'dismiss' sets how future dialogs are answered.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["log", "accept", "dismiss"] },
                    "text": { "type": "string" },
                    "clear": { "type": "boolean" }
                }
            }
        },
        {
            "name": "browse_upload",
            "description": "Attach one or more local files to an <input type=\"file\"> via CDP DOM.setFileInputFiles (works for any file size, including videos and images).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "files": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Absolute local file path(s) to upload."
                    },
                    "target": {
                        "type": "string",
                        "description": "Optional CSS selector for the file input (defaults to 'input[type=\"file\"]')."
                    },
                    "tab": { "type": "string" }
                },
                "required": ["files"]
            }
        },
        {
            "name": "browse_submit",
            "description": "Submit a form (by @eN ref or CSS selector, defaults to first <form>).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string" },
                    "tab": { "type": "string" }
                }
            }
        },
        {
            "name": "browse_eval",
            "description": "Execute sandboxed QuickJS JavaScript against the live page DOM (4 MiB heap limit, 1.5s watchdog).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "script": { "type": "string" },
                    "tab": { "type": "string" }
                },
                "required": ["script"]
            }
        },
        {
            "name": "browse_markdown",
            "description": "Extract clean Markdown content from the current page for reading/RAG.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tab": { "type": "string" },
                    "main_only": { "type": "boolean" },
                    "max_chars": { "type": "integer" }
                }
            }
        },
        {
            "name": "browse_extract",
            "description": "Extract structured JSON objects matching an item CSS selector and optional field specs (e.g. {\"title\": \".title\", \"link\": \"a@href\"}).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "selector": { "type": "string" },
                    "fields": { "type": "object", "additionalProperties": { "type": "string" } },
                    "limit": { "type": "integer" },
                    "tab": { "type": "string" }
                },
                "required": ["selector"]
            }
        },
        {
            "name": "browse_back",
            "description": "Navigate back in the tab's bounded history.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tab": { "type": "string" }
                }
            }
        },
        {
            "name": "browse_tabs",
            "description": "Manage browser tabs: action = list | new | switch | close.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "new", "switch", "close"] },
                    "tab": { "type": "string" }
                }
            }
        },
        {
            "name": "browse_memory",
            "description": "Inspect real OS process RAM (Working Set / Private MB) and optionally compact history/working set.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "compact": { "type": "boolean" }
                }
            }
        },
        {
            "name": "browse_screenshot",
            "description": "Capture a PNG screenshot (viewport or full scrolled page, optionally annotated with @eN Set-of-Mark boxes) of the live NanoBrowse window.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "full_page": { "type": "boolean", "description": "Scroll and capture the entire page height (default: false)" },
                    "annotate": { "type": "boolean", "description": "Draw numbered @eN Set-of-Mark bounding boxes on interactive elements (default: false)" },
                    "save_path": { "type": "string", "description": "Optional file path to save the PNG image" }
                }
            }
        },
        {
            "name": "browse_type",
            "description": "Type text character-by-character (firing keyboard/input events for search boxes, React/Vue apps, autocomplete).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "Optional @eN ref, CSS selector, or text=... (defaults to focused element)" },
                    "text": { "type": "string" },
                    "clear": { "type": "boolean" },
                    "tab": { "type": "string" }
                },
                "required": ["text"]
            }
        },
        {
            "name": "browse_press_key",
            "description": "Dispatch a keyboard key press (Enter, Escape, Tab, ArrowDown, ArrowUp, Backspace, etc.) to the active or targeted element.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "key": { "type": "string", "description": "Key name such as Enter, Escape, Tab, ArrowDown" },
                    "target": { "type": "string" },
                    "modifiers": { "type": "array", "items": { "type": "string" } },
                    "tab": { "type": "string" }
                },
                "required": ["key"]
            }
        },
        {
            "name": "browse_scroll",
            "description": "Scroll the page (up, down, left, right, top, bottom) or scroll a target element into view.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "direction": { "type": "string", "enum": ["up", "down", "left", "right", "top", "bottom"] },
                    "amount": { "type": "integer", "description": "Pixels to scroll (default 520)" },
                    "target": { "type": "string" },
                    "tab": { "type": "string" }
                }
            }
        },
        {
            "name": "browse_select",
            "description": "Choose an option inside a <select> dropdown by value or visible label.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string" },
                    "value": { "type": "string" },
                    "tab": { "type": "string" }
                },
                "required": ["target", "value"]
            }
        },
        {
            "name": "browse_wait_for",
            "description": "Wait until a selector becomes visible, page text appears, or URL contains a substring (survives navigation).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string" },
                    "text": { "type": "string" },
                    "url_contains": { "type": "string" },
                    "timeout_ms": { "type": "integer" },
                    "tab": { "type": "string" }
                }
            }
        },
        {
            "name": "browse_forward",
            "description": "Navigate forward in tab history.",
            "inputSchema": { "type": "object", "properties": { "tab": { "type": "string" } } }
        },
        {
            "name": "browse_reload",
            "description": "Reload the active or specified tab.",
            "inputSchema": { "type": "object", "properties": { "tab": { "type": "string" } } }
        },
        {
            "name": "browse_console",
            "description": "Read recent browser console logs and uncaught runtime errors from the live tab.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer" },
                    "clear": { "type": "boolean" },
                    "tab": { "type": "string" }
                }
            }
        },
        {
            "name": "browse_network",
            "description": "Read recent fetch/XHR network requests and HTTP status codes observed on the live tab.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer" },
                    "clear": { "type": "boolean" },
                    "tab": { "type": "string" }
                }
            }
        }
    ])
}

/// Per-agent private tab. Every MCP client (one stdio server process per agent) gets its own tab by
/// default, so agents running at the same time never act on each other's page.
/// NANOBROWSE_SESSION=<name> picks a fixed name, =off shares the active tab like before.
fn default_session() -> Option<String> {
    static S: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    S.get_or_init(|| match std::env::var("NANOBROWSE_SESSION") {
        Ok(v) if matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "none" | "0" | "false") => None,
        Ok(v) if !v.trim().is_empty() && !v.trim().eq_ignore_ascii_case("auto") => Some(v.trim().to_string()),
        _ => Some(format!("mcp-{}", std::process::id())),
    })
    .clone()
}

static CALL_SESSION: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

const GLOBAL_ACTIONS: &[&str] = &["window", "quit", "dialogs", "tabs", "sessions"];

fn with_session(mut payload: Value) -> Value {
    let has_tab = payload["tab"].as_str().is_some_and(|t| !t.is_empty());
    let global = GLOBAL_ACTIONS.iter().any(|a| payload["action"] == *a);
    if !has_tab && !global && payload["session"].is_null() {
        if let Some(s) = CALL_SESSION.lock().ok().and_then(|g| g.clone()) {
            payload["session"] = Value::String(s);
        }
    }
    payload
}

/// Closes this agent's private tab when the MCP client disconnects (never starts the browser for it).
fn close_default_session() {
    let Some(name) = default_session() else { return };
    if crate::live::live_status(9333) != Some(true) {
        return;
    }
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3)))
        .http_status_as_error(false)
        .build()
        .new_agent();
    let body = json!({ "action": "sessions", "sub": "close", "name": name }).to_string();
    let _ = agent
        .post("http://127.0.0.1:9333/v1/live/exec")
        .header("Content-Type", "application/json")
        .send(body.as_bytes());
}

fn live_exec_if_running(payload: Value) -> Option<Result<Value, String>> {
    let payload = with_session(payload);
    let quick = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(250)))
        .http_status_as_error(false)
        .build()
        .new_agent();
    let _ = &quick;
    // Auto-start the real browser hidden in the background; fall back to QuickJS only if that fails.
    if let Err(e) = crate::live::ensure_live(9333) {
        if ["upload", "window", "quit", "dialogs"].iter().any(|a| payload["action"] == *a) {
            return Some(Err(e));
        }
        return None;
    }

    let exec_agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .new_agent();
    let mut resp = match exec_agent
        .post("http://127.0.0.1:9333/v1/live/exec")
        .header("Content-Type", "application/json")
        .send(payload.to_string().as_bytes())
    {
        Ok(r) => r,
        Err(e) => return Some(Err(format!("Live bridge failed: {e}"))),
    };
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    let val: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => return Some(Err(format!("Invalid JSON from live bridge ({status}): {e}"))),
    };
    if status >= 400 {
        let msg = val["error"].as_str().unwrap_or(&text).to_string();
        return Some(Err(msg));
    }
    Some(Ok(val))
}

fn try_live_tool(name: &str, args: &Value) -> Option<Value> {
    if args["headless"].as_bool() == Some(true) {
        return None;
    }
    if name == "browse_downloads" {
        crate::live::ensure_live(9333).ok()?;
        let quick = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .http_status_as_error(false)
            .build()
            .new_agent();
        let mut resp = quick.get("http://127.0.0.1:9333/v1/browser/state").call().ok()?;
        let st: Value = serde_json::from_str(&resp.body_mut().read_to_string().ok()?).ok()?;
        let lim = args["limit"].as_u64().unwrap_or(10) as usize;
        let list: Vec<Value> = st["downloads"].as_array().cloned().unwrap_or_default().into_iter().take(lim).collect();
        let out = json!({ "downloads": list });
        return Some(tool_ok_text(serde_json::to_string_pretty(&out).unwrap_or_default(), out));
    }
    if name == "browse_memory" {
        let quick = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_millis(600)))
            .http_status_as_error(false)
            .build()
            .new_agent();
        let mut st_resp = quick.get("http://127.0.0.1:9333/v1/live/status").call().ok()?;
        let st_json: Value = serde_json::from_str(&st_resp.body_mut().read_to_string().ok()?).ok()?;
        if !st_json["live_gui"].as_bool().unwrap_or(false) {
            return None;
        }
        let mut br_resp = quick.get("http://127.0.0.1:9333/v1/browser/state").call().ok()?;
        let br_val: Value = serde_json::from_str(&br_resp.body_mut().read_to_string().ok()?).ok()?;
        let summary = json!({
            "live_gui": true,
            "cdp_port": br_val["cdp_port"],
            "tabs_open": br_val["tab_stats"]["total_tabs"].as_u64().unwrap_or(1),
            "process": br_val["memory"],
            "memory": br_val["memory"],
            "tab_stats": br_val["tab_stats"],
            "blocked": br_val["blocked"],
        });
        let pretty = serde_json::to_string_pretty(&summary).unwrap_or_default();
        return Some(tool_ok_text(pretty, summary));
    }

    let payload = match name {
        "browse_open" => json!({ "action": "open", "url": args["url"], "tab": args["tab"] }),
        "browse_snapshot" => json!({ "action": "snapshot", "max_elements": args["max_elements"], "tab": args["tab"] }),
        "browse_click" => json!({ "action": "click", "target": args["target"], "x": args["x"], "y": args["y"], "tab": args["tab"] }),
        "browse_hover" => json!({ "action": "hover", "target": args["target"], "x": args["x"], "y": args["y"], "tab": args["tab"] }),
        "browse_fill" => json!({ "action": "fill", "target": args["target"], "value": args["value"], "tab": args["tab"] }),
        "browse_dialogs" => json!({ "action": "dialogs", "sub": args["action"].as_str().unwrap_or("log"), "text": args["text"], "clear": args["clear"] }),
        "browse_window" => {
            let a = args["action"].as_str().unwrap_or("status");
            if a == "quit" { json!({ "action": "quit" }) } else { json!({ "action": "window", "sub": a }) }
        }
        "browse_upload" => json!({ "action": "upload", "target": args["target"], "files": args["files"], "tab": args["tab"] }),
        "browse_type" => json!({ "action": "type", "target": args["target"], "text": args["text"], "clear": args["clear"], "tab": args["tab"] }),
        "browse_press_key" => json!({ "action": "press_key", "key": args["key"], "target": args["target"], "modifiers": args["modifiers"], "tab": args["tab"] }),
        "browse_scroll" => json!({ "action": "scroll", "direction": args["direction"], "amount": args["amount"], "target": args["target"], "tab": args["tab"] }),
        "browse_select" => json!({ "action": "select", "target": args["target"], "value": args["value"], "tab": args["tab"] }),
        "browse_wait_for" => json!({ "action": "wait_for", "target": args["target"], "text": args["text"], "url_contains": args["url_contains"], "timeout_ms": args["timeout_ms"], "tab": args["tab"] }),
        "browse_submit" => json!({ "action": "submit", "target": args["target"], "tab": args["tab"] }),
        "browse_eval" => json!({ "action": "eval", "script": args["script"], "tab": args["tab"] }),
        "browse_markdown" => json!({ "action": "markdown", "max_chars": args["max_chars"], "tab": args["tab"] }),
        "browse_extract" => json!({ "action": "extract", "selector": args["selector"], "fields": args["fields"], "limit": args["limit"], "tab": args["tab"] }),
        "browse_back" => json!({ "action": "back", "tab": args["tab"] }),
        "browse_forward" => json!({ "action": "forward", "tab": args["tab"] }),
        "browse_reload" => json!({ "action": "reload", "tab": args["tab"] }),
        "browse_console" => json!({ "action": "console_logs", "limit": args["limit"], "clear": args["clear"], "tab": args["tab"] }),
        "browse_network" => json!({ "action": "network_log", "limit": args["limit"], "clear": args["clear"], "tab": args["tab"] }),
        "browse_tabs" => json!({ "action": "tabs", "sub": args["action"].as_str().unwrap_or("list"), "tab": args["tab"] }),
        "browse_screenshot" => json!({
            "action": "screenshot",
            "full_page": args["full_page"].as_bool().unwrap_or(false),
            "annotate": args["annotate"].as_bool().unwrap_or(false),
            "save_path": args["save_path"],
        }),
        _ => return None,
    };

    let res = live_exec_if_running(payload)?;
    Some(match res {
        Ok(val) => {
            let text = val["snapshot"]["text"]
                .as_str()
                .or_else(|| val["markdown"].as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| serde_json::to_string_pretty(&val).unwrap_or_default());
            tool_ok_text(text, val)
        }
        Err(e) => tool_err_text(e),
    })
}

fn tool_ok_text(text: String, structured: Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": structured,
        "isError": false
    })
}

fn tool_err_text(msg: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": msg }],
        "isError": true
    })
}

fn dispatch_tool(engine: &mut BrowserEngine, name: &str, args: &Value) -> Value {
    if let Some(live_resp) = try_live_tool(name, args) {
        return live_resp;
    }
    let tab = args["tab"].as_str();
    match name {
        "browse_open" => {
            let Some(url) = args["url"].as_str() else {
                return tool_err_text("Missing required 'url' argument".into());
            };
            let run_js = args["run_js"].as_bool();
            match engine.open_url(tab, url, run_js) {
                Ok(rep) => tool_ok_text(
                    format!(
                        "{}\n\n[RAM: {:.2} MB RSS | Fetch: {} ms | Bytes: {}]",
                        rep.snapshot.text,
                        rep.memory.working_set_mb,
                        rep.fetch_ms,
                        rep.bytes_read
                    ),
                    serde_json::to_value(&rep).unwrap_or(Value::Null),
                ),
                Err(e) => tool_err_text(e),
            }
        }
        "browse_snapshot" => {
            let mode = args["mode"]
                .as_str()
                .map(SnapshotMode::parse)
                .unwrap_or(SnapshotMode::Compact);
            let max_elements = args["max_elements"].as_u64().map(|n| n as usize);
            match engine.snapshot(tab, mode, max_elements) {
                Ok(snap) => tool_ok_text(
                    snap.text.clone(),
                    serde_json::to_value(&snap).unwrap_or(Value::Null),
                ),
                Err(e) => tool_err_text(e),
            }
        }
        "browse_click" => {
            let Some(target) = args["target"].as_str() else {
                return tool_err_text("Missing required 'target' argument".into());
            };
            match engine.click(tab, target) {
                Ok(rep) => tool_ok_text(
                    rep.snapshot.text.clone(),
                    serde_json::to_value(&rep).unwrap_or(Value::Null),
                ),
                Err(e) => tool_err_text(e),
            }
        }
        "browse_fill" => {
            let Some(target) = args["target"].as_str() else {
                return tool_err_text("Missing required 'target' argument".into());
            };
            let Some(value) = args["value"].as_str() else {
                return tool_err_text("Missing required 'value' argument".into());
            };
            match engine.fill(tab, target, value) {
                Ok(rep) => tool_ok_text(
                    rep.snapshot.text.clone(),
                    serde_json::to_value(&rep).unwrap_or(Value::Null),
                ),
                Err(e) => tool_err_text(e),
            }
        }
        "browse_upload" => {
            tool_err_text("browse_upload requires the live Nano Browse GUI window to be running (uses WebView2 CDP DOM.setFileInputFiles).".into())
        }
        "browse_submit" => {
            let target = args["target"].as_str();
            match engine.submit(tab, target) {
                Ok(rep) => tool_ok_text(
                    rep.snapshot.text.clone(),
                    serde_json::to_value(&rep).unwrap_or(Value::Null),
                ),
                Err(e) => tool_err_text(e),
            }
        }
        "browse_eval" => {
            let Some(script) = args["script"].as_str() else {
                return tool_err_text("Missing required 'script' argument".into());
            };
            match engine.eval_js(tab, script) {
                Ok(rep) => {
                    let pretty = serde_json::to_string_pretty(&rep).unwrap_or_default();
                    if let Some(ref err) = rep.error {
                        tool_err_text(format!("JS Error: {err}\n{pretty}"))
                    } else {
                        tool_ok_text(pretty, serde_json::to_value(&rep).unwrap_or(Value::Null))
                    }
                }
                Err(e) => tool_err_text(e),
            }
        }
        "browse_markdown" => {
            let main_only = args["main_only"].as_bool().unwrap_or(true);
            let max_chars = args["max_chars"].as_u64().unwrap_or(16_000) as usize;
            match engine.markdown(tab, main_only, max_chars) {
                Ok(md) => tool_ok_text(md.clone(), json!({ "markdown": md })),
                Err(e) => tool_err_text(e),
            }
        }
        "browse_extract" => {
            let Some(selector) = args["selector"].as_str() else {
                return tool_err_text("Missing required 'selector' argument".into());
            };
            let limit = args["limit"].as_u64().unwrap_or(50) as usize;
            let mut fields = Vec::new();
            if let Some(obj) = args["fields"].as_object() {
                for (k, v) in obj {
                    if let Some(spec) = v.as_str() {
                        fields.push((k.clone(), spec.to_string()));
                    }
                }
            }
            match engine.extract(tab, selector, &fields, limit) {
                Ok(items) => {
                    let pretty = serde_json::to_string_pretty(&items).unwrap_or_default();
                    tool_ok_text(pretty, json!({ "items": items }))
                }
                Err(e) => tool_err_text(e),
            }
        }
        "browse_back" => match engine.back(tab) {
            Ok(rep) => tool_ok_text(
                rep.snapshot.text.clone(),
                serde_json::to_value(&rep).unwrap_or(Value::Null),
            ),
            Err(e) => tool_err_text(e),
        },
        "browse_tabs" => {
            let action = args["action"].as_str().unwrap_or("list");
            match action {
                "new" => {
                    let id = engine.new_tab(true);
                    let tabs = engine.list_tabs();
                    tool_ok_text(
                        format!("Opened tab {id}"),
                        json!({ "created": id, "tabs": tabs }),
                    )
                }
                "switch" => {
                    let Some(tid) = tab else {
                        return tool_err_text("Missing 'tab' for switch".into());
                    };
                    match engine.switch_tab(tid) {
                        Ok(id) => tool_ok_text(
                            format!("Active tab: {id}"),
                            json!({ "active": id, "tabs": engine.list_tabs() }),
                        ),
                        Err(e) => tool_err_text(e),
                    }
                }
                "close" => {
                    let target = tab.unwrap_or(engine.active_tab_id()).to_string();
                    match engine.close_tab(&target) {
                        Ok(active) => tool_ok_text(
                            format!("Closed {target}; active tab: {active}"),
                            json!({ "active": active, "tabs": engine.list_tabs() }),
                        ),
                        Err(e) => tool_err_text(e),
                    }
                }
                _ => {
                    let tabs = engine.list_tabs();
                    let pretty = serde_json::to_string_pretty(&tabs).unwrap_or_default();
                    tool_ok_text(pretty, json!({ "tabs": tabs }))
                }
            }
        }
        "browse_memory" => {
            let compact = args["compact"].as_bool().unwrap_or(false);
            let rep = if compact {
                engine.compact(true)
            } else {
                engine.memory_report()
            };
            let pretty = serde_json::to_string_pretty(&rep).unwrap_or_default();
            tool_ok_text(pretty, serde_json::to_value(&rep).unwrap_or(Value::Null))
        }
        "browse_screenshot" | "browse_hover" | "browse_type" | "browse_press_key"
        | "browse_scroll" | "browse_select" | "browse_wait_for" | "browse_forward"
        | "browse_reload" | "browse_console" | "browse_network" => {
            tool_err_text(format!("{name} yêu cầu cửa sổ trình duyệt NanoBrowse (nano-browse.exe gui) đang chạy."))
        }
        other => tool_err_text(format!("Unknown tool '{other}'")),
    }
}

/// Processes a single JSON-RPC 2.0 request and optionally returns a JSON-RPC response.
pub fn handle_mcp_message(engine: &mut BrowserEngine, req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req["method"].as_str().unwrap_or("");

    // Notifications without id do not receive a response.
    if id.is_none() && method.starts_with("notifications/") {
        return None;
    }

    let resp = match method {
        "initialize" => {
            let proto = req["params"]["protocolVersion"]
                .as_str()
                .unwrap_or("2024-11-05");
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": proto,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": {
                        "name": "nano-browse",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            })
        }
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => {
            let mut tools = mcp_tools_schema();
            if let Some(arr) = tools.as_array_mut() {
                for t in arr.iter_mut() {
                    let props = &mut t["inputSchema"]["properties"];
                    if props.get("tab").is_some() {
                        props["session"] = json!({
                            "type": "string",
                            "description": "Private tab name. Default: this agent's own tab (created on first use, closed when the agent disconnects)."
                        });
                    }
                }
            }
            json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": tools } })
        }
        "tools/call" => {
            {
                let a = &req["params"]["arguments"];
                let s = a["session"].as_str().filter(|s| !s.is_empty()).map(String::from).or_else(default_session);
                if let Ok(mut g) = CALL_SESSION.lock() {
                    *g = s;
                }
            }
            let tool_name = req["params"]["name"].as_str().unwrap_or("");
            let args = &req["params"]["arguments"];
            let result = dispatch_tool(engine, tool_name, args);
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result
            })
        }
        _ => {
            id.as_ref()?;
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {method}")
                }
            })
        }
    };

    Some(resp)
}

#[derive(Clone, Copy)]
enum Framing {
    LineDelimited,
    ContentLength,
}

/// Runs the MCP server over stdin/stdout supporting both newline JSON-RPC and Content-Length framing.
pub fn serve_stdio(config: EngineConfig) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = io::BufWriter::new(stdout.lock());
    let mut engine = BrowserEngine::new(config);

    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let (framing, payload) = if trimmed.starts_with('{') {
            (Framing::LineDelimited, trimmed.to_string())
        } else if let Some(len_str) = trimmed
            .strip_prefix("Content-Length:")
            .or_else(|| trimmed.strip_prefix("content-length:"))
        {
            let content_len: usize = len_str.trim().parse().unwrap_or(0);
            // Drain remaining header lines until empty line
            loop {
                let mut hline = String::new();
                if reader.read_line(&mut hline)? == 0 || hline.trim().is_empty() {
                    break;
                }
            }
            let mut buf = vec![0u8; content_len];
            reader.read_exact(&mut buf)?;
            let text = String::from_utf8_lossy(&buf).to_string();
            (Framing::ContentLength, text)
        } else {
            continue;
        };

        let msg: Value = match serde_json::from_str(&payload) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                write_frame(&mut writer, framing, &err)?;
                continue;
            }
        };

        if let Some(resp) = handle_mcp_message(&mut engine, &msg) {
            write_frame(&mut writer, framing, &resp)?;
        }
    }
    close_default_session();
    Ok(())
}

fn write_frame<W: Write>(writer: &mut W, framing: Framing, msg: &Value) -> io::Result<()> {
    let encoded = serde_json::to_string(msg).unwrap_or_default();
    match framing {
        Framing::LineDelimited => {
            writeln!(writer, "{encoded}")?;
        }
        Framing::ContentLength => {
            write!(writer, "Content-Length: {}\r\n\r\n{}", encoded.len(), encoded)?;
        }
    }
    writer.flush()
}
