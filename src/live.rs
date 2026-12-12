//! Auto-start of the real (WebView2) browser in a hidden window, so AI agents get the full
//! engine — SPAs, logins kept in the profile, CDP file upload, screenshots — without any window
//! appearing. CLI and MCP call `ensure_live` before live actions; nothing else needs to run first.
//!
//! Opt out with `NANOBROWSE_NO_AUTOLIVE=1` (keeps the old QuickJS-only daemon behaviour).

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

fn quick_agent(ms: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(ms)))
        .http_status_as_error(false)
        .build()
        .new_agent()
}

/// `Some(true)` = live GUI daemon on `port`, `Some(false)` = a plain (QuickJS) daemon, `None` = nothing listening.
pub fn live_status(port: u16) -> Option<bool> {
    let mut resp = quick_agent(400)
        .get(&format!("http://127.0.0.1:{port}/v1/live/status"))
        .call()
        .ok()?;
    let raw = resp.body_mut().read_to_string().ok()?;
    let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    Some(v["live_gui"].as_bool().unwrap_or(false))
}

pub fn autolive_disabled() -> bool {
    std::env::var_os("NANOBROWSE_NO_AUTOLIVE").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// The WebView2 browser binary: `nano-browse.exe` next to the running exe (CLI or MCP).
fn gui_exe() -> Option<PathBuf> {
    let cur = std::env::current_exe().ok()?;
    let sib = cur.with_file_name(if cfg!(windows) { "nano-browse.exe" } else { "nano-browse" });
    if sib.exists() {
        return Some(sib);
    }
    let stem = cur.file_stem()?.to_str()?.to_ascii_lowercase();
    (stem == "nano-browse").then_some(cur)
}

/// Make sure a live (WebView2) browser owns `port`; start it hidden when needed.
pub fn ensure_live(port: u16) -> Result<(), String> {
    match live_status(port) {
        Some(true) => return Ok(()),
        _ if autolive_disabled() => return Err("live browser not running (NANOBROWSE_NO_AUTOLIVE is set)".into()),
        Some(false) => {
            // A QuickJS-only daemon holds the port: retire it so the live browser can take over.
            let _ = quick_agent(1500)
                .post(&format!("http://127.0.0.1:{port}/v1/shutdown"))
                .header("Content-Type", "application/json")
                .send(b"{}".as_slice());
            let dl = Instant::now() + Duration::from_secs(4);
            while Instant::now() < dl && live_status(port).is_some() {
                thread::sleep(Duration::from_millis(100));
            }
        }
        None => {}
    }

    spawn_gui(true, None)?;

    let deadline = Instant::now() + Duration::from_secs(40);
    while Instant::now() < deadline {
        if live_status(port) == Some(true) {
            // let the first tab finish creating its WebView before agents act on it
            thread::sleep(Duration::from_millis(800));
            return Ok(());
        }
        thread::sleep(Duration::from_millis(150));
    }
    Err(format!("Hidden browser did not come up on port {port} within 40s"))
}

/// Start the WebView2 browser detached (`hidden` = no window, agent mode).
pub fn spawn_gui(hidden: bool, url: Option<&str>) -> Result<(), String> {
    let exe = gui_exe().ok_or("nano-browse.exe (WebView2 browser) not found next to this executable")?;
    let mut cmd = Command::new(exe);
    cmd.arg("gui");
    if hidden {
        cmd.arg("--hidden").env("NANOBROWSE_HIDDEN", "1");
    } else {
        cmd.env_remove("NANOBROWSE_HIDDEN");
    }
    if let Some(u) = url {
        cmd.args(["--url", u]);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
        // The long-lived browser must not inherit our stdout/stderr pipe, or a caller doing
        // `nano-browse-cli open ... | head` would wait forever for EOF.
        unsafe { no_inherit_std_handles() };
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("Failed to start browser: {e}"))
}

#[cfg(windows)]
unsafe fn no_inherit_std_handles() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(n: u32) -> isize;
        fn SetHandleInformation(h: isize, mask: u32, flags: u32) -> i32;
    }
    const HANDLE_FLAG_INHERIT: u32 = 1;
    for n in [-10i32 as u32, -11i32 as u32, -12i32 as u32] {
        unsafe {
            let h = GetStdHandle(n);
            if h != 0 && h != -1 {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

fn live_exec(port: u16, body: Value, ms: u64) -> Option<Value> {
    let mut resp = quick_agent(ms)
        .post(&format!("http://127.0.0.1:{port}/v1/live/exec"))
        .header("Content-Type", "application/json")
        .send(body.to_string().as_bytes())
        .ok()?;
    serde_json::from_str(&resp.body_mut().read_to_string().ok()?).ok()
}

/// The user opens NanoBrowse while an agent's hidden browser owns the profile. A second browser
/// on the same profile cannot start, so instead: if the hidden one is idle, restart it as a normal
/// window (GPU + extensions back on; tabs and logins are kept); if an agent is busy with it right
/// now, just show it. Returns true when the request was handed to the existing browser.
pub fn hand_off_to_running(port: u16, url: Option<&str>) -> bool {
    if live_status(port) != Some(true) {
        return false;
    }
    let st = live_exec(port, serde_json::json!({ "action": "window", "sub": "status" }), 3000).unwrap_or(Value::Null);
    let hidden_mode = st["hidden_mode"].as_bool().unwrap_or(false);
    let idle_ms = st["idle_ms"].as_u64().unwrap_or(u64::MAX);
    if hidden_mode && idle_ms > 60_000 {
        let _ = live_exec(port, serde_json::json!({ "action": "quit" }), 3000);
        let t0 = Instant::now();
        while live_status(port).is_some() && t0.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(200));
        }
        thread::sleep(Duration::from_millis(1200));
        return false; // caller starts a normal window now
    }
    let _ = live_exec(port, serde_json::json!({ "action": "window", "sub": "show" }), 3000);
    if let Some(u) = url {
        let _ = live_exec(port, serde_json::json!({ "action": "open", "url": u }), 20000);
    }
    true
}
