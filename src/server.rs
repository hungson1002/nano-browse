use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::engine::{BrowserEngine, EngineConfig};
use crate::memory;
use crate::snapshot::SnapshotMode;
use crate::storage::{self, BrowserStore, DownloadEntry};

const UI_HTML: &str = include_str!("ui.html");
const NEWTAB_HTML: &str = include_str!("ui_newtab.html");
const INCOGNITO_HTML: &str = include_str!("ui_incognito.html");
const SETTINGS_HTML: &str = include_str!("ui_settings.html");
const CAPTURE_HTML: &str = include_str!("ui_capture.html");
const ERROR_HTML: &str = include_str!("ui_error.html");
const HTTP_FONTS_CSS: &str = include_str!(concat!(env!("OUT_DIR"), "/http_fonts.css"));
include!(concat!(env!("OUT_DIR"), "/http_fonts_table.rs"));

pub type HubCallback = Arc<dyn Fn(&str) + Send + Sync>;
pub type LiveBridgeFn = Arc<dyn Fn(Value, SyncSender<Result<Value, String>>) + Send + Sync>;

fn url_encode_suggest(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Fast, CSP-proof server-side snippet translator using Google Translate GTX endpoint.
/// Auto-translates Vietnamese -> English when `preferred_tl == "vi"` and input is already Vietnamese.
pub fn translate_text_snippet(text: &str, preferred_tl: &str) -> Result<(String, String), String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Chưa có văn bản để dịch".to_string());
    }
    let snippet: String = trimmed.chars().take(1200).collect();
    let target_primary = if preferred_tl == "en" { "en" } else { "vi" };
    let cache_key = format!("{target_primary}|{snippet}");

    static TR_CACHE: OnceLock<Mutex<Vec<(String, (String, String))>>> = OnceLock::new();
    let cache = TR_CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((_, hit)) = guard.iter().find(|(k, _)| k == &cache_key) {
            return Ok(hit.clone());
        }
    }

    static TR_AGENT: OnceLock<Agent> = OnceLock::new();
    let agent = TR_AGENT.get_or_init(|| {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_millis(2600)))
            .build()
            .new_agent()
    });

    let call_gtx = |tl: &str| -> Result<(String, String), String> {
        let enc = url_encode_suggest(&snippet);
        let url = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={tl}&dt=t&q={enc}"
        );
        let mut resp = agent
            .get(&url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0.0.0")
            .call()
            .map_err(|e| format!("Lỗi kết nối dịch: {e}"))?;
        if resp.status().as_u16() >= 400 {
            return Err(format!("Máy chủ dịch trả về HTTP {}", resp.status().as_u16()));
        }
        let body = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("Không đọc được bản dịch: {e}"))?;
        let val: Value = serde_json::from_str(&body).map_err(|_| "Phản hồi dịch không hợp lệ".to_string())?;
        let mut translated = String::new();
        if let Some(segs) = val.get(0).and_then(|v| v.as_array()) {
            for seg in segs {
                if let Some(part) = seg.get(0).and_then(|v| v.as_str()) {
                    translated.push_str(part);
                }
            }
        }
        let src_lang = val
            .get(2)
            .and_then(|v| v.as_str())
            .unwrap_or("auto")
            .to_string();
        if translated.trim().is_empty() {
            return Err("Không dịch được đoạn văn bản này".to_string());
        }
        Ok((translated, src_lang))
    };

    let (mut translated, src_lang) = call_gtx(target_primary)?;
    let mut final_tl = target_primary.to_string();
    if src_lang.eq_ignore_ascii_case(target_primary) {
        let alt_tl = if target_primary == "vi" { "en" } else { "vi" };
        if let Ok((alt_tr, _)) = call_gtx(alt_tl) {
            translated = alt_tr;
            final_tl = alt_tl.to_string();
        }
    }
    let result = (translated, format!("{src_lang} → {final_tl}"));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 80 {
            guard.remove(0);
        }
        guard.push((cache_key, result.clone()));
    }
    Ok(result)
}

/// Fast, cached live search autocomplete fetcher (Google Suggest / DuckDuckGo AC) with 1.4s timeout.
pub fn fetch_search_suggestions(query: &str, engine: &str, lang: &str) -> Vec<String> {
    let q = query.trim();
    if q.is_empty() || q.len() > 160 {
        return Vec::new();
    }
    let cache_key = format!("{}|{}|{}", engine, lang, q.to_lowercase());
    static CACHE: OnceLock<Mutex<Vec<(String, Vec<String>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((_, hit)) = guard.iter().find(|(k, _)| k == &cache_key) {
            return hit.clone();
        }
    }

    static AGENT: OnceLock<Agent> = OnceLock::new();
    let agent = AGENT.get_or_init(|| {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_millis(1400)))
            .build()
            .new_agent()
    });

    let enc = url_encode_suggest(q);
    let hl = if lang == "en" { "en" } else { "vi" };
    let url = if engine == "duckduckgo" {
        format!("https://duckduckgo.com/ac/?q={enc}&type=list")
    } else {
        format!("https://suggestqueries.google.com/complete/search?client=firefox&hl={hl}&q={enc}")
    };

    let mut out: Vec<String> = Vec::new();
    if let Ok(mut resp) = agent
        .get(&url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0.0.0")
        .call()
    {
        if resp.status().as_u16() == 200 {
            if let Ok(text) = resp.body_mut().read_to_string() {
                if let Ok(val) = serde_json::from_str::<Value>(&text) {
                    if let Some(arr) = val.get(1).and_then(|v| v.as_array()) {
                        for item in arr {
                            if let Some(s) = item.as_str() {
                                let clean = s.trim();
                                if !clean.is_empty()
                                    && !clean.eq_ignore_ascii_case(q)
                                    && !out.iter().any(|x| x.eq_ignore_ascii_case(clean))
                                {
                                    out.push(clean.to_string());
                                    if out.len() >= 6 {
                                        break;
                                    }
                                }
                            }
                        }
                    } else if let Some(arr) = val.as_array() {
                        for item in arr {
                            if let Some(s) = item.get("phrase").and_then(|v| v.as_str()) {
                                let clean = s.trim();
                                if !clean.is_empty()
                                    && !clean.eq_ignore_ascii_case(q)
                                    && !out.iter().any(|x| x.eq_ignore_ascii_case(clean))
                                {
                                    out.push(clean.to_string());
                                    if out.len() >= 6 {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 64 {
            guard.remove(0);
        }
        guard.push((cache_key, out.clone()));
    }
    out
}

fn json_response(status: u16, body: Value) -> Response<std::io::Cursor<Vec<u8>>> {
    let bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec());
    let ct = Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..])
        .unwrap();
    let cors = Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]).unwrap();
    let cors_m = Header::from_bytes(
        &b"Access-Control-Allow-Methods"[..],
        &b"GET, POST, DELETE, OPTIONS"[..],
    )
    .unwrap();
    let cors_h = Header::from_bytes(
        &b"Access-Control-Allow-Headers"[..],
        &b"Content-Type, Range"[..],
    )
    .unwrap();
    Response::from_data(bytes)
        .with_status_code(StatusCode(status))
        .with_header(ct)
        .with_header(cors)
        .with_header(cors_m)
        .with_header(cors_h)
}

fn html_response(html: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    let header =
        Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
    Response::from_data(html.as_bytes().to_vec())
        .with_status_code(StatusCode(200))
        .with_header(header)
}

fn png_response(bytes: Vec<u8>) -> Response<std::io::Cursor<Vec<u8>>> {
    let ct = Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap();
    let cc = Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap();
    Response::from_data(bytes)
        .with_status_code(StatusCode(200))
        .with_header(ct)
        .with_header(cc)
}

fn call_live(bridge: &LiveBridgeFn, payload: Value) -> Result<Value, String> {
    let (tx, rx) = mpsc::sync_channel(1);
    bridge(payload, tx);
    rx.recv_timeout(Duration::from_secs(30))
        .map_err(|_| "Hết thời gian chờ phản hồi từ cửa sổ trình duyệt".to_string())?
}

fn respond_live_async(req: Request, bridge: &LiveBridgeFn, payload: Value) {
    let bridge = Arc::clone(bridge);
    thread::spawn(move || {
        let resp = match call_live(&bridge, payload) {
            Ok(v) => json_response(200, v),
            Err(e) => json_response(500, json!({ "error": e })),
        };
        let _ = req.respond(resp);
    });
}

fn read_json_body(req: &mut Request) -> Result<Value, String> {
    let mut raw = String::new();
    req.as_reader()
        .take(1024 * 1024)
        .read_to_string(&mut raw)
        .map_err(|e| format!("Failed reading request body: {e}"))?;
    if raw.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON body: {e}"))
}

fn serve_loop(
    server: Server,
    engine: Arc<Mutex<BrowserEngine>>,
    store: Arc<BrowserStore>,
    blocked_count: Option<Arc<AtomicU64>>,
    on_hub_action: Option<HubCallback>,
    live_bridge: Option<LiveBridgeFn>,
    stop: Arc<AtomicBool>,
    state_seq: Arc<AtomicU64>,
) {
    while !stop.load(Ordering::Relaxed) {
        let mut req = match server.recv_timeout(Duration::from_millis(80)) {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(_) => break,
        };

        let method = req.method().clone();
        let raw_url = req.url().to_string();
        let path = raw_url.split('?').next().unwrap_or("/").to_string();

        if method == Method::Options {
            let _ = req.respond(json_response(204, Value::Null));
            continue;
        }

        if method == Method::Get && path == "/proxy.pac" {
            let tun_port = raw_url
                .split('?')
                .nth(1)
                .and_then(|q| {
                    q.split('&').find_map(|kv| {
                        kv.strip_prefix("t=")
                            .and_then(|v| v.parse::<u16>().ok())
                    })
                })
                .unwrap_or(0);
            let pac_body = if tun_port > 0 && store.settings().anti_dpi {
                format!(
                    "function FindProxyForURL(url, host) {{\n\
  var h = (host || \"\").toLowerCase();\n\
  if (isPlainHostName(h) || h === \"localhost\" || h === \"127.0.0.1\" || h === \"[::1]\" || h === \"::1\" ||\n\
      shExpMatch(h, \"*.local\") || shExpMatch(h, \"10.*\") || shExpMatch(h, \"192.168.*\") ||\n\
      shExpMatch(h, \"172.16.*\") || shExpMatch(h, \"172.17.*\") || shExpMatch(h, \"172.18.*\") || shExpMatch(h, \"172.19.*\") ||\n\
      shExpMatch(h, \"172.2?.*\") || shExpMatch(h, \"172.30.*\") || shExpMatch(h, \"172.31.*\")) {{\n\
    return \"DIRECT\";\n\
  }}\n\
  function m(h, d) {{ return h === d || (h.length > d.length && h.slice(-d.length - 1) === \".\" + d); }}\n\
  var direct = [\n\
    \"google.com\", \"google.com.vn\", \"googleapis.com\", \"gstatic.com\", \"googleusercontent.com\",\n\
    \"youtube.com\", \"youtu.be\", \"googlevideo.com\", \"ytimg.com\", \"ggpht.com\",\n\
    \"tiktok.com\", \"tiktokcdn.com\", \"tiktokcdn-us.com\", \"tiktokv.com\", \"byteoversea.com\", \"ibytedtos.com\", \"ibyteimg.com\", \"muscdn.com\",\n\
    \"facebook.com\", \"fbcdn.net\", \"fbsbx.com\", \"instagram.com\", \"cdninstagram.com\", \"messenger.com\",\n\
    \"microsoft.com\", \"live.com\", \"office.com\", \"bing.com\", \"windows.net\", \"msn.com\",\n\
    \"github.com\", \"githubusercontent.com\", \"githubassets.com\", \"apple.com\", \"icloud.com\",\n\
    \"chatgpt.com\", \"openai.com\", \"oaistatic.com\", \"oaiusercontent.com\", \"claude.ai\",\n\
    \"zalo.me\", \"zadn.vn\", \"zaloapp.com\", \"zingmp3.vn\",\n\
    \"vnexpress.net\", \"vnecdn.net\", \"tuoitre.vn\", \"dantri.com.vn\", \"thanhnien.vn\",\n\
    \"shopee.vn\", \"shopeemobile.com\", \"lazada.vn\"\n\
  ];\n\
  for (var i = 0; i < direct.length; i++) {{\n\
    if (m(h, direct[i])) return \"DIRECT\";\n\
  }}\n\
  return \"PROXY 127.0.0.1:{tun_port}; DIRECT\";\n\
}}\n"
                )
            } else {
                "function FindProxyForURL(url, host) { return \"DIRECT\"; }\n".to_string()
            };
            let mut resp = Response::from_string(pac_body).with_status_code(StatusCode(200));
            if let Ok(h) = Header::from_bytes(
                &b"Content-Type"[..],
                &b"application/x-ns-proxy-autoconfig; charset=utf-8"[..],
            ) {
                resp.add_header(h);
            }
            if let Ok(h) = Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]) {
                resp.add_header(h);
            }
            let _ = req.respond(resp);
            continue;
        }

        if method == Method::Get && path == "/assets/fonts.css" {
            let mut resp = Response::from_string(HTTP_FONTS_CSS).with_status_code(StatusCode(200));
            if let Ok(h) = Header::from_bytes(&b"Content-Type"[..], &b"text/css; charset=utf-8"[..]) {
                resp.add_header(h);
            }
            if let Ok(h) = Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=31536000, immutable"[..]) {
                resp.add_header(h);
            }
            if let Ok(h) = Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]) {
                resp.add_header(h);
            }
            let _ = req.respond(resp);
            continue;
        }

        if method == Method::Get {
            if let Some(fname) = path.strip_prefix("/assets/fonts/") {
                if let Some(bytes) = lookup_embedded_font_woff2(fname) {
                    let mut resp = Response::from_data(bytes.to_vec()).with_status_code(StatusCode(200));
                    if let Ok(h) = Header::from_bytes(&b"Content-Type"[..], &b"font/woff2"[..]) {
                        resp.add_header(h);
                    }
                    if let Ok(h) = Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=31536000, immutable"[..]) {
                        resp.add_header(h);
                    }
                    if let Ok(h) = Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]) {
                        resp.add_header(h);
                    }
                    let _ = req.respond(resp);
                } else {
                    let _ = req.respond(json_response(404, json!({ "error": "Font not found" })));
                }
                continue;
            }
        }

        if method == Method::Get && path == "/" {
            let _ = req.respond(html_response(UI_HTML));
            continue;
        }

        if method == Method::Get && path == "/newtab" {
            let _ = req.respond(html_response(NEWTAB_HTML));
            continue;
        }

        if method == Method::Get && path == "/incognito" {
            let _ = req.respond(html_response(INCOGNITO_HTML));
            continue;
        }

        if method == Method::Get && path == "/capture" {
            let _ = req.respond(html_response(CAPTURE_HTML));
            continue;
        }

        if method == Method::Get && path == "/error" {
            let _ = req.respond(html_response(ERROR_HTML));
            continue;
        }

        if method == Method::Get && path == "/v1/browser/capture.png" {
            if let Some(cap) = store.get_capture() {
                let _ = req.respond(png_response(cap.png_bytes));
            } else {
                let _ = req.respond(json_response(404, json!({ "error": "Chưa có ảnh chụp nào" })));
            }
            continue;
        }

        if method == Method::Get && path == "/v1/browser/capture-meta" {
            if let Some(cap) = store.get_capture() {
                let _ = req.respond(json_response(
                    200,
                    json!({
                        "ready": true,
                        "width": cap.width,
                        "height": cap.height,
                        "bytes": cap.png_bytes.len(),
                        "mode": cap.mode,
                        "source_url": cap.source_url,
                        "captured_ms": cap.captured_ms,
                    }),
                ));
            } else {
                let _ = req.respond(json_response(200, json!({ "ready": false })));
            }
            continue;
        }

        if method == Method::Get && path == "/v1/live/status" {
            let cdp_port = store.active_cdp_port();
            let _ = req.respond(json_response(
                200,
                json!({
                    "live_gui": live_bridge.is_some(),
                    "cdp_port": if cdp_port > 0 { Value::from(cdp_port) } else { Value::Null },
                    "cdp_http": if cdp_port > 0 { Value::from(format!("http://127.0.0.1:{cdp_port}")) } else { Value::Null },
                }),
            ));
            continue;
        }

        if method == Method::Get && path == "/v1/agent/spec" {
            let cdp_port = store.active_cdp_port();
            let cdp_url = if cdp_port > 0 {
                Some(format!("http://127.0.0.1:{cdp_port}"))
            } else {
                None
            };
            let _ = req.respond(json_response(
                200,
                json!({
                    "name": "NanoBrowse",
                    "protocol_version": "2.0",
                    "live_gui": live_bridge.is_some(),
                    "cdp_port": cdp_port,
                    "cdp_http": cdp_url,
                    "cdp_targets_endpoint": cdp_url.as_ref().map(|u| format!("{u}/json/list")),
                    "cdp_version_endpoint": cdp_url.as_ref().map(|u| format!("{u}/json/version")),
                    "live_exec_endpoint": "/v1/live/exec",
                    "actions": [
                        "tabs", "open", "back", "forward", "reload",
                        "snapshot", "click", "hover", "fill", "upload", "type", "press_key",
                        "scroll", "select", "wait_for", "extract", "markdown",
                        "eval", "screenshot", "console_logs", "network_log"
                    ],
                    "screenshot_options": { "mode": ["viewport", "fullpage"], "annotate": "boolean (Set-of-Mark @eN overlay)" },
                    "target_selectors": ["@eN ref", "CSS selector", "text=... visible text", "{x, y} coordinates"],
                    "mcp_tools": [
                        "browse_open", "browse_snapshot", "browse_click", "browse_hover",
                        "browse_fill", "browse_upload", "browse_type", "browse_press_key", "browse_scroll",
                        "browse_select", "browse_wait_for", "browse_submit", "browse_eval",
                        "browse_markdown", "browse_extract", "browse_back", "browse_forward",
                        "browse_reload", "browse_tabs", "browse_console", "browse_network",
                        "browse_memory", "browse_screenshot"
                    ]
                }),
            ));
            continue;
        }

        if method == Method::Get && path == "/v1/browser/wallpaper/media" {
            let Some((wp_path, mime)) = store.active_wallpaper_path() else {
                let _ = req.respond(json_response(404, json!({ "error": "Không có hình nền cục bộ" })));
                continue;
            };
            let Ok(mut file) = fs::File::open(&wp_path) else {
                let _ = req.respond(json_response(404, json!({ "error": "Không mở được tệp hình nền" })));
                continue;
            };
            let total = file.metadata().map(|m| m.len()).unwrap_or(0);
            let range_hdr = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("Range"))
                .map(|h| h.value.as_str().to_string());
            let ct = Header::from_bytes(&b"Content-Type"[..], mime.as_bytes()).unwrap();
            let ar = Header::from_bytes(&b"Accept-Ranges"[..], &b"bytes"[..]).unwrap();
            let cc = Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap();

            if let Some(r_val) = range_hdr {
                if let Some((start, end)) = parse_http_range(&r_val, total) {
                    let len = (end - start + 1) as usize;
                    let mut buf = vec![0u8; len];
                    if file.seek(SeekFrom::Start(start)).is_ok() && file.read_exact(&mut buf).is_ok() {
                        let cr_val = format!("bytes {start}-{end}/{total}");
                        let cr = Header::from_bytes(&b"Content-Range"[..], cr_val.as_bytes()).unwrap();
                        let resp = Response::from_data(buf)
                            .with_status_code(StatusCode(206))
                            .with_header(ct)
                            .with_header(ar)
                            .with_header(cr)
                            .with_header(cc);
                        let _ = req.respond(resp);
                    } else {
                        let _ = req.respond(json_response(500, json!({ "error": "Lỗi đọc dải byte hình nền" })));
                    }
                } else {
                    let cr_val = format!("bytes */{total}");
                    let cr = Header::from_bytes(&b"Content-Range"[..], cr_val.as_bytes()).unwrap();
                    let resp = Response::from_data(Vec::new())
                        .with_status_code(StatusCode(416))
                        .with_header(cr);
                    let _ = req.respond(resp);
                }
            } else {
                let resp = Response::from_file(file)
                    .with_status_code(StatusCode(200))
                    .with_header(ct)
                    .with_header(ar)
                    .with_header(cc);
                let _ = req.respond(resp);
            }
            continue;
        }

        if method == Method::Post && path == "/v1/browser/wallpaper/upload" {
            let ct_mime = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("Content-Type"))
                .map(|h| h.value.as_str().split(';').next().unwrap_or("").trim().to_string());
            let q_ext = query_param(&raw_url, "ext")
                .or_else(|| {
                    query_param(&raw_url, "name").and_then(|n| {
                        Path::new(&n)
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|s| s.to_string())
                    })
                })
                .unwrap_or_default();
            let mut bytes = Vec::new();
            const MAX_WP_UPLOAD: u64 = 32 * 1024 * 1024;
            if let Err(e) = req.as_reader().take(MAX_WP_UPLOAD + 1).read_to_end(&mut bytes) {
                let _ = req.respond(json_response(400, json!({ "error": format!("Lỗi đọc dữ liệu hình nền: {e}") })));
                continue;
            }
            if (bytes.len() as u64) > MAX_WP_UPLOAD {
                let _ = req.respond(json_response(413, json!({ "error": "Tệp tải qua HTTP vượt giới hạn 32 MiB — hãy dùng nút 'Chọn từ máy' cho video lớn hơn" })));
                continue;
            }
            match store.save_wallpaper_bytes(&q_ext, &bytes, ct_mime.as_deref()) {
                Ok(saved) => {
                    if let Some(ref cb) = on_hub_action {
                        cb("settings_changed");
                    }
                    let _ = req.respond(json_response(200, json!({ "ok": true, "settings": saved })));
                }
                Err(e) => {
                    let _ = req.respond(json_response(400, json!({ "error": e })));
                }
            }
            continue;
        }

        if method == Method::Get
            && matches!(
                path.as_str(),
                "/settings"
                    | "/history"
                    | "/downloads"
                    | "/bookmarks"
                    | "/sync"
                    | "/performance"
                    | "/extensions"
            )
        {
            let _ = req.respond(html_response(SETTINGS_HTML));
            continue;
        }

        if method == Method::Get && path == "/v1/browser/sync/export" {
            let _ = req.respond(json_response(200, store.export_sync_bundle()));
            continue;
        }

        if method == Method::Get && path == "/v1/browser/state" {
            let settings = store.settings();
            let restart_needed = settings.restart_required_vs(store.startup_snapshot());
            let mem = memory::read_process_memory();
            let blocked = blocked_count
                .as_ref()
                .map(|b| b.load(Ordering::Relaxed))
                .unwrap_or(0);
            let cdp_port = store.active_cdp_port();
            let _ = req.respond(json_response(
                200,
                json!({
                    "settings": settings,
                    "resolved_doh_template": settings.resolved_doh_template(),
                    "doh_label": settings.doh_provider_label(),
                    "restart_needed": restart_needed,
                    "bookmarks": store.bookmarks(),
                    "bookmark_folders": store.bookmark_folders(),
                    "history": store.history(),
                    "downloads": store.downloads(),
                    "saved_logins": store.saved_logins_view(),
                    "sync_status": store.sync_status(),
                    "external_profiles": store.discover_external_profiles(),
                    "blocked": blocked,
                    "memory": mem,
                    "tab_stats": store.tab_stats(),
                    "notes": store.notes(),
                    "extensions": store.extensions(),
                    "install_status": storage::system_install_status(),
                    "app_version": env!("CARGO_PKG_VERSION"),
                    "cdp_port": cdp_port,
                }),
            ));
            continue;
        }

        if path == "/v1/browser/suggest" && method == Method::Get {
            let q = query_param(&raw_url, "q").unwrap_or_default();
            let s = store.settings();
            let suggestions = fetch_search_suggestions(&q, &s.search_engine, &s.language);
            let _ = req.respond(json_response(
                200,
                json!({ "query": q.trim(), "suggestions": suggestions }),
            ));
            continue;
        }

        if path == "/v1/browser/extensions/icon" && method == Method::Get {
            let id = query_param(&raw_url, "id").unwrap_or_default();
            if let Some((icon_path, mime)) = store.resolve_extension_icon_file(id.trim()) {
                if let Ok(bytes) = std::fs::read(&icon_path) {
                    let mut resp = Response::from_data(bytes).with_status_code(StatusCode(200));
                    if let Ok(h) = Header::from_bytes(&b"Content-Type"[..], mime.as_bytes()) {
                        resp.add_header(h);
                    }
                    if let Ok(h) = Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=3600"[..]) {
                        resp.add_header(h);
                    }
                    if let Ok(h) = Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..]) {
                        resp.add_header(h);
                    }
                    let _ = req.respond(resp);
                    continue;
                }
            }
            let _ = req.respond(Response::from_data(Vec::new()).with_status_code(StatusCode(404)));
            continue;
        }

        if path == "/v1/browser/extensions" {
            if method == Method::Get {
                if let Some(ref bridge) = live_bridge {
                    respond_live_async(req, bridge, json!({ "action": "extensions", "sub": "list" }));
                } else {
                    let _ = req.respond(json_response(
                        200,
                        json!({ "ok": true, "extensions": store.extensions() }),
                    ));
                }
                continue;
            }
            let body = if method == Method::Delete && raw_url.contains('?') {
                json!({})
            } else {
                match read_json_body(&mut req) {
                    Ok(v) => v,
                    Err(e) => {
                        let _ = req.respond(json_response(400, json!({ "error": e })));
                        continue;
                    }
                }
            };
            if method == Method::Delete {
                let id = query_param(&raw_url, "id")
                    .or_else(|| body["id"].as_str().map(|s| s.to_string()))
                    .unwrap_or_default();
                if let Some(ref bridge) = live_bridge {
                    respond_live_async(
                        req,
                        bridge,
                        json!({ "action": "extensions", "sub": "remove", "id": id }),
                    );
                } else {
                    let ok = store.remove_extension_record(id.trim());
                    let _ = req.respond(json_response(
                        200,
                        json!({ "ok": ok, "extensions": store.extensions() }),
                    ));
                }
                continue;
            }
            if method == Method::Post {
                let act = body["action"].as_str().unwrap_or("");
                match act {
                    "pick_folder" => {
                        if let Some(ref cb) = on_hub_action {
                            cb("pick_ext_folder_dialog");
                        }
                        let _ = req.respond(json_response(200, json!({ "ok": true })));
                    }
                    "pick_package" => {
                        if let Some(ref cb) = on_hub_action {
                            cb("pick_ext_package_dialog");
                        }
                        let _ = req.respond(json_response(200, json!({ "ok": true })));
                    }
                    "install_path" => {
                        let p_str = body["path"].as_str().unwrap_or("").trim().to_string();
                        if p_str.is_empty() {
                            let _ = req.respond(json_response(
                                400,
                                json!({ "error": "Thiếu đường dẫn tiện ích" }),
                            ));
                        } else if let Some(ref bridge) = live_bridge {
                            respond_live_async(
                                req,
                                bridge,
                                json!({ "action": "extensions", "sub": "install_path", "path": p_str }),
                            );
                        } else {
                            let resp = match store.stage_extension_source(Path::new(&p_str)) {
                                Ok(meta) => {
                                    let saved = store.upsert_extension(meta);
                                    json_response(
                                        200,
                                        json!({
                                            "ok": true,
                                            "extension": saved,
                                            "extensions": store.extensions(),
                                        }),
                                    )
                                }
                                Err(e) => json_response(400, json!({ "error": e })),
                            };
                            let _ = req.respond(resp);
                        }
                    }
                    "toggle" => {
                        let id = body["id"].as_str().unwrap_or("").trim().to_string();
                        let enabled = body["enabled"].as_bool().unwrap_or(true);
                        if id.is_empty() {
                            let _ = req.respond(json_response(
                                400,
                                json!({ "error": "Thiếu id tiện ích" }),
                            ));
                        } else if let Some(ref bridge) = live_bridge {
                            respond_live_async(
                                req,
                                bridge,
                                json!({ "action": "extensions", "sub": "toggle", "id": id, "enabled": enabled }),
                            );
                        } else {
                            let ok = store.set_extension_enabled(&id, enabled);
                            let _ = req.respond(json_response(
                                200,
                                json!({ "ok": ok, "extensions": store.extensions() }),
                            ));
                        }
                    }
                    "pin" => {
                        let id = body["id"].as_str().unwrap_or("").trim().to_string();
                        let pinned = body["pinned"].as_bool().unwrap_or(true);
                        if id.is_empty() {
                            let _ = req.respond(json_response(
                                400,
                                json!({ "error": "Thiếu id tiện ích" }),
                            ));
                        } else {
                            let ok = store.set_extension_pinned(&id, pinned);
                            if let Some(ref cb) = on_hub_action {
                                cb("extensions_changed");
                            }
                            let _ = req.respond(json_response(
                                200,
                                json!({ "ok": ok, "extensions": store.extensions() }),
                            ));
                        }
                    }
                    "open_popup" | "open_options" => {
                        let id = body["id"].as_str().unwrap_or("").trim().to_string();
                        if id.is_empty() {
                            let _ = req.respond(json_response(
                                400,
                                json!({ "error": "Thiếu id tiện ích" }),
                            ));
                        } else {
                            if let Some(ref cb) = on_hub_action {
                                cb(&format!("ext_{act}:{id}"));
                            }
                            let _ = req.respond(json_response(200, json!({ "ok": true })));
                        }
                    }
                    "remove" => {
                        let id = body["id"].as_str().unwrap_or("").trim().to_string();
                        if id.is_empty() {
                            let _ = req.respond(json_response(
                                400,
                                json!({ "error": "Thiếu id tiện ích" }),
                            ));
                        } else if let Some(ref bridge) = live_bridge {
                            respond_live_async(
                                req,
                                bridge,
                                json!({ "action": "extensions", "sub": "remove", "id": id }),
                            );
                        } else {
                            let ok = store.remove_extension_record(&id);
                            let _ = req.respond(json_response(
                                200,
                                json!({ "ok": ok, "extensions": store.extensions() }),
                            ));
                        }
                    }
                    _ => {
                        let _ = req.respond(json_response(
                            400,
                            json!({ "error": "Hành động tiện ích không hợp lệ" }),
                        ));
                    }
                }
                continue;
            }
        }

        if path.starts_with("/v1/browser/") {
            let body = if method == Method::Get || (method == Method::Delete && raw_url.contains('?')) {
                json!({})
            } else {
                match read_json_body(&mut req) {
                    Ok(v) => v,
                    Err(e) => {
                        let _ = req.respond(json_response(400, json!({ "error": e })));
                        continue;
                    }
                }
            };

            let resp = match (method.clone(), path.as_str()) {
                (Method::Post, "/v1/browser/settings") => {
                    let mut next = store.settings();
                    if let Some(v) = body["hardware_accel"].as_bool() {
                        next.hardware_accel = v;
                    }
                    if let Some(v) = body["doh_enabled"].as_bool() {
                        next.doh_enabled = v;
                    }
                    if let Some(v) = body["doh_provider"].as_str() {
                        next.doh_provider = v.to_string();
                    }
                    if let Some(v) = body["doh_custom_url"].as_str() {
                        next.doh_custom_url = storage::normalize_user_url(v);
                    }
                    if let Some(v) = body["shield_enabled"].as_bool() {
                        next.shield_enabled = v;
                    }
                    if let Some(v) = body["startup_boost"].as_bool() {
                        next.startup_boost = v;
                    }
                    if let Some(v) = body["memory_saver"].as_bool() {
                        next.memory_saver = v;
                    }
                    if let Some(v) = body["show_bookmarks_bar"].as_bool() {
                        next.show_bookmarks_bar = v;
                    }
                    if let Some(v) = body["search_engine"].as_str() {
                        next.search_engine = v.to_string();
                    }
                    if let Some(v) = body["startup_mode"].as_str() {
                        next.startup_mode = v.to_string();
                    }
                    if let Some(v) = body["startup_custom_url"].as_str() {
                        next.startup_custom_url = storage::normalize_user_url(v);
                    }
                    if let Some(v) = body["default_zoom"].as_f64() {
                        next.default_zoom = v;
                    }
                    if let Some(v) = body["theme_mode"].as_str() {
                        next.theme_mode = v.to_string();
                    }
                    if let Some(v) = body["language"].as_str() {
                        next.language = v.to_string();
                    }
                    if let Some(v) = body["tab_snooze_minutes"].as_u64() {
                        next.tab_snooze_minutes = v.min(1440) as u32;
                    }
                    if let Some(v) = body["autofill_enabled"].as_bool() {
                        next.autofill_enabled = v;
                    }
                    if let Some(v) = body["auto_sync"].as_bool() {
                        next.auto_sync = v;
                    }
                    if let Some(v) = body["anti_dpi"].as_bool() {
                        next.anti_dpi = v;
                    }
                    if let Some(v) = body["network_boost"].as_bool() {
                        next.network_boost = v;
                    }
                    if let Some(v) = body["wallpaper_mode"].as_str() {
                        next.wallpaper_mode = v.to_string();
                    }
                    if let Some(v) = body["wallpaper_preset"].as_str() {
                        next.wallpaper_preset = v.to_string();
                    }
                    if let Some(v) = body["wallpaper_url"].as_str() {
                        next.wallpaper_url = storage::normalize_user_url(v);
                    }
                    if let Some(v) = body["wallpaper_file"].as_str() {
                        next.wallpaper_file = v.to_string();
                    }
                    if let Some(v) = body["wallpaper_mime"].as_str() {
                        next.wallpaper_mime = v.to_string();
                    }
                    if let Some(v) = body["wallpaper_dim"].as_u64() {
                        next.wallpaper_dim = v.min(85) as u8;
                    }
                    if let Some(v) = body["wallpaper_blur"].as_u64() {
                        next.wallpaper_blur = v.min(24) as u8;
                    }
                    if let Some(v) = body["accent_color"].as_str() {
                        next.accent_color = v.to_string();
                    }
                    if let Some(v) = body["toolbar_density"].as_str() {
                        next.toolbar_density = v.to_string();
                    }
                    if let Some(v) = body["layout_mode"].as_str() {
                        if matches!(v, "spatial" | "compact_rail" | "top_classic") {
                            next.layout_mode = v.to_string();
                        }
                    }
                    if let Some(v) = body["nt_show_clock"].as_bool() {
                        next.nt_show_clock = v;
                    }
                    if let Some(v) = body["nt_clock_24h"].as_bool() {
                        next.nt_clock_24h = v;
                    }
                    if let Some(v) = body["nt_greeting"].as_str() {
                        next.nt_greeting = v.to_string();
                    }
                    if let Some(v) = body["nt_show_shortcuts"].as_bool() {
                        next.nt_show_shortcuts = v;
                    }
                    if let Some(v) = body["nt_show_recent"].as_bool() {
                        next.nt_show_recent = v;
                    }
                    if let Some(v) = body["nt_show_status"].as_bool() {
                        next.nt_show_status = v;
                    }
                    if let Some(v) = body["cdp_enabled"].as_bool() {
                        next.cdp_enabled = v;
                    }
                    if let Some(v) = body["cdp_port"].as_u64() {
                        next.cdp_port = v.clamp(1024, 65535) as u16;
                    }
                    if let Some(v) = body["ai_cursor_visual"].as_bool() {
                        next.ai_cursor_visual = v;
                    }
                    if let Some(arr) = body["allowlisted_hosts"].as_array() {
                        next.allowlisted_hosts = arr
                            .iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect();
                    }
                    if let Some(v) = body["update_repo"].as_str() {
                        next.update_repo = v.trim().to_string();
                    }
                    if let Some(v) = body["selection_bar_enabled"].as_bool() {
                        next.selection_bar_enabled = v;
                    }
                    if let Some(v) = body["video_dl_btn_enabled"].as_bool() {
                        next.video_dl_btn_enabled = v;
                    }
                    if let Some(v) = body["show_web_panels"].as_bool() {
                        next.show_web_panels = v;
                    }
                    if let Some(v) = body["show_workspaces"].as_bool() {
                        next.show_workspaces = v;
                    }
                    if let Some(v) = body["web_panel_width"].as_u64() {
                        next.web_panel_width = v.clamp(320, 980) as u32;
                    }
                    if body["reset_web_panels"].as_bool() == Some(true) {
                        next.web_panels = storage::default_web_panels();
                    } else if let Some(arr) = body["web_panels"].as_array() {
                        let mut panels: Vec<storage::WebPanelConfig> = Vec::new();
                        let mut seen_ids = std::collections::HashSet::new();
                        for (idx, item) in arr.iter().enumerate() {
                            if panels.len() >= 16 {
                                break;
                            }
                            let raw_url = item["url"].as_str().unwrap_or("").trim();
                            if raw_url.is_empty() {
                                continue;
                            }
                            let norm_url = storage::normalize_user_url(raw_url);
                            let raw_id = item["id"].as_str().unwrap_or("").trim();
                            let id = if !raw_id.is_empty() && !seen_ids.contains(raw_id) {
                                raw_id.to_string()
                            } else {
                                format!("wp_{}_{}", storage::now_epoch_ms() % 100000, idx)
                            };
                            seen_ids.insert(id.clone());
                            let raw_title = item["title"].as_str().unwrap_or("").trim();
                            let title = if raw_title.is_empty() {
                                norm_url
                                    .trim_start_matches("https://")
                                    .trim_start_matches("http://")
                                    .split('/')
                                    .next()
                                    .unwrap_or("Web Panel")
                                    .chars()
                                    .take(32)
                                    .collect()
                            } else {
                                raw_title.chars().take(32).collect()
                            };
                            panels.push(storage::WebPanelConfig {
                                id,
                                title,
                                url: norm_url,
                            });
                        }
                        next.web_panels = panels;
                    }
                    if let Some(arr) = body["workspaces"].as_array() {
                        const PALETTE: &[&str] = &["#38bdf8", "#3b82f6", "#10b981", "#a78bfa", "#f59e0b", "#f472b6", "#22d3ee"];
                        let mut wss: Vec<storage::WorkspaceConfig> = Vec::new();
                        let mut seen_ids = std::collections::HashSet::new();
                        for (idx, item) in arr.iter().enumerate() {
                            if wss.len() >= 12 {
                                break;
                            }
                            let raw_name = item["name"].as_str().unwrap_or("").trim();
                            if raw_name.is_empty() {
                                continue;
                            }
                            let raw_id = item["id"].as_str().unwrap_or("").trim();
                            let id = if !raw_id.is_empty() && !seen_ids.contains(raw_id) {
                                raw_id.to_string()
                            } else {
                                format!("ws_{}_{}", storage::now_epoch_ms() % 100000, idx)
                            };
                            seen_ids.insert(id.clone());
                            let raw_color = item["color"].as_str().unwrap_or("").trim();
                            let color = if raw_color.len() == 7
                                && raw_color.starts_with('#')
                                && raw_color[1..].chars().all(|c| c.is_ascii_hexdigit())
                            {
                                raw_color.to_string()
                            } else {
                                PALETTE[idx % PALETTE.len()].to_string()
                            };
                            wss.push(storage::WorkspaceConfig {
                                id,
                                name: raw_name.chars().take(24).collect(),
                                color,
                            });
                        }
                        if !wss.iter().any(|w| w.id == "personal") {
                            wss.insert(
                                0,
                                storage::WorkspaceConfig {
                                    id: "personal".to_string(),
                                    name: "Cá nhân".to_string(),
                                    color: "#38bdf8".to_string(),
                                },
                            );
                        }
                        next.workspaces = wss;
                        if !next.workspaces.iter().any(|w| w.id == next.active_workspace) {
                            next.active_workspace = storage::default_workspace_id();
                        }
                    }
                    if let Some(ws_id) = body["active_workspace"].as_str() {
                        let t = ws_id.trim();
                        if next.workspaces.iter().any(|w| w.id == t) {
                            next.active_workspace = t.to_string();
                        }
                    }

                    let saved = store.update_settings(next);
                    let profile_root = storage::default_app_data_dir().join("webview_profile");
                    storage::apply_webview_local_state(&profile_root, &saved);
                    let restart_needed = saved.restart_required_vs(store.startup_snapshot());
                    if let Some(ref cb) = on_hub_action {
                        cb("settings_changed");
                    }
                    json_response(
                        200,
                        json!({
                            "ok": true,
                            "settings": saved,
                            "resolved_doh_template": saved.resolved_doh_template(),
                            "restart_needed": restart_needed,
                        }),
                    )
                }
                (Method::Post, "/v1/browser/dns-test") => {
                    let target = body["url"]
                        .as_str()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| store.settings().resolved_doh_template());
                    let res = storage::test_doh_resolver(&target);
                    json_response(200, serde_json::to_value(res).unwrap_or(Value::Null))
                }
                (Method::Post, "/v1/browser/bookmarks") => {
                    let url = body["url"].as_str().unwrap_or("").trim();
                    if url.is_empty() {
                        json_response(400, json!({ "error": "Thiếu URL dấu trang" }))
                    } else {
                        let id = body["id"].as_str();
                        let title = body["title"].as_str().unwrap_or(url);
                        let folder = body["folder"].as_str().unwrap_or("");
                        let item = store.upsert_bookmark_by_id(id, title, url, folder);
                        if let Some(ref cb) = on_hub_action {
                            cb("bookmarks_changed");
                        }
                        json_response(
                            200,
                            json!({
                                "ok": true,
                                "item": item,
                                "bookmarks": store.bookmarks(),
                                "bookmark_folders": store.bookmark_folders(),
                            }),
                        )
                    }
                }
                (Method::Post, "/v1/browser/bookmarks/folder") => {
                    let act = body["action"].as_str().unwrap_or("");
                    let name = body["name"].as_str().unwrap_or("");
                    match act {
                        "create" => {
                            let folders = store.create_bookmark_folder(name);
                            if let Some(ref cb) = on_hub_action {
                                cb("bookmarks_changed");
                            }
                            json_response(
                                200,
                                json!({
                                    "ok": true,
                                    "bookmarks": store.bookmarks(),
                                    "bookmark_folders": folders,
                                }),
                            )
                        }
                        "rename" => {
                            let new_name = body["new_name"].as_str().unwrap_or("");
                            store.rename_bookmark_folder(name, new_name);
                            if let Some(ref cb) = on_hub_action {
                                cb("bookmarks_changed");
                            }
                            json_response(
                                200,
                                json!({
                                    "ok": true,
                                    "bookmarks": store.bookmarks(),
                                    "bookmark_folders": store.bookmark_folders(),
                                }),
                            )
                        }
                        "delete" => {
                            let delete_items = body["delete_items"].as_bool().unwrap_or(false);
                            store.delete_bookmark_folder(name, delete_items);
                            if let Some(ref cb) = on_hub_action {
                                cb("bookmarks_changed");
                            }
                            json_response(
                                200,
                                json!({
                                    "ok": true,
                                    "bookmarks": store.bookmarks(),
                                    "bookmark_folders": store.bookmark_folders(),
                                }),
                            )
                        }
                        _ => json_response(400, json!({ "error": "Unknown folder action" })),
                    }
                }
                (Method::Delete, "/v1/browser/bookmarks") => {
                    let id = body["id"].as_str();
                    let url = body["url"].as_str();
                    store.remove_bookmark(id, url);
                    if let Some(ref cb) = on_hub_action {
                        cb("bookmarks_changed");
                    }
                    json_response(
                        200,
                        json!({
                            "ok": true,
                            "bookmarks": store.bookmarks(),
                            "bookmark_folders": store.bookmark_folders(),
                        }),
                    )
                }
                (Method::Delete, "/v1/browser/logins") => {
                    let id = body["id"].as_str();
                    store.remove_saved_login(id);
                    json_response(200, json!({ "ok": true, "saved_logins": store.saved_logins_view() }))
                }
                (Method::Delete, "/v1/browser/history") => {
                    let id = body["id"].as_str();
                    store.remove_history(id);
                    json_response(200, json!({ "ok": true, "history": store.history() }))
                }
                (Method::Delete, "/v1/browser/downloads") => {
                    let id = body["id"].as_str();
                    store.remove_downloads(id);
                    json_response(200, json!({ "ok": true, "downloads": store.downloads() }))
                }
                (Method::Post, "/v1/browser/action") => {
                    let act = body["action"].as_str().unwrap_or("");
                    match act {
                        "free_ram" => {
                            memory::trim_working_set();
                            if let Some(ref cb) = on_hub_action {
                                cb("free_ram");
                            }
                            json_response(200, json!({ "ok": true, "memory": memory::read_process_memory(), "tab_stats": store.tab_stats() }))
                        }
                        "hibernate_bg" => {
                            if let Some(ref cb) = on_hub_action {
                                cb("hibernate_bg");
                            }
                            json_response(200, json!({ "ok": true, "memory": memory::read_process_memory(), "tab_stats": store.tab_stats() }))
                        }
                        "go_home" => {
                            if let Some(ref cb) = on_hub_action {
                                cb("go_home");
                            }
                            json_response(200, json!({ "ok": true }))
                        }
                        "clear_browsing_data" => {
                            store.remove_history(None);
                            if let Some(ref cb) = on_hub_action {
                                cb("clear_browsing_data");
                            }
                            json_response(200, json!({ "ok": true }))
                        }
                        "relaunch" => {
                            if let Some(ref cb) = on_hub_action {
                                cb("relaunch");
                            }
                            json_response(200, json!({ "ok": true }))
                        }
                        _ => json_response(400, json!({ "error": "Unknown browser action" })),
                    }
                }
                (Method::Post, "/v1/browser/bookmarks/import-browser") => {
                    match store.import_from_installed_browsers() {
                        Ok((added, sources)) => {
                            if let Some(ref cb) = on_hub_action {
                                cb("bookmarks_changed");
                            }
                            json_response(
                                200,
                                json!({
                                    "ok": true,
                                    "added": added,
                                    "sources": sources,
                                    "bookmarks": store.bookmarks(),
                                }),
                            )
                        }
                        Err(e) => json_response(404, json!({ "error": e })),
                    }
                }
                (Method::Post, "/v1/browser/bookmarks/import-html") => {
                    let html = body["html"].as_str().unwrap_or("");
                    if html.trim().is_empty() {
                        json_response(400, json!({ "error": "Tệp HTML rỗng" }))
                    } else {
                        let added = store.import_bookmarks_html(html);
                        if let Some(ref cb) = on_hub_action {
                            cb("bookmarks_changed");
                        }
                        json_response(
                            200,
                            json!({
                                "ok": true,
                                "added": added,
                                "bookmarks": store.bookmarks(),
                            }),
                        )
                    }
                }
                (Method::Post, "/v1/browser/capture-save-quick") => {
                    let Some(cap) = store.get_capture() else {
                        let _ = req.respond(json_response(404, json!({ "error": "Không có ảnh để lưu" })));
                        continue;
                    };
                    let ts = storage::now_epoch_ms();
                    let downloads = std::env::var_os("USERPROFILE")
                        .map(PathBuf::from)
                        .unwrap_or_else(std::env::temp_dir)
                        .join("Downloads");
                    let _ = fs::create_dir_all(&downloads);
                    let fname = format!("nano-capture-{ts}.png");
                    let out_path = downloads.join(&fname);
                    match fs::write(&out_path, &cap.png_bytes) {
                        Ok(()) => {
                            let path_str = out_path.to_string_lossy().to_string();
                            let sz = cap.png_bytes.len() as i64;
                            store.upsert_download(DownloadEntry {
                                id: format!("dl_cap_{ts}"),
                                file_name: fname,
                                url: cap.source_url,
                                path: path_str.clone(),
                                total_bytes: sz,
                                received_bytes: sz,
                                state: "completed".to_string(),
                                started_ms: ts,
                            });
                            json_response(200, json!({ "ok": true, "path": path_str }))
                        }
                        Err(e) => json_response(500, json!({ "error": format!("Lưu tệp thất bại: {e}") })),
                    }
                }
                (Method::Post, "/v1/browser/capture-save-dialog") => {
                    if let Some(ref cb) = on_hub_action {
                        cb("save_capture_dialog");
                    }
                    json_response(200, json!({ "ok": true }))
                }
                (Method::Post, "/v1/browser/sync/import-profile") => {
                    let prof_path = body["path"].as_str().unwrap_or("");
                    let bm = body["bookmarks"].as_bool().unwrap_or(true);
                    let hist = body["history"].as_bool().unwrap_or(true);
                    let logins = body["logins"].as_bool().unwrap_or(true);
                    let cookies = body["cookies"].as_bool().unwrap_or(true);
                    let close_src = body["close_source_browser"].as_bool().unwrap_or(false);
                    match store.sync_from_external_profile(prof_path, bm, hist, logins, cookies, close_src) {
                        Ok(summary) => {
                            if let Some(ref cb) = on_hub_action {
                                cb("bookmarks_changed");
                                if summary.imported_cookies > 0 {
                                    cb("inject_cookies");
                                }
                            }
                            json_response(
                                200,
                                json!({
                                    "ok": true,
                                    "summary": summary,
                                    "source_browser_name": summary.source_browser_name,
                                    "added_bookmarks": summary.added_bookmarks,
                                    "updated_bookmarks": summary.updated_bookmarks,
                                    "added_history": summary.added_history,
                                    "imported_logins": summary.imported_logins,
                                    "imported_cookies": summary.imported_cookies,
                                    "cookies_locked": summary.cookies_locked,
                                    "bookmarks": store.bookmarks(),
                                    "bookmark_folders": store.bookmark_folders(),
                                    "history": store.history(),
                                    "saved_logins": store.saved_logins_view(),
                                }),
                            )
                        }
                        Err(e) => json_response(400, json!({ "error": e })),
                    }
                }
                (Method::Post, "/v1/browser/sync/reset") => {
                    store.reset_synced_data_to_default();
                    if let Some(ref cb) = on_hub_action {
                        cb("clear_browsing_data");
                        cb("bookmarks_changed");
                        cb("settings_changed");
                    }
                    json_response(
                        200,
                        json!({
                            "ok": true,
                            "bookmarks": store.bookmarks(),
                            "bookmark_folders": store.bookmark_folders(),
                            "history": store.history(),
                            "saved_logins": store.saved_logins_view(),
                            "sync_status": store.sync_status(),
                        }),
                    )
                }
                (Method::Post, "/v1/browser/sync/github-device-start") => {
                    match BrowserStore::start_github_device_flow(&store, on_hub_action.clone()) {
                        Ok(df) => {
                            let ver_url = df.verification_uri.clone();
                            json_response(
                                200,
                                json!({
                                    "ok": true,
                                    "device_flow": df,
                                    "verification_uri": ver_url,
                                    "sync_status": store.sync_status(),
                                }),
                            )
                        }
                        Err(e) => json_response(400, json!({ "error": e })),
                    }
                }
                (Method::Get, "/v1/browser/sync/github-device-poll")
                | (Method::Post, "/v1/browser/sync/github-device-poll") => json_response(
                    200,
                    json!({
                        "ok": true,
                        "sync_status": store.sync_status(),
                        "settings": store.settings(),
                        "bookmarks": store.bookmarks(),
                        "bookmark_folders": store.bookmark_folders(),
                        "history": store.history(),
                        "saved_logins": store.saved_logins_view(),
                        "notes": store.notes(),
                    }),
                ),
                (Method::Post, "/v1/browser/sync/github-device-cancel") => {
                    let st = store.cancel_github_device_flow();
                    json_response(200, json!({ "ok": true, "sync_status": st }))
                }
                (Method::Post, "/v1/browser/sync/github-cli-connect") => {
                    match store.connect_github_via_cli() {
                        Ok(st) => {
                            if let Some(ref cb) = on_hub_action {
                                cb("cloud_auth_done");
                            }
                            json_response(
                                200,
                                json!({
                                    "ok": true,
                                    "sync_status": st,
                                    "settings": store.settings(),
                                    "bookmarks": store.bookmarks(),
                                    "bookmark_folders": store.bookmark_folders(),
                                    "history": store.history(),
                                    "saved_logins": store.saved_logins_view(),
                                    "notes": store.notes(),
                                }),
                            )
                        }
                        Err(e) => json_response(400, json!({ "error": e })),
                    }
                }
                (Method::Post, "/v1/browser/sync/restore-session") => {
                    match store.restore_cloud_session_to_disk() {
                        Some(sess) => {
                            if let Some(ref cb) = on_hub_action {
                                cb("restore_cloud_session");
                            }
                            json_response(200, json!({ "ok": true, "tabs_restored": sess.tabs.len() }))
                        }
                        None => json_response(404, json!({ "error": "Chưa có phiên tab nào từ đám mây." })),
                    }
                }
                (Method::Post, "/v1/browser/sync/github-login") => {
                    let token = body["token"].as_str().unwrap_or("");
                    match store.github_login(token) {
                        Ok(_st) => {
                            let _ = store.github_pull_and_merge();
                            let _ = store.github_push();
                            if let Some(ref cb) = on_hub_action {
                                cb("cloud_auth_done");
                            }
                            json_response(
                                200,
                                json!({
                                    "ok": true,
                                    "sync_status": store.sync_status(),
                                    "settings": store.settings(),
                                    "bookmarks": store.bookmarks(),
                                    "bookmark_folders": store.bookmark_folders(),
                                    "history": store.history(),
                                    "saved_logins": store.saved_logins_view(),
                                    "notes": store.notes(),
                                }),
                            )
                        }
                        Err(e) => json_response(400, json!({ "error": e })),
                    }
                }
                (Method::Post, "/v1/browser/sync/e2ee") => {
                    let act = body["action"].as_str().unwrap_or("set");
                    if act == "clear" {
                        let st = store.clear_e2ee_passphrase();
                        json_response(
                            200,
                            json!({
                                "ok": true,
                                "sync_status": st,
                                "saved_logins": store.saved_logins_view(),
                                "notes": store.notes(),
                            }),
                        )
                    } else {
                        let pass = body["passphrase"].as_str().unwrap_or("");
                        match store.set_e2ee_passphrase(pass) {
                            Ok((unlocked_logins, unlocked_notes)) => {
                                let st = store.sync_status();
                                if st.signed_in && unlocked_logins == 0 && unlocked_notes == 0 {
                                    let _ = store.github_push();
                                }
                                if let Some(ref cb) = on_hub_action {
                                    cb("settings_changed");
                                }
                                json_response(
                                    200,
                                    json!({
                                        "ok": true,
                                        "unlocked_logins": unlocked_logins,
                                        "unlocked_notes": unlocked_notes,
                                        "sync_status": store.sync_status(),
                                        "saved_logins": store.saved_logins_view(),
                                        "notes": store.notes(),
                                    }),
                                )
                            }
                            Err(e) => json_response(400, json!({ "error": e })),
                        }
                    }
                }
                (Method::Post, "/v1/browser/sync/github-push") => match store.github_push() {
                    Ok(st) => json_response(200, json!({ "ok": true, "sync_status": st })),
                    Err(e) => json_response(400, json!({ "error": e })),
                },
                (Method::Post, "/v1/browser/sync/github-pull") => match store.github_pull_and_merge() {
                    Ok((st, added_bm)) => {
                        if let Some(ref cb) = on_hub_action {
                            cb("settings_changed");
                            cb("bookmarks_changed");
                        }
                        json_response(
                            200,
                            json!({
                                "ok": true,
                                "added_bookmarks": added_bm,
                                "sync_status": st,
                                "settings": store.settings(),
                                "bookmarks": store.bookmarks(),
                                "bookmark_folders": store.bookmark_folders(),
                                "history": store.history(),
                                "saved_logins": store.saved_logins_view(),
                                "notes": store.notes(),
                            }),
                        )
                    }
                    Err(e) => json_response(400, json!({ "error": e })),
                },
                (Method::Post, "/v1/browser/sync/github-logout") => {
                    let st = store.github_logout();
                    if let Some(ref cb) = on_hub_action {
                        cb("settings_changed");
                    }
                    json_response(200, json!({ "ok": true, "sync_status": st }))
                }
                (Method::Post, "/v1/browser/sync/onedrive") => {
                    let dir = body["direction"].as_str().unwrap_or("push");
                    match store.onedrive_sync(dir) {
                        Ok((st, added_bm)) => {
                            if let Some(ref cb) = on_hub_action {
                                cb("settings_changed");
                                cb("bookmarks_changed");
                            }
                            json_response(
                                200,
                                json!({
                                    "ok": true,
                                    "added_bookmarks": added_bm,
                                    "sync_status": st,
                                    "settings": store.settings(),
                                    "bookmarks": store.bookmarks(),
                                    "bookmark_folders": store.bookmark_folders(),
                                    "history": store.history(),
                                    "saved_logins": store.saved_logins_view(),
                                    "notes": store.notes(),
                                }),
                            )
                        }
                        Err(e) => json_response(400, json!({ "error": e })),
                    }
                }
                (Method::Post, "/v1/browser/sync/import-bundle") => {
                    match store.import_sync_bundle(&body) {
                        Ok((added_bm, tabs_cnt)) => {
                            if let Some(ref cb) = on_hub_action {
                                cb("settings_changed");
                            }
                            json_response(
                                200,
                                json!({
                                    "ok": true,
                                    "added_bookmarks": added_bm,
                                    "tabs_restored": tabs_cnt,
                                    "settings": store.settings(),
                                    "bookmarks": store.bookmarks(),
                                    "saved_logins": store.saved_logins_view(),
                                    "notes": store.notes(),
                                    "sync_status": store.sync_status(),
                                }),
                            )
                        }
                        Err(e) => json_response(400, json!({ "error": e })),
                    }
                }
                (Method::Post, "/v1/browser/open-path") => {
                    let file_path = body["path"].as_str().unwrap_or("").trim();
                    let reveal = body["reveal"].as_bool().unwrap_or(true);
                    let p = Path::new(file_path);
                    if file_path.is_empty() || !p.exists() {
                        json_response(404, json!({ "error": "Tệp không còn tồn tại trên ổ đĩa" }))
                    } else if !reveal {
                        if storage::launch_local_file(p) {
                            json_response(200, json!({ "ok": true }))
                        } else {
                            json_response(500, json!({ "error": "Không thể mở tệp" }))
                        }
                    } else {
                        #[cfg(target_os = "windows")]
                        {
                            use std::os::windows::process::CommandExt;
                            const CREATE_NO_WINDOW: u32 = 0x08000000;
                            let _ = Command::new("explorer.exe")
                                .raw_arg(format!("/select,\"{file_path}\""))
                                .creation_flags(CREATE_NO_WINDOW)
                                .spawn();
                        }
                        json_response(200, json!({ "ok": true }))
                    }
                }
                (Method::Post, "/v1/browser/windows/create-shortcut") => {
                    match std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| storage::create_windows_shortcuts(&exe)) {
                        Ok(paths) => json_response(200, json!({ "ok": true, "paths": paths })),
                        Err(e) => json_response(400, json!({ "error": e })),
                    }
                }
                (Method::Post, "/v1/browser/windows/register-default") => {
                    match std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| storage::register_windows_default_browser(&exe)) {
                        Ok(()) => json_response(200, json!({ "ok": true })),
                        Err(e) => json_response(400, json!({ "error": e })),
                    }
                }
                (Method::Post, "/v1/browser/windows/install-app") => {
                    if body["gui"].as_bool() == Some(true) {
                        match std::env::current_exe() {
                            Ok(exe) => {
                                #[cfg(target_os = "windows")]
                                {
                                    use std::os::windows::process::CommandExt;
                                    const CREATE_NO_WINDOW: u32 = 0x08000000;
                                    let _ = Command::new(&exe)
                                        .arg("setup")
                                        .creation_flags(CREATE_NO_WINDOW)
                                        .spawn();
                                }
                                json_response(200, json!({ "ok": true, "launched_wizard": true }))
                            }
                            Err(e) => json_response(400, json!({ "error": e.to_string() })),
                        }
                    } else {
                        let shortcuts = body["create_shortcuts"].as_bool().unwrap_or(true);
                        match storage::install_to_windows_system(shortcuts, false, false) {
                            Ok(st) => json_response(200, json!({ "ok": true, "install_status": st })),
                            Err(e) => json_response(400, json!({ "error": e })),
                        }
                    }
                }
                (Method::Post, "/v1/browser/windows/export-installer") => {
                    match storage::export_standalone_installer(None) {
                        Ok(path) => json_response(200, json!({ "ok": true, "path": path })),
                        Err(e) => json_response(400, json!({ "error": e })),
                    }
                }
                (Method::Post, "/v1/browser/update/check") => {
                    let repo = body["repo"]
                        .as_str()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| store.settings().update_repo);
                    let tok = store.github_token();
                    let res = storage::check_github_release_update(&repo, tok.as_deref());
                    json_response(200, serde_json::to_value(res).unwrap_or(Value::Null))
                }
                (Method::Post, "/v1/browser/update/apply") => {
                    let url = body["download_url"].as_str().unwrap_or("").trim();
                    if url.is_empty() {
                        json_response(400, json!({ "error": "Thiếu download_url bản cập nhật" }))
                    } else {
                        let tok = store.github_token();
                        match storage::download_and_stage_update(url, tok.as_deref()) {
                            Ok(exe_path) => {
                                if let Some(ref cb) = on_hub_action {
                                    cb("relaunch");
                                }
                                json_response(200, json!({ "ok": true, "exe_path": exe_path }))
                            }
                            Err(e) => json_response(400, json!({ "error": e })),
                        }
                    }
                }
                (Method::Post, "/v1/browser/wallpaper/pick") => {
                    if let Some(ref cb) = on_hub_action {
                        cb("pick_wallpaper_dialog");
                    }
                    json_response(200, json!({ "ok": true }))
                }
                (Method::Post, "/v1/browser/wallpaper/reset") => {
                    let saved = store.reset_wallpaper();
                    if let Some(ref cb) = on_hub_action {
                        cb("settings_changed");
                    }
                    json_response(200, json!({ "ok": true, "settings": saved }))
                }
                (Method::Post, "/v1/browser/shield/allowlist") => {
                    let host = body["host"].as_str().unwrap_or("").trim();
                    if host.is_empty() {
                        json_response(400, json!({ "error": "Thiếu tên miền" }))
                    } else {
                        let added = store.toggle_allowlist_host(host);
                        if let Some(ref cb) = on_hub_action {
                            cb("settings_changed");
                        }
                        json_response(
                            200,
                            json!({
                                "ok": true,
                                "allowlisted": added,
                                "allowlisted_hosts": store.settings().allowlisted_hosts,
                            }),
                        )
                    }
                }
                (Method::Post, "/v1/browser/downloads/control") => {
                    let id = body["id"].as_str().unwrap_or("").trim();
                    let cmd = body["command"].as_str().unwrap_or("").trim();
                    if id.is_empty() || !matches!(cmd, "pause" | "resume" | "cancel") {
                        json_response(400, json!({ "error": "Thiếu id hoặc lệnh không hợp lệ" }))
                    } else {
                        if let Some(ref cb) = on_hub_action {
                            cb(&format!("dl_{cmd}:{id}"));
                        }
                        json_response(200, json!({ "ok": true }))
                    }
                }
                (Method::Get, "/v1/browser/notes") => {
                    json_response(200, json!({ "notes": store.notes() }))
                }
                (Method::Post, "/v1/browser/notes") => {
                    let id = body["id"].as_str();
                    let title = body["title"].as_str().unwrap_or("");
                    let content = body["content"].as_str().unwrap_or("");
                    let url = body["url"].as_str().unwrap_or("");
                    let note = store.upsert_note(id, title, content, url);
                    json_response(200, json!({ "ok": true, "note": note, "notes": store.notes() }))
                }
                (Method::Delete, "/v1/browser/notes") => {
                    let id = query_param(&raw_url, "id")
                        .or_else(|| body["id"].as_str().map(|s| s.to_string()))
                        .unwrap_or_default();
                    let deleted = store.delete_note(id.trim());
                    json_response(200, json!({ "ok": deleted, "notes": store.notes() }))
                }
                _ => json_response(404, json!({ "error": "Unknown browser route" })),
            };
            let _ = req.respond(resp);
            continue;
        }

        if method == Method::Get && path == "/v1/health" {
            let eng = engine.lock().unwrap();
            let mem = eng.memory_report();
            let cdp_port = store.active_cdp_port();
            let _ = req.respond(json_response(
                200,
                json!({
                    "ok": true,
                    "active_tab": eng.active_tab_id(),
                    "tabs_open": mem.tabs_open,
                    "working_set_mb": mem.process.working_set_mb,
                    "private_mb": mem.process.private_mb,
                    "cdp_port": if cdp_port > 0 { Value::from(cdp_port) } else { Value::Null },
                }),
            ));
            continue;
        }

        if method == Method::Get && path == "/v1/memory" {
            let eng = engine.lock().unwrap();
            let _ = req.respond(json_response(
                200,
                serde_json::to_value(eng.memory_report()).unwrap_or(Value::Null),
            ));
            continue;
        }

        if method == Method::Get && path == "/v1/tabs" {
            if let Some(ref bridge) = live_bridge {
                respond_live_async(req, bridge, json!({ "action": "tabs", "sub": "list" }));
                continue;
            }
            let eng = engine.lock().unwrap();
            let _ = req.respond(json_response(
                200,
                json!({ "active": eng.active_tab_id(), "tabs": eng.list_tabs() }),
            ));
            continue;
        }

        if method == Method::Get && path == "/v1/console" {
            if let Some(ref bridge) = live_bridge {
                let tab = query_param(&raw_url, "tab");
                let limit = query_param(&raw_url, "limit")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(50);
                respond_live_async(
                    req,
                    bridge,
                    json!({ "action": "console_logs", "limit": limit, "tab": tab }),
                );
                continue;
            }
            let _ = req.respond(json_response(200, json!({ "logs": [] })));
            continue;
        }

        if method == Method::Get && path == "/v1/network" {
            if let Some(ref bridge) = live_bridge {
                let tab = query_param(&raw_url, "tab");
                let limit = query_param(&raw_url, "limit")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(50);
                respond_live_async(
                    req,
                    bridge,
                    json!({ "action": "network_log", "limit": limit, "tab": tab }),
                );
                continue;
            }
            let _ = req.respond(json_response(200, json!({ "entries": [] })));
            continue;
        }

        let body = match read_json_body(&mut req) {
            Ok(v) => v,
            Err(e) => {
                let _ = req.respond(json_response(400, json!({ "error": e })));
                continue;
            }
        };

        if method == Method::Post && path == "/v1/live/exec" {
            let Some(ref bridge) = live_bridge else {
                let _ = req.respond(json_response(503, json!({ "error": "Cửa sổ trình duyệt chưa chạy" })));
                continue;
            };
            respond_live_async(req, bridge, body);
            continue;
        }

        let use_live = live_bridge.is_some() && body["headless"].as_bool() != Some(true);
        if use_live {
            let bridge = live_bridge.as_ref().unwrap();
            let mapped = match (method.clone(), path.as_str()) {
                (Method::Post, "/v1/tabs") => Some(json!({ "action": "tabs", "sub": "new" })),
                (Method::Post, "/v1/tabs/switch") => {
                    Some(json!({ "action": "tabs", "sub": "switch", "tab": body["tab"] }))
                }
                (Method::Delete, "/v1/tabs") | (Method::Post, "/v1/tabs/close") => {
                    Some(json!({ "action": "tabs", "sub": "close", "tab": body["tab"] }))
                }
                (Method::Post, "/v1/open") => {
                    Some(json!({ "action": "open", "url": body["url"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/snapshot") => {
                    Some(json!({ "action": "snapshot", "max_elements": body["max_elements"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/click") => {
                    Some(json!({ "action": "click", "target": body["target"], "x": body["x"], "y": body["y"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/hover") => {
                    Some(json!({ "action": "hover", "target": body["target"], "x": body["x"], "y": body["y"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/fill") => {
                    Some(json!({ "action": "fill", "target": body["target"], "value": body["value"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/type") => {
                    Some(json!({ "action": "type", "target": body["target"], "text": body["text"], "clear": body["clear"], "delay_ms": body["delay_ms"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/press_key") => {
                    Some(json!({ "action": "press_key", "key": body["key"], "target": body["target"], "modifiers": body["modifiers"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/scroll") => {
                    Some(json!({ "action": "scroll", "direction": body["direction"], "amount": body["amount"], "target": body["target"], "x": body["x"], "y": body["y"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/select") => {
                    Some(json!({ "action": "select", "target": body["target"], "value": body["value"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/wait_for") => {
                    Some(json!({ "action": "wait_for", "target": body["target"], "text": body["text"], "url_contains": body["url_contains"], "timeout_ms": body["timeout_ms"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/submit") => {
                    Some(json!({ "action": "submit", "target": body["target"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/eval") => {
                    Some(json!({ "action": "eval", "script": body["script"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/markdown") => {
                    Some(json!({ "action": "markdown", "max_chars": body["max_chars"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/extract") => {
                    Some(json!({ "action": "extract", "selector": body["selector"], "fields": body["fields"], "limit": body["limit"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/screenshot") => {
                    Some(json!({
                        "action": "screenshot",
                        "mode": body["mode"],
                        "full_page": body["full_page"],
                        "annotate": body["annotate"],
                        "save_path": body["save_path"],
                        "tab": body["tab"]
                    }))
                }
                (Method::Post, "/v1/back") => {
                    Some(json!({ "action": "back", "tab": body["tab"] }))
                }
                (Method::Post, "/v1/forward") => {
                    Some(json!({ "action": "forward", "tab": body["tab"] }))
                }
                (Method::Post, "/v1/reload") => {
                    Some(json!({ "action": "reload", "tab": body["tab"] }))
                }
                (Method::Post, "/v1/console") => {
                    Some(json!({ "action": "console_logs", "limit": body["limit"], "clear": body["clear"], "tab": body["tab"] }))
                }
                (Method::Post, "/v1/network") => {
                    Some(json!({ "action": "network_log", "limit": body["limit"], "clear": body["clear"], "tab": body["tab"] }))
                }
                _ => None,
            };
            if let Some(mut payload) = mapped {
                // agent session (private tab) travels with every routed request
                if body["session"].as_str().is_some_and(|s| !s.is_empty()) && payload["action"] != "tabs" {
                    payload["session"] = body["session"].clone();
                }
                respond_live_async(req, bridge, payload);
                continue;
            }
        }

        let tab = body["tab"].as_str();

        if method == Method::Post && path == "/v1/shutdown" {
            stop.store(true, Ordering::Relaxed);
            let _ = req.respond(json_response(200, json!({ "ok": true, "stopping": true })));
            break;
        }

        let mut eng = engine.lock().unwrap();
        let mut mutated = false;
        let resp = match (method, path.as_str()) {
            (Method::Post, "/v1/tabs") => {
                mutated = true;
                let id = eng.new_tab(true);
                json_response(200, json!({ "created": id, "tabs": eng.list_tabs() }))
            }
            (Method::Post, "/v1/tabs/switch") => {
                let Some(tid) = tab else {
                    let _ = req.respond(json_response(400, json!({ "error": "Missing 'tab'" })));
                    continue;
                };
                match eng.switch_tab(tid) {
                    Ok(active) => {
                        mutated = true;
                        json_response(200, json!({ "active": active, "tabs": eng.list_tabs() }))
                    }
                    Err(e) => json_response(404, json!({ "error": e })),
                }
            }
            (Method::Delete, "/v1/tabs") | (Method::Post, "/v1/tabs/close") => {
                let target = tab.unwrap_or(eng.active_tab_id()).to_string();
                match eng.close_tab(&target) {
                    Ok(active) => {
                        mutated = true;
                        json_response(200, json!({ "active": active, "tabs": eng.list_tabs() }))
                    }
                    Err(e) => json_response(404, json!({ "error": e })),
                }
            }
            (Method::Post, "/v1/open") => {
                let Some(url) = body["url"].as_str() else {
                    let _ = req.respond(json_response(400, json!({ "error": "Missing 'url'" })));
                    continue;
                };
                let run_js = body["run_js"].as_bool();
                match eng.open_url(tab, url, run_js) {
                    Ok(rep) => {
                        mutated = true;
                        json_response(200, serde_json::to_value(rep).unwrap_or(Value::Null))
                    }
                    Err(e) => json_response(502, json!({ "error": e })),
                }
            }
            (Method::Post, "/v1/snapshot") => {
                let mode = body["mode"]
                    .as_str()
                    .map(SnapshotMode::parse)
                    .unwrap_or(SnapshotMode::Compact);
                let max_elements = body["max_elements"].as_u64().map(|n| n as usize);
                match eng.snapshot(tab, mode, max_elements) {
                    Ok(snap) => json_response(200, serde_json::to_value(snap).unwrap_or(Value::Null)),
                    Err(e) => json_response(400, json!({ "error": e })),
                }
            }
            (Method::Post, "/v1/click") => {
                let Some(target) = body["target"].as_str() else {
                    let _ = req.respond(json_response(400, json!({ "error": "Missing 'target'" })));
                    continue;
                };
                match eng.click(tab, target) {
                    Ok(rep) => {
                        mutated = true;
                        json_response(200, serde_json::to_value(rep).unwrap_or(Value::Null))
                    }
                    Err(e) => json_response(400, json!({ "error": e })),
                }
            }
            (Method::Post, "/v1/fill") => {
                let Some(target) = body["target"].as_str() else {
                    let _ = req.respond(json_response(400, json!({ "error": "Missing 'target'" })));
                    continue;
                };
                let Some(value) = body["value"].as_str() else {
                    let _ = req.respond(json_response(400, json!({ "error": "Missing 'value'" })));
                    continue;
                };
                match eng.fill(tab, target, value) {
                    Ok(rep) => {
                        mutated = true;
                        json_response(200, serde_json::to_value(rep).unwrap_or(Value::Null))
                    }
                    Err(e) => json_response(400, json!({ "error": e })),
                }
            }
            (Method::Post, "/v1/submit") => {
                let target = body["target"].as_str();
                match eng.submit(tab, target) {
                    Ok(rep) => {
                        mutated = true;
                        json_response(200, serde_json::to_value(rep).unwrap_or(Value::Null))
                    }
                    Err(e) => json_response(400, json!({ "error": e })),
                }
            }
            (Method::Post, "/v1/eval") => {
                let Some(script) = body["script"].as_str() else {
                    let _ = req.respond(json_response(400, json!({ "error": "Missing 'script'" })));
                    continue;
                };
                match eng.eval_js(tab, script) {
                    Ok(rep) => {
                        mutated = true;
                        json_response(200, serde_json::to_value(rep).unwrap_or(Value::Null))
                    }
                    Err(e) => json_response(400, json!({ "error": e })),
                }
            }
            (Method::Post, "/v1/markdown") => {
                let main_only = body["main_only"].as_bool().unwrap_or(true);
                let max_chars = body["max_chars"].as_u64().unwrap_or(16_000) as usize;
                match eng.markdown(tab, main_only, max_chars) {
                    Ok(md) => json_response(200, json!({ "markdown": md })),
                    Err(e) => json_response(400, json!({ "error": e })),
                }
            }
            (Method::Post, "/v1/extract") => {
                let Some(selector) = body["selector"].as_str() else {
                    let _ = req.respond(json_response(400, json!({ "error": "Missing 'selector'" })));
                    continue;
                };
                let limit = body["limit"].as_u64().unwrap_or(50) as usize;
                let mut fields = Vec::new();
                if let Some(obj) = body["fields"].as_object() {
                    for (k, v) in obj {
                        if let Some(spec) = v.as_str() {
                            fields.push((k.clone(), spec.to_string()));
                        }
                    }
                }
                match eng.extract(tab, selector, &fields, limit) {
                    Ok(items) => json_response(200, json!({ "items": items })),
                    Err(e) => json_response(400, json!({ "error": e })),
                }
            }
            (Method::Post, "/v1/back") => match eng.back(tab) {
                Ok(rep) => {
                    mutated = true;
                    json_response(200, serde_json::to_value(rep).unwrap_or(Value::Null))
                }
                Err(e) => json_response(400, json!({ "error": e })),
            },
            (Method::Post, "/v1/compact") => {
                let trim_os = body["trim_os"].as_bool().unwrap_or(true);
                let rep = eng.compact(trim_os);
                mutated = true;
                json_response(200, serde_json::to_value(rep).unwrap_or(Value::Null))
            }
            _ => json_response(404, json!({ "error": "Unknown route" })),
        };
        drop(eng);
        if mutated {
            state_seq.fetch_add(1, Ordering::Relaxed);
        }
        let _ = req.respond(resp);
    }
}

/// Runs the local HTTP micro-daemon using a shared `BrowserEngine`, stop flag, and state sequence counter.
pub fn run_http_daemon_shared(
    port: u16,
    engine: Arc<Mutex<BrowserEngine>>,
    stop: Arc<AtomicBool>,
    state_seq: Arc<AtomicU64>,
) -> Result<(), String> {
    let addr = format!("127.0.0.1:{port}");
    let server = Server::http(&addr).map_err(|e| format!("Failed to bind {addr}: {e}"))?;
    eprintln!("nano-browse daemon listening on http://{addr}");
    eprintln!("Inspector UI: http://{addr}/");
    let store = BrowserStore::load_default();
    serve_loop(server, engine, store, None, None, None, stop, state_seq);
    Ok(())
}

/// Spawns a background HTTP micro-daemon on `preferred_port` (falling back to `preferred_port..=preferred_port+10`).
pub fn spawn_background_daemon(
    preferred_port: u16,
    engine: Arc<Mutex<BrowserEngine>>,
    stop: Arc<AtomicBool>,
    state_seq: Arc<AtomicU64>,
) -> Option<(u16, thread::JoinHandle<()>)> {
    let store = BrowserStore::load_default();
    spawn_background_daemon_with_store(preferred_port, engine, store, None, None, stop, state_seq)
}

/// Spawns the HTTP daemon with explicit shared `BrowserStore`, blocked counter, and hub action callback.
pub fn spawn_background_daemon_with_store(
    preferred_port: u16,
    engine: Arc<Mutex<BrowserEngine>>,
    store: Arc<BrowserStore>,
    blocked_count: Option<Arc<AtomicU64>>,
    on_hub_action: Option<HubCallback>,
    stop: Arc<AtomicBool>,
    state_seq: Arc<AtomicU64>,
) -> Option<(u16, thread::JoinHandle<()>)> {
    spawn_background_daemon_full(
        preferred_port,
        engine,
        store,
        blocked_count,
        on_hub_action,
        None,
        stop,
        state_seq,
    )
}

/// Spawns the HTTP daemon with full support for Live WebView2 GUI Bridge + Capture + Settings Hub.
#[allow(clippy::too_many_arguments)]
pub fn spawn_background_daemon_full(
    preferred_port: u16,
    engine: Arc<Mutex<BrowserEngine>>,
    store: Arc<BrowserStore>,
    blocked_count: Option<Arc<AtomicU64>>,
    on_hub_action: Option<HubCallback>,
    live_bridge: Option<LiveBridgeFn>,
    stop: Arc<AtomicBool>,
    state_seq: Arc<AtomicU64>,
) -> Option<(u16, thread::JoinHandle<()>)> {
    let end_port = preferred_port.saturating_add(10);
    for port in preferred_port..=end_port {
        let addr = format!("127.0.0.1:{port}");
        if let Ok(server) = Server::http(&addr) {
            let handle = thread::spawn(move || {
                serve_loop(
                    server,
                    engine,
                    store,
                    blocked_count,
                    on_hub_action,
                    live_bridge,
                    stop,
                    state_seq,
                );
            });
            return Some((port, handle));
        }
    }
    None
}

/// Runs the local HTTP micro-daemon and Agent Inspector UI (blocking).
pub fn run_http_daemon(port: u16, config: EngineConfig) -> Result<(), String> {
    let engine = Arc::new(Mutex::new(BrowserEngine::new(config)));
    let stop = Arc::new(AtomicBool::new(false));
    let state_seq = Arc::new(AtomicU64::new(0));
    run_http_daemon_shared(port, engine, stop, state_seq)
}

fn query_param(raw_url: &str, key: &str) -> Option<String> {
    let qs = raw_url.split_once('?')?.1;
    for (k, v) in url::form_urlencoded::parse(qs.as_bytes()) {
        if k == key {
            return Some(v.into_owned());
        }
    }
    None
}

fn parse_http_range(header_val: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header_val.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (s_part, e_part) = first.split_once('-')?;
    const DEFAULT_CHUNK: u64 = 2 * 1024 * 1024;
    if s_part.is_empty() {
        let suffix: u64 = e_part.trim().parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = s_part.trim().parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if e_part.trim().is_empty() {
        (start + DEFAULT_CHUNK - 1).min(total - 1)
    } else {
        e_part.trim().parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}
