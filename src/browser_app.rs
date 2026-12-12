use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tao::event::{ElementState, Event, MouseButton, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{
    CursorIcon, Fullscreen, Icon, ResizeDirection, Theme as TaoTheme, Window, WindowBuilder,
};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{
    MemoryUsageLevel, NewWindowResponse, PageLoadEvent, Rect, Theme as WryTheme, WebContext,
    WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows,
};

use crate::adblock::{self, ShortcutAction};
use nano_browse::engine::{BrowserEngine, EngineConfig};
use nano_browse::memory;
use nano_browse::server;
use nano_browse::storage::{
    self, BrowserSettings, BrowserStore, CapturedImage, DownloadEntry, SavedTab, WebPanelConfig,
    WorkspaceConfig,
};

const CHROME_HTML: &str = include_str!("ui_chrome.html");
const RAIL_HTML: &str = include_str!("ui_rail.html");
const POPOVER_HTML: &str = include_str!("ui_popover.html");
const SIDEBAR_HTML: &str = include_str!("ui_sidebar.html");
const PEEK_HTML: &str = include_str!("ui_peek.html");
const SPLIT_HTML: &str = include_str!("ui_split.html");
const CONTENT_BRIDGE_JS: &str = include_str!("content_bridge.js");
pub(crate) const EMBEDDED_FONTS_CSS: &str =
    include_str!(concat!(env!("OUT_DIR"), "/embedded_fonts.css"));
#[allow(dead_code)]
pub(crate) const ICON_32_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon_32_rgba.bin"));
pub(crate) const ICON_64_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon_64_rgba.bin"));

pub(crate) fn inject_embedded_fonts(html: &str) -> String {
    html.replacen("/*__NB_EMBEDDED_FONTS__*/", EMBEDDED_FONTS_CSS, 1)
}

const SUBFRAME_VIDEO_HOOK_JS: &str = r#"(function(){
  if (window === window.top || window.__nb_subvdl) return;
  window.__nb_subvdl = true;
  let host = null, btn = null, curV = null, ht = 0, hov = false, last = 0;
  function kill(){ clearTimeout(ht); curV = null; hov = false; if(host && host.isConnected) host.remove(); host = null; btn = null; }
  function srcOf(v){
    if(!v) return '';
    const d = v.currentSrc || v.getAttribute('src') || v.src || '';
    if(d && /^https?:/i.test(d)) return d;
    try{ for(const s of v.querySelectorAll('source[src]')){ const u = s.src || s.getAttribute('src') || ''; if(/^https?:/i.test(u)) return u; } }catch(_){}
    return d;
  }
  function okRect(r){ return r.width >= 105 && r.height >= 80 && (r.width * r.height) >= 11000; }
  function pos(v){
    if(!btn) return;
    if(!v || !v.isConnected){ if(!hov) kill(); return; }
    const r = v.getBoundingClientRect();
    if(!okRect(r)){ if(!hov) kill(); return; }
    btn.style.left = Math.max(8, Math.min(window.innerWidth - 118, Math.round(r.left + r.width/2 - 54))) + 'px';
    btn.style.top = Math.max(8, Math.round(r.top + 10)) + 'px';
  }
  function show(v){
    curV = v;
    if(!host || !host.isConnected){
      host = document.createElement('div');
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483645;pointer-events:none;';
      const sh = host.attachShadow({ mode: 'open' });
      const isEnDl = () => {
        if (window.__nb_lang === 'en') return true;
        if (window.__nb_lang === 'vi') return false;
        try { if (window.top && window.top.__nb_lang) return window.top.__nb_lang === 'en'; } catch (_) {}
        return false;
      };
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = isEnDl() ? '⬇ Download video' : '⬇ Tải video';
      b.style.cssText = 'position:fixed;pointer-events:auto;height:30px;padding:0 12px;border-radius:999px;border:1px solid rgba(220,238,242,0.25);background:rgba(16,26,31,0.92);color:#eef5f7;font:600 12px/1 "Segoe UI",system-ui,sans-serif;cursor:pointer;box-shadow:0 6px 20px rgba(0,0,0,0.55);';
      const stopEv = (ev) => { ev.stopPropagation(); };
      b.addEventListener('pointerdown', stopEv);
      b.addEventListener('mousedown', stopEv);
      b.addEventListener('pointerup', stopEv);
      b.addEventListener('mouseup', stopEv);
      b.onmouseenter = () => { hov = true; clearTimeout(ht); };
      b.onmouseleave = () => { hov = false; clearTimeout(ht); ht = setTimeout(() => { if(!hov) kill(); }, 1600); };
      b.onclick = (ev) => {
        ev.preventDefault(); ev.stopPropagation();
        const enNow = isEnDl();
        b.textContent = enNow ? '✓ Downloading...' : '✓ Đang tải...';
        setTimeout(() => { if(b && b.isConnected) b.textContent = isEnDl() ? '⬇ Download video' : '⬇ Tải video'; }, 1600);
        try{ window.top.postMessage({ __nb_subframe_video_dl: true, video_src: srcOf(curV), frame_url: location.href, title: document.title || '', format: 'mp4' }, '*'); }catch(_){}
      };
      sh.appendChild(b);
      (document.documentElement || document.body).appendChild(host);
      btn = b;
    }
    pos(v);
    clearTimeout(ht);
    ht = setTimeout(() => { if(!hov) kill(); }, 2200);
  }
  document.addEventListener('pointermove', (e) => {
    if(hov) return;
    const now = Date.now(); if(now - last < 70) return; last = now;
    let best = null, bestA = 0;
    for(const v of document.querySelectorAll('video')){
      const r = v.getBoundingClientRect();
      if(!okRect(r)) continue;
      if(e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom){
        const a = r.width * r.height; if(a > bestA){ bestA = a; best = v; }
      }
    }
    if(best) show(best); else if(host && !hov){ clearTimeout(ht); ht = setTimeout(() => { if(!hov) kill(); }, 400); }
  }, { passive: true, capture: true });
})();"#;

const CHROME_HEIGHT_SPATIAL: f64 = 54.0;
const RAIL_WIDTH_CAPSULE: f64 = 78.0;
const RAIL_WIDTH_EXPANDED: f64 = 232.0;
const PANEL_DEFAULT_WIDTH: f64 = 440.0;
const PANEL_MIN_WIDTH: f64 = 320.0;
const PANEL_MAX_WIDTH: f64 = 980.0;
const PANEL_HEADER_H: f64 = 44.0;
const PANEL_PAD_LEFT: f64 = 3.0;
const PANEL_PAD_BOTTOM: f64 = 4.0;
const PANEL_RESIZE_RAIL_W: f64 = 9.0;
const PEEK_BAR_H: f64 = 42.0;
const SPLIT_HEADER_H: f64 = 34.0;
const SPLIT_GUTTER_W: f64 = 10.0;
const SPLIT_EDGE_PAD: f64 = 3.0;
const SPLIT_PANE_INSET: f64 = 2.0;
const SPATIAL_FRAME_PAD: f64 = 0.0;
const CHROME_HEIGHT_BASE: f64 = 88.0;
const CHROME_HEIGHT_BM: f64 = 118.0;
const CHROME_HEIGHT_COMPACT: f64 = 78.0;
const CHROME_HEIGHT_COMPACT_BM: f64 = 106.0;
const SIDEBAR_WIDTH: f64 = 350.0;

#[derive(Debug)]
enum AppEvent {
    /// Live `hover`: JS resolved the element (scrolled into view); now move the real mouse there via CDP.
    LiveHoverMove(String, f64, f64, Value, SyncSender<Result<Value, String>>),
    /// Ctrl+Shift+Q (and Ctrl+Shift+W without startup boost): save and really exit.
    QuitNow,
    ChromeIpc(String),
    PopoverIpc(String),
    SidebarIpc(String),
    PeekIpc(String),
    PanelBarIpc(String),
    SplitBarIpc(String),
    TabFocused(String),
    PageTranslateBatchReady {
        tab_id: String,
        batch_id: String,
        ok: bool,
        segments: Vec<String>,
        lang_pair: String,
    },
    TranslateReady {
        tab_id: String,
        req_id: String,
        ok: bool,
        translated: String,
        lang_pair: String,
        err: String,
    },
    VideoToast {
        text: String,
    },
    WebFullscreenChanged {
        tab_id: String,
        fullscreen: bool,
    },
    OmniSuggestReady {
        query: String,
        suggestions: Vec<String>,
    },
    ContentIpc {
        tab_id: String,
        raw: String,
    },
    PageLoad {
        tab_id: String,
        finished: bool,
        url: String,
    },
    TitleChanged {
        tab_id: String,
        title: String,
    },
    HistoryChanged {
        tab_id: String,
    },
    NewWindowReq {
        incognito: bool,
        url: String,
    },
    Shortcut(ShortcutAction),
    AdBlocked,
    DownloadUpdated,
    CwsInstallProgress {
        ext_id: String,
        name: String,
        pct: u8,
    },
    ExtensionStaged {
        cws_id: Option<String>,
        res: Result<nano_browse::storage::InstalledExtension, String>,
    },
    AudioChanged {
        tab_id: String,
        playing: bool,
    },
    HubSync(String),
    LiveReq(Value, SyncSender<Result<Value, String>>),
    NavError {
        tab_id: String,
        url: String,
        error_status: i32,
        http_code: i32,
    },
    CaptureDone {
        req_id: u64,
        tab_id: String,
        after: String,
        mode: String,
        source_url: String,
        orig_y: Option<f64>,
        crop_rect: Option<(f64, f64, f64, f64, f64, f64)>,
        res: Result<String, String>,
    },
    PdfDone {
        source_url: String,
        res: Result<String, String>,
    },
    StartAnnotatedCapture {
        req_id: u64,
        tab_id: String,
        full_page: bool,
        after: String,
        count: usize,
    },
    PollWaits,
    WaitCheckResult {
        wait_id: u64,
        res_json: String,
    },
    TickRam,
    AnimTick,
}

#[derive(Clone)]
struct NavEntry {
    url: String,
    title: String,
}

#[derive(Clone)]
struct ClosedTabEntry {
    url: String,
    title: String,
    workspace: String,
    closed_ms: u64,
}

struct PeekSession {
    url: String,
    title: String,
    bar_wv: WebView,
    content_wv: WebView,
}

#[derive(Clone)]
struct BrowserTab {
    id: String,
    url: String,
    title: String,
    loading: bool,
    incognito: bool,
    nav_stack: Vec<NavEntry>,
    nav_idx: usize,
    pending_user_nav: bool,
    nav_traversing: bool,
    reloading: bool,
    on_error_page: bool,
    pinned: bool,
    muted: bool,
    playing_audio: bool,
    hibernated: bool,
    suspended: bool,
    wv_can_back: bool,
    wv_can_forward: bool,
    scroll_y: f64,
    last_active_ms: u64,
    group: String,
    group_color: String,
    workspace: String,
    is_home_pin: bool,
    reader_active: bool,
    pip_active: bool,
    translate_active: bool,
}

impl BrowserTab {
    fn new(id: String, url: String, title: String, loading: bool, incognito: bool) -> Self {
        let entry = NavEntry {
            url: url.clone(),
            title: title.clone(),
        };
        Self {
            id,
            url,
            title,
            loading,
            incognito,
            nav_stack: vec![entry],
            nav_idx: 0,
            pending_user_nav: true,
            nav_traversing: false,
            reloading: false,
            on_error_page: false,
            pinned: false,
            muted: false,
            playing_audio: false,
            hibernated: false,
            suspended: false,
            wv_can_back: false,
            wv_can_forward: false,
            scroll_y: 0.0,
            last_active_ms: storage::now_epoch_ms(),
            group: String::new(),
            group_color: String::new(),
            workspace: "personal".to_string(),
            is_home_pin: false,
            reader_active: false,
            pip_active: false,
            translate_active: false,
        }
    }
}

fn trim_working_set_async() {
    thread::spawn(|| {
        thread::sleep(Duration::from_millis(260));
        memory::trim_working_set();
    });
}

fn is_internal_dest_url(url: &str, port: u16) -> bool {
    let base = format!("http://127.0.0.1:{port}/");
    if let Some(rest) = url.strip_prefix(&base) {
        let r = rest.split('?').next().unwrap_or(rest).trim_matches('/');
        return matches!(
            r,
            "newtab" | "settings" | "sync" | "history" | "downloads" | "bookmarks" | "performance" | "extensions"
        );
    }
    false
}

fn is_hub_route_url(url: &str, port: u16) -> bool {
    let base = format!("http://127.0.0.1:{port}/");
    if let Some(rest) = url.strip_prefix(&base) {
        let r = rest.split('?').next().unwrap_or(rest).trim_matches('/');
        return matches!(
            r,
            "settings" | "sync" | "history" | "downloads" | "bookmarks" | "performance" | "extensions"
        );
    }
    false
}

fn sanitize_video_stem(raw: &str, fallback: &str) -> String {
    let mut out = String::with_capacity(64);
    for ch in raw.chars() {
        if out.chars().count() >= 58 {
            break;
        }
        if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\r' | '\n' | '\t') {
            out.push(' ');
        } else if !ch.is_control() {
            out.push(ch);
        }
    }
    let clean = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = clean.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed
    }
}

fn is_streaming_platform_url(url: &str) -> bool {
    let low = url.to_ascii_lowercase();
    const PLATFORMS: &[&str] = &[
        "youtube.com/",
        "youtu.be/",
        "tiktok.com/",
        "facebook.com/",
        "fb.watch/",
        "instagram.com/",
        "x.com/",
        "twitter.com/",
        "vimeo.com/",
        "dailymotion.com/",
        "twitch.tv/",
        "bilibili.com/",
        "reddit.com/",
        "soundcloud.com/",
        "zingmp3.vn/",
    ];
    PLATFORMS.iter().any(|p| low.contains(p))
}

struct TempFileGuard(Option<PathBuf>);
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

struct CustomCancelGuard(String);
impl Drop for CustomCancelGuard {
    fn drop(&mut self) {
        adblock::unregister_custom_download_cancel(&self.0);
    }
}

fn find_exe_on_path(name: &str) -> Option<PathBuf> {
    let out = Command::new("where.exe")
        .arg(name)
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let p = PathBuf::from(line.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn find_ffmpeg_exe() -> Option<PathBuf> {
    if let Some(p) = find_exe_on_path("ffmpeg") {
        return Some(p);
    }
    for base in [storage::default_app_data_dir(), storage::host_default_app_data_dir()] {
        let p = base.join("tools").join("ffmpeg.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let link = local.join("Microsoft").join("WinGet").join("Links").join("ffmpeg.exe");
        if link.is_file() {
            return Some(link);
        }
        let pkgs = local.join("Microsoft").join("WinGet").join("Packages");
        if let Ok(entries) = std::fs::read_dir(&pkgs) {
            for ent in entries.flatten() {
                let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if !name.contains("ffmpeg") {
                    continue;
                }
                let root = ent.path();
                let direct_bin = root.join("bin").join("ffmpeg.exe");
                if direct_bin.is_file() {
                    return Some(direct_bin);
                }
                if let Ok(sub_entries) = std::fs::read_dir(&root) {
                    for sub in sub_entries.flatten() {
                        let cand = sub.path().join("bin").join("ffmpeg.exe");
                        if cand.is_file() {
                            return Some(cand);
                        }
                    }
                }
            }
        }
    }
    None
}

fn find_node_exe() -> Option<PathBuf> {
    if let Some(p) = find_exe_on_path("node") {
        return Some(p);
    }
    for cand in [
        PathBuf::from(r"C:\Program Files\nodejs\node.exe"),
        PathBuf::from(r"C:\Program Files (x86)\nodejs\node.exe"),
    ] {
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let cand = local.join("Programs").join("nodejs").join("node.exe");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn pick_unique_video_stem(dl_dir: &std::path::Path, base_stem: &str, ts: u64) -> String {
    let has_collision = |cand: &str| -> bool {
        let prefix = format!("{}.", cand.to_ascii_lowercase());
        if let Ok(rd) = std::fs::read_dir(dl_dir) {
            for ent in rd.flatten() {
                let fname = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if fname.starts_with(&prefix) {
                    return true;
                }
            }
        }
        false
    };
    if !has_collision(base_stem) {
        return base_stem.to_string();
    }
    let cand1 = format!("{base_stem}_{}", ts % 10000);
    if !has_collision(&cand1) {
        return cand1;
    }
    for idx in 1..100u32 {
        let cand = format!("{base_stem}_{}_{idx}", ts % 100000);
        if !has_collision(&cand) {
            return cand;
        }
    }
    format!("{base_stem}_{ts}")
}

fn find_downloaded_file_for_stem(dl_dir: &std::path::Path, stem: &str) -> Option<PathBuf> {
    let prefix = format!("{}.", stem.to_ascii_lowercase());
    let mut best: Option<(u64, PathBuf)> = None;
    let rd = std::fs::read_dir(dl_dir).ok()?;
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let fname = ent.file_name().to_string_lossy().to_ascii_lowercase();
        if !fname.starts_with(&prefix) {
            continue;
        }
        if fname.ends_with(".part") || fname.ends_with(".ytdl") || fname.ends_with(".temp") {
            continue;
        }
        let len = ent.metadata().map(|m| m.len()).unwrap_or(0);
        if len == 0 {
            continue;
        }
        if best.as_ref().is_none_or(|(b_len, _)| len > *b_len) {
            best = Some((len, p));
        }
    }
    best.map(|(_, p)| p)
}

fn cleanup_stem_files(dl_dir: &std::path::Path, stem: &str, only_partials: bool) {
    let prefix = format!("{}.", stem.to_ascii_lowercase());
    if let Ok(rd) = std::fs::read_dir(dl_dir) {
        for ent in rd.flatten() {
            let fname = ent.file_name().to_string_lossy().to_ascii_lowercase();
            if !fname.starts_with(&prefix) {
                continue;
            }
            let is_partial =
                fname.ends_with(".part") || fname.ends_with(".ytdl") || fname.ends_with(".temp");
            if !only_partials || is_partial {
                let _ = std::fs::remove_file(ent.path());
            }
        }
    }
}

fn find_or_bootstrap_ytdlp(proxy: &EventLoopProxy<AppEvent>, en: bool) -> Result<PathBuf, String> {
    if let Some(p) = find_exe_on_path("yt-dlp") {
        return Ok(p);
    }
    for base in [storage::default_app_data_dir(), storage::host_default_app_data_dir()] {
        let cand = base.join("tools").join("yt-dlp.exe");
        if cand.is_file()
            && std::fs::metadata(&cand)
                .map(|m| m.len() > 2_000_000)
                .unwrap_or(false)
        {
            return Ok(cand);
        }
    }
    let tools_dir = storage::default_app_data_dir().join("tools");
    let _ = std::fs::create_dir_all(&tools_dir);
    let ytdlp_path = tools_dir.join("yt-dlp.exe");
    let _ = proxy.send_event(AppEvent::VideoToast {
        text: if en {
            "Downloading video helper (yt-dlp, first-time only)..."
        } else {
            "Đang tải công cụ hỗ trợ video (yt-dlp, chỉ 1 lần đầu)..."
        }
        .to_string(),
    });
    let tmp_path = tools_dir.join("yt-dlp.exe.part");
    let dl_url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
    let saved = storage::download_url_to_temp_with_pct(dl_url, &tmp_path, |_, _| {})?;
    let _ = std::fs::remove_file(&ytdlp_path);
    std::fs::rename(&saved, &ytdlp_path)
        .map_err(|e| format!("Không thể lưu yt-dlp.exe: {e}"))?;
    Ok(ytdlp_path)
}

#[allow(clippy::too_many_arguments)]
fn spawn_universal_video_download(
    store: Arc<BrowserStore>,
    proxy: EventLoopProxy<AppEvent>,
    video_src: String,
    page_url: String,
    top_url: String,
    title: String,
    format: String,
    user_agent: String,
    sniffed_urls: Vec<String>,
    cookies: Vec<adblock::ExportedCookie>,
    en: bool,
) {
    thread::spawn(move || {
        let fmt = if format.eq_ignore_ascii_case("mp3") { "mp3" } else { "mp4" };
        let ts = storage::now_epoch_ms();
        let dl_id = format!("vdl_{ts}");
        let cancel_flag = Arc::new(AtomicBool::new(false));
        adblock::register_custom_download_cancel(&dl_id, Arc::clone(&cancel_flag));
        let _cancel_guard = CustomCancelGuard(dl_id.clone());

        let dl_dir = store.default_user_downloads_dir();
        let base_stem = sanitize_video_stem(&title, &format!("video_{ts}"));
        let unique_stem = pick_unique_video_stem(&dl_dir, &base_stem, ts);
        let ext = if fmt == "mp3" {
            "mp3"
        } else if video_src.to_ascii_lowercase().contains(".webm") {
            "webm"
        } else {
            "mp4"
        };
        let out_path = dl_dir.join(format!("{unique_stem}.{ext}"));
        let file_name = out_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("video.mp4")
            .to_string();
        let effective_page = if !page_url.trim().is_empty() {
            page_url.clone()
        } else {
            top_url.clone()
        };
        let referer_url = if !top_url.trim().is_empty() && top_url.starts_with("http") {
            top_url.clone()
        } else if effective_page.starts_with("http") {
            effective_page.clone()
        } else {
            String::new()
        };
        let ua_opt = if user_agent.trim().is_empty() {
            None
        } else {
            Some(user_agent.trim())
        };

        let make_entry = |fname: &str, path_str: &str, url_str: &str, recv: i64, total: i64, state: &str| DownloadEntry {
            id: dl_id.clone(),
            file_name: fname.to_string(),
            url: url_str.to_string(),
            path: path_str.to_string(),
            total_bytes: total,
            received_bytes: recv,
            state: state.to_string(),
            started_ms: ts,
        };

        store.upsert_download_progress(
            make_entry(
                &file_name,
                &out_path.to_string_lossy(),
                &effective_page,
                0,
                0,
                "in_progress",
            ),
            true,
        );
        let _ = proxy.send_event(AppEvent::DownloadUpdated);

        let is_platform = is_streaming_platform_url(&effective_page) || is_streaming_platform_url(&top_url);
        let pick_direct_http_media = || -> Option<String> {
            if (video_src.starts_with("http://") || video_src.starts_with("https://"))
                && !video_src.contains("blob:")
            {
                return Some(video_src.clone());
            }
            sniffed_urls
                .iter()
                .rev()
                .find(|u| u.starts_with("http://") || u.starts_with("https://"))
                .cloned()
        };

        let mut tried_direct_url: Option<String> = None;
        let ffmpeg_opt = find_ffmpeg_exe();

        if !is_platform && fmt != "mp3" {
            if let Some(media_url) = pick_direct_http_media() {
                if media_url.to_ascii_lowercase().contains(".m3u8") {
                    if let Some(ref ff_bin) = ffmpeg_opt {
                        let mut cmd = Command::new(ff_bin);
                        cmd.creation_flags(0x08000000);
                        cmd.arg("-y");
                        let mut hdrs = String::new();
                        if !referer_url.is_empty() {
                            hdrs.push_str(&format!("Referer: {referer_url}\r\n"));
                        }
                        if let Some(ck) = adblock::cookie_header_for_url(&cookies, &media_url) {
                            hdrs.push_str(&format!("Cookie: {ck}\r\n"));
                        }
                        if let Some(ua) = ua_opt {
                            hdrs.push_str(&format!("User-Agent: {ua}\r\n"));
                        }
                        if !hdrs.is_empty() {
                            cmd.args(["-headers", &hdrs]);
                        }
                        cmd.args(["-i", &media_url, "-c", "copy", "-bsf:a", "aac_adtstoasc"]);
                        cmd.arg(&out_path);
                        let ok = cmd
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()
                            .ok()
                            .map(|mut ch| loop {
                                if cancel_flag.load(Ordering::Relaxed) {
                                    let _ = ch.kill();
                                    let _ = ch.wait();
                                    return false;
                                }
                                match ch.try_wait() {
                                    Ok(Some(st)) => return st.success(),
                                    Ok(None) => thread::sleep(Duration::from_millis(120)),
                                    Err(_) => return false,
                                }
                            })
                            .unwrap_or(false);
                        if ok && out_path.is_file() {
                            let sz = std::fs::metadata(&out_path).map(|m| m.len() as i64).unwrap_or(0);
                            store.upsert_download(make_entry(
                                &file_name,
                                &out_path.to_string_lossy(),
                                &media_url,
                                sz,
                                sz,
                                "completed",
                            ));
                            let _ = proxy.send_event(AppEvent::DownloadUpdated);
                            let _ = proxy.send_event(AppEvent::VideoToast {
                                text: if en {
                                    format!("Downloaded: {file_name}")
                                } else {
                                    format!("Đã tải xong: {file_name}")
                                },
                            });
                            return;
                        }
                        let _ = std::fs::remove_file(&out_path);
                        if cancel_flag.load(Ordering::Relaxed) {
                            store.upsert_download(make_entry(
                                &file_name,
                                &out_path.to_string_lossy(),
                                &media_url,
                                0,
                                0,
                                "interrupted",
                            ));
                            let _ = proxy.send_event(AppEvent::DownloadUpdated);
                            return;
                        }
                    }
                } else {
                    tried_direct_url = Some(media_url.clone());
                    let px_p = proxy.clone();
                    let referer = if referer_url.is_empty() {
                        None
                    } else {
                        Some(referer_url.as_str())
                    };
                    let cookie_hdr = adblock::cookie_header_for_url(&cookies, &media_url);
                    match storage::download_url_to_path_with_headers(
                        &store,
                        &dl_id,
                        &file_name,
                        &media_url,
                        referer,
                        cookie_hdr.as_deref(),
                        ua_opt,
                        &out_path,
                        Some(&cancel_flag),
                        true,
                        move || {
                            let _ = px_p.send_event(AppEvent::DownloadUpdated);
                        },
                    ) {
                        Ok(entry) if entry.received_bytes > 0 => {
                            let _ = proxy.send_event(AppEvent::DownloadUpdated);
                            let _ = proxy.send_event(AppEvent::VideoToast {
                                text: if en {
                                    format!("Downloaded: {file_name}")
                                } else {
                                    format!("Đã tải xong: {file_name}")
                                },
                            });
                            return;
                        }
                        _ => {
                            let _ = std::fs::remove_file(&out_path);
                            if cancel_flag.load(Ordering::Relaxed) {
                                return;
                            }
                        }
                    }
                }
            }
        }

        // Tier 3: yt-dlp.exe for YouTube, TikTok, Facebook, X, Vimeo, MP3, HLS, and blob: MSE streams
        let ytdlp_target = if !effective_page.is_empty() && effective_page.starts_with("http") {
            effective_page.clone()
        } else if !top_url.is_empty() && top_url.starts_with("http") {
            top_url.clone()
        } else {
            video_src.clone()
        };
        let ytdlp_bin = match find_or_bootstrap_ytdlp(&proxy, en) {
            Ok(p) => p,
            Err(err) => {
                store.upsert_download(make_entry(
                    &file_name,
                    &out_path.to_string_lossy(),
                    &ytdlp_target,
                    0,
                    0,
                    "interrupted",
                ));
                let _ = proxy.send_event(AppEvent::DownloadUpdated);
                let _ = proxy.send_event(AppEvent::VideoToast {
                    text: if en {
                        format!("Video download failed: {err}")
                    } else {
                        format!("Không tải được video: {err}")
                    },
                });
                return;
            }
        };

        let cookie_tmp = std::env::temp_dir().join(format!(
            "nb_vdl_cookies_{ts}_{}.txt",
            std::process::id()
        ));
        let cookie_guard = if adblock::write_netscape_cookies_file(&cookies, &cookie_tmp) {
            TempFileGuard(Some(cookie_tmp.clone()))
        } else {
            TempFileGuard(None)
        };

        let tmpl = dl_dir.join(format!("{unique_stem}.%(ext)s"));
        let mut cmd = Command::new(&ytdlp_bin);
        cmd.creation_flags(0x08000000);
        cmd.env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8");
        cmd.args([
            "--newline",
            "--no-playlist",
            "--playlist-items",
            "1",
            "--encoding",
            "utf-8",
            "--no-warnings",
            "--progress",
            "--force-overwrites",
        ]);
        if let Some(node_bin) = find_node_exe() {
            cmd.args(["--js-runtimes", &format!("node:{}", node_bin.display())]);
        }
        if let Some(ref ff_bin) = ffmpeg_opt {
            cmd.arg("--ffmpeg-location").arg(ff_bin);
        }
        if fmt == "mp3" {
            if ffmpeg_opt.is_some() {
                cmd.args(["-x", "--audio-format", "mp3", "--audio-quality", "0"]);
            } else {
                cmd.args(["-f", "ba[ext=m4a]/ba/b"]);
            }
        } else if ffmpeg_opt.is_some() {
            cmd.args([
                "-f",
                "bv*[height<=1080][ext=mp4]+ba[ext=m4a]/b[height<=1080][ext=mp4]/bv*[height<=1080]+ba/b",
                "--merge-output-format",
                "mp4",
            ]);
        } else {
            cmd.args(["-f", "b[height<=1080][ext=mp4]/b[ext=mp4]/b"]);
        }
        if let Some(ref ck_path) = cookie_guard.0 {
            cmd.arg("--cookies").arg(ck_path);
        }
        if let Some(ua) = ua_opt {
            cmd.args(["--user-agent", ua]);
        }
        let target_low = ytdlp_target.to_ascii_lowercase();
        let is_yt = target_low.contains("youtube.com/") || target_low.contains("youtu.be/");
        if !referer_url.is_empty() && !is_yt {
            cmd.args(["--referer", &referer_url]);
        }
        cmd.arg("-o").arg(&tmpl).arg(&ytdlp_target);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                store.upsert_download(make_entry(
                    &file_name,
                    &out_path.to_string_lossy(),
                    &ytdlp_target,
                    0,
                    0,
                    "interrupted",
                ));
                let _ = proxy.send_event(AppEvent::DownloadUpdated);
                let _ = proxy.send_event(AppEvent::VideoToast {
                    text: format!("yt-dlp error: {err}"),
                });
                return;
            }
        };

        // Drain stderr concurrently to avoid pipe-buffer deadlock and preserve error reason.
        let stderr_lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let stderr_handle = child.stderr.take().map(|stderr| {
            let err_buf = Arc::clone(&stderr_lines);
            thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut raw = Vec::with_capacity(512);
                while reader.read_until(b'\n', &mut raw).unwrap_or(0) > 0 {
                    let line = String::from_utf8_lossy(&raw).trim().to_string();
                    raw.clear();
                    if !line.is_empty() {
                        if let Ok(mut guard) = err_buf.lock() {
                            guard.push(line);
                            if guard.len() > 8 {
                                guard.remove(0);
                            }
                        }
                    }
                }
            })
        });

        // Drain stdout concurrently via raw byte lines (lossy UTF-8) so Vietnamese titles never abort the pipe.
        let observed_path = Arc::new(Mutex::new(out_path.clone()));
        let stdout_handle = child.stdout.take().map(|stdout| {
            let store_out = Arc::clone(&store);
            let px_out = proxy.clone();
            let dl_id_out = dl_id.clone();
            let fname_def = file_name.clone();
            let target_out = ytdlp_target.clone();
            let obs_out = Arc::clone(&observed_path);
            let cancel_out = Arc::clone(&cancel_flag);
            thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut raw = Vec::with_capacity(512);
                let mut last_push_ms = 0u64;
                while reader.read_until(b'\n', &mut raw).unwrap_or(0) > 0 {
                    let line = String::from_utf8_lossy(&raw);
                    let t = line.trim();
                    if let Some(rest) = t.strip_prefix("[Merger] Merging formats into \"") {
                        if let Some(p) = rest.strip_suffix('"') {
                            *obs_out.lock().unwrap() = PathBuf::from(p);
                        }
                    } else if let Some(rest) = t.strip_prefix("[ExtractAudio] Destination: ") {
                        *obs_out.lock().unwrap() = PathBuf::from(rest.trim());
                    } else if let Some(rest) = t.strip_prefix("[download] Destination: ") {
                        *obs_out.lock().unwrap() = PathBuf::from(rest.trim());
                    } else if let Some(idx) = t.find('%') {
                        if t.starts_with("[download]") && !cancel_out.load(Ordering::Relaxed) {
                            let prefix = t[..idx].trim_end();
                            let num_s = prefix.split_whitespace().last().unwrap_or("");
                            if let Ok(pct) = num_s.parse::<f64>() {
                                let now = storage::now_epoch_ms();
                                if now.saturating_sub(last_push_ms) >= 220 {
                                    last_push_ms = now;
                                    let cur_p = obs_out.lock().unwrap().clone();
                                    let fname_now = cur_p
                                        .file_name()
                                        .and_then(|s| s.to_str())
                                        .unwrap_or(&fname_def)
                                        .to_string();
                                    let recv = (pct.clamp(0.0, 99.9) * 1000.0).round() as i64;
                                    store_out.upsert_download_progress(
                                        DownloadEntry {
                                            id: dl_id_out.clone(),
                                            file_name: fname_now,
                                            url: target_out.clone(),
                                            path: cur_p.to_string_lossy().to_string(),
                                            total_bytes: 100_000,
                                            received_bytes: recv,
                                            state: "in_progress".to_string(),
                                            started_ms: ts,
                                        },
                                        false,
                                    );
                                    let _ = px_out.send_event(AppEvent::DownloadUpdated);
                                }
                            }
                        }
                    }
                    raw.clear();
                }
            })
        });

        // Poll child completion with responsive cancellation (kills yt-dlp within ~120ms on Cancel).
        let mut was_cancelled = false;
        let ok = loop {
            if cancel_flag.load(Ordering::Relaxed) {
                was_cancelled = true;
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
            match child.try_wait() {
                Ok(Some(st)) => break st.success(),
                Ok(None) => thread::sleep(Duration::from_millis(120)),
                Err(_) => break false,
            }
        };

        if let Some(h) = stdout_handle {
            let _ = h.join();
        }
        if let Some(h) = stderr_handle {
            let _ = h.join();
        }

        if was_cancelled {
            cleanup_stem_files(&dl_dir, &unique_stem, false);
            store.upsert_download(make_entry(
                &file_name,
                &out_path.to_string_lossy(),
                &ytdlp_target,
                0,
                0,
                "interrupted",
            ));
            let _ = proxy.send_event(AppEvent::DownloadUpdated);
            return;
        }

        let mut final_path = observed_path.lock().unwrap().clone();
        if !final_path.is_file() {
            if let Some(found) = find_downloaded_file_for_stem(&dl_dir, &unique_stem) {
                final_path = found;
            }
        }
        cleanup_stem_files(&dl_dir, &unique_stem, true);

        if ok && final_path.is_file() {
            let sz = std::fs::metadata(&final_path).map(|m| m.len() as i64).unwrap_or(0);
            let fname_done = final_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&file_name);
            store.upsert_download(make_entry(
                fname_done,
                &final_path.to_string_lossy(),
                &ytdlp_target,
                sz,
                sz,
                "completed",
            ));
            let _ = proxy.send_event(AppEvent::DownloadUpdated);
            let _ = proxy.send_event(AppEvent::VideoToast {
                text: if en {
                    format!("Downloaded: {fname_done}")
                } else {
                    format!("Đã tải xong: {fname_done}")
                },
            });
            return;
        }

        // Reverse fallback: if yt-dlp failed on a platform feed/embed page but we captured a direct HTTP(S) media stream, try authenticated direct download!
        if !cancel_flag.load(Ordering::Relaxed) {
            if let Some(fb_url) = pick_direct_http_media().filter(|u| {
                !u.to_ascii_lowercase().contains(".m3u8")
                    && tried_direct_url.as_deref() != Some(u.as_str())
            }) {
                let px_p = proxy.clone();
                let referer = if referer_url.is_empty() {
                    None
                } else {
                    Some(referer_url.as_str())
                };
                let cookie_hdr = adblock::cookie_header_for_url(&cookies, &fb_url);
                if let Ok(entry) = storage::download_url_to_path_with_headers(
                    &store,
                    &dl_id,
                    &file_name,
                    &fb_url,
                    referer,
                    cookie_hdr.as_deref(),
                    ua_opt,
                    &out_path,
                    Some(&cancel_flag),
                    true,
                    move || {
                        let _ = px_p.send_event(AppEvent::DownloadUpdated);
                    },
                ) {
                    if entry.received_bytes > 0 {
                        let _ = proxy.send_event(AppEvent::DownloadUpdated);
                        let _ = proxy.send_event(AppEvent::VideoToast {
                            text: if en {
                                format!("Downloaded: {file_name}")
                            } else {
                                format!("Đã tải xong: {file_name}")
                            },
                        });
                        return;
                    }
                }
                let _ = std::fs::remove_file(&out_path);
            }
        }

        let err_hint = stderr_lines
            .lock()
            .ok()
            .and_then(|v| {
                v.iter()
                    .rev()
                    .find(|l| l.starts_with("ERROR:"))
                    .or_else(|| v.last())
                    .cloned()
            })
            .unwrap_or_default();
        let short_hint: String = err_hint
            .trim_start_matches("ERROR:")
            .trim()
            .chars()
            .take(86)
            .collect();

        store.upsert_download(make_entry(
            &file_name,
            &final_path.to_string_lossy(),
            &ytdlp_target,
            0,
            0,
            "interrupted",
        ));
        let _ = proxy.send_event(AppEvent::DownloadUpdated);
        let _ = proxy.send_event(AppEvent::VideoToast {
            text: if short_hint.is_empty() {
                if en {
                    "Could not extract downloadable video from this page".to_string()
                } else {
                    "Không thể trích xuất luồng video từ trang này".to_string()
                }
            } else if en {
                format!("Video download failed: {short_hint}")
            } else {
                format!("Không tải được video: {short_hint}")
            },
        });
    });
}

fn normalize_omnibox_input(raw: &str, daemon_port: u16, settings: &BrowserSettings) -> String {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("file://")
        || lower.starts_with("chrome-extension://")
        || lower.starts_with("extension://")
    {
        return trimmed.to_string();
    }
    let is_win_path = (trimmed.len() >= 3
        && trimmed.as_bytes().get(1) == Some(&b':')
        && matches!(trimmed.as_bytes().get(2), Some(b'\\') | Some(b'/')))
        || trimmed.starts_with("\\\\");
    if is_win_path || std::path::Path::new(trimmed).exists() {
        let abs = std::fs::canonicalize(trimmed)
            .ok()
            .unwrap_or_else(|| PathBuf::from(trimmed));
        let mut s = abs.to_string_lossy().replace('\\', "/");
        if let Some(rest) = s.strip_prefix("//?/") {
            s = rest.to_string();
        }
        let encoded = s.replace(' ', "%20");
        return if encoded.starts_with("//") {
            format!("file:{encoded}")
        } else {
            format!("file:///{encoded}")
        };
    }
    if lower == "chrome://extensions" || lower == "edge://extensions" {
        return format!("http://127.0.0.1:{daemon_port}/extensions");
    }
    if let Some(rest) = lower.strip_prefix("nano://") {
        let route = rest.trim_matches('/');
        let path = match route {
            "" | "newtab" => "newtab",
            "incognito" => "incognito",
            "history" => "history",
            "downloads" => "downloads",
            "bookmarks" => "bookmarks",
            "extensions" => "extensions",
            "capture" => "capture",
            "error" => "error",
            "sync" => "sync",
            "performance" => "performance",
            "settings" | "dns" => "settings",
            _ => "settings",
        };
        return format!("http://127.0.0.1:{daemon_port}/{path}");
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let after_scheme = trimmed.split("://").nth(1).unwrap_or("");
        let host_part = after_scheme.split('/').next().unwrap_or("");
        if host_part.chars().any(char::is_whitespace) {
            return settings.search_url_for(trimmed);
        }
        return trimmed.to_string();
    }
    if lower.starts_with("localhost")
        || lower.starts_with("127.0.0.1")
        || lower.starts_with("[::1]")
    {
        return format!("http://{trimmed}");
    }
    if !trimmed.contains(' ') && trimmed.contains('.') {
        format!("https://{trimmed}")
    } else {
        settings.search_url_for(trimmed)
    }
}

fn url_encode_comp(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

fn url_decode_comp(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h1 = (bytes[i + 1] as char).to_digit(16);
            let h2 = (bytes[i + 2] as char).to_digit(16);
            if let (Some(a), Some(b)) = (h1, h2) {
                out.push(((a * 16) + b) as u8);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn extract_error_target_url(raw_url: &str, daemon_port: u16) -> Option<String> {
    let err_prefix = format!("http://127.0.0.1:{daemon_port}/error?");
    let query = raw_url.strip_prefix(&err_prefix)?;
    for pair in query.split('&') {
        if let Some(val) = pair.strip_prefix("url=") {
            let decoded = url_decode_comp(val);
            if !decoded.trim().is_empty() {
                return Some(decoded);
            }
        }
    }
    None
}

fn logical_nav_url(raw_url: &str, daemon_port: u16) -> String {
    extract_error_target_url(raw_url, daemon_port).unwrap_or_else(|| raw_url.to_string())
}

fn short_domain_badge(raw_url: &str, daemon_port: u16) -> String {
    let disp = display_url_for(raw_url, daemon_port);
    if disp.starts_with("nano://") {
        return disp;
    }
    if let Some(rest) = disp.split("://").nth(1) {
        let host = rest.split('/').next().unwrap_or("").trim();
        if !host.is_empty() {
            return host.to_string();
        }
    }
    disp.chars().take(28).collect()
}

fn favicon_host_for(raw_url: &str) -> String {
    let lower = raw_url.trim().to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return String::new();
    }
    if let Some(rest) = raw_url.split("://").nth(1) {
        let host_port = rest.split('/').next().unwrap_or("").trim();
        let host = host_port.split(':').next().unwrap_or("").trim();
        if !host.is_empty() && host != "127.0.0.1" && host != "localhost" {
            return host.to_string();
        }
    }
    String::new()
}

fn display_url_for(raw_url: &str, daemon_port: u16) -> String {
    if let Some(orig) = extract_error_target_url(raw_url, daemon_port) {
        return orig;
    }
    let prefix = format!("http://127.0.0.1:{daemon_port}/");
    if let Some(rest) = raw_url.strip_prefix(&prefix) {
        let route = rest.split('?').next().unwrap_or(rest).trim_matches('/');
        if matches!(
            route,
            "settings"
                | "sync"
                | "history"
                | "downloads"
                | "bookmarks"
                | "extensions"
                | "capture"
                | "newtab"
                | "incognito"
                | "performance"
        ) {
            return format!("nano://{route}");
        }
    }
    raw_url.to_string()
}

fn tao_theme_opt(mode: &str) -> Option<TaoTheme> {
    match mode {
        "dark" => Some(TaoTheme::Dark),
        "light" => Some(TaoTheme::Light),
        _ => None,
    }
}

fn wry_theme_opt(mode: &str) -> WryTheme {
    match mode {
        "dark" => WryTheme::Dark,
        "light" => WryTheme::Light,
        _ => WryTheme::Auto,
    }
}

fn profile_dir() -> PathBuf {
    storage::default_app_data_dir().join("webview_profile")
}

fn calc_rects(
    win_w: f64,
    win_h: f64,
    chrome_h_target: f64,
    rail_w_target: f64,
    sidebar_open: bool,
    inset: f64,
    frame_pad: f64,
) -> (Rect, Rect, Rect, Rect) {
    let w = (win_w - inset * 2.0).max(320.0);
    let h = (win_h - inset * 2.0).max(200.0);
    let chrome_h = chrome_h_target.min(h);
    let body_h = (h - chrome_h).max(40.0);
    let rail_w = if rail_w_target > 0.0 && w > 520.0 {
        rail_w_target.min((w * 0.36).max(62.0))
    } else {
        0.0
    };
    let sb_w = if sidebar_open && (w - rail_w) > 580.0 {
        SIDEBAR_WIDTH
    } else {
        0.0
    };
    let avail_w = (w - rail_w - sb_w).max(200.0);
    let pad = if rail_w > 0.0 { frame_pad } else { 0.0 };
    let content_w = (avail_w - pad).max(180.0);
    let content_h = (body_h - pad).max(40.0);

    let chrome_rect = Rect {
        position: LogicalPosition::new(inset, inset).into(),
        size: LogicalSize::new(w, chrome_h).into(),
    };
    let rail_rect = Rect {
        position: LogicalPosition::new(inset, inset + chrome_h).into(),
        size: LogicalSize::new(rail_w.max(1.0), body_h).into(),
    };
    let content_rect = Rect {
        position: LogicalPosition::new(inset + rail_w, inset + chrome_h).into(),
        size: LogicalSize::new(content_w, content_h).into(),
    };
    let sidebar_rect = Rect {
        position: LogicalPosition::new(inset + rail_w + avail_w, inset + chrome_h).into(),
        size: LogicalSize::new(SIDEBAR_WIDTH, content_h).into(),
    };
    (chrome_rect, rail_rect, content_rect, sidebar_rect)
}

/// Evaluates simple arithmetic expressions (e.g. `245*18`, `(1920/1080)`, `15% * 450000`) safely.
fn eval_quick_math(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() < 3 || s.len() > 64 {
        return None;
    }
    let has_op = s.chars().any(|c| matches!(c, '+' | '-' | '*' | '/' | '^' | '%'));
    if !has_op
        || !s.chars().all(|c| {
            c.is_ascii_digit()
                || matches!(c, '.' | '+' | '-' | '*' | '/' | '^' | '%' | '(' | ')' | ' ' | 'x' | 'X')
        })
    {
        return None;
    }
    let cleaned = s.replace(['x', 'X'], "*").replace(' ', "");
    let bytes = cleaned.as_bytes();
    fn parse_expr(b: &[u8], i: &mut usize) -> Option<f64> {
        let mut lhs = parse_term(b, i)?;
        while *i < b.len() {
            match b[*i] {
                b'+' => {
                    *i += 1;
                    lhs += parse_term(b, i)?;
                }
                b'-' => {
                    *i += 1;
                    lhs -= parse_term(b, i)?;
                }
                _ => break,
            }
        }
        Some(lhs)
    }
    fn parse_term(b: &[u8], i: &mut usize) -> Option<f64> {
        let mut lhs = parse_pow(b, i)?;
        while *i < b.len() {
            match b[*i] {
                b'*' => {
                    *i += 1;
                    lhs *= parse_pow(b, i)?;
                }
                b'/' => {
                    *i += 1;
                    let r = parse_pow(b, i)?;
                    if r.abs() < f64::EPSILON {
                        return None;
                    }
                    lhs /= r;
                }
                _ => break,
            }
        }
        Some(lhs)
    }
    fn parse_pow(b: &[u8], i: &mut usize) -> Option<f64> {
        let base = parse_atom(b, i)?;
        if *i < b.len() && b[*i] == b'^' {
            *i += 1;
            let exp = parse_pow(b, i)?;
            return Some(base.powf(exp));
        }
        Some(base)
    }
    fn parse_atom(b: &[u8], i: &mut usize) -> Option<f64> {
        if *i >= b.len() {
            return None;
        }
        if b[*i] == b'-' {
            *i += 1;
            return Some(-parse_atom(b, i)?);
        }
        if b[*i] == b'+' {
            *i += 1;
            return parse_atom(b, i);
        }
        if b[*i] == b'(' {
            *i += 1;
            let v = parse_expr(b, i)?;
            if *i >= b.len() || b[*i] != b')' {
                return None;
            }
            *i += 1;
            if *i < b.len() && b[*i] == b'%' {
                *i += 1;
                return Some(v / 100.0);
            }
            return Some(v);
        }
        let start = *i;
        let mut dot = false;
        while *i < b.len() && (b[*i].is_ascii_digit() || (b[*i] == b'.' && !dot)) {
            if b[*i] == b'.' {
                dot = true;
            }
            *i += 1;
        }
        if *i == start {
            return None;
        }
        let mut num = std::str::from_utf8(&b[start..*i]).ok()?.parse::<f64>().ok()?;
        if *i < b.len() && b[*i] == b'%' {
            *i += 1;
            num /= 100.0;
        }
        Some(num)
    }
    let mut pos = 0usize;
    let val = parse_expr(bytes, &mut pos)?;
    if pos != bytes.len() || !val.is_finite() {
        return None;
    }
    if (val - val.round()).abs() < 1e-9 && val.abs() < 1e15 {
        Some(format!("{}", val.round() as i64))
    } else {
        let s = format!("{val:.6}");
        Some(s.trim_end_matches('0').trim_end_matches('.').to_string())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EdgeHit {
    None,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

fn detect_resize_edge(w: f64, h: f64, x: f64, y: f64, inset: f64) -> EdgeHit {
    if inset <= 0.0 {
        return EdgeHit::None;
    }
    let l = x < inset;
    let r = x >= w - inset;
    let t = y < inset;
    let b = y >= h - inset;
    match (l, r, t, b) {
        (true, _, true, _) => EdgeHit::TopLeft,
        (_, true, true, _) => EdgeHit::TopRight,
        (true, _, _, true) => EdgeHit::BottomLeft,
        (_, true, _, true) => EdgeHit::BottomRight,
        (true, _, _, _) => EdgeHit::Left,
        (_, true, _, _) => EdgeHit::Right,
        (_, _, true, _) => EdgeHit::Top,
        (_, _, _, true) => EdgeHit::Bottom,
        _ => EdgeHit::None,
    }
}

fn build_content_webview(
    tab_id: String,
    window: &Window,
    web_context: Option<&mut WebContext>,
    bounds: Rect,
    url: &str,
    incognito: bool,
    visible: bool,
    browser_args: &str,
    store: Arc<BrowserStore>,
    shield_enabled: Arc<AtomicBool>,
    blocked_count: Arc<AtomicU64>,
    proxy: EventLoopProxy<AppEvent>,
) -> Result<WebView, String> {
    let builder = match web_context {
        Some(ctx) if !incognito => WebViewBuilder::new_with_web_context(ctx),
        _ => WebViewBuilder::new(),
    };

    let proxy_load = proxy.clone();
    let proxy_title = proxy.clone();
    let proxy_newwin = proxy.clone();
    let proxy_content = proxy.clone();
    let tid_load = tab_id.clone();
    let tid_title = tab_id.clone();
    let tid_content = tab_id.clone();

    let boot_theme = store.settings().theme_mode;
    let boot_is_light = boot_theme == "light"
        || (boot_theme != "dark" && window.theme() == TaoTheme::Light);
    let bg_color = if incognito {
        (16, 23, 27, 255)
    } else if boot_is_light {
        (229, 237, 238, 255)
    } else {
        (18, 26, 30, 255)
    };

    let wv = builder
        .with_bounds(bounds)
        .with_visible(visible)
        .with_incognito(incognito)
        .with_browser_extensions_enabled(!incognito && !is_hidden_mode())
        .with_url(url)
        .with_theme(if incognito {
            WryTheme::Dark
        } else {
            wry_theme_opt(&boot_theme)
        })
        .with_background_color(bg_color)
        .with_devtools(true)
        .with_clipboard(true)
        .with_browser_accelerator_keys(false)
        .with_additional_browser_args(browser_args)
        .with_initialization_script_for_main_only(CONTENT_BRIDGE_JS, true)
        .with_initialization_script(SUBFRAME_VIDEO_HOOK_JS)
        .with_ipc_handler(move |req| {
            let _ = proxy_content.send_event(AppEvent::ContentIpc {
                tab_id: tid_content.clone(),
                raw: req.body().to_string(),
            });
        })
        .with_new_window_req_handler(move |target_url, _features| {
            let _ = proxy_newwin.send_event(AppEvent::NewWindowReq {
                incognito,
                url: target_url,
            });
            NewWindowResponse::Deny
        })
        .with_on_page_load_handler(move |evt, loaded_url| {
            let finished = matches!(evt, PageLoadEvent::Finished);
            let _ = proxy_load.send_event(AppEvent::PageLoad {
                tab_id: tid_load.clone(),
                finished,
                url: loaded_url,
            });
        })
        .with_document_title_changed_handler(move |title| {
            let _ = proxy_title.send_event(AppEvent::TitleChanged {
                tab_id: tid_title.clone(),
                title,
            });
        })
        .build_as_child(window)
        .map_err(|e| format!("Failed to create content WebView (tab={tab_id}, incognito={incognito}): {e}"))?;

    let proxy_hist = proxy.clone();
    let tid_hist = tab_id.clone();
    adblock::install_history_changed_handler(&wv, move || {
        let _ = proxy_hist.send_event(AppEvent::HistoryChanged {
            tab_id: tid_hist.clone(),
        });
    });

    let proxy_blk = proxy.clone();
    adblock::install_network_shield(
        tab_id.clone(),
        &wv,
        Arc::clone(&store),
        shield_enabled,
        blocked_count,
        move || {
            let _ = proxy_blk.send_event(AppEvent::AdBlocked);
        },
    );

    let proxy_dl = proxy.clone();
    let store_crx = Arc::clone(&store);
    let proxy_crx = proxy.clone();
    adblock::install_download_manager(
        &wv,
        store,
        incognito,
        move || {
            let _ = proxy_dl.send_event(AppEvent::DownloadUpdated);
        },
        move |crx_path| {
            spawn_stage_and_install_crx(Arc::clone(&store_crx), proxy_crx.clone(), crx_path);
        },
    );

    let proxy_err = proxy.clone();
    let tid_err = tab_id.clone();
    adblock::install_error_page_handler(&wv, move |url, error_status, http_code| {
        let _ = proxy_err.send_event(AppEvent::NavError {
            tab_id: tid_err.clone(),
            url,
            error_status,
            http_code,
        });
    });

    let proxy_aud = proxy.clone();
    let tid_aud = tab_id.clone();
    adblock::install_audio_monitor(&wv, move |playing| {
        let _ = proxy_aud.send_event(AppEvent::AudioChanged {
            tab_id: tid_aud.clone(),
            playing,
        });
    });

    if is_hidden_mode() {
        adblock::install_script_dialog_autohandler(&wv);
    }

    let proxy_foc = proxy.clone();
    let tid_foc = tab_id.clone();
    adblock::install_focus_handler(&wv, move || {
        let _ = proxy_foc.send_event(AppEvent::TabFocused(tid_foc.clone()));
    });

    let proxy_fs = proxy.clone();
    let tid_fs = tab_id;
    adblock::install_fullscreen_handler(&wv, move |fullscreen| {
        let _ = proxy_fs.send_event(AppEvent::WebFullscreenChanged {
            tab_id: tid_fs.clone(),
            fullscreen,
        });
    });

    let proxy_key = proxy;
    adblock::install_accelerator_keys(&wv, move |act| {
        let _ = proxy_key.send_event(AppEvent::Shortcut(act));
    });

    Ok(wv)
}

fn pick_free_cdp_port(preferred: u16) -> Option<u16> {
    if preferred >= 1024 && std::net::TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return Some(preferred);
    }
    for port in 9222..=9260u16 {
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return Some(port);
        }
    }
    None
}

fn spawn_stage_and_install_crx(
    store: Arc<BrowserStore>,
    proxy: EventLoopProxy<AppEvent>,
    crx_path: PathBuf,
) {
    let en = store.settings().language == "en";
    let msg = if en {
        "ext_toast:Extracting & installing extension..."
    } else {
        "ext_toast:Đang giải nén & cài đặt tiện ích..."
    };
    let _ = proxy.send_event(AppEvent::HubSync(msg.to_string()));
    thread::spawn(move || {
        let res = store.stage_extension_source(&crx_path);
        let _ = proxy.send_event(AppEvent::ExtensionStaged { cws_id: None, res });
    });
}

/// `nano-browse.exe gui --hidden` (or NANOBROWSE_HIDDEN=1): the full WebView2 browser with no visible
/// window, driven by agents over the HTTP daemon / MCP. `window show|hide` toggles it at runtime.
/// Last time an agent talked to the live browser (for the hidden-mode idle auto-quit).
static LAST_AGENT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Minutes without agent calls before a hidden browser quits itself (NANOBROWSE_IDLE_QUIT_MIN, 0 = never).
fn idle_quit_ms() -> u64 {
    std::env::var("NANOBROWSE_IDLE_QUIT_MIN")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|m| (m.max(0.0) * 60_000.0) as u64)
        .unwrap_or(10 * 60_000)
}

fn is_hidden_mode() -> bool {
    std::env::var_os("NANOBROWSE_HIDDEN").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

pub fn run_visual_browser(preferred_port: u16, initial_url: Option<String>) -> Result<(), String> {
    adblock::enable_win32_dark_menus();
    let engine = Arc::new(Mutex::new(BrowserEngine::new(EngineConfig::default())));
    let store = BrowserStore::load_default();
    let boot_settings = store.settings();
    let stop = Arc::new(AtomicBool::new(false));
    let smart_tunnel =
        nano_browse::tunnel::spawn_smart_tunnel_with_warmup(Arc::clone(&store), Arc::clone(&stop), true).ok();
    let smart_tunnel_port = smart_tunnel.as_ref().map(|(p, _)| *p);
    let _tunnel_handle = smart_tunnel.map(|(_, h)| h);
    let hidden = is_hidden_mode();
    // Hidden agent mode always exposes CDP so external agents (Playwright/puppeteer) can attach too.
    let force_cdp = hidden
        || std::env::var_os("NANOBROWSE_ENABLE_CDP").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let cdp_port = if boot_settings.cdp_enabled || force_cdp {
        let p = pick_free_cdp_port(boot_settings.cdp_port);
        if let Some(port_num) = p {
            store.set_active_cdp_port(port_num);
        }
        p
    } else {
        None
    };

    // Enforce DNS-over-HTTPS & GPU state inside WebView2 `EBWebView\Local State` BEFORE WebContext initializes.
    let prof_dir = profile_dir();
    storage::apply_webview_local_state(&prof_dir, &boot_settings);

    let state_seq = Arc::new(AtomicU64::new(0));
    let shield_enabled = Arc::new(AtomicBool::new(boot_settings.shield_enabled));
    let blocked_count = Arc::new(AtomicU64::new(0));

    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let proxy_hub = proxy.clone();
    let hub_cb: server::HubCallback = Arc::new(move |kind: &str| {
        let _ = proxy_hub.send_event(AppEvent::HubSync(kind.to_string()));
    });

    let proxy_live = proxy.clone();
    let live_bridge: server::LiveBridgeFn = Arc::new(move |payload: Value, tx| {
        if proxy_live.send_event(AppEvent::LiveReq(payload, tx)).is_err() {
            // Event loop closed
        }
    });

    let daemon = server::spawn_background_daemon_full(
        preferred_port,
        Arc::clone(&engine),
        Arc::clone(&store),
        Some(Arc::clone(&blocked_count)),
        Some(hub_cb),
        Some(live_bridge),
        Arc::clone(&stop),
        Arc::clone(&state_seq),
    );
    let daemon_port = daemon.as_ref().map(|(p, _)| *p).unwrap_or(preferred_port);
    let _daemon_handle = daemon.map(|(_, h)| h);

    // Use Selective Smart PAC so 99% of traffic runs DIRECT over native HTTP/3 QUIC (0-RTT UDP) + Encrypted DoH,
    // while ISP-SNI-throttled domains seamlessly route through the SNI-fragmenting tunnel!
    let pac_url = smart_tunnel_port
        .map(|tp| format!("http://127.0.0.1:{daemon_port}/proxy.pac?t={tp}"));
    let mut browser_args = boot_settings.build_browser_args_with_pac_and_cdp(pac_url.as_deref(), cdp_port);
    if hidden {
        // An invisible window must not be throttled: timers, rAF and renderers keep full speed.
        browser_args.push_str(" --disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows");
        // Nobody looks at the hidden window: software rendering is enough (screenshots still work) and
        // saves the ~400 MB GPU process. NANOBROWSE_HIDDEN_GPU=1 keeps the GPU (WebGL-heavy sites).
        if std::env::var_os("NANOBROWSE_HIDDEN_GPU").is_none() {
            browser_args = browser_args
                .split(' ')
                .filter(|a| !a.is_empty() && *a != "--enable-gpu-rasterization" && *a != "--enable-zero-copy")
                .collect::<Vec<_>>()
                .join(" ");
            browser_args.push_str(" --disable-gpu --disable-gpu-compositing");
        }
    }

    // Pre-warm DNS cache for pinned bookmarks & web panels in a low-priority background thread (0ms UI impact).
    if boot_settings.network_boost {
        let mut warm_hosts: Vec<String> = Vec::new();
        for bm in store.bookmarks().iter().take(8) {
            let h = favicon_host_for(&bm.url);
            if !h.is_empty() && !warm_hosts.contains(&h) {
                warm_hosts.push(h);
            }
        }
        for wp in boot_settings.web_panels.iter().take(6) {
            let h = favicon_host_for(&wp.url);
            if !h.is_empty() && !warm_hosts.contains(&h) {
                warm_hosts.push(h);
            }
        }
        if !warm_hosts.is_empty() {
            let _ = thread::Builder::new()
                .name("nb-dns-prewarm".to_string())
                .stack_size(128 * 1024)
                .spawn(move || {
                    for h in warm_hosts {
                        let _ = std::net::ToSocketAddrs::to_socket_addrs(&(h.as_str(), 443u16));
                    }
                });
        }
    }

    let newtab_url = format!("http://127.0.0.1:{daemon_port}/newtab");
    let incognito_url = format!("http://127.0.0.1:{daemon_port}/incognito");

    let force_restore = initial_url.as_deref() == Some("@restore");
    let boot_nt_title = if boot_settings.language == "en" { "New Tab" } else { "Tab mới" };
    let (init_tabs, init_active_idx, init_next_seq) = if let Some(raw_init) = if force_restore {
        None
    } else {
        initial_url
            .as_deref()
            .map(|u| normalize_omnibox_input(u, daemon_port, &boot_settings))
            .filter(|s| !s.is_empty())
    } {
        (
            vec![BrowserTab::new(
                "t1".to_string(),
                raw_init,
                boot_nt_title.to_string(),
                true,
                false,
            )],
            0usize,
            2usize,
        )
    } else if force_restore || boot_settings.startup_mode == "restore" {
        if let Some(sess) = store.load_session() {
            let mut restored = Vec::new();
            let mut mapped_active: Option<usize> = None;
            for (i, st_tab) in sess.tabs.iter().enumerate() {
                let norm = normalize_omnibox_input(
                    &display_url_for(&st_tab.url, daemon_port),
                    daemon_port,
                    &boot_settings,
                );
                let url = if norm.is_empty() { newtab_url.clone() } else { norm };
                // Never restore internal Settings / Error / Hub tabs on startup
                if url != newtab_url && is_internal_dest_url(&url, daemon_port) {
                    continue;
                }
                if i == sess.active_idx {
                    mapped_active = Some(restored.len());
                }
                let mut tab = BrowserTab::new(
                    format!("t{}", restored.len() + 1),
                    url,
                    if st_tab.title == "Tab mới" || st_tab.title == "New Tab" {
                        boot_nt_title.to_string()
                    } else {
                        st_tab.title.clone()
                    },
                    false,
                    false,
                );
                tab.pinned = st_tab.pinned;
                tab.group = st_tab.group.clone();
                tab.group_color = st_tab.group_color.clone();
                tab.workspace = if st_tab.workspace.trim().is_empty() {
                    "personal".to_string()
                } else {
                    st_tab.workspace.clone()
                };
                restored.push(tab);
            }
            let boot_ws = if boot_settings.active_workspace.trim().is_empty() {
                "personal".to_string()
            } else {
                boot_settings.active_workspace.clone()
            };
            if restored.is_empty() {
                let mut t = BrowserTab::new(
                    "t1".to_string(),
                    newtab_url.clone(),
                    boot_nt_title.to_string(),
                    true,
                    false,
                );
                t.workspace = boot_ws;
                t.is_home_pin = true;
                (vec![t], 0, 2)
            } else {
                let mut pinned_home_ws: HashSet<String> = HashSet::new();
                for t in restored.iter_mut() {
                    t.hibernated = false;
                    if !t.incognito && t.url == newtab_url && pinned_home_ws.insert(t.workspace.clone()) {
                        t.is_home_pin = true;
                    }
                }
                let mut idx = mapped_active.unwrap_or(0).min(restored.len() - 1);
                if !pinned_home_ws.contains(&boot_ws) {
                    let mut home_t = BrowserTab::new(
                        format!("t{}", restored.len() + 1),
                        newtab_url.clone(),
                        boot_nt_title.to_string(),
                        false,
                        false,
                    );
                    home_t.workspace = boot_ws;
                    home_t.is_home_pin = true;
                    restored.insert(0, home_t);
                    idx = if mapped_active.is_some() { idx + 1 } else { 0 };
                }
                for (i, t) in restored.iter_mut().enumerate() {
                    t.loading = i == idx;
                }
                let next_s = restored.len() + 2;
                (restored, idx, next_s)
            }
        } else {
            let mut t = BrowserTab::new(
                "t1".to_string(),
                newtab_url.clone(),
                boot_nt_title.to_string(),
                true,
                false,
            );
            t.workspace = if boot_settings.active_workspace.trim().is_empty() {
                "personal".to_string()
            } else {
                boot_settings.active_workspace.clone()
            };
            t.is_home_pin = true;
            (vec![t], 0, 2)
        }
    } else if boot_settings.startup_mode == "custom" && !boot_settings.startup_custom_url.is_empty() {
        let u = normalize_omnibox_input(&boot_settings.startup_custom_url, daemon_port, &boot_settings);
        let mut t = BrowserTab::new(
            "t1".to_string(),
            u,
            boot_nt_title.to_string(),
            true,
            false,
        );
        t.workspace = if boot_settings.active_workspace.trim().is_empty() {
            "personal".to_string()
        } else {
            boot_settings.active_workspace.clone()
        };
        (vec![t], 0, 2)
    } else {
        let mut t = BrowserTab::new(
            "t1".to_string(),
            newtab_url.clone(),
            boot_nt_title.to_string(),
            true,
            false,
        );
        t.workspace = if boot_settings.active_workspace.trim().is_empty() {
            "personal".to_string()
        } else {
            boot_settings.active_workspace.clone()
        };
        t.is_home_pin = true;
        (vec![t], 0, 2)
    };

    let start_url = init_tabs[init_active_idx].url.clone();

    let app_icon = Icon::from_rgba(ICON_64_RGBA.to_vec(), 64, 64).ok();

    let shell_bg = if boot_settings.theme_mode == "light" {
        (229, 237, 238, 255)
    } else {
        (18, 26, 30, 255)
    };
    let window = WindowBuilder::new()
        .with_title("NanoBrowse")
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .with_inner_size(tao::dpi::LogicalSize::new(1340.0, 860.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(640.0, 480.0))
        .with_maximized(!hidden)
        .with_visible(!hidden)
        .with_theme(tao_theme_opt(&boot_settings.theme_mode))
        .with_background_color(shell_bg)
        .with_window_icon(app_icon.clone())
        .with_taskbar_icon(app_icon)
        .build(&event_loop)
        .map_err(|e| format!("Failed to create browser window: {e}"))?;

    #[cfg(target_os = "windows")]
    {
        let ico_loc = std::env::current_exe()
            .ok()
            .map(|p| storage::ensure_installed_icon_file(&p))
            .unwrap_or_default();
        adblock::apply_win11_taskbar_icon(window.hwnd() as isize, &ico_loc);
        adblock::enable_clip_children(window.hwnd() as isize);
    }

    let eff_boot_light = boot_settings.theme_mode == "light"
        || (boot_settings.theme_mode != "dark" && window.theme() == TaoTheme::Light);
    let shell_bg = if eff_boot_light {
        (229, 237, 238, 255)
    } else {
        (18, 26, 30, 255)
    };

    adblock::apply_win11_rounded_corners(window.hwnd() as isize);
    window.set_maximized(true);

    let prof_dir_for_state = prof_dir.clone();
    let mut web_context = WebContext::new(Some(prof_dir));
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let init_win_size = (
        if size.width >= 480.0 { size.width } else { 1340.0 },
        if size.height >= 360.0 { size.height } else { 860.0 },
    );
    let init_rail_w = match boot_settings.layout_mode.as_str() {
        "top_classic" => 0.0,
        "compact_rail" => {
            if init_win_size.0 < 780.0 {
                RAIL_WIDTH_CAPSULE
            } else {
                RAIL_WIDTH_EXPANDED
            }
        }
        _ => RAIL_WIDTH_CAPSULE,
    };
    let init_chrome_h = if init_rail_w > 0.0 {
        CHROME_HEIGHT_SPATIAL
    } else {
        match (
            boot_settings.toolbar_density == "compact",
            boot_settings.show_bookmarks_bar,
        ) {
            (true, true) => CHROME_HEIGHT_COMPACT_BM,
            (true, false) => CHROME_HEIGHT_COMPACT,
            (false, true) => CHROME_HEIGHT_BM,
            (false, false) => CHROME_HEIGHT_BASE,
        }
    };
    let init_inset = if window.is_maximized() || window.fullscreen().is_some() {
        0.0
    } else {
        4.0
    };
    let (chrome_rect, rail_rect, content_rect, sidebar_rect) = calc_rects(
        init_win_size.0,
        init_win_size.1,
        init_chrome_h,
        init_rail_w,
        false,
        init_inset,
        SPATIAL_FRAME_PAD,
    );

    let proxy_chrome = proxy.clone();
    let chrome_wv = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_bounds(chrome_rect)
        .with_html(inject_embedded_fonts(CHROME_HTML))
        .with_theme(wry_theme_opt(&boot_settings.theme_mode))
        .with_background_color(shell_bg)
        .with_browser_accelerator_keys(false)
        .with_browser_extensions_enabled(!is_hidden_mode())
        .with_additional_browser_args(&browser_args)
        .with_ipc_handler(move |req| {
            let _ = proxy_chrome.send_event(AppEvent::ChromeIpc(req.body().to_string()));
        })
        .build_as_child(&window)
        .map_err(|e| format!("Failed to create chrome WebView: {e}"))?;

    let proxy_ck = proxy.clone();
    adblock::install_accelerator_keys(&chrome_wv, move |act| {
        let _ = proxy_ck.send_event(AppEvent::Shortcut(act));
    });

    // The page itself is created right after the toolbar, before the tab rail/popover/sidebar, so the
    // first page starts loading and painting ~0.4 s earlier at startup.
    let active_tab_id = init_tabs[init_active_idx].id.clone();
    let active_tab_ws = init_tabs[init_active_idx].workspace.clone();
    let mut init_tab_wvs = HashMap::new();
    if active_tab_ws.is_empty() || active_tab_ws == "personal" {
        let content_wv = build_content_webview(
            active_tab_id.clone(),
            &window,
            Some(&mut web_context),
            content_rect,
            &start_url,
            false,
            true,
            &browser_args,
            Arc::clone(&store),
            Arc::clone(&shield_enabled),
            Arc::clone(&blocked_count),
            proxy.clone(),
        )?;

        if (boot_settings.default_zoom - 1.0).abs() > 0.01 {
            let _ = content_wv.zoom(boot_settings.default_zoom);
        }

        let _ = content_wv.set_memory_usage_level(MemoryUsageLevel::Normal);
        init_tab_wvs.insert(active_tab_id, content_wv);
    }

    let proxy_rail = proxy.clone();
    let rail_wv = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_bounds(rail_rect)
        .with_visible(init_rail_w > 0.0)
        .with_html(inject_embedded_fonts(RAIL_HTML))
        .with_theme(wry_theme_opt(&boot_settings.theme_mode))
        .with_background_color(shell_bg)
        .with_browser_accelerator_keys(false)
        .with_browser_extensions_enabled(!is_hidden_mode())
        .with_additional_browser_args(&browser_args)
        .with_ipc_handler(move |req| {
            let _ = proxy_rail.send_event(AppEvent::ChromeIpc(req.body().to_string()));
        })
        .build_as_child(&window)
        .map_err(|e| format!("Failed to create rail WebView: {e}"))?;

    let proxy_rk = proxy.clone();
    adblock::install_accelerator_keys(&rail_wv, move |act| {
        let _ = proxy_rk.send_event(AppEvent::Shortcut(act));
    });

    let pop_init_light = eff_boot_light;
    let pop_bg = if pop_init_light {
        (244, 248, 248, 255)
    } else {
        (23, 34, 39, 255)
    };
    let popover_win = WindowBuilder::new()
        .with_title("")
        .with_decorations(false)
        .with_undecorated_shadow(false)
        .with_resizable(false)
        .with_maximizable(false)
        .with_minimizable(false)
        .with_visible(false)
        .with_focused(false)
        .with_focusable(false)
        .with_skip_taskbar(true)
        .with_owner_window(window.hwnd())
        .with_inner_size(tao::dpi::LogicalSize::new(520.0, 240.0))
        .with_theme(tao_theme_opt(&boot_settings.theme_mode))
        .with_background_color(pop_bg)
        .build(&event_loop)
        .map_err(|e| format!("Failed to create popover window: {e}"))?;
    adblock::apply_win11_popover_frame(popover_win.hwnd() as isize, pop_init_light);

    let proxy_pop = proxy.clone();
    let popover_wv = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_html(inject_embedded_fonts(POPOVER_HTML))
        .with_theme(wry_theme_opt(&boot_settings.theme_mode))
        .with_background_color(pop_bg)
        .with_browser_accelerator_keys(false)
        .with_browser_extensions_enabled(!is_hidden_mode())
        .with_additional_browser_args(&browser_args)
        .with_ipc_handler(move |req| {
            let _ = proxy_pop.send_event(AppEvent::PopoverIpc(req.body().to_string()));
        })
        .build(&popover_win)
        .map_err(|e| format!("Failed to create popover WebView: {e}"))?;

    let proxy_pk = proxy.clone();
    adblock::install_accelerator_keys(&popover_wv, move |act| {
        let _ = proxy_pk.send_event(AppEvent::Shortcut(act));
    });

    let proxy_sb = proxy.clone();
    let sidebar_wv = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_bounds(sidebar_rect)
        .with_visible(false)
        .with_html(inject_embedded_fonts(SIDEBAR_HTML))
        .with_theme(wry_theme_opt(&boot_settings.theme_mode))
        .with_background_color(shell_bg)
        .with_browser_accelerator_keys(false)
        .with_browser_extensions_enabled(!is_hidden_mode())
        .with_additional_browser_args(&browser_args)
        .with_ipc_handler(move |req| {
            let _ = proxy_sb.send_event(AppEvent::SidebarIpc(req.body().to_string()));
        })
        .build_as_child(&window)
        .map_err(|e| format!("Failed to create sidebar WebView: {e}"))?;

    let proxy_sk = proxy.clone();
    adblock::install_accelerator_keys(&sidebar_wv, move |act| {
        let _ = proxy_sk.send_event(AppEvent::Shortcut(act));
    });

    let _ = chrome_wv.set_memory_usage_level(MemoryUsageLevel::Low);
    let _ = rail_wv.set_memory_usage_level(MemoryUsageLevel::Low);
    let _ = popover_wv.set_memory_usage_level(MemoryUsageLevel::Low);
    let _ = sidebar_wv.set_memory_usage_level(MemoryUsageLevel::Low);

    for ext in store.extensions() {
        let p = PathBuf::from(&ext.path);
        if p.join("manifest.json").is_file() {
            let st_ext = Arc::clone(&store);
            let meta = ext.clone();
            let want_enabled = ext.enabled;
            let px_ext = proxy.clone();
            adblock::add_browser_extension_async(&chrome_wv, &p, move |res| {
                if let Ok((id, _name, rt_en)) = res {
                    let mut updated = meta;
                    updated.id = id.clone();
                    updated.enabled = want_enabled;
                    st_ext.upsert_extension(updated);
                    if !want_enabled && rt_en {
                        let _ = px_ext.send_event(AppEvent::HubSync(
                            format!("ext_disable_boot:{id}"),
                        ));
                    }
                    let _ = px_ext.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                }
            });
        }
    }

    if store.sync_status().signed_in && boot_settings.auto_sync {
        let st_sync = Arc::clone(&store);
        let px_sync = proxy.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1400));
            let _ = st_sync.github_pull_and_merge();
            let _ = px_sync.send_event(AppEvent::HubSync("cloud_synced".to_string()));
        });
    }

    let stop_tick = Arc::clone(&stop);
    let proxy_tick = proxy.clone();
    thread::spawn(move || {
        while !stop_tick.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_secs(2));
            if stop_tick.load(Ordering::Relaxed) {
                break;
            }
            if proxy_tick.send_event(AppEvent::TickRam).is_err() {
                break;
            }
        }
    });

    struct PendingLive {
        reply: SyncSender<Result<Value, String>>,
        save_path: Option<String>,
        annotate: bool,
        annotated_count: usize,
    }

    struct PendingWait {
        reply: SyncSender<Result<Value, String>>,
        tab_id: String,
        pred: Value,
        deadline: std::time::Instant,
        in_flight: bool,
    }

    struct AppState {
        window: Window,
        _web_context: WebContext,
        prof_dir: PathBuf,
        extra_web_contexts: HashMap<String, WebContext>,
        chrome_wv: WebView,
        rail_wv: WebView,
        popover_win: Window,
        popover_wv: WebView,
        popover_kind: Option<String>,
        omni_last_query: String,
        omni_typed_query: String,
        web_fullscreen: bool,
        f11_fullscreen: bool,
        tab_wvs: HashMap<String, WebView>,
        suspended_tabs: HashSet<String>,
        sidebar_wv: WebView,
        proxy: EventLoopProxy<AppEvent>,
        store: Arc<BrowserStore>,
        browser_args: String,
        tabs: Vec<BrowserTab>,
        closed_tabs: Vec<ClosedTabEntry>,
        active_idx: usize,
        last_web_tab_id: Option<String>,
        next_tab_seq: usize,
        next_req_seq: u64,
        pending_live: HashMap<u64, PendingLive>,
        pending_waits: HashMap<u64, PendingWait>,
        wait_poll_active: Arc<AtomicBool>,
        /// one pending live `open` per tab, so agents can load several tabs in parallel
        pending_open: HashMap<String, (u64, SyncSender<Result<Value, String>>)>,
        /// background tabs already switched to low memory by cool_background_tabs()
        cooled_tabs: RefCell<HashSet<String>>,
        /// agent session name -> its private tab id
        agent_sessions: HashMap<String, String>,
        /// window closed while "startup boost" keeps the process alive
        boost_hidden: bool,
        /// A new-tab page prepared in the background (like Chrome's spare renderer) so Ctrl+T is instant.
        spare_tab: Option<(String, WebView)>,
        last_tab_open_ms: u64,
        pending_chrome_probe: Option<SyncSender<Result<Value, String>>>,
        sidebar_open: bool,
        overlay_on: bool,
        zoom: f64,
        newtab_url: String,
        incognito_url: String,
        daemon_port: u16,
        shield_enabled: Arc<AtomicBool>,
        blocked_count: Arc<AtomicU64>,
        stop: Arc<AtomicBool>,
        cursor_pos: (f64, f64),
        last_valid_win_size: (f64, f64),
        split_pair: Option<(String, String)>,
        split_bar_wv: Option<WebView>,
        split_ratio: f64,
        collapsed_groups: HashSet<String>,
        omni_items: Vec<String>,
        omni_cached_rows: Vec<Value>,
        omni_sel: Option<usize>,
        omni_x: f64,
        omni_width: f64,
        last_dl_id: String,
        last_dl_page_refresh_ms: u64,
        ext_popup: Option<(String, WebView)>,
        peek_session: Option<PeekSession>,
        panel_bar_wv: Option<WebView>,
        panel_wvs: HashMap<String, WebView>,
        active_panel_id: Option<String>,
        panel_live_width: f64,
        anim_running: Arc<AtomicBool>,
        rail_width_override: Option<f64>,
        rail_anim: Option<(f64, f64, u64, u64)>,
        panel_offset_x: f64,
        panel_anim: Option<(String, f64, f64, u64, u64, bool)>,
        cws_installing: Option<(String, String, u8)>,
        cached_mem: RefCell<(u64, memory::ProcessMemoryStats)>,
        last_adblock_push_ms: u64,
        last_layout_geom: (String, String, bool, u32),
    }

    impl AppState {
        fn active_tab(&self) -> &BrowserTab {
            &self.tabs[self.active_idx]
        }

        fn active_tab_mut(&mut self) -> &mut BrowserTab {
            &mut self.tabs[self.active_idx]
        }

        fn active_wv(&self) -> Option<&WebView> {
            self.tab_wvs.get(&self.tabs[self.active_idx].id)
        }

        fn wv_for(&self, tab_id: &str) -> Option<&WebView> {
            self.tab_wvs
                .get(tab_id)
                .or_else(|| {
                    tab_id
                        .strip_prefix("panel:")
                        .and_then(|pid| self.panel_wvs.get(pid))
                })
                .or_else(|| {
                    if tab_id == "peek" {
                        self.peek_session.as_ref().map(|p| &p.content_wv)
                    } else {
                        None
                    }
                })
        }

        fn first_normal_wv(&self) -> Option<&WebView> {
            self.tabs
                .iter()
                .find(|t| !t.incognito)
                .and_then(|t| self.tab_wvs.get(&t.id))
                .or_else(|| self.active_wv())
        }

        fn current_inset(&self) -> f64 {
            if self.window.is_maximized() || self.window.fullscreen().is_some() {
                0.0
            } else {
                4.0
            }
        }

        #[allow(dead_code)]
        fn start_ui_anim_ticker(&self) {
            if !self.anim_running.swap(true, Ordering::AcqRel) {
                let running = Arc::clone(&self.anim_running);
                let stop = Arc::clone(&self.stop);
                let px = self.proxy.clone();
                let _ = thread::Builder::new()
                    .name("nb-ui-anim".to_string())
                    .stack_size(96 * 1024)
                    .spawn(move || {
                        while running.load(Ordering::Acquire) && !stop.load(Ordering::Relaxed) {
                            thread::sleep(Duration::from_millis(8));
                            if !running.load(Ordering::Acquire) || stop.load(Ordering::Relaxed) {
                                break;
                            }
                            if px.send_event(AppEvent::AnimTick).is_err() {
                                break;
                            }
                        }
                        running.store(false, Ordering::Release);
                    });
            }
        }

        fn rail_width_for(&self, win_w: f64) -> f64 {
            if self.web_fullscreen || self.f11_fullscreen {
                return 0.0;
            }
            if let Some(w_ovr) = self.rail_width_override {
                return w_ovr.max(0.0);
            }
            match self.store.settings().layout_mode.as_str() {
                "top_classic" => 0.0,
                "compact_rail" => {
                    if win_w < 780.0 {
                        RAIL_WIDTH_CAPSULE
                    } else {
                        RAIL_WIDTH_EXPANDED
                    }
                }
                _ => RAIL_WIDTH_CAPSULE,
            }
        }

        fn chrome_height(&self) -> f64 {
            if self.web_fullscreen || self.f11_fullscreen {
                return 0.0;
            }
            let s = self.store.settings();
            if s.layout_mode != "top_classic" {
                return CHROME_HEIGHT_SPATIAL;
            }
            match (s.toolbar_density == "compact", s.show_bookmarks_bar) {
                (true, true) => CHROME_HEIGHT_COMPACT_BM,
                (true, false) => CHROME_HEIGHT_COMPACT,
                (false, true) => CHROME_HEIGHT_BM,
                (false, false) => CHROME_HEIGHT_BASE,
            }
        }

        fn refresh_valid_win_size(&mut self) {
            if self.window.is_minimized() {
                return;
            }
            let size = self
                .window
                .inner_size()
                .to_logical::<f64>(self.window.scale_factor());
            if size.width >= 480.0 && size.height >= 360.0 {
                self.last_valid_win_size = (size.width, size.height);
            }
        }

        fn active_panel_width(&self, win_w: f64) -> f64 {
            let has_panel = self.active_panel_id.is_some() || self.panel_anim.is_some();
            if self.web_fullscreen || self.f11_fullscreen || !has_panel {
                return 0.0;
            }
            let inset = self.current_inset();
            let w = (win_w - inset * 2.0).max(320.0);
            let rail_w = self.rail_width_for(win_w);
            if (w - rail_w) > 380.0 {
                let max_w = (w - rail_w - 56.0).clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH);
                self.panel_live_width.clamp(PANEL_MIN_WIDTH, max_w)
            } else {
                0.0
            }
        }

        fn current_content_rects(&self) -> (Rect, Rect, Rect, Rect) {
            let (win_w, win_h) = if self.window.is_minimized() {
                self.last_valid_win_size
            } else {
                let size = self
                    .window
                    .inner_size()
                    .to_logical::<f64>(self.window.scale_factor());
                if size.width >= 480.0 && size.height >= 360.0 {
                    (size.width, size.height)
                } else {
                    self.last_valid_win_size
                }
            };
            let rail_w = self.rail_width_for(win_w);
            let frame_pad = if rail_w > 0.0 { SPATIAL_FRAME_PAD } else { 0.0 };
            calc_rects(
                win_w,
                win_h,
                self.chrome_height(),
                rail_w,
                self.sidebar_open,
                self.current_inset(),
                frame_pad,
            )
        }

        fn sync_floating_panel_bounds(&self) {
            let (win_w, win_h) = self.last_valid_win_size;
            let inset = self.current_inset();
            let h = (win_h - inset * 2.0).max(200.0);
            let chrome_h = self.chrome_height().min(h);
            let body_h = (h - chrome_h).max(40.0);
            let rail_w = self.rail_width_for(win_w);
            let panel_w = self.active_panel_width(win_w);

            let visible_pid = self
                .active_panel_id
                .as_deref()
                .or_else(|| self.panel_anim.as_ref().map(|(pid, ..)| pid.as_str()));

            if panel_w > 0.0 {
                if let Some(active_pid) = visible_pid {
                    let shell_x = (inset + rail_w + 4.0 + self.panel_offset_x).max(inset + 8.0);
                    let shell_y = inset + chrome_h + 6.0;
                    let shell_h = (body_h - 14.0).max(160.0);
                    let shell_rect = Rect {
                        position: LogicalPosition::new(shell_x, shell_y).into(),
                        size: LogicalSize::new(panel_w, shell_h).into(),
                    };
                    let inner_w = (panel_w - PANEL_PAD_LEFT - PANEL_RESIZE_RAIL_W).max(200.0);
                    let inner_h = (shell_h - PANEL_HEADER_H - PANEL_PAD_BOTTOM).max(80.0);
                    let body_rect = Rect {
                        position: LogicalPosition::new(shell_x + PANEL_PAD_LEFT, shell_y + PANEL_HEADER_H).into(),
                        size: LogicalSize::new(inner_w, inner_h).into(),
                    };
                    let scale = self.window.scale_factor();
                    let shell_r = (14.0 * scale).round() as i32;
                    let inner_r = (9.0 * scale).round() as i32;

                    if let Some(ref pb) = self.panel_bar_wv {
                        let _ = pb.set_bounds(shell_rect);
                        let _ = pb.set_visible(true);
                        adblock::apply_webview_rounded_rgn(pb, shell_r);
                        adblock::bring_webview_to_top(pb);
                    }
                    for (pid, pwv) in &self.panel_wvs {
                        if pid == active_pid {
                            let _ = pwv.set_bounds(body_rect);
                            let _ = pwv.set_visible(true);
                            let _ = pwv.set_memory_usage_level(MemoryUsageLevel::Normal);
                            adblock::apply_webview_rounded_rgn(pwv, inner_r);
                            adblock::bring_webview_to_top(pwv);
                        } else {
                            let _ = pwv.set_visible(false);
                            let _ = pwv.set_memory_usage_level(MemoryUsageLevel::Low);
                        }
                    }
                }
            } else {
                if let Some(ref pb) = self.panel_bar_wv {
                    let _ = pb.set_visible(false);
                }
                for pwv in self.panel_wvs.values() {
                    let _ = pwv.set_visible(false);
                    let _ = pwv.set_memory_usage_level(MemoryUsageLevel::Low);
                }
            }
        }

        fn ensure_tab_webview(&mut self, pos: usize) {
            if pos >= self.tabs.len() {
                return;
            }
            let tid = self.tabs[pos].id.clone();
            if let Some(wv) = self.tab_wvs.get(&tid) {
                if self.suspended_tabs.remove(&tid) {
                    adblock::resume_webview(wv);
                }
                self.tabs[pos].suspended = false;
                self.tabs[pos].hibernated = false;
                return;
            }
            let (_, _, ct, _) = self.current_content_rects();
            let url = self.tabs[pos].url.clone();
            let incog = self.tabs[pos].incognito;
            let muted = self.tabs[pos].muted;
            let ws_id = self.tabs[pos].workspace.clone();
            let visible = pos == self.active_idx;
            let ctx_opt = if incog {
                None
            } else if !ws_id.is_empty() && ws_id != "personal" {
                let ws_dir = self.prof_dir.join("workspaces").join(&ws_id);
                let _ = std::fs::create_dir_all(&ws_dir);
                Some(
                    self.extra_web_contexts
                        .entry(ws_id)
                        .or_insert_with(|| WebContext::new(Some(ws_dir))),
                )
            } else {
                Some(&mut self._web_context)
            };
            if let Ok(wv) = build_content_webview(
                tid.clone(),
                &self.window,
                ctx_opt,
                ct,
                &url,
                incog,
                visible,
                &self.browser_args,
                Arc::clone(&self.store),
                Arc::clone(&self.shield_enabled),
                Arc::clone(&self.blocked_count),
                self.proxy.clone(),
            ) {
                if (self.zoom - 1.0).abs() > 0.01 {
                    let _ = wv.zoom(self.zoom);
                }
                adblock::set_webview_muted(&wv, muted);
                let _ = wv.set_memory_usage_level(if visible {
                    MemoryUsageLevel::Normal
                } else {
                    MemoryUsageLevel::Low
                });
                self.tab_wvs.insert(tid, wv);
                self.tabs[pos].hibernated = false;
                self.tabs[pos].suspended = false;
                self.tabs[pos].loading = true;
                self.enforce_hot_webview_cap();
            }
        }

        fn enforce_hot_webview_cap(&mut self) {
            let s = self.store.settings();
            if s.tab_snooze_minutes == 0 {
                return;
            }
            let max_hot = if s.memory_saver { 16 } else { 24 };
            while self.tab_wvs.len() > max_hot {
                let candidate = self
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(i, t)| {
                        *i != self.active_idx
                            && !self.is_tab_in_split(&t.id)
                            && self.tab_wvs.contains_key(&t.id)
                            && !t.playing_audio
                    })
                    .min_by_key(|(_, t)| (t.pinned, t.last_active_ms))
                    .map(|(i, _)| i);
                let Some(ev_idx) = candidate else {
                    break;
                };
                let ev_id = self.tabs[ev_idx].id.clone();
                self.tab_wvs.remove(&ev_id);
                self.suspended_tabs.remove(&ev_id);
                let t = &mut self.tabs[ev_idx];
                t.hibernated = true;
                t.suspended = false;
                t.loading = false;
                t.wv_can_back = false;
                t.wv_can_forward = false;
                trim_working_set_async();
            }
        }

        fn is_tab_in_split(&self, tid: &str) -> bool {
            self.split_pair
                .as_ref()
                .is_some_and(|(l, r)| l == tid || r == tid)
        }

        fn active_split_pair(&self) -> Option<(String, String)> {
            let (l, r) = self.split_pair.as_ref()?;
            if l == r {
                return None;
            }
            let act_id = &self.tabs.get(self.active_idx)?.id;
            if act_id != l && act_id != r {
                return None;
            }
            if self.tabs.iter().any(|t| &t.id == l) && self.tabs.iter().any(|t| &t.id == r) {
                Some((l.clone(), r.clone()))
            } else {
                None
            }
        }

        fn split_partner_candidates(&self, primary_id: &str) -> Vec<usize> {
            let primary_incog = self
                .tabs
                .iter()
                .find(|t| t.id == primary_id)
                .is_some_and(|t| t.incognito);
            let mut cands: Vec<usize> = self
                .visible_web_tab_indices()
                .into_iter()
                .filter(|&i| {
                    let t = &self.tabs[i];
                    t.id != primary_id && t.incognito == primary_incog
                })
                .collect();
            cands.sort_by(|&a, &b| self.tabs[b].last_active_ms.cmp(&self.tabs[a].last_active_ms));
            cands
        }

        fn ensure_split_bar_webview(&mut self) {
            if self.split_bar_wv.is_some() {
                return;
            }
            let s = self.store.settings();
            let eff_light = self.effective_is_light(&s.theme_mode);
            let bg_color = if eff_light {
                (229, 237, 238, 255)
            } else {
                (18, 26, 30, 255)
            };
            let dummy_rect = Rect {
                position: LogicalPosition::new(80.0, 56.0).into(),
                size: LogicalSize::new(960.0, 620.0).into(),
            };
            let px_bar = self.proxy.clone();
            let px_ak = self.proxy.clone();
            if let Ok(swv) = WebViewBuilder::new_with_web_context(&mut self._web_context)
                .with_bounds(dummy_rect)
                .with_visible(false)
                .with_html(inject_embedded_fonts(SPLIT_HTML))
                .with_theme(wry_theme_opt(&s.theme_mode))
                .with_background_color(bg_color)
                .with_browser_extensions_enabled(!is_hidden_mode())
                .with_browser_accelerator_keys(false)
                .with_additional_browser_args(&self.browser_args)
                .with_ipc_handler(move |req| {
                    let _ = px_bar.send_event(AppEvent::SplitBarIpc(req.body().to_string()));
                })
                .build_as_child(&self.window)
            {
                adblock::install_accelerator_keys(&swv, move |act| {
                    let _ = px_ak.send_event(AppEvent::Shortcut(act));
                });
                let _ = swv.set_memory_usage_level(MemoryUsageLevel::Low);
                self.split_bar_wv = Some(swv);
            }
        }

        fn push_split_bar_state(&self, left_w_opt: Option<f64>) {
            let Some(ref sb) = self.split_bar_wv else { return; };
            let Some((left_id, right_id)) = self.active_split_pair() else { return; };
            let Some(lt) = self.tabs.iter().find(|t| t.id == left_id) else { return; };
            let Some(rt) = self.tabs.iter().find(|t| t.id == right_id) else { return; };
            let s = self.store.settings();
            let act_id = &self.tabs[self.active_idx].id;
            let active_side = if act_id == &right_id { "right" } else { "left" };
            let l_url = self
                .tab_wvs
                .get(&left_id)
                .and_then(|w| w.url().ok())
                .filter(|u| !u.is_empty() && u != "about:blank")
                .unwrap_or_else(|| lt.url.clone());
            let r_url = self
                .tab_wvs
                .get(&right_id)
                .and_then(|w| w.url().ok())
                .filter(|u| !u.is_empty() && u != "about:blank")
                .unwrap_or_else(|| rt.url.clone());
            let cfg = json!({
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
                "ratio": self.split_ratio,
                "left_w": left_w_opt,
                "active_side": active_side,
                "left": {
                    "id": lt.id,
                    "title": lt.title,
                    "url": l_url,
                    "incognito": lt.incognito,
                },
                "right": {
                    "id": rt.id,
                    "title": rt.title,
                    "url": r_url,
                    "incognito": rt.incognito,
                },
            });
            let _ = sb.evaluate_script(&format!(
                "window.__setSplitBar && window.__setSplitBar({cfg});"
            ));
        }

        fn show_split_picker_popover(&mut self, side: &str, anchor_x: f64) {
            let Some((left_id, right_id)) = self.active_split_pair() else { return; };
            let current_side_id = if side == "right" { right_id.as_str() } else { left_id.as_str() };
            let other_side_id = if side == "right" { left_id.as_str() } else { right_id.as_str() };
            let cur_incog = self
                .tabs
                .iter()
                .find(|t| t.id == current_side_id)
                .is_some_and(|t| t.incognito);
            let vis = self.visible_web_tab_indices();
            let items: Vec<Value> = vis
                .into_iter()
                .filter_map(|i| {
                    let t = &self.tabs[i];
                    if t.incognito != cur_incog || t.id == other_side_id {
                        return None;
                    }
                    Some(json!({
                        "id": t.id,
                        "title": t.title,
                        "host": short_domain_badge(&t.url, self.daemon_port),
                        "favicon": favicon_host_for(&t.url),
                        "current": t.id == current_side_id,
                    }))
                })
                .collect();
            let (win_w, win_h) = self.last_valid_win_size;
            let inset = self.current_inset();
            let chrome_h = self.chrome_height();
            let rail_w = self.rail_width_for(win_w);
            let pop_w = 300.0f64.min((win_w - 24.0).max(240.0));
            let pop_h = ((items.len() as f64) * 38.0 + 132.0).clamp(170.0, (win_h - chrome_h - 60.0).clamp(170.0, 380.0));
            let raw_x = inset + rail_w + anchor_x - pop_w + 28.0;
            let pop_x = raw_x.clamp(inset + rail_w + 6.0, (win_w - inset - pop_w - 8.0).max(inset + rail_w + 6.0));
            let pop_y = inset + chrome_h + SPLIT_HEADER_H + 2.0;
            let s = self.store.settings();
            let cfg = json!({
                "mode": "split_picker",
                "side": side,
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
                "items": items,
            });
            self.popover_kind = Some("split_picker".to_string());
            let _ = self.popover_wv.evaluate_script(&format!(
                "window.__showPopover && window.__showPopover({cfg});"
            ));
            self.show_popover_at(pop_x, pop_y, pop_w, pop_h);
        }

        fn sync_visibility_and_bounds(&mut self) {
            self.refresh_valid_win_size();
            self.ensure_tab_webview(self.active_idx);
            if let Some((ref l, ref r)) = self.split_pair.clone() {
                let l_pos = self.tabs.iter().position(|t| t.id == *l);
                let r_pos = self.tabs.iter().position(|t| t.id == *r);
                if let (Some(lp), Some(rp)) = (l_pos, r_pos) {
                    if l != r {
                        self.ensure_tab_webview(lp);
                        self.ensure_tab_webview(rp);
                    } else {
                        self.split_pair = None;
                    }
                } else {
                    self.split_pair = None;
                }
            }

            let (win_w, win_h) = self.last_valid_win_size;
            let active_id = self.tabs[self.active_idx].id.clone();

            if self.web_fullscreen || self.f11_fullscreen {
                let _ = self.chrome_wv.set_visible(false);
                let _ = self.rail_wv.set_visible(false);
                let _ = self.sidebar_wv.set_visible(false);
                if let Some(ref sb) = self.split_bar_wv {
                    let _ = sb.set_visible(false);
                }
                if let Some(ref pb) = self.panel_bar_wv {
                    let _ = pb.set_visible(false);
                }
                for pwv in self.panel_wvs.values() {
                    let _ = pwv.set_visible(false);
                }
                self.close_link_peek();
                adblock::hide_owned_popover(self.popover_win.hwnd() as isize);
                self.popover_kind = None;
                self.ext_popup = None;
                let full_rect = Rect {
                    position: LogicalPosition::new(0.0, 0.0).into(),
                    size: LogicalSize::new(win_w.max(320.0), win_h.max(200.0)).into(),
                };
                for (id, wv) in &self.tab_wvs {
                    if id != &active_id {
                        let _ = wv.set_visible(false);
                    }
                }
                if let Some(wv) = self.tab_wvs.get(&active_id) {
                    self.cooled_tabs.borrow_mut().remove(&active_id);
                    if self.suspended_tabs.remove(&active_id) {
                        adblock::resume_webview(wv);
                    }
                    let _ = wv.set_bounds(full_rect);
                    let _ = wv.set_visible(true);
                    adblock::apply_webview_rounded_rgn(wv, 0);
                    let _ = wv.set_memory_usage_level(MemoryUsageLevel::Normal);
                }
                return;
            }

            let inset = self.current_inset();
            let w = (win_w - inset * 2.0).max(320.0);
            let h = (win_h - inset * 2.0).max(200.0);
            let chrome_h = self.chrome_height().min(h);
            let body_h = (h - chrome_h).max(40.0);
            let rail_w = self.rail_width_for(win_w);
            let sb_w = if self.sidebar_open && (w - rail_w) > 580.0 {
                SIDEBAR_WIDTH
            } else {
                0.0
            };
            let frame_pad = if rail_w > 0.0 { SPATIAL_FRAME_PAD } else { 0.0 };
            let content_w = (w - rail_w - sb_w - frame_pad).max(200.0);
            let content_h = (body_h - frame_pad).max(40.0);
            let (cr, rr, ct, sb) = self.current_content_rects();

            let _ = self.chrome_wv.set_bounds(cr);
            let _ = self.chrome_wv.set_visible(true);
            let _ = self.rail_wv.set_bounds(rr);
            let _ = self.rail_wv.set_visible(rail_w > 0.0);

            let split_active = self
                .active_split_pair()
                .filter(|_| content_w >= 520.0);

            if let Some((left_id, right_id)) = split_active {
                self.ensure_split_bar_webview();
                let usable_w = (content_w - SPLIT_GUTTER_W - SPLIT_EDGE_PAD * 2.0).max(400.0);
                let ratio = self.split_ratio.clamp(0.24, 0.76);
                let min_pane = 200.0f64.min((usable_w * 0.45).max(160.0));
                let left_w = (usable_w * ratio).round().clamp(min_pane, (usable_w - min_pane).max(min_pane));
                let right_w = (usable_w - left_w).max(min_pane);
                let base_x = inset + rail_w;
                let base_y = inset + chrome_h;
                let pane_y = base_y + SPLIT_HEADER_H + SPLIT_PANE_INSET;
                let pane_h = (content_h - SPLIT_HEADER_H - SPLIT_EDGE_PAD - SPLIT_PANE_INSET * 2.0).max(60.0);
                let split_shell_rect = Rect {
                    position: LogicalPosition::new(base_x, base_y).into(),
                    size: LogicalSize::new(content_w, content_h).into(),
                };
                let left_rect = Rect {
                    position: LogicalPosition::new(base_x + SPLIT_EDGE_PAD + SPLIT_PANE_INSET, pane_y).into(),
                    size: LogicalSize::new((left_w - SPLIT_PANE_INSET * 2.0).max(160.0), pane_h).into(),
                };
                let right_rect = Rect {
                    position: LogicalPosition::new(
                        base_x + SPLIT_EDGE_PAD + left_w + SPLIT_GUTTER_W + SPLIT_PANE_INSET,
                        pane_y,
                    ).into(),
                    size: LogicalSize::new((right_w - SPLIT_PANE_INSET * 2.0).max(160.0), pane_h).into(),
                };
                let scale = self.window.scale_factor();
                let pane_r = (8.0 * scale).round() as i32;

                for (id, wv) in &self.tab_wvs {
                    if id != &left_id && id != &right_id {
                        let _ = wv.set_visible(false);
                        // Stays warm (fast to switch back to); cool_background_tabs() lowers it after idling.
                    }
                }
                if let Some(ref sb_wv) = self.split_bar_wv {
                    let _ = sb_wv.set_bounds(split_shell_rect);
                    let _ = sb_wv.set_visible(true);
                }
                if let Some(wv) = self.tab_wvs.get(&left_id) {
                    self.cooled_tabs.borrow_mut().remove(&left_id);
                    if self.suspended_tabs.remove(&left_id) {
                        adblock::resume_webview(wv);
                    }
                    let _ = wv.set_bounds(left_rect);
                    let _ = wv.set_visible(true);
                    adblock::apply_webview_rounded_rgn(wv, pane_r);
                    adblock::bring_webview_to_top(wv);
                    let _ = wv.set_memory_usage_level(MemoryUsageLevel::Normal);
                }
                if let Some(wv) = self.tab_wvs.get(&right_id) {
                    self.cooled_tabs.borrow_mut().remove(&right_id);
                    if self.suspended_tabs.remove(&right_id) {
                        adblock::resume_webview(wv);
                    }
                    let _ = wv.set_bounds(right_rect);
                    let _ = wv.set_visible(true);
                    adblock::apply_webview_rounded_rgn(wv, pane_r);
                    adblock::bring_webview_to_top(wv);
                    let _ = wv.set_memory_usage_level(MemoryUsageLevel::Normal);
                }
                self.push_split_bar_state(Some(left_w));
            } else {
                if let Some(ref sb_wv) = self.split_bar_wv {
                    let _ = sb_wv.set_visible(false);
                }
                for (id, wv) in &self.tab_wvs {
                    if id != &active_id {
                        let _ = wv.set_visible(false);
                        // Stays warm (fast to switch back to); cool_background_tabs() lowers it after idling.
                    }
                }
                if let Some(wv) = self.tab_wvs.get(&active_id) {
                    self.cooled_tabs.borrow_mut().remove(&active_id);
                    if self.suspended_tabs.remove(&active_id) {
                        adblock::resume_webview(wv);
                    }
                    let _ = wv.set_bounds(ct);
                    let _ = wv.set_visible(true);
                    adblock::apply_webview_rounded_rgn(wv, 0);
                    let _ = wv.set_memory_usage_level(MemoryUsageLevel::Normal);
                }
            }
            let _ = self.sidebar_wv.set_bounds(sb);
            let _ = self.sidebar_wv.set_visible(self.sidebar_open);

            // Float Web Panel cleanly ON TOP of active browser content (never shrinking or shifting tabs)
            self.sync_floating_panel_bounds();

            if let Some(ref peek) = self.peek_session {
                let pw = (content_w * 0.78).clamp(480.0, 960.0).min((content_w - 24.0).max(300.0));
                let ph = (content_h * 0.84).clamp(360.0, 820.0).min((content_h - 24.0).max(240.0));
                let px = inset + rail_w + ((content_w - pw) / 2.0).max(8.0);
                let py = inset + chrome_h + ((content_h - ph) / 2.0).max(8.0);
                let bar_rect = Rect {
                    position: LogicalPosition::new(px, py).into(),
                    size: LogicalSize::new(pw, PEEK_BAR_H).into(),
                };
                let body_rect = Rect {
                    position: LogicalPosition::new(px, py + PEEK_BAR_H).into(),
                    size: LogicalSize::new(pw, (ph - PEEK_BAR_H).max(160.0)).into(),
                };
                let _ = peek.bar_wv.set_bounds(bar_rect);
                let _ = peek.bar_wv.set_visible(true);
                let _ = peek.content_wv.set_bounds(body_rect);
                let _ = peek.content_wv.set_visible(true);
                adblock::bring_webview_to_top(&peek.bar_wv);
                adblock::bring_webview_to_top(&peek.content_wv);
            }
            if let Some((_, ref ext_wv)) = self.ext_popup {
                adblock::bring_webview_to_top(ext_wv);
            }
        }

        fn push_chrome_state(&self) {
            let mem = {
                let now_ms = storage::now_epoch_ms();
                let mut cache = self.cached_mem.borrow_mut();
                if now_ms.saturating_sub(cache.0) >= 2000 {
                    cache.0 = now_ms;
                    cache.1 = memory::read_process_memory();
                }
                cache.1.clone()
            };
            let active = self.active_tab();
            let cur_url = self
                .active_wv()
                .and_then(|wv| wv.url().ok())
                .filter(|u| !u.is_empty() && u != "about:blank")
                .unwrap_or_else(|| active.url.clone());
            let disp_url = display_url_for(&cur_url, self.daemon_port);
            let is_newtab = cur_url == self.newtab_url || cur_url == self.incognito_url;
            let can_back = active.wv_can_back || active.nav_idx > 0;
            let can_fwd = active.wv_can_forward || (active.nav_idx + 1 < active.nav_stack.len());
            let settings = self.store.settings();
            let bookmarks = self.store.bookmarks();
            let is_bookmarked = self.store.is_bookmarked(&cur_url);
            let sync_view = self.store.sync_status();
            let downloading_count = self
                .store
                .downloads()
                .iter()
                .filter(|d| d.state == "in_progress")
                .count();

            let mut hibernated_cnt = 0usize;
            let mut pinned_cnt = 0usize;
            let tabs_json: Vec<Value> = self
                .tabs
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    if t.hibernated {
                        hibernated_cnt += 1;
                    }
                    if t.pinned {
                        pinned_cnt += 1;
                    }
                    json!({
                        "id": t.id,
                        "url": t.url,
                        "title": t.title,
                        "active": i == self.active_idx,
                        "incognito": t.incognito,
                        "loading": t.loading,
                        "on_error": t.on_error_page,
                        "pinned": t.pinned,
                        "muted": t.muted,
                        "playing_audio": t.playing_audio,
                        "hibernated": t.hibernated,
                        "suspended": t.suspended,
                        "group": t.group,
                        "group_color": t.group_color,
                        "workspace": t.workspace,
                        "is_home_pin": t.is_home_pin,
                        "in_split": self.is_tab_in_split(&t.id),
                    })
                })
                .collect();

            self.store.set_tab_stats(storage::TabRuntimeStats {
                total_tabs: self.tabs.len(),
                hot_webviews: self.tab_wvs.len(),
                suspended_tabs: self.suspended_tabs.len(),
                hibernated_tabs: hibernated_cnt,
                pinned_tabs: pinned_cnt,
            });

            let active_host = favicon_host_for(&cur_url);
            let site_allowlisted = !active_host.is_empty() && self.store.is_host_allowlisted(&active_host);
            let cdp_port = self.store.active_cdp_port();
            let collapsed_vec: Vec<&String> = self.collapsed_groups.iter().collect();
            let cws_inst_json = self.cws_installing.as_ref().map(|(id, name, pct)| {
                json!({
                    "id": id,
                    "name": name,
                    "pct": pct,
                })
            });

            let state = json!({
                "tabs": tabs_json,
                "active_url": cur_url,
                "display_url": disp_url,
                "active_incognito": active.incognito,
                "active_is_home_pin": active.is_home_pin,
                "is_newtab": is_newtab,
                "loading": active.loading,
                "maximized": self.window.is_maximized(),
                "can_back": can_back,
                "can_forward": can_fwd,
                "zoom": self.zoom,
                "shield_on": self.shield_enabled.load(Ordering::Relaxed),
                "site_allowlisted": site_allowlisted,
                "blocked": self.blocked_count.load(Ordering::Relaxed),
                "doh_enabled": settings.doh_enabled,
                "doh_label": settings.doh_provider_label(),
                "network_boost": settings.network_boost,
                "show_bookmarks_bar": settings.show_bookmarks_bar,
                "bookmarked": is_bookmarked,
                "bookmarks": bookmarks,
                "bookmark_folders": self.store.bookmark_folders(),
                "theme_mode": settings.theme_mode,
                "accent_color": settings.accent_color,
                "toolbar_density": settings.toolbar_density,
                "layout_mode": settings.layout_mode,
                "language": settings.language,
                "sync_user": if sync_view.signed_in { sync_view.username } else { String::new() },
                "syncing": sync_view.syncing,
                "sync_dirty": sync_view.dirty,
                "downloading_count": downloading_count,
                "host_rss_mb": mem.working_set_mb,
                "host_priv_mb": mem.private_mb,
                "sidebar_open": self.sidebar_open,
                "overlay_on": self.overlay_on,
                "split_active": self.active_split_pair().is_some(),
                "split_pair": self.split_pair.as_ref().map(|(l, r)| json!([l, r])),
                "reader_active": active.reader_active,
                "pip_active": active.pip_active,
                "translate_active": active.translate_active,
                "collapsed_groups": collapsed_vec,
                "cdp_port": cdp_port,
                "daemon_port": self.daemon_port,
                "extensions": self.store.extensions(),
                "ext_popup_id": self.ext_popup.as_ref().map(|(id, _)| id.as_str()).unwrap_or(""),
                "cws_installing": cws_inst_json,
                "active_workspace": settings.active_workspace,
                "workspaces": settings.workspaces,
                "web_panels": settings.web_panels,
                "show_web_panels": settings.show_web_panels,
                "show_workspaces": settings.show_workspaces,
                "active_panel_id": self.active_panel_id.as_deref().unwrap_or(""),
            });
            let _ = self.chrome_wv.evaluate_script(&format!(
                "window.__updateChrome && window.__updateChrome({state});"
            ));
            if settings.layout_mode != "top_classic" {
                let _ = self.rail_wv.evaluate_script(&format!(
                    "window.__updateRail && window.__updateRail({state});"
                ));
            }
            if self.active_split_pair().is_some() {
                self.push_split_bar_state(None);
            }

            if self.sidebar_open {
                let exe = std::env::current_exe()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|_| "nano-browse.exe".to_string());
                let meta = json!({
                    "host_rss_mb": mem.working_set_mb,
                    "host_priv_mb": mem.private_mb,
                    "port": self.daemon_port,
                    "cdp_port": cdp_port,
                    "blocked": self.blocked_count.load(Ordering::Relaxed),
                    "theme_mode": settings.theme_mode,
                    "accent_color": settings.accent_color,
                    "language": settings.language,
                    "active_url": cur_url,
                    "active_title": active.title,
                    "exe": exe,
                });
                let _ = self
                    .sidebar_wv
                    .evaluate_script(&format!("window.__setMeta && window.__setMeta({meta});"));
            }
        }

        /// Startup boost: closing the window hides it instead of quitting, so reopening is instant.
        /// The session is saved first; unless "restore tabs" is chosen the next open starts fresh.
        /// Builds the spare new-tab page while the user is idle (never in hidden agent mode).
        fn prepare_spare_tab(&mut self) {
            if self.spare_tab.is_some() || is_hidden_mode() || self.boost_hidden || !self.window.is_visible() {
                return;
            }
            if storage::now_epoch_ms().saturating_sub(self.last_tab_open_ms) < 1500 {
                return;
            }
            let id = format!("t{}", self.next_tab_seq);
            self.next_tab_seq += 1;
            let (_, _, ct, _) = self.current_content_rects();
            let url = self.newtab_url.clone();
            if let Ok(wv) = build_content_webview(
                id.clone(),
                &self.window,
                Some(&mut self._web_context),
                ct,
                &url,
                false,
                false,
                &self.browser_args,
                Arc::clone(&self.store),
                Arc::clone(&self.shield_enabled),
                Arc::clone(&self.blocked_count),
                self.proxy.clone(),
            ) {
                let _ = wv.set_memory_usage_level(MemoryUsageLevel::Low);
                self.spare_tab = Some((id, wv));
            }
        }

        fn boost_hide(&mut self) -> bool {
            let s = self.store.settings();
            if !s.startup_boost || is_hidden_mode() {
                return false;
            }
            self.close_popover();
            self.save_session_now();
            if s.startup_mode != "restore" {
                let keep = self.active_tab().id.clone();
                let others: Vec<String> = self.tabs.iter().filter(|t| t.id != keep).map(|t| t.id.clone()).collect();
                for id in others {
                    self.close_tab(&id);
                }
                let start = if s.startup_mode == "custom" && !s.startup_custom_url.is_empty() {
                    s.startup_custom_url.clone()
                } else {
                    self.newtab_url.clone()
                };
                self.navigate_active_tab(start);
            }
            for wv in self.tab_wvs.values() {
                adblock::set_webview_muted(wv, true);
            }
            self.window.set_visible(false);
            self.boost_hidden = true;
            trim_working_set_async();
            true
        }

        fn boost_show(&mut self) {
            if !self.boost_hidden {
                return;
            }
            self.boost_hidden = false;
            for t in &self.tabs {
                if let Some(wv) = self.tab_wvs.get(&t.id) {
                    adblock::set_webview_muted(wv, t.muted);
                }
            }
            self.sync_visibility_and_bounds();
            self.push_chrome_state();
        }

        fn save_session_now(&self) {
            let mut non_incog: Vec<SavedTab> = Vec::new();
            let mut mapped_idx = 0usize;
            for (i, t) in self.tabs.iter().enumerate() {
                if t.incognito {
                    continue;
                }
                if i == self.active_idx {
                    mapped_idx = non_incog.len();
                }
                non_incog.push(SavedTab {
                    url: t.url.clone(),
                    title: t.title.clone(),
                    pinned: t.pinned,
                    group: t.group.clone(),
                    group_color: t.group_color.clone(),
                    workspace: t.workspace.clone(),
                });
            }
            if !non_incog.is_empty() {
                self.store.save_session(&non_incog, mapped_idx);
            }
        }

        fn alloc_req_id(&mut self) -> u64 {
            let id = self.next_req_seq;
            self.next_req_seq = self.next_req_seq.saturating_add(1);
            id
        }

        fn run_live_exec_on_webview(
            wv: &WebView,
            action: &str,
            payload: &Value,
            reply: SyncSender<Result<Value, String>>,
        ) {
            let act_json = serde_json::to_string(action).unwrap_or_default();
            let pay_json = serde_json::to_string(payload).unwrap_or_else(|_| "{}".into());
            let script = format!(
                "window.__nb ? window.__nb.liveExec(0, {act_json}, {pay_json}) : {{\"ok\":false,\"error\":\"Bridge chưa sẵn sàng\"}}"
            );
            let reply_cell = Arc::new(Mutex::new(Some(reply)));
            let reply_cb = Arc::clone(&reply_cell);
            if let Err(e) = wv.evaluate_script_with_callback(&script, move |res_json| {
                let parsed = match serde_json::from_str::<Value>(&res_json) {
                    Ok(v) if v["ok"].as_bool() == Some(true) => Ok(v["data"].clone()),
                    Ok(v) => Err(v["error"]
                        .as_str()
                        .unwrap_or("Live action failed")
                        .to_string()),
                    Err(_) => Err("Không đọc được kết quả thực thi JS".to_string()),
                };
                if let Some(tx) = reply_cb.lock().unwrap().take() {
                    let _ = tx.send(parsed);
                }
            }) {
                if let Some(tx) = reply_cell.lock().unwrap().take() {
                    let _ = tx.send(Err(format!("evaluate_script failed: {e}")));
                }
            }
        }

        fn start_capture_mode(&mut self, req_id: u64, full_page: bool, after: &str) {
            let Some(wv) = self.active_wv() else { return; };
            let after_s = after.to_string();
            let tid = self.active_tab().id.clone();
            if full_page {
                let after_json = serde_json::to_string(&after_s).unwrap_or_else(|_| "\"studio\"".into());
                let _ = wv.evaluate_script(&format!(
                    "window.__nb && window.__nb.prepareFullPageCapture({req_id}, {after_json});"
                ));
            } else {
                let proxy_cap = self.proxy.clone();
                let src_url = wv.url().unwrap_or_else(|_| self.active_tab().url.clone());
                adblock::capture_cdp_screenshot(
                    wv,
                    adblock::CaptureClip::Viewport,
                    move |res| {
                        let _ = proxy_cap.send_event(AppEvent::CaptureDone {
                            req_id,
                            tab_id: tid,
                            after: after_s,
                            mode: "viewport".to_string(),
                            source_url: src_url,
                            orig_y: None,
                            crop_rect: None,
                            res,
                        });
                    },
                );
            }
        }

        fn start_region_capture(
            &mut self,
            req_id: u64,
            after: &str,
            left: f64,
            top: f64,
            width: f64,
            height: f64,
            vw: f64,
            vh: f64,
        ) {
            let Some(wv) = self.active_wv() else { return; };
            let proxy_cap = self.proxy.clone();
            let after_s = after.to_string();
            let tid = self.active_tab().id.clone();
            let src_url = wv.url().unwrap_or_else(|_| self.active_tab().url.clone());
            adblock::capture_cdp_screenshot(
                wv,
                adblock::CaptureClip::Viewport,
                move |res| {
                    let _ = proxy_cap.send_event(AppEvent::CaptureDone {
                        req_id,
                        tab_id: tid,
                        after: after_s,
                        mode: "region".to_string(),
                        source_url: src_url,
                        orig_y: None,
                        crop_rect: Some((left, top, width, height, vw, vh)),
                        res,
                    });
                },
            );
        }

        fn start_pdf_capture(&mut self) {
            let Some(wv) = self.active_wv() else { return; };
            let proxy_pdf = self.proxy.clone();
            let src_url = wv.url().unwrap_or_else(|_| self.active_tab().url.clone());
            adblock::print_cdp_pdf(wv, move |res| {
                let _ = proxy_pdf.send_event(AppEvent::PdfDone {
                    source_url: src_url,
                    res,
                });
            });
        }

        fn navigate_active_tab(&mut self, target: String) {
            self.ensure_tab_webview(self.active_idx);
            let port = self.daemon_port;
            let same_logical = {
                let tab = self.active_tab();
                tab.nav_stack
                    .get(tab.nav_idx)
                    .map(|e| logical_nav_url(&e.url, port) == logical_nav_url(&target, port))
                    .unwrap_or(false)
            };
            {
                let tab = self.active_tab_mut();
                if same_logical {
                    tab.reloading = true;
                    tab.nav_traversing = false;
                    tab.pending_user_nav = false;
                } else {
                    tab.nav_stack.truncate(tab.nav_idx + 1);
                    tab.nav_stack.push(NavEntry {
                        url: target.clone(),
                        title: display_url_for(&target, port),
                    });
                    tab.nav_idx = tab.nav_stack.len() - 1;
                    tab.pending_user_nav = true;
                    tab.nav_traversing = false;
                    tab.reloading = false;
                    tab.on_error_page = false;
                }
                tab.url = target.clone();
                tab.scroll_y = 0.0;
                tab.loading = true;
            }
            if let Some(wv) = self.active_wv() {
                let _ = wv.load_url(&target);
                let _ = wv.focus();
            }
            self.push_chrome_state();
        }

        fn jump_history_active_tab(&mut self, target_idx: usize) {
            let (entry, cur_idx) = {
                let tab = self.active_tab();
                if target_idx >= tab.nav_stack.len() || target_idx == tab.nav_idx {
                    return;
                }
                (tab.nav_stack[target_idx].clone(), tab.nav_idx)
            };
            let delta = (target_idx as isize) - (cur_idx as isize);
            let can_native = self.active_wv().is_some_and(|wv| {
                (delta < 0 && adblock::webview_can_go_back(wv))
                    || (delta > 0 && adblock::webview_can_go_forward(wv))
            });
            let port = self.daemon_port;
            {
                let tab = self.active_tab_mut();
                tab.nav_idx = target_idx;
                tab.url = entry.url.clone();
                tab.title = entry.title.clone();
                tab.loading = !can_native;
                tab.nav_traversing = true;
                tab.pending_user_nav = false;
                tab.reloading = false;
                tab.on_error_page = extract_error_target_url(&entry.url, port).is_some();
            }
            self.ensure_tab_webview(self.active_idx);
            if let Some(wv) = self.active_wv() {
                if can_native {
                    if delta == -1 {
                        let _ = adblock::webview_go_back(wv);
                    } else if delta == 1 {
                        let _ = adblock::webview_go_forward(wv);
                    } else {
                        let _ = wv.evaluate_script(&format!("window.history.go({delta});"));
                    }
                } else {
                    let _ = wv.load_url(&entry.url);
                }
                let _ = wv.focus();
            }
            self.save_session_now();
            self.push_chrome_state();
        }

        fn go_back_active_tab(&mut self) {
            self.ensure_tab_webview(self.active_idx);
            let port = self.daemon_port;
            let live_wv_url = self
                .active_wv()
                .and_then(|wv| wv.url().ok())
                .unwrap_or_default();
            let err_orig = extract_error_target_url(&live_wv_url, port)
                .or_else(|| extract_error_target_url(&self.active_tab().url, port));
            if self.active_tab().on_error_page || err_orig.is_some() {
                let newtab_u = self.newtab_url.clone();
                let incog_u = self.incognito_url.clone();
                let other_has_home_pin = self
                    .tabs
                    .iter()
                    .enumerate()
                    .any(|(i, t)| i != self.active_idx && t.is_home_pin);
                let en_fb = self.store.settings().language == "en";
                let target_url = {
                    let tab = self.active_tab_mut();
                    if let Some(orig) = err_orig {
                        let cur_i = tab.nav_idx;
                        if let Some(cur_entry) = tab.nav_stack.get_mut(cur_i) {
                            cur_entry.url = orig;
                        }
                    }
                    tab.on_error_page = false;
                    tab.pending_user_nav = false;
                    tab.reloading = false;
                    tab.nav_traversing = true;
                    tab.loading = true;
                    if tab.nav_idx > 0 {
                        tab.nav_idx -= 1;
                        let e = tab.nav_stack[tab.nav_idx].clone();
                        tab.url = e.url.clone();
                        tab.title = e.title;
                        if tab.nav_idx == 0 && e.url == newtab_u && !tab.incognito && !other_has_home_pin {
                            tab.is_home_pin = true;
                        }
                        e.url
                    } else {
                        let fallback = if tab.incognito { incog_u } else { newtab_u.clone() };
                        let fallback_title = if tab.incognito {
                            if en_fb { "Incognito Tab".to_string() } else { "Tab ẩn danh".to_string() }
                        } else if en_fb {
                            "New Tab".to_string()
                        } else {
                            "Tab mới".to_string()
                        };
                        tab.nav_stack = vec![NavEntry {
                            url: fallback.clone(),
                            title: fallback_title.clone(),
                        }];
                        tab.nav_idx = 0;
                        tab.url = fallback.clone();
                        tab.title = fallback_title;
                        if !tab.incognito && !other_has_home_pin {
                            tab.is_home_pin = true;
                        }
                        fallback
                    }
                };
                if let Some(wv) = self.active_wv() {
                    let _ = wv.load_url(&target_url);
                    let _ = wv.focus();
                }
                self.save_session_now();
                self.push_chrome_state();
                return;
            }
            if let Some(wv) = self.active_wv() {
                if adblock::webview_can_go_back(wv) && adblock::webview_go_back(wv) {
                    {
                        let tab = self.active_tab_mut();
                        tab.nav_traversing = true;
                        tab.pending_user_nav = false;
                        tab.reloading = false;
                        if tab.nav_idx > 0 {
                            tab.nav_idx -= 1;
                            if let Some(e) = tab.nav_stack.get(tab.nav_idx) {
                                tab.url = e.url.clone();
                                tab.title = e.title.clone();
                            }
                        }
                    }
                    if let Some(wv2) = self.active_wv() {
                        let _ = wv2.focus();
                    }
                    self.push_chrome_state();
                    return;
                }
            }
            let idx = self.active_tab().nav_idx;
            if idx > 0 {
                self.jump_history_active_tab(idx - 1);
            }
        }

        fn go_forward_active_tab(&mut self) {
            self.ensure_tab_webview(self.active_idx);
            if let Some(wv) = self.active_wv() {
                if adblock::webview_can_go_forward(wv) && adblock::webview_go_forward(wv) {
                    {
                        let tab = self.active_tab_mut();
                        tab.nav_traversing = true;
                        tab.pending_user_nav = false;
                        tab.reloading = false;
                        if tab.nav_idx + 1 < tab.nav_stack.len() {
                            tab.nav_idx += 1;
                            if let Some(e) = tab.nav_stack.get(tab.nav_idx) {
                                tab.url = e.url.clone();
                                tab.title = e.title.clone();
                            }
                        }
                    }
                    if let Some(wv2) = self.active_wv() {
                        let _ = wv2.focus();
                    }
                    self.push_chrome_state();
                    return;
                }
            }
            let (idx, len) = {
                let tab = self.active_tab();
                (tab.nav_idx, tab.nav_stack.len())
            };
            if idx + 1 < len {
                self.jump_history_active_tab(idx + 1);
            }
        }

        fn stop_active_tab_load(&mut self) {
            if let Some(wv) = self.active_wv() {
                adblock::webview_stop(wv);
            }
            let tab = self.active_tab_mut();
            tab.loading = false;
            tab.reloading = false;
            tab.pending_user_nav = false;
            tab.nav_traversing = false;
            self.push_chrome_state();
        }

        fn reload_active_tab(&mut self) {
            self.ensure_tab_webview(self.active_idx);
            let port = self.daemon_port;
            let cur = self
                .active_wv()
                .and_then(|wv| wv.url().ok())
                .unwrap_or_else(|| self.active_tab().url.clone());
            let err_orig = extract_error_target_url(&cur, port).or_else(|| {
                let tab = self.active_tab();
                tab.nav_stack
                    .get(tab.nav_idx)
                    .and_then(|e| extract_error_target_url(&e.url, port))
            });
            {
                let tab = self.active_tab_mut();
                tab.reloading = true;
                tab.nav_traversing = false;
                tab.pending_user_nav = false;
                tab.loading = true;
            }
            if let Some(orig) = err_orig {
                self.active_tab_mut().url = orig.clone();
                if let Some(wv) = self.active_wv() {
                    let _ = wv.load_url(&orig);
                }
            } else if let Some(wv) = self.active_wv() {
                let _ = wv.reload();
            }
            self.push_chrome_state();
        }

        fn show_page_toast(&self, msg: &str) {
            let msg_json = serde_json::to_string(msg).unwrap_or_else(|_| "\"\"".into());
            let script = format!("window.__nb && window.__nb.showToast({msg_json});");
            if let Some(wv) = self.active_wv() {
                let _ = wv.evaluate_script(&script);
            }
            if let Some(ref pid) = self.active_panel_id {
                if let Some(pwv) = self.panel_wvs.get(pid) {
                    let _ = pwv.evaluate_script(&script);
                }
            }
            if let Some(ref peek) = self.peek_session {
                let _ = peek.content_wv.evaluate_script(&script);
            }
        }

        fn effective_overlay_theme(&self, theme_mode: &str) -> String {
            if self.active_tab().incognito {
                "dark".to_string()
            } else if self.effective_is_light(theme_mode) {
                "light".to_string()
            } else {
                "dark".to_string()
            }
        }

        fn effective_is_light(&self, theme_mode: &str) -> bool {
            theme_mode == "light"
                || (theme_mode != "dark" && self.window.theme() == TaoTheme::Light)
        }

        fn sync_live_theme_and_settings(&mut self) {
            let s = self.store.settings();
            let had_active_panel = self.active_panel_id.is_some();
            if !s.show_web_panels && self.active_panel_id.is_some() {
                self.active_panel_id = None;
            }
            if let Some(ref pid) = self.active_panel_id {
                if !s.web_panels.iter().any(|p| &p.id == pid) {
                    self.active_panel_id = None;
                }
            }
            let panel_closed_by_settings = had_active_panel && self.active_panel_id.is_none();
            self.panel_wvs.retain(|k, _| s.web_panels.iter().any(|p| &p.id == k));
            let en_lang = s.language == "en";
            for tab in &mut self.tabs {
                if !tab.incognito && !s.workspaces.iter().any(|w| w.id == tab.workspace) {
                    tab.workspace = storage::default_workspace_id();
                }
                if tab.title == "Tab mới" || tab.title == "New Tab" {
                    tab.title = if en_lang { "New Tab".to_string() } else { "Tab mới".to_string() };
                } else if tab.title == "Tab ẩn danh" || tab.title == "Incognito Tab" {
                    tab.title = if en_lang { "Incognito Tab".to_string() } else { "Tab ẩn danh".to_string() };
                }
            }
            if !s.show_workspaces && self.popover_kind.as_deref() == Some("workspaces") {
                self.close_popover();
            }
            let eff_light = self.effective_is_light(&s.theme_mode);
            self.shield_enabled.store(s.shield_enabled, Ordering::Relaxed);
            self.panel_live_width = (s.web_panel_width as f64).clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH);

            let s_json = serde_json::to_value(&s).unwrap_or_else(|_| json!({}));
            let lang_js = if en_lang { "en" } else { "vi" };
            let live_js = format!(
                "window.__nb_lang='{lang_js}';if(window.__nbApplyLiveSettings){{window.__nbApplyLiveSettings({s_json});}}else if(window.loadState){{window.loadState();}}"
            );

            // 1. Fire visible surfaces FIRST on the exact same VSync frame (chrome + rail + active tab)
            self.push_chrome_state();
            let active_tid = self.tabs.get(self.active_idx).map(|t| t.id.clone());
            if let Some(ref tid) = active_tid {
                if let Some(wv) = self.tab_wvs.get(tid) {
                    let _ = wv.evaluate_script(&live_js);
                }
            }

            // 2. Update WebView2 shared profile color scheme ONCE (on chrome_wv) + Win32 frames
            self.window.set_theme(tao_theme_opt(&s.theme_mode));
            self.popover_win.set_theme(tao_theme_opt(&s.theme_mode));
            adblock::apply_win11_popover_frame(self.popover_win.hwnd() as isize, eff_light);
            adblock::apply_webview_theme(&self.chrome_wv, &s.theme_mode, eff_light, false, false, true);
            adblock::apply_webview_theme(&self.rail_wv, &s.theme_mode, eff_light, false, false, false);
            adblock::apply_webview_theme(&self.popover_wv, &s.theme_mode, eff_light, false, false, false);
            adblock::apply_webview_theme(&self.sidebar_wv, &s.theme_mode, eff_light, false, false, false);
            if let Some(ref sb) = self.split_bar_wv {
                adblock::apply_webview_theme(sb, &s.theme_mode, eff_light, false, false, false);
                if self.active_split_pair().is_some() {
                    self.push_split_bar_state(None);
                }
            }
            if let Some(ref pb) = self.panel_bar_wv {
                adblock::apply_webview_theme(pb, &s.theme_mode, eff_light, false, false, false);
                if let Some(ref pid) = self.active_panel_id {
                    if let Some(cfg_p) = s.web_panels.iter().find(|p| &p.id == pid) {
                        let bar_cfg = json!({
                            "mode": "panel",
                            "id": cfg_p.id,
                            "url": cfg_p.url,
                            "title": cfg_p.title,
                            "theme": self.effective_overlay_theme(&s.theme_mode),
                            "lang": s.language,
                            "width": self.active_panel_width(self.last_valid_win_size.0).round() as u32,
                        });
                        let _ = pb.evaluate_script(&format!("window.__setBar && window.__setBar({bar_cfg});"));
                    }
                }
            }
            for pwv in self.panel_wvs.values() {
                adblock::apply_webview_theme(pwv, &s.theme_mode, eff_light, false, false, false);
            }
            if let Some(ref peek) = self.peek_session {
                adblock::apply_webview_theme(&peek.bar_wv, &s.theme_mode, eff_light, false, false, false);
                adblock::apply_webview_theme(&peek.content_wv, &s.theme_mode, eff_light, false, false, false);
                let bar_cfg = json!({
                    "mode": "peek",
                    "url": peek.url,
                    "title": peek.title,
                    "theme": self.effective_overlay_theme(&s.theme_mode),
                    "lang": s.language,
                });
                let _ = peek.bar_wv.evaluate_script(&format!("window.__setBar && window.__setBar({bar_cfg});"));
            }

            let _ = self.sidebar_wv.evaluate_script(&live_js);
            for pwv in self.panel_wvs.values() {
                let _ = pwv.evaluate_script(&live_js);
            }
            if let Some(ref peek) = self.peek_session {
                let _ = peek.content_wv.evaluate_script(&live_js);
            }
            for tab in &self.tabs {
                if let Some(wv) = self.tab_wvs.get(&tab.id) {
                    adblock::apply_webview_theme(wv, &s.theme_mode, eff_light, tab.incognito, false, false);
                    if active_tid.as_deref() != Some(tab.id.as_str()) {
                        let _ = wv.evaluate_script(&live_js);
                    }
                    if !s.autofill_enabled {
                        let _ = wv.evaluate_script("window.__nb_creds = [];");
                    }
                }
            }
            match self.popover_kind.as_deref() {
                Some("extensions") => self.show_extensions_popover(false),
                Some("downloads") => self.show_downloads_popover(false),
                Some("workspaces") => self.show_workspaces_popover(false),
                Some("recently_closed") => self.show_recently_closed_popover(false),
                Some("omnibox") => {
                    let rows = self.omni_cached_rows.clone();
                    self.render_omnibox_popup(Some(Value::Array(rows)));
                }
                _ => {}
            }
            let cur_geom = (
                s.layout_mode.clone(),
                s.toolbar_density.clone(),
                s.show_bookmarks_bar,
                s.web_panel_width,
            );
            if cur_geom != self.last_layout_geom || panel_closed_by_settings {
                self.last_layout_geom = cur_geom;
                self.sync_visibility_and_bounds();
            }
            self.push_prefs_to_wv();
        }

        fn open_editor_with_capture(&self, b64: &str, width: u32, height: u32, mode: &str) {
            let Some(wv) = self.active_wv() else { return; };
            let s = self.store.settings();
            let data_url = format!("data:image/png;base64,{b64}");
            let cfg = json!({
                "data_url": data_url,
                "width": width,
                "height": height,
                "mode": mode,
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "lang": s.language,
            });
            let _ = wv.evaluate_script(&format!(
                "window.__nb && window.__nb.openCaptureEditor({cfg});"
            ));
            let _ = wv.focus();
        }

        fn save_png_with_dialog_and_toast(&self, png_bytes: &[u8], source_url: String) {
            let ts = storage::now_epoch_ms();
            let default_name = format!("nano-capture-{ts}.png");
            let hwnd = self.window.hwnd();
            if let Some(path) = adblock::show_save_png_dialog(hwnd, &default_name) {
                if std::fs::write(&path, png_bytes).is_ok() {
                    let en = self.store.settings().language == "en";
                    let fname = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or(default_name);
                    let sz = png_bytes.len() as i64;
                    self.store.upsert_download(nano_browse::storage::DownloadEntry {
                        id: format!("dl_cap_{ts}"),
                        file_name: fname.clone(),
                        url: source_url,
                        path: path.to_string_lossy().to_string(),
                        total_bytes: sz,
                        received_bytes: sz,
                        state: "completed".to_string(),
                        started_ms: ts,
                    });
                    self.show_page_toast(&if en {
                        format!("Saved image: {fname}")
                    } else {
                        format!("Đã lưu ảnh: {fname}")
                    });
                    self.push_chrome_state();
                }
            }
        }

        fn remember_last_web_tab(&mut self) {
            if let Some(cur) = self.tabs.get(self.active_idx) {
                if !cur.incognito && !is_internal_dest_url(&cur.url, self.daemon_port) {
                    self.last_web_tab_id = Some(cur.id.clone());
                }
            }
        }

        fn try_return_to_last_web_tab(&mut self) -> bool {
            let active_ws = self.store.settings().active_workspace;
            if let Some(ref tid) = self.last_web_tab_id.clone() {
                if let Some(pos) = self.tabs.iter().position(|t| {
                    &t.id == tid
                        && !is_internal_dest_url(&t.url, self.daemon_port)
                        && (t.incognito || t.workspace == active_ws || active_ws.is_empty())
                }) {
                    if pos != self.active_idx {
                        self.switch_tab_by_index(pos);
                        return true;
                    }
                }
            }
            if let Some(pos) = self.tabs.iter().enumerate().filter(|(i, t)| {
                *i != self.active_idx
                    && !t.incognito
                    && !is_internal_dest_url(&t.url, self.daemon_port)
                    && (t.workspace == active_ws || active_ws.is_empty())
            }).max_by_key(|(_, t)| t.last_active_ms).map(|(i, _)| i) {
                self.switch_tab_by_index(pos);
                return true;
            }
            false
        }

        fn go_home(&mut self) {
            let active_ws = self.store.settings().active_workspace;
            let cur = self.active_tab();
            if !cur.incognito && cur.is_home_pin && cur.url == self.newtab_url {
                if self.try_return_to_last_web_tab() {
                    return;
                }
                return;
            }
            self.remember_last_web_tab();
            if let Some(pos) = self.tabs.iter().position(|t| {
                !t.incognito
                    && t.is_home_pin
                    && t.url == self.newtab_url
                    && (t.workspace == active_ws || active_ws.is_empty())
            }) {
                self.switch_tab_by_index(pos);
                return;
            }
            let nt = self.newtab_url.clone();
            self.open_new_tab(nt, false);
            self.tabs[self.active_idx].is_home_pin = true;
            self.push_chrome_state();
        }

        fn open_internal_hub(&mut self, route: &str) {
            let base = format!("http://127.0.0.1:{}/", self.daemon_port);
            let target = format!("{base}{route}");
            let is_hub_url = |u: &str| {
                if let Some(rest) = u.strip_prefix(&base) {
                    let r = rest.split('?').next().unwrap_or(rest).trim_matches('/');
                    matches!(r, "settings" | "sync" | "history" | "downloads" | "bookmarks" | "performance" | "extensions")
                } else {
                    false
                }
            };
            let cur_url = self.active_tab().url.clone();
            if !self.active_tab().incognito {
                if let Some(rest) = cur_url.strip_prefix(&base) {
                    let cur_r = rest.split('?').next().unwrap_or(rest).trim_matches('/');
                    if cur_r == route && self.try_return_to_last_web_tab() {
                        return;
                    }
                }
            }
            self.remember_last_web_tab();
            if let Some(pos) = self.tabs.iter().position(|t| !t.incognito && is_hub_url(&t.url)) {
                self.switch_tab_by_index(pos);
                let route_json = serde_json::to_string(route).unwrap_or_else(|_| "\"settings\"".into());
                if let Some(wv) = self.active_wv() {
                    let _ = wv.evaluate_script(&format!(
                        "if(window.switchView){{window.switchView({route_json});if(window.loadState)window.loadState();}}else{{location.href='{target}';}}"
                    ));
                }
                self.tabs[pos].url = target;
                self.push_chrome_state();
            } else {
                self.open_new_tab(target, false);
            }
        }

        fn open_settings_section(&mut self, anchor_id: &str) {
            let base = format!("http://127.0.0.1:{}/", self.daemon_port);
            let target = format!("{base}settings?focus={anchor_id}");
            let is_hub_url = |u: &str| {
                if let Some(rest) = u.strip_prefix(&base) {
                    let r = rest.split('?').next().unwrap_or(rest).trim_matches('/');
                    matches!(r, "settings" | "sync" | "history" | "downloads" | "bookmarks" | "performance" | "extensions")
                } else {
                    false
                }
            };
            self.remember_last_web_tab();
            let anchor_json = serde_json::to_string(anchor_id).unwrap_or_else(|_| "\"\"".into());
            if let Some(pos) = self.tabs.iter().position(|t| !t.incognito && is_hub_url(&t.url)) {
                self.switch_tab_by_index(pos);
                if let Some(wv) = self.active_wv() {
                    let _ = wv.evaluate_script(&format!(
                        "if(window.switchView){{window.switchView('settings');if(window.loadState)window.loadState();if(window.__focusSettingsAnchor)window.__focusSettingsAnchor({anchor_json});}}else{{location.href='{target}';}}"
                    ));
                }
                self.tabs[pos].url = format!("{base}settings");
                self.push_chrome_state();
            } else {
                self.open_new_tab(target, false);
            }
        }

        fn open_glass_menu(
            &self,
            menu_id: &str,
            x: Option<f64>,
            right: Option<f64>,
            items: Value,
            extra: Value,
        ) {
            let wv_opt = if let Some((ref left_id, ref right_id)) = self.active_split_pair() {
                if x.is_some() && right.is_none() {
                    self.tab_wvs.get(left_id).or_else(|| self.active_wv())
                } else if right.is_some() {
                    self.tab_wvs.get(right_id).or_else(|| self.active_wv())
                } else {
                    self.active_wv()
                }
            } else {
                self.active_wv()
            };
            let Some(wv) = wv_opt else { return; };
            let s = self.store.settings();
            let mut cfg = serde_json::Map::new();
            cfg.insert("menu_id".to_string(), json!(menu_id));
            cfg.insert("theme".to_string(), json!(self.effective_overlay_theme(&s.theme_mode)));
            cfg.insert("y".to_string(), json!(6.0));
            cfg.insert("items".to_string(), items);
            cfg.insert("extra".to_string(), extra);
            if let Some(xv) = x {
                cfg.insert("x".to_string(), json!(xv));
            }
            if let Some(rv) = right {
                cfg.insert("right".to_string(), json!(rv));
            }
            let cfg_val = Value::Object(cfg);
            let _ = wv.evaluate_script(&format!(
                "window.__nb && (window.__nb.hideChromeTip(), window.__nb.showMenu({cfg_val}));"
            ));
            let _ = wv.focus();
        }

        fn open_capture_overlay(&self) {
            let Some(wv) = self.active_wv() else { return; };
            let s = self.store.settings();
            let cfg = json!({
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "lang": s.language,
            });
            let _ = wv.evaluate_script(&format!(
                "window.__nb && window.__nb.openCaptureOverlay({cfg});"
            ));
            let _ = wv.focus();
        }

        fn show_popover_at(&self, logical_x: f64, logical_y: f64, logical_w: f64, logical_h: f64) {
            let pop_is_light =
                self.effective_overlay_theme(&self.store.settings().theme_mode) == "light";
            adblock::apply_win11_popover_frame(self.popover_win.hwnd() as isize, pop_is_light);
            let sf = self.window.scale_factor();
            adblock::show_owned_popover(
                self.window.hwnd() as isize,
                self.popover_win.hwnd() as isize,
                (logical_x * sf).round() as i32,
                (logical_y * sf).round() as i32,
                (logical_w * sf).round() as i32,
                (logical_h * sf).round() as i32,
            );
        }

        fn close_popover(&mut self) {
            if self.popover_kind.take().is_some() {
                adblock::hide_owned_popover(self.popover_win.hwnd() as isize);
                let _ = self
                    .popover_wv
                    .evaluate_script("window.__onPopoverHidden && window.__onPopoverHidden();");
            }
        }

        fn hide_tooltip_popover(&mut self) {
            match self.popover_kind.as_deref() {
                Some("tooltip") => self.close_popover(),
                Some("tab_tip") => {
                    if !adblock::is_cursor_or_focus_in_popover(self.popover_win.hwnd() as isize) {
                        self.close_popover();
                    }
                }
                _ => {}
            }
        }

        fn show_tab_tip_popover(&mut self, msg: &Value) {
            if matches!(
                self.popover_kind.as_deref(),
                Some("omnibox" | "downloads" | "extensions" | "workspaces" | "recently_closed" | "split_picker")
            ) || self.ext_popup.is_some()
            {
                return;
            }
            let tab_id = msg["tab_id"].as_str().unwrap_or("").trim();
            if tab_id.is_empty() {
                self.hide_tooltip_popover();
                return;
            }
            let raw_title = msg["title"].as_str().unwrap_or("Tab").trim();
            let raw_host = msg["host"].as_str().unwrap_or("").trim();
            let can_close = msg["can_close"].as_bool().unwrap_or(true);
            let pinned = msg["pinned"].as_bool().unwrap_or(false);
            let audio = msg["audio"].as_bool().unwrap_or(false);
            let muted = msg["muted"].as_bool().unwrap_or(false);
            let ry = msg["y"].as_f64().unwrap_or(0.0);
            let rh = msg["h"].as_f64().unwrap_or(36.0);

            let title_clean: String = if raw_title.chars().count() > 28 {
                let mut s: String = raw_title.chars().take(27).collect();
                s.push('…');
                s
            } else {
                raw_title.to_string()
            };
            let show_host = !raw_host.is_empty()
                && raw_host.to_ascii_lowercase() != raw_title.to_ascii_lowercase();
            let host_clean: String = if show_host {
                if raw_host.chars().count() > 18 {
                    let mut s: String = raw_host.chars().take(17).collect();
                    s.push('…');
                    s
                } else {
                    raw_host.to_string()
                }
            } else {
                String::new()
            };

            let title_w = (title_clean.chars().count() as f64) * 7.5;
            let host_w = if host_clean.is_empty() {
                0.0
            } else {
                (host_clean.chars().count() as f64) * 6.9 + 14.0
            };
            let acts_w = (if audio { 30.0 } else { 0.0 }) + (if can_close { 30.0 } else { 0.0 });
            let tip_w = (title_w + host_w + acts_w + 28.0).clamp(112.0, 360.0);
            let tip_h = 36.0;

            let (win_w, win_h) = self.last_valid_win_size;
            let inset = self.current_inset();
            let chrome_h = self.chrome_height();
            let tip_x = (inset + 64.0).min((win_w - inset - tip_w - 8.0).max(inset + 64.0));
            let tip_y = (inset + chrome_h + ry + rh * 0.5 - tip_h * 0.5)
                .clamp(inset + 6.0, (win_h - inset - tip_h - 6.0).max(inset + 6.0));

            let s = self.store.settings();
            let cfg = json!({
                "mode": "tab_tip",
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
                "tab_id": tab_id,
                "title": title_clean,
                "host": host_clean,
                "can_close": can_close,
                "pinned": pinned,
                "audio": audio,
                "muted": muted,
            });
            self.popover_kind = Some("tab_tip".to_string());
            let _ = self.popover_wv.evaluate_script(&format!(
                "window.__showPopover && window.__showPopover({cfg});"
            ));
            self.show_popover_at(tip_x, tip_y, tip_w, tip_h);
        }

        fn show_tooltip_popover(
            &mut self,
            source: &str,
            raw_text: &str,
            rx: f64,
            ry: f64,
            rw: f64,
            rh: f64,
        ) {
            if matches!(
                self.popover_kind.as_deref(),
                Some("omnibox" | "downloads" | "extensions" | "workspaces" | "recently_closed" | "split_picker")
            ) || self.ext_popup.is_some()
            {
                return;
            }
            let trimmed = raw_text.trim();
            if trimmed.is_empty() {
                self.hide_tooltip_popover();
                return;
            }
            let (label_part, kbd_part): (&str, Option<&str>) =
                if let Some(open) = trimmed.rfind('(') {
                    if trimmed.ends_with(')') && open > 0 {
                        let inner = trimmed[open + 1..trimmed.len() - 1].trim();
                        let inner_len = inner.chars().count();
                        if (2..=18).contains(&inner_len)
                            && inner.chars().all(|c| {
                                c.is_ascii_alphanumeric()
                                    || matches!(c, '+' | ',' | ' ' | '/' | '-' | '←' | '→' | '↑' | '↓')
                            })
                        {
                            (trimmed[..open].trim(), Some(inner))
                        } else {
                            (trimmed, None)
                        }
                    } else {
                        (trimmed, None)
                    }
                } else {
                    (trimmed, None)
                };

            let label_clean: String = if label_part.chars().count() > 44 {
                let mut s: String = label_part.chars().take(43).collect();
                s.push('…');
                s
            } else {
                label_part.to_string()
            };
            let display_text = if let Some(kbd) = kbd_part {
                format!("{label_clean} ({kbd})")
            } else {
                label_clean.clone()
            };

            let label_chars = label_clean.chars().count() as f64;
            let kbd_extra = kbd_part
                .map(|k| (k.chars().count() as f64) * 7.6 + 22.0)
                .unwrap_or(0.0);
            let tip_w = (label_chars * 7.4 + kbd_extra + 26.0).clamp(60.0, 356.0);
            let tip_h = 32.0;

            let (win_w, win_h) = self.last_valid_win_size;
            let inset = self.current_inset();
            let chrome_h = self.chrome_height();
            let (tip_x, tip_y) = if source == "rail" {
                let x = (inset + rx + rw + 8.0)
                    .clamp(inset + 62.0, (win_w - inset - tip_w - 8.0).max(inset + 62.0));
                let y = (inset + chrome_h + ry + rh * 0.5 - tip_h * 0.5)
                    .clamp(inset + 6.0, (win_h - inset - tip_h - 6.0).max(inset + 6.0));
                (x, y)
            } else if source == "panel_bar" {
                let rail_w = self.rail_width_for(win_w);
                let x = (inset + rail_w + 4.0 + rx + rw * 0.5 - tip_w * 0.5)
                    .clamp(inset + 8.0, (win_w - inset - tip_w - 8.0).max(inset + 8.0));
                let y = (inset + chrome_h + 6.0 + ry + rh + 6.0)
                    .clamp(inset + chrome_h + 4.0, (win_h - inset - tip_h - 6.0).max(inset + chrome_h + 4.0));
                (x, y)
            } else if source == "split_bar" {
                let rail_w = self.rail_width_for(win_w);
                let x = (inset + rail_w + rx + rw * 0.5 - tip_w * 0.5)
                    .clamp(inset + 8.0, (win_w - inset - tip_w - 8.0).max(inset + 8.0));
                let y = (inset + chrome_h + ry + rh + 6.0)
                    .clamp(inset + chrome_h + 4.0, (win_h - inset - tip_h - 6.0).max(inset + chrome_h + 4.0));
                (x, y)
            } else if source == "peek" {
                let w = (win_w - inset * 2.0).max(320.0);
                let h = (win_h - inset * 2.0).max(200.0);
                let body_h = (h - chrome_h).max(40.0);
                let rail_w = self.rail_width_for(win_w);
                let sb_w = if self.sidebar_open && (w - rail_w) > 580.0 {
                    SIDEBAR_WIDTH
                } else {
                    0.0
                };
                let frame_pad = if rail_w > 0.0 { SPATIAL_FRAME_PAD } else { 0.0 };
                let content_w = (w - rail_w - sb_w - frame_pad).max(200.0);
                let content_h = (body_h - frame_pad).max(40.0);
                let pw = (content_w * 0.78).clamp(480.0, 960.0).min((content_w - 24.0).max(300.0));
                let ph = (content_h * 0.84).clamp(360.0, 820.0).min((content_h - 24.0).max(240.0));
                let px = inset + rail_w + ((content_w - pw) / 2.0).max(8.0);
                let py = inset + chrome_h + ((content_h - ph) / 2.0).max(8.0);
                let x = (px + rx + rw * 0.5 - tip_w * 0.5)
                    .clamp(inset + 8.0, (win_w - inset - tip_w - 8.0).max(inset + 8.0));
                let y = (py + ry + rh + 6.0)
                    .clamp(inset + chrome_h + 4.0, (win_h - inset - tip_h - 6.0).max(inset + chrome_h + 4.0));
                (x, y)
            } else {
                let x = (inset + rx + rw * 0.5 - tip_w * 0.5)
                    .clamp(inset + 8.0, (win_w - inset - tip_w - 8.0).max(inset + 8.0));
                let y = (inset + ry + rh + 6.0).max(inset + chrome_h + 4.0);
                (x, y)
            };

            let s = self.store.settings();
            let cfg = json!({
                "mode": "tooltip",
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
                "text": display_text,
            });
            self.popover_kind = Some("tooltip".to_string());
            let _ = self.popover_wv.evaluate_script(&format!(
                "window.__showPopover && window.__showPopover({cfg});"
            ));
            self.show_popover_at(tip_x, tip_y, tip_w, tip_h);
        }

        fn dismiss_active_popovers(&mut self) {
            self.close_popover();
            if let Some(wv) = self.active_wv() {
                let _ = wv.evaluate_script(
                    "window.__nb && (window.__nb.closeMenu(), window.__nb.closeOmniPopup(), window.__nb.closeDownloadsPopover(), window.__nb.closeExtensionsPopover(), window.__nb.closeBookmarkEditor(), window.__nb.hideChromeTip());",
                );
            }
        }

        fn close_ext_popup(&mut self) {
            self.close_popover();
            if self.ext_popup.take().is_some() {
                self.push_chrome_state();
            }
        }

        fn open_tab_with_options(&mut self, url: String, incognito: bool, adjacent: bool, switch_to: bool) {
            let now = storage::now_epoch_ms();
            if switch_to {
                self.remember_last_web_tab();
                self.close_link_peek();
                self.close_ext_popup();
                self.dismiss_active_popovers();
                if let Some(prev) = self.tabs.get_mut(self.active_idx) {
                    prev.last_active_ms = now;
                }
            }
            self.last_tab_open_ms = now;
            let personal_ws = {
                let w = self.store.settings().active_workspace;
                w.trim().is_empty() || w == "personal"
            };
            let spare = if url == self.newtab_url && !incognito && personal_ws { self.spare_tab.take() } else { None };
            let id = match &spare {
                Some((sid, _)) => sid.clone(),
                None => {
                    let i = format!("t{}", self.next_tab_seq);
                    self.next_tab_seq += 1;
                    i
                }
            };
            let is_nt_focus = url == self.newtab_url || url == self.incognito_url;
            let en_nt = self.store.settings().language == "en";
            let title = if incognito && url == self.incognito_url {
                if en_nt { "Incognito Tab".to_string() } else { "Tab ẩn danh".to_string() }
            } else if url == self.newtab_url {
                if en_nt { "New Tab".to_string() } else { "Tab mới".to_string() }
            } else {
                display_url_for(&url, self.daemon_port)
            };
            let mut tab = BrowserTab::new(
                id,
                url,
                title,
                true,
                incognito,
            );
            let cur_ws = self.store.settings().active_workspace;
            tab.workspace = if cur_ws.trim().is_empty() {
                "personal".to_string()
            } else {
                cur_ws
            };
            let insert_idx = if adjacent {
                (self.active_idx + 1).min(self.tabs.len())
            } else {
                self.tabs.len()
            };
            self.tabs.insert(insert_idx, tab);
            if let Some((sid, wv)) = spare {
                if (self.zoom - 1.0).abs() > 0.01 {
                    let _ = wv.zoom(self.zoom);
                }
                let _ = wv.set_memory_usage_level(MemoryUsageLevel::Normal);
                // refresh shortcuts/recent/clock prepared earlier
                let _ = wv.evaluate_script("try{typeof loadState==='function'&&loadState();typeof updateClock==='function'&&updateClock();}catch(_){}");
                self.tab_wvs.insert(sid, wv);
                self.tabs[insert_idx].loading = false;
            }
            if switch_to {
                self.active_idx = insert_idx;
                // Push rail/chrome state BEFORE synchronous WebView2 creation so tab-enter animation runs at 0ms
                self.push_chrome_state();
                self.sync_visibility_and_bounds();
                if let Some(wv) = self.active_wv() {
                    let _ = wv.focus();
                    if is_nt_focus {
                        let _ = wv.evaluate_script(
                            "setTimeout(()=>{const q=document.getElementById('q');if(q){q.focus();q.select();}},60);"
                        );
                    }
                }
            } else {
                if insert_idx <= self.active_idx {
                    self.active_idx += 1;
                }
                self.push_chrome_state();
                self.ensure_tab_webview(insert_idx);
            }
            self.save_session_now();
        }

        fn open_new_tab(&mut self, url: String, incognito: bool) {
            self.open_tab_with_options(url, incognito, false, true);
        }

        fn switch_tab_by_index(&mut self, pos: usize) {
            if pos < self.tabs.len() && pos != self.active_idx {
                self.remember_last_web_tab();
                self.close_link_peek();
                self.dismiss_active_popovers();
                let now = storage::now_epoch_ms();
                self.tabs[self.active_idx].last_active_ms = now;
                self.active_idx = pos;
                self.tabs[pos].hibernated = false;
                self.tabs[pos].last_active_ms = now;
                // Push rail/chrome highlight FIRST for 0ms instant tab-switch feedback
                self.push_chrome_state();
                self.sync_visibility_and_bounds();
                if let Some(wv) = self.active_wv() {
                    adblock::set_webview_muted(wv, self.tabs[pos].muted);
                    let _ = wv.focus();
                }
                self.save_session_now();
            }
        }

        fn switch_tab(&mut self, id: &str) {
            self.close_ext_popup();
            if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
                self.switch_tab_by_index(pos);
            }
        }

        fn push_prefs_to_wv(&self) {
            let s = self.store.settings();
            let shield = self.shield_enabled.load(Ordering::Relaxed);
            let cfg = json!({
                "shield": shield,
                "theme": s.theme_mode,
                "lang": s.language,
                "accent": s.accent_color,
                "ai_cursor": s.ai_cursor_visual,
                "selection_bar": s.selection_bar_enabled,
                "video_dl_btn": s.video_dl_btn_enabled,
                "network_boost": s.network_boost,
            });
            let script = format!("window.__nb && window.__nb.setPrefs({cfg});");
            for wv in self.tab_wvs.values() {
                let _ = wv.evaluate_script(&script);
            }
            for wv in self.panel_wvs.values() {
                let _ = wv.evaluate_script(&script);
            }
        }

        fn show_workspaces_popover(&mut self, toggle: bool) {
            if toggle && self.popover_kind.as_deref() == Some("workspaces") {
                self.close_popover();
                return;
            }
            self.ext_popup = None;
            let s = self.store.settings();
            let (win_w, win_h) = self.last_valid_win_size;
            let inset = self.current_inset();
            let chrome_h = self.chrome_height();
            let rail_w = self.rail_width_for(win_w);
            let items: Vec<Value> = s
                .workspaces
                .iter()
                .map(|ws| {
                    let cnt = self
                        .tabs
                        .iter()
                        .filter(|t| {
                            !t.incognito
                                && !is_internal_dest_url(&t.url, self.daemon_port)
                                && t.workspace == ws.id
                        })
                        .count();
                    json!({
                        "id": ws.id,
                        "name": ws.name,
                        "color": ws.color,
                        "tab_count": cnt,
                    })
                })
                .collect();
            let pop_w = 304.0f64.min((win_w - 24.0).max(240.0));
            let pop_h = (116.0 + items.len() as f64 * 42.0).clamp(180.0, (win_h - chrome_h - 36.0).max(200.0));
            let pop_x = (inset + rail_w + 6.0).min((win_w - inset - pop_w - 8.0).max(inset + 8.0));
            let pop_y = (inset + chrome_h + 70.0).min((win_h - inset - pop_h - 14.0).max(inset + chrome_h + 8.0));
            let cfg = json!({
                "mode": "workspaces",
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
                "active_id": s.active_workspace,
                "items": items,
            });
            self.popover_kind = Some("workspaces".to_string());
            let _ = self.popover_wv.evaluate_script(&format!(
                "window.__showPopover && window.__showPopover({cfg});"
            ));
            self.show_popover_at(pop_x, pop_y, pop_w, pop_h);
        }

        fn switch_workspace(&mut self, ws_id: &str) {
            let target = ws_id.trim();
            if target.is_empty() {
                return;
            }
            let mut s = self.store.settings();
            if !s.workspaces.iter().any(|w| w.id == target) {
                return;
            }
            s.active_workspace = target.to_string();
            self.store.update_settings(s);
            self.close_popover();
            self.close_link_peek();
            let best_pos = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| !t.incognito && t.workspace == target)
                .max_by_key(|(_, t)| (!is_internal_dest_url(&t.url, self.daemon_port), t.last_active_ms))
                .map(|(i, _)| i);
            if let Some(pos) = best_pos {
                if pos != self.active_idx {
                    self.switch_tab_by_index(pos);
                } else {
                    self.push_chrome_state();
                }
            } else {
                let nt = self.newtab_url.clone();
                self.open_new_tab(nt, false);
                self.tabs[self.active_idx].is_home_pin = true;
                self.push_chrome_state();
            }
        }

        fn create_workspace(&mut self, raw_name: &str) {
            let name = raw_name.trim().chars().take(22).collect::<String>();
            if name.is_empty() {
                return;
            }
            let mut s = self.store.settings();
            let mut slug: String = name
                .to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            slug = slug.trim_matches('_').to_string();
            let ws_id = if slug.is_empty() || s.workspaces.iter().any(|w| w.id == slug) {
                format!("ws_{}", storage::now_epoch_ms() % 100000)
            } else {
                slug
            };
            const PALETTE: &[&str] = &["#38bdf8", "#a78bfa", "#34d399", "#f59e0b", "#f472b6", "#22d3ee"];
            let color = PALETTE[s.workspaces.len() % PALETTE.len()].to_string();
            s.workspaces.push(WorkspaceConfig {
                id: ws_id.clone(),
                name,
                color,
            });
            s.active_workspace = ws_id.clone();
            self.store.update_settings(s);
            self.switch_workspace(&ws_id);
        }

        fn delete_workspace(&mut self, ws_id: &str) {
            let target = ws_id.trim();
            if target.is_empty() || target == "personal" {
                return;
            }
            let mut s = self.store.settings();
            let before = s.workspaces.len();
            s.workspaces.retain(|w| w.id != target);
            if s.workspaces.len() == before {
                return;
            }
            for tab in &mut self.tabs {
                if tab.workspace == target {
                    tab.workspace = storage::default_workspace_id();
                }
            }
            let was_active = s.active_workspace == target;
            if was_active {
                s.active_workspace = storage::default_workspace_id();
            }
            self.store.update_settings(s);
            self.save_session_now();
            self.push_chrome_state();
            if self.popover_kind.as_deref() == Some("workspaces") {
                self.show_workspaces_popover(false);
            }
            let en = self.store.settings().language == "en";
            self.show_page_toast(if en {
                "Workspace removed — tabs moved to Personal"
            } else {
                "Đã xoá không gian — các tab đã chuyển về Cá nhân"
            });
        }

        fn show_recently_closed_popover(&mut self, toggle: bool) {
            if toggle && self.popover_kind.as_deref() == Some("recently_closed") {
                self.close_popover();
                return;
            }
            self.ext_popup = None;
            let s = self.store.settings();
            let (win_w, win_h) = self.last_valid_win_size;
            let inset = self.current_inset();
            let chrome_h = self.chrome_height();
            let rail_w = self.rail_width_for(win_w);
            let items: Vec<Value> = self
                .closed_tabs
                .iter()
                .rev()
                .take(15)
                .map(|e| {
                    let host = favicon_host_for(&e.url);
                    json!({
                        "url": e.url,
                        "title": e.title,
                        "host": host,
                        "favicon": host,
                        "workspace": e.workspace,
                        "closed_ms": e.closed_ms,
                    })
                })
                .collect();
            let pop_w = 356.0f64.min((win_w - 24.0).max(260.0));
            let pop_h = (128.0 + items.len().max(1) as f64 * 38.0)
                .clamp(196.0, (win_h - chrome_h - 36.0).min(430.0).max(220.0));
            let pop_x = (inset + rail_w + 6.0).min((win_w - inset - pop_w - 8.0).max(inset + 8.0));
            let pop_y = (inset + chrome_h + 10.0).min((win_h - inset - pop_h - 14.0).max(inset + chrome_h + 8.0));
            let cfg = json!({
                "mode": "recently_closed",
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
                "items": items,
            });
            self.popover_kind = Some("recently_closed".to_string());
            let _ = self.popover_wv.evaluate_script(&format!(
                "window.__showPopover && window.__showPopover({cfg});"
            ));
            self.show_popover_at(pop_x, pop_y, pop_w, pop_h);
        }

        fn reopen_closed_at(&mut self, rev_index: usize) {
            if self.closed_tabs.is_empty() {
                return;
            }
            let len = self.closed_tabs.len();
            let actual_idx = len.saturating_sub(1).saturating_sub(rev_index.min(len - 1));
            let entry = self.closed_tabs.remove(actual_idx);
            self.close_popover();
            if !entry.workspace.is_empty() && entry.workspace != self.store.settings().active_workspace {
                let mut s = self.store.settings();
                if s.workspaces.iter().any(|w| w.id == entry.workspace) {
                    s.active_workspace = entry.workspace.clone();
                    self.store.update_settings(s);
                }
            }
            self.open_new_tab(entry.url, false);
        }

        fn close_link_peek(&mut self) {
            if self.peek_session.take().is_some() {
                if let Some(wv) = self.active_wv() {
                    let _ = wv.evaluate_script("window.__nb && window.__nb.setPeekBackdrop(false);");
                    let _ = wv.focus();
                }
            }
        }

        fn open_link_peek(&mut self, url: String, title: String) {
            let trimmed = url.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            self.close_popover();
            self.close_ext_popup();
            self.close_link_peek();

            let s = self.store.settings();
            let eff_light = self.effective_is_light(&s.theme_mode);
            let bg_color = if eff_light {
                (244, 248, 248, 255)
            } else {
                (23, 34, 39, 255)
            };
            let (_, _, ct, _) = self.current_content_rects();
            let dummy_rect = Rect {
                position: ct.position,
                size: LogicalSize::new(640.0, 480.0).into(),
            };
            let px_bar = self.proxy.clone();
            let px_ak1 = self.proxy.clone();
            let init_cfg = json!({
                "mode": "peek",
                "url": trimmed,
                "title": if title.trim().is_empty() { display_url_for(&trimmed, self.daemon_port) } else { title.clone() },
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "lang": s.language,
            });
            let init_js = format!("window.addEventListener('DOMContentLoaded', () => {{ window.__setBar && window.__setBar({init_cfg}); }});");
            let bar_wv = match WebViewBuilder::new_with_web_context(&mut self._web_context)
                .with_bounds(dummy_rect)
                .with_html(inject_embedded_fonts(PEEK_HTML))
                .with_initialization_script(&init_js)
                .with_theme(wry_theme_opt(&s.theme_mode))
                .with_background_color(bg_color)
                .with_browser_extensions_enabled(!is_hidden_mode())
                .with_browser_accelerator_keys(false)
                .with_additional_browser_args(&self.browser_args)
                .with_ipc_handler(move |req| {
                    let _ = px_bar.send_event(AppEvent::PeekIpc(req.body().to_string()));
                })
                .build_as_child(&self.window)
            {
                Ok(w) => w,
                Err(_) => return,
            };
            adblock::install_accelerator_keys(&bar_wv, move |act| {
                let _ = px_ak1.send_event(AppEvent::Shortcut(act));
            });

            let ws_id = self.active_tab().workspace.clone();
            let incog = self.active_tab().incognito;
            let ctx_opt = if incog {
                None
            } else if !ws_id.is_empty() && ws_id != "personal" {
                let ws_dir = self.prof_dir.join("workspaces").join(&ws_id);
                let _ = std::fs::create_dir_all(&ws_dir);
                Some(
                    self.extra_web_contexts
                        .entry(ws_id)
                        .or_insert_with(|| WebContext::new(Some(ws_dir))),
                )
            } else {
                Some(&mut self._web_context)
            };
            let content_wv = match build_content_webview(
                "peek".to_string(),
                &self.window,
                ctx_opt,
                dummy_rect,
                &trimmed,
                incog,
                true,
                &self.browser_args,
                Arc::clone(&self.store),
                Arc::clone(&self.shield_enabled),
                Arc::clone(&self.blocked_count),
                self.proxy.clone(),
            ) {
                Ok(w) => w,
                Err(_) => return,
            };

            if let Some(wv) = self.active_wv() {
                let _ = wv.evaluate_script("window.__nb && window.__nb.setPeekBackdrop(true);");
            }
            self.peek_session = Some(PeekSession {
                url: trimmed,
                title,
                bar_wv,
                content_wv,
            });
            self.sync_visibility_and_bounds();
            if let Some(ref p) = self.peek_session {
                let _ = p.content_wv.focus();
            }
        }

        fn promote_link_peek(&mut self) {
            if let Some(peek) = self.peek_session.take() {
                let target = peek
                    .content_wv
                    .url()
                    .ok()
                    .filter(|u| !u.is_empty() && u != "about:blank")
                    .unwrap_or(peek.url);
                if let Some(wv) = self.active_wv() {
                    let _ = wv.evaluate_script("window.__nb && window.__nb.setPeekBackdrop(false);");
                }
                let incog = self.active_tab().incognito;
                self.open_tab_with_options(target, incog, true, true);
            }
        }

        fn reload_link_peek(&self) {
            if let Some(ref peek) = self.peek_session {
                let _ = peek.content_wv.reload();
            }
        }

        fn close_web_panel(&mut self) {
            if self.active_panel_id.take().is_some() {
                self.panel_anim = None;
                self.panel_offset_x = 0.0;
                self.sync_visibility_and_bounds();
                self.push_chrome_state();
            }
        }

        fn toggle_web_panel(&mut self, id: &str) {
            if self.active_panel_id.as_deref() == Some(id) {
                self.close_web_panel();
                return;
            }
            let s = self.store.settings();
            let Some(cfg_p) = s.web_panels.iter().find(|p| p.id == id).cloned() else {
                return;
            };
            self.close_popover();
            self.close_ext_popup();
            let eff_light = self.effective_is_light(&s.theme_mode);
            let bg_color = if eff_light {
                (244, 248, 248, 255)
            } else {
                (23, 34, 39, 255)
            };
            let dummy_rect = Rect {
                position: LogicalPosition::new(82.0, 60.0).into(),
                size: LogicalSize::new(PANEL_DEFAULT_WIDTH, 520.0).into(),
            };
            if self.panel_bar_wv.is_none() {
                let px_bar = self.proxy.clone();
                let px_ak = self.proxy.clone();
                if let Ok(bwv) = WebViewBuilder::new_with_web_context(&mut self._web_context)
                    .with_bounds(dummy_rect)
                    .with_html(inject_embedded_fonts(PEEK_HTML))
                    .with_theme(wry_theme_opt(&s.theme_mode))
                    .with_background_color(bg_color)
                    .with_browser_extensions_enabled(!is_hidden_mode())
                    .with_browser_accelerator_keys(false)
                    .with_additional_browser_args(&self.browser_args)
                    .with_ipc_handler(move |req| {
                        let _ = px_bar.send_event(AppEvent::PanelBarIpc(req.body().to_string()));
                    })
                    .build_as_child(&self.window)
                {
                    adblock::install_accelerator_keys(&bwv, move |act| {
                        let _ = px_ak.send_event(AppEvent::Shortcut(act));
                    });
                    self.panel_bar_wv = Some(bwv);
                }
            }
            if !self.panel_wvs.contains_key(&cfg_p.id) {
                if let Ok(pwv) = build_content_webview(
                    format!("panel:{}", cfg_p.id),
                    &self.window,
                    Some(&mut self._web_context),
                    dummy_rect,
                    &cfg_p.url,
                    false,
                    true,
                    &self.browser_args,
                    Arc::clone(&self.store),
                    Arc::clone(&self.shield_enabled),
                    Arc::clone(&self.blocked_count),
                    self.proxy.clone(),
                ) {
                    self.panel_wvs.insert(cfg_p.id.clone(), pwv);
                }
            }
            self.active_panel_id = Some(cfg_p.id.clone());
            self.panel_anim = None;
            self.panel_offset_x = 0.0;
            if let Some(ref bwv) = self.panel_bar_wv {
                let bar_cfg = json!({
                    "mode": "panel",
                    "id": cfg_p.id,
                    "url": cfg_p.url,
                    "title": cfg_p.title,
                    "theme": self.effective_overlay_theme(&s.theme_mode),
                    "lang": s.language,
                    "width": self.active_panel_width(self.last_valid_win_size.0).round() as u32,
                });
                let _ = bwv.evaluate_script(&format!(
                    "if(window.__setBar){{window.__setBar({bar_cfg});}}else{{setTimeout(()=>window.__setBar&&window.__setBar({bar_cfg}),120);}}"
                ));
            }
            self.sync_visibility_and_bounds();
            self.push_chrome_state();
        }

        fn sync_overlay_bar_meta(
            &mut self,
            tab_id: &str,
            title_opt: Option<&str>,
            url_opt: Option<&str>,
        ) {
            let s = self.store.settings();
            if let Some(pid) = tab_id.strip_prefix("panel:") {
                if self.active_panel_id.as_deref() != Some(pid) {
                    return;
                }
                let live_url = url_opt
                    .map(str::trim)
                    .filter(|u| !u.is_empty() && *u != "about:blank")
                    .map(ToString::to_string)
                    .or_else(|| {
                        self.panel_wvs
                            .get(pid)
                            .and_then(|w| w.url().ok())
                            .filter(|u| !u.is_empty() && u != "about:blank")
                    })
                    .or_else(|| {
                        s.web_panels
                            .iter()
                            .find(|p| p.id == pid)
                            .map(|p| p.url.clone())
                    })
                    .unwrap_or_default();
                let fallback_title = s
                    .web_panels
                    .iter()
                    .find(|p| p.id == pid)
                    .map(|p| p.title.clone())
                    .unwrap_or_else(|| display_url_for(&live_url, self.daemon_port));
                let eff_title = title_opt
                    .map(str::trim)
                    .filter(|t| !t.is_empty() && *t != "__nb_ipc_wake__")
                    .map(ToString::to_string)
                    .unwrap_or(fallback_title);
                if let Some(ref bwv) = self.panel_bar_wv {
                    let bar_cfg = json!({
                        "mode": "panel",
                        "id": pid,
                        "url": live_url,
                        "title": eff_title,
                        "theme": self.effective_overlay_theme(&s.theme_mode),
                        "lang": s.language,
                        "width": self.active_panel_width(self.last_valid_win_size.0).round() as u32,
                    });
                    let _ = bwv.evaluate_script(&format!(
                        "window.__setBar && window.__setBar({bar_cfg});"
                    ));
                }
            } else if tab_id == "peek" {
                let theme_str = self.effective_overlay_theme(&s.theme_mode);
                if let Some(ref mut peek) = self.peek_session {
                    if let Some(u) = url_opt
                        .map(str::trim)
                        .filter(|u| !u.is_empty() && *u != "about:blank")
                    {
                        peek.url = u.to_string();
                    } else if let Ok(live_u) = peek.content_wv.url() {
                        if !live_u.is_empty() && live_u != "about:blank" {
                            peek.url = live_u;
                        }
                    }
                    if let Some(t) = title_opt
                        .map(str::trim)
                        .filter(|t| !t.is_empty() && *t != "__nb_ipc_wake__")
                    {
                        peek.title = t.to_string();
                    }
                    let bar_cfg = json!({
                        "mode": "peek",
                        "url": peek.url,
                        "title": peek.title,
                        "theme": theme_str,
                        "lang": s.language,
                    });
                    let _ = peek.bar_wv.evaluate_script(&format!(
                        "window.__setBar && window.__setBar({bar_cfg});"
                    ));
                }
            }
        }

        fn promote_web_panel(&mut self) {
            let Some(pid) = self.active_panel_id.clone() else {
                return;
            };
            let url = self
                .panel_wvs
                .get(&pid)
                .and_then(|w| w.url().ok())
                .filter(|u| !u.is_empty() && u != "about:blank")
                .or_else(|| {
                    self.store
                        .settings()
                        .web_panels
                        .into_iter()
                        .find(|p| p.id == pid)
                        .map(|p| p.url)
                });
            self.close_web_panel();
            if let Some(u) = url {
                self.open_new_tab(u, false);
            }
        }

        fn reload_web_panel(&self) {
            if let Some(ref pid) = self.active_panel_id {
                if let Some(pwv) = self.panel_wvs.get(pid) {
                    let _ = pwv.reload();
                }
            }
        }

        fn pin_tab_as_web_panel(&mut self, tab_id: &str) {
            let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id).cloned() else {
                return;
            };
            if is_internal_dest_url(&tab.url, self.daemon_port) || !tab.url.starts_with("http") {
                return;
            }
            let mut s = self.store.settings();
            if s.web_panels.iter().any(|p| p.url == tab.url) {
                if let Some(existing) = s.web_panels.iter().find(|p| p.url == tab.url) {
                    let pid = existing.id.clone();
                    self.toggle_web_panel(&pid);
                }
                return;
            }
            let pid = format!("wp_{}", storage::now_epoch_ms() % 100000);
            let title = if tab.title.trim().is_empty() {
                favicon_host_for(&tab.url)
            } else {
                tab.title.chars().take(28).collect()
            };
            s.web_panels.push(WebPanelConfig {
                id: pid.clone(),
                title,
                url: tab.url,
            });
            self.store.update_settings(s);
            self.push_chrome_state();
            let en = self.store.settings().language == "en";
            self.show_page_toast(if en {
                "Pinned to Side Web Panels"
            } else {
                "Đã ghim vào Web Panel bên trái"
            });
        }

        fn unpin_web_panel(&mut self, panel_id: &str) {
            let mut s = self.store.settings();
            s.web_panels.retain(|p| p.id != panel_id);
            self.store.update_settings(s);
            self.panel_wvs.remove(panel_id);
            if self.active_panel_id.as_deref() == Some(panel_id) {
                self.active_panel_id = None;
                self.sync_visibility_and_bounds();
            }
            self.push_chrome_state();
        }

        fn reorder_tab(&mut self, id: &str, to_index: usize) {
            let Some(from) = self.tabs.iter().position(|t| t.id == id) else {
                return;
            };
            let active_id = self.tabs[self.active_idx].id.clone();
            let pinned_cnt = self.tabs.iter().filter(|t| t.pinned).count();
            let is_pinned = self.tabs[from].pinned;
            let (min_i, max_i) = if is_pinned {
                (0usize, pinned_cnt.saturating_sub(1))
            } else {
                (pinned_cnt, self.tabs.len().saturating_sub(1))
            };
            let target = to_index.clamp(min_i, max_i);
            if from != target {
                let item = self.tabs.remove(from);
                self.tabs.insert(target, item);
                if let Some(ni) = self.tabs.iter().position(|t| t.id == active_id) {
                    self.active_idx = ni;
                }
                self.save_session_now();
            }
            self.push_chrome_state();
        }

        fn toggle_pin_tab(&mut self, id: &str) {
            let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
                return;
            };
            let active_id = self.tabs[self.active_idx].id.clone();
            let mut item = self.tabs.remove(pos);
            item.pinned = !item.pinned;
            let pinned_cnt = self.tabs.iter().filter(|t| t.pinned).count();
            // Pinned tabs always live in the leading partition [0..pinned_cnt]
            self.tabs.insert(pinned_cnt, item);
            if let Some(ni) = self.tabs.iter().position(|t| t.id == active_id) {
                self.active_idx = ni;
            }
            self.save_session_now();
            self.push_chrome_state();
        }

        fn toggle_mute_tab(&mut self, id: &str) {
            let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
                return;
            };
            self.tabs[pos].muted = !self.tabs[pos].muted;
            let muted = self.tabs[pos].muted;
            if let Some(wv) = self.wv_for(id) {
                adblock::set_webview_muted(wv, muted);
            }
            self.push_chrome_state();
        }

        /// Background tabs keep their rendering caches for a while so switching back paints instantly
        /// (dropping them on every hide made each switch re-decode and re-raster the page: 3x slower).
        /// After 90 s unused they are told to use little memory.
        fn cool_background_tabs(&mut self) {
            let now = storage::now_epoch_ms();
            let active_id = self.active_tab().id.clone();
            for t in &self.tabs {
                if t.id == active_id || self.is_tab_in_split(&t.id) || now.saturating_sub(t.last_active_ms) < 90_000 {
                    continue;
                }
                if let Some(wv) = self.tab_wvs.get(&t.id) {
                    if self.cooled_tabs.borrow_mut().insert(t.id.clone()) {
                        let _ = wv.set_memory_usage_level(MemoryUsageLevel::Low);
                    }
                }
            }
            self.cooled_tabs.borrow_mut().retain(|id| id != &active_id);
        }

        fn hibernate_idle_tabs(&mut self) {
            let snooze_min = self.store.settings().tab_snooze_minutes;
            if snooze_min == 0 {
                return;
            }
            let now = storage::now_epoch_ms();
            let deep_evict_ms = (snooze_min as u64).saturating_mul(60_000);
            let warm_suspend_ms = (deep_evict_ms / 2).max(5 * 60_000);
            let mut changed = false;

            // Step 1: Warm-suspend long-idle background WebViews only when auto-snooze is explicitly enabled
            let to_suspend: Vec<String> = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(i, t)| {
                    *i != self.active_idx
                        && !self.is_tab_in_split(&t.id)
                        && !t.pinned
                        && !t.playing_audio
                        && !t.loading
                        && !t.suspended
                        && !t.hibernated
                        && self.tab_wvs.contains_key(&t.id)
                        && now.saturating_sub(t.last_active_ms) >= warm_suspend_ms
                })
                .map(|(_, t)| t.id.clone())
                .collect();
            for tid in to_suspend {
                if let Some(wv) = self.tab_wvs.get(&tid) {
                    adblock::try_suspend_webview(wv);
                    self.suspended_tabs.insert(tid.clone());
                    if let Some(t) = self.tabs.iter_mut().find(|x| x.id == tid) {
                        t.suspended = true;
                        changed = true;
                    }
                }
            }

            // Step 2: Deep-evict long-idle unpinned background tabs back to 0 MB after snooze_min
            let to_evict: Vec<String> = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(i, t)| {
                    *i != self.active_idx
                        && !self.is_tab_in_split(&t.id)
                        && !t.pinned
                        && !t.playing_audio
                        && !t.hibernated
                        && self.tab_wvs.contains_key(&t.id)
                        && now.saturating_sub(t.last_active_ms) >= deep_evict_ms
                })
                .map(|(_, t)| t.id.clone())
                .collect();
            for tid in to_evict {
                self.tab_wvs.remove(&tid);
                self.suspended_tabs.remove(&tid);
                if let Some(t) = self.tabs.iter_mut().find(|x| x.id == tid) {
                    t.hibernated = true;
                    t.suspended = false;
                    t.wv_can_back = false;
                    t.wv_can_forward = false;
                    changed = true;
                }
            }

            if changed {
                trim_working_set_async();
                self.push_chrome_state();
            }
        }

        fn hibernate_background_now(&mut self) {
            let active_id = self.active_tab().id.clone();
            let bg_ids: Vec<String> = self
                .tabs
                .iter()
                .filter(|t| {
                    t.id != active_id
                        && !self.is_tab_in_split(&t.id)
                        && !t.playing_audio
                        && self.tab_wvs.contains_key(&t.id)
                })
                .map(|t| t.id.clone())
                .collect();
            for tid in bg_ids {
                if let Some(wv) = self.tab_wvs.get(&tid) {
                    adblock::try_suspend_webview(wv);
                    let _ = wv.set_memory_usage_level(MemoryUsageLevel::Low);
                    self.suspended_tabs.insert(tid.clone());
                    if let Some(t) = self.tabs.iter_mut().find(|x| x.id == tid) {
                        t.suspended = true;
                    }
                }
            }
            memory::trim_working_set();
            self.push_chrome_state();
        }

        fn render_omnibox_popup(&mut self, items_json: Option<Value>) {
            let items_val = items_json.unwrap_or_else(|| json!([]));
            let arr = items_val.as_array();
            let count = arr.map(|a| a.len()).unwrap_or(0);
            let lonely_echo = count == 1
                && arr
                    .and_then(|a| a.first())
                    .and_then(|v| v["kind"].as_str())
                    .is_some_and(|k| k == "search" || k == "url");
            if count == 0 || lonely_echo {
                if self.popover_kind.as_deref() == Some("omnibox") {
                    self.close_popover();
                }
                return;
            }
            let s = self.store.settings();
            let (win_w, win_h) = self.last_valid_win_size;
            let inset = self.current_inset();
            let chrome_h = self.chrome_height();
            let pop_w = (self.omni_width + 20.0).clamp(440.0, (win_w - 24.0).max(440.0));
            let pop_h = ((count as f64) * 44.0 + 44.0)
                .clamp(88.0, (win_h - chrome_h - 24.0).clamp(200.0, 424.0));
            let pop_x = self
                .omni_x
                .clamp(inset + 8.0, (win_w - inset - pop_w - 8.0).max(inset + 8.0));
            let pop_y = inset + chrome_h + 4.0;
            let cfg = json!({
                "mode": "omnibox",
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
                "query": self.omni_last_query,
                "selected": self.omni_sel,
                "items": items_val,
            });
            self.popover_kind = Some("omnibox".to_string());
            let _ = self.popover_wv.evaluate_script(&format!(
                "window.__showPopover && window.__showPopover({cfg});"
            ));
            self.show_popover_at(pop_x, pop_y, pop_w, pop_h);
        }

        /// Chrome-style inline autocomplete: the most visited site (history + bookmarks) whose address
        /// starts with what was typed. "vne" -> "vnexpress.net"; with a "/" typed, whole paths match.
        fn omni_inline_completion(&self, q: &str) -> Option<String> {
            let ql = q.trim().to_ascii_lowercase();
            if ql.is_empty() || ql.contains(' ') || ql.contains("://") {
                return None;
            }
            let internal = format!("127.0.0.1:{}", self.daemon_port);
            let strip = |u: &str| -> Option<String> {
                let l = u.trim().to_ascii_lowercase();
                let rest = l.strip_prefix("https://").or_else(|| l.strip_prefix("http://"))?;
                if rest.starts_with(&internal) {
                    return None;
                }
                Some(rest.strip_prefix("www.").unwrap_or(rest).to_string())
            };
            let mut score: HashMap<String, (u32, u64)> = HashMap::new();
            let mut add = |url: &str, weight: u32, ts: u64| {
                if let Some(d) = strip(url) {
                    let cand = if ql.contains('/') {
                        d.split(['?', '#']).next().unwrap_or("").trim_end_matches('/').to_string()
                    } else {
                        d.split('/').next().unwrap_or("").to_string()
                    };
                    if cand.len() > ql.len() && cand.starts_with(&ql) {
                        let e = score.entry(cand).or_insert((0, 0));
                        e.0 += weight;
                        e.1 = e.1.max(ts);
                    }
                }
            };
            for h in self.store.history() {
                add(&h.url, 1, h.visited_ms);
            }
            for b in self.store.bookmarks() {
                add(&b.url, 3, 0);
            }
            score.into_iter().max_by(|a, b| (a.1 .0, a.1 .1).cmp(&(b.1 .0, b.1 .1))).map(|(k, _)| k)
        }

        fn build_omnibox_candidates(&self, query: &str) -> (Vec<String>, Vec<Value>) {
            let q = query.trim();
            let q_low = q.to_ascii_lowercase();
            let s = self.store.settings();
            let en = s.language == "en";
            let incog = self.active_tab().incognito;

            let mut urls: Vec<String> = Vec::new();
            let mut items: Vec<Value> = Vec::new();

            // 1. Instant Calculator row
            if let Some(ans) = eval_quick_math(q) {
                urls.push(format!("__copy__:{ans}"));
                items.push(json!({
                    "kind": "calc",
                    "title": format!("= {ans}"),
                    "hint": q,
                    "url": format!("__copy__:{ans}"),
                    "copy_val": ans,
                    "badge": if en { "Copy" } else { "Chép" },
                    "favicon": "",
                }));
            }

            let mut seen_canon: HashSet<String> = HashSet::new();
            let canon_key = |u: &str| -> String {
                u.trim()
                    .to_ascii_lowercase()
                    .replace("://www.", "://")
                    .trim_end_matches('/')
                    .to_string()
            };
            let mut push_item = |kind: &str,
                                 title: String,
                                 hint: String,
                                 url: String,
                                 badge: &str,
                                 tab_id: &str| {
                let ck = canon_key(&url);
                if items.len() >= 8 || !seen_canon.insert(ck) {
                    return;
                }
                let clean_hint = if hint.eq_ignore_ascii_case(&title) {
                    String::new()
                } else {
                    hint
                };
                let fav = if matches!(kind, "url" | "bookmark" | "history" | "tab") {
                    favicon_host_for(&url)
                } else {
                    String::new()
                };
                urls.push(url.clone());
                items.push(json!({
                    "kind": kind,
                    "title": title,
                    "hint": clean_hint,
                    "url": url,
                    "badge": badge,
                    "tab_id": tab_id,
                    "favicon": fav,
                }));
            };

            let hubs = [
                ("nano://settings", if en { "Settings" } else { "Cài đặt NanoBrowse" }),
                ("nano://extensions", if en { "Extensions" } else { "Tiện ích mở rộng" }),
                ("nano://bookmarks", if en { "Bookmarks" } else { "Dấu trang" }),
                ("nano://history", if en { "History" } else { "Nhật ký" }),
                ("nano://downloads", if en { "Downloads" } else { "Tải xuống" }),
                ("nano://sync", if en { "Sync & Account" } else { "Đồng bộ & Tài khoản" }),
                ("nano://capture", if en { "Capture Studio" } else { "Xưởng ảnh chụp" }),
            ];

            let direct_url = normalize_omnibox_input(q, self.daemon_port, &s);
            let disp_direct = display_url_for(&direct_url, self.daemon_port);
            let exact_hub = hubs.iter().find(|(hu, _)| *hu == q_low || *hu == disp_direct);

            let looks_like_url = !q.contains(' ')
                && (q.contains('.')
                    || q_low.starts_with("http://")
                    || q_low.starts_with("https://")
                    || q_low.starts_with("nano://")
                    || q_low.starts_with("file://")
                    || q_low.starts_with("localhost"));

            if let Some((hu, ht)) = exact_hub {
                push_item("hub", (*ht).to_string(), (*hu).to_string(), (*hu).to_string(), "", "");
            } else if looks_like_url {
                push_item("url", disp_direct.clone(), String::new(), direct_url, "", "");
            } else {
                let eng_lbl = match s.search_engine.as_str() {
                    "duckduckgo" => "DuckDuckGo",
                    "brave" => "Brave",
                    "bing" => "Bing",
                    "startpage" => "Startpage",
                    _ => "Google",
                };
                push_item(
                    "search",
                    q.to_string(),
                    if en {
                        format!("Search with {eng_lbl}")
                    } else {
                        format!("Tìm với {eng_lbl}")
                    },
                    s.search_url_for(q),
                    "",
                    "",
                );
            }

            // 2. Switch to already-open tab
            for (idx, t) in self.tabs.iter().enumerate() {
                if idx == self.active_idx {
                    continue;
                }
                if t.title.to_ascii_lowercase().contains(&q_low)
                    || t.url.to_ascii_lowercase().contains(&q_low)
                {
                    push_item(
                        "tab",
                        t.title.clone(),
                        display_url_for(&t.url, self.daemon_port),
                        format!("__tab__:{}", t.id),
                        if en { "Switch tab" } else { "Chuyển tab" },
                        &t.id,
                    );
                }
            }

            for (hu, ht) in hubs {
                if hu.contains(&q_low) || ht.to_ascii_lowercase().contains(&q_low) {
                    push_item("hub", ht.to_string(), hu.to_string(), hu.to_string(), "", "");
                }
            }

            for bm in self.store.bookmarks() {
                if bm.title.to_ascii_lowercase().contains(&q_low)
                    || bm.url.to_ascii_lowercase().contains(&q_low)
                {
                    let host = short_domain_badge(&bm.url, self.daemon_port);
                    push_item("bookmark", bm.title, host, bm.url, "", "");
                }
            }

            if !incog {
                for h in self.store.history() {
                    if h.title.to_ascii_lowercase().contains(&q_low)
                        || h.url.to_ascii_lowercase().contains(&q_low)
                    {
                        let host = short_domain_badge(&h.url, self.daemon_port);
                        push_item("history", h.title, host, h.url, "", "");
                    }
                }
            }

            let quick_domains = [
                "youtube.com",
                "github.com",
                "google.com",
                "vnexpress.net",
                "wikipedia.org",
                "chatgpt.com",
                "facebook.com",
                "reddit.com",
            ];
            for dom in quick_domains {
                if dom.contains(&q_low) {
                    let full = format!("https://{dom}/");
                    push_item("url", dom.to_string(), String::new(), full, "", "");
                }
            }

            (urls, items)
        }

        fn update_omnibox_popup(&mut self, query: &str, x: f64, width: f64) {
            self.omni_x = x;
            self.omni_width = width;
            self.omni_typed_query = query.to_string();
            let trimmed = query.trim().to_string();
            self.omni_last_query = trimmed.clone();
            if trimmed.is_empty() {
                self.omni_items.clear();
                self.omni_cached_rows.clear();
                self.omni_sel = None;
                self.close_popover();
                return;
            }
            let completion = self.omni_inline_completion(&trimmed);
            let _ = self.chrome_wv.evaluate_script(&format!(
                "window.__omniInline && window.__omniInline({}, {});",
                serde_json::to_string(query).unwrap_or_default(),
                serde_json::to_string(&completion).unwrap_or_default()
            ));
            let (urls, items) = self.build_omnibox_candidates(&trimmed);
            self.omni_items = urls;
            self.omni_cached_rows = items.clone();
            self.omni_sel = None;
            self.render_omnibox_popup(Some(Value::Array(items)));

            let looks_url = trimmed.contains("://")
                || trimmed.starts_with("nano://")
                || (!trimmed.contains(' ') && trimmed.contains('.'));
            if trimmed.len() >= 2 && !looks_url {
                let s = self.store.settings();
                let eng = s.search_engine.clone();
                let lang = s.language.clone();
                let px = self.proxy.clone();
                let q_bg = trimmed;
                thread::spawn(move || {
                    let sugs = server::fetch_search_suggestions(&q_bg, &eng, &lang);
                    if !sugs.is_empty() {
                        let _ = px.send_event(AppEvent::OmniSuggestReady {
                            query: q_bg,
                            suggestions: sugs,
                        });
                    }
                });
            }
        }

        fn step_omnibox_popup(&mut self, dir: i32) {
            if self.omni_items.is_empty() {
                return;
            }
            let len = self.omni_items.len();
            let next: Option<usize> = match self.omni_sel {
                None => Some(if dir >= 0 { 0 } else { len - 1 }),
                Some(i) => {
                    if dir >= 0 {
                        if i + 1 < len { Some(i + 1) } else { None }
                    } else if i > 0 {
                        Some(i - 1)
                    } else {
                        None
                    }
                }
            };
            self.omni_sel = next;
            let preview_str = match next {
                Some(idx) => {
                    let row = &self.omni_cached_rows[idx];
                    let kind = row["kind"].as_str().unwrap_or("");
                    if kind == "search" {
                        row["title"].as_str().unwrap_or("").to_string()
                    } else {
                        let u = &self.omni_items[idx];
                        if u.starts_with("__") {
                            self.omni_typed_query.clone()
                        } else {
                            display_url_for(u, self.daemon_port)
                        }
                    }
                }
                None => self.omni_typed_query.clone(),
            };
            let pv_json = serde_json::to_string(&preview_str).unwrap_or_else(|_| "\"\"".into());
            let _ = self.chrome_wv.evaluate_script(&format!(
                "window.__setOmniPreview && window.__setOmniPreview({pv_json});"
            ));
            self.render_omnibox_popup(Some(Value::Array(self.omni_cached_rows.clone())));
        }

        fn show_downloads_popover(&mut self, toggle: bool) {
            if toggle && self.popover_kind.as_deref() == Some("downloads") {
                self.close_popover();
                return;
            }
            self.ext_popup = None;
            let s = self.store.settings();
            let dls = self.store.downloads();
            let (win_w, win_h) = self.last_valid_win_size;
            let inset = self.current_inset();
            let chrome_h = self.chrome_height();
            let pop_w = 372.0f64.min((win_w - 24.0).max(280.0));
            let pop_h = (win_h - chrome_h - 32.0).clamp(240.0, 410.0);
            let pop_x = (win_w - inset - pop_w - 14.0).max(inset + 8.0);
            let pop_y = inset + chrome_h + 4.0;
            let cfg = json!({
                "mode": "downloads",
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
                "items": dls,
            });
            self.popover_kind = Some("downloads".to_string());
            let _ = self.popover_wv.evaluate_script(&format!(
                "window.__showPopover && window.__showPopover({cfg});"
            ));
            self.show_popover_at(pop_x, pop_y, pop_w, pop_h);
        }

        fn show_extensions_popover(&mut self, toggle: bool) {
            if toggle && self.popover_kind.as_deref() == Some("extensions") {
                self.close_popover();
                return;
            }
            self.ext_popup = None;
            let s = self.store.settings();
            let exts = self.store.extensions();
            let (win_w, win_h) = self.last_valid_win_size;
            let inset = self.current_inset();
            let chrome_h = self.chrome_height();
            let pop_w = 372.0f64.min((win_w - 24.0).max(280.0));
            let pop_h = (win_h - chrome_h - 32.0).clamp(240.0, 420.0);
            let pop_x = (win_w - inset - pop_w - 14.0).max(inset + 8.0);
            let pop_y = inset + chrome_h + 4.0;
            let cfg = json!({
                "mode": "extensions",
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
                "port": self.daemon_port,
                "items": exts,
            });
            self.popover_kind = Some("extensions".to_string());
            let _ = self.popover_wv.evaluate_script(&format!(
                "window.__showPopover && window.__showPopover({cfg});"
            ));
            self.show_popover_at(pop_x, pop_y, pop_w, pop_h);
        }

        fn toggle_extension_popup(&mut self, ext_id: &str, anchor_x: f64) {
            if self.ext_popup.as_ref().is_some_and(|(id, _)| id == ext_id) {
                self.close_ext_popup();
                return;
            }
            self.ext_popup = None;
            self.dismiss_active_popovers();
            let Some(ext) = self
                .store
                .extensions()
                .into_iter()
                .find(|e| e.id == ext_id && e.enabled)
            else {
                self.show_extensions_popover(false);
                return;
            };
            if !ext.popup_path.trim().is_empty() {
                let popup_url = format!(
                    "chrome-extension://{}/{}",
                    ext.id,
                    ext.popup_path.trim_start_matches('/')
                );
                let (win_w, win_h) = self.last_valid_win_size;
                let inset = self.current_inset();
                let chrome_h = self.chrome_height();
                let pop_w = 376.0f64.min((win_w - 24.0).max(260.0));
                let pop_h = (win_h - chrome_h - inset * 2.0 - 20.0).clamp(280.0, 520.0);
                let pop_x = (anchor_x - pop_w + 26.0)
                    .clamp(inset + 8.0, (win_w - inset - pop_w - 8.0).max(inset + 8.0));
                let pop_y = inset + chrome_h + 2.0;
                let rect = Rect {
                    position: LogicalPosition::new(pop_x, pop_y).into(),
                    size: LogicalSize::new(pop_w, pop_h).into(),
                };
                let s = self.store.settings();
                let px_nw = self.proxy.clone();
                let px_ak = self.proxy.clone();
                let built = WebViewBuilder::new_with_web_context(&mut self._web_context)
                    .with_bounds(rect)
                    .with_url(&popup_url)
                    .with_theme(wry_theme_opt(&s.theme_mode))
                    .with_browser_extensions_enabled(!is_hidden_mode())
                    .with_additional_browser_args(&self.browser_args)
                    .with_new_window_req_handler(move |url, _| {
                        if !url.is_empty() && url != "about:blank" {
                            let _ = px_nw.send_event(AppEvent::NewWindowReq {
                                incognito: false,
                                url,
                            });
                        }
                        NewWindowResponse::Deny
                    })
                    .build_as_child(&self.window);
                if let Ok(wv) = built {
                    adblock::install_accelerator_keys(&wv, move |act| {
                        let _ = px_ak.send_event(AppEvent::Shortcut(act));
                    });
                    adblock::bring_webview_to_top(&wv);
                    let _ = wv.focus();
                    self.ext_popup = Some((ext.id.clone(), wv));
                    self.push_chrome_state();
                    return;
                }
            }
            if !ext.options_path.trim().is_empty() {
                let opt_url = format!(
                    "chrome-extension://{}/{}",
                    ext.id,
                    ext.options_path.trim_start_matches('/')
                );
                self.open_new_tab(opt_url, false);
            } else {
                self.show_extensions_popover(false);
            }
        }

        fn notify_cws_install_result(&self, cws_id: &str, ok: bool, err: &str) {
            let id_j = serde_json::to_string(cws_id).unwrap_or_else(|_| "\"\"".into());
            let err_j = serde_json::to_string(err).unwrap_or_else(|_| "\"\"".into());
            let js = format!(
                "if(window.__nb && window.__nb.onCwsInstallResult) window.__nb.onCwsInstallResult({id_j}, {ok}, {err_j});"
            );
            for wv in self.tab_wvs.values() {
                let _ = wv.evaluate_script(&js);
            }
        }

        fn toggle_reader_mode(&self) {
            let Some(wv) = self.active_wv() else { return; };
            let s = self.store.settings();
            let cfg = json!({
                "theme": s.theme_mode,
                "lang": s.language,
            });
            let _ = wv.evaluate_script(&format!(
                "window.__nb && window.__nb.toggleReaderMode({cfg});"
            ));
            let _ = wv.focus();
        }

        fn open_bookmark_editor_for(
            &self,
            item: &nano_browse::storage::BookmarkItem,
            right_offset: f64,
            toggle: bool,
        ) {
            let Some(wv) = self.active_wv() else { return; };
            let s = self.store.settings();
            let folders = self.store.bookmark_folders();
            let cfg = json!({
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "lang": s.language,
                "toggle": toggle,
                "rightOffset": right_offset,
                "item": item,
                "folders": folders,
            });
            let _ = wv.evaluate_script(&format!(
                "window.__nb && (window.__nb.hideChromeTip(), window.__nb.showBookmarkEditor({cfg}));"
            ));
            let _ = wv.focus();
        }

        fn open_bookmark_editor_current(&mut self, right_offset: f64) {
            let cur_url = self
                .active_wv()
                .and_then(|wv| wv.url().ok())
                .unwrap_or_else(|| self.active_tab().url.clone());
            if cur_url.is_empty()
                || cur_url == self.newtab_url
                || cur_url == self.incognito_url
            {
                return;
            }
            let title = self.active_tab().title.clone();
            let was = self.store.is_bookmarked(&cur_url);
            let norm = cur_url.trim().trim_end_matches('/');
            let item = if was {
                self.store
                    .bookmarks()
                    .into_iter()
                    .find(|b| b.url.trim().trim_end_matches('/') == norm)
                    .unwrap_or_else(|| self.store.add_bookmark(&title, &cur_url, ""))
            } else {
                let added = self.store.add_bookmark(&title, &cur_url, "");
                self.push_chrome_state();
                added
            };
            self.open_bookmark_editor_for(&item, right_offset, was);
        }

        fn open_bookmark_folder_menu(
            &self,
            folder: &str,
            x: Option<f64>,
            right: Option<f64>,
        ) {
            let bms = self.store.bookmarks();
            let folders = self.store.bookmark_folders();
            let port = self.daemon_port;
            let en = self.store.settings().language == "en";
            let mut items: Vec<Value> = Vec::new();
            let mut seen_subs: Vec<String> = Vec::new();

            if folder == "__other__" {
                let buckets = ["Bookmark khác", "Quay số nhanh", "Di động", "Pinboard"];
                for &bk in &buckets {
                    if bk == "Bookmark khác" {
                        continue;
                    }
                    let prefix = format!("{bk} / ");
                    let has_any = bms
                        .iter()
                        .any(|b| b.folder == bk || b.folder.starts_with(&prefix))
                        || folders.iter().any(|f| f == bk || f.starts_with(&prefix));
                    if has_any {
                        seen_subs.push(bk.to_string());
                        items.push(json!({
                            "id": format!("sub:{bk}"),
                            "label": bk,
                            "shortcut": "›",
                            "icon": "folder"
                        }));
                    }
                }
                let root_prefix = "Bookmark khác / ";
                for f in folders.iter().chain(bms.iter().map(|b| &b.folder)) {
                    if let Some(rest) = f.strip_prefix(root_prefix) {
                        if let Some(sub) = rest.split(" / ").next().map(str::trim).filter(|s| !s.is_empty()) {
                            let full = format!("{root_prefix}{sub}");
                            if !seen_subs.iter().any(|s| s == &full) {
                                seen_subs.push(full.clone());
                                items.push(json!({
                                    "id": format!("sub:{full}"),
                                    "label": sub,
                                    "shortcut": "›",
                                    "icon": "folder"
                                }));
                            }
                        }
                    }
                }
                for b in bms.iter().filter(|b| b.folder == "Bookmark khác") {
                    items.push(json!({
                        "id": format!("url:{}", b.url),
                        "label": b.title,
                        "shortcut": short_domain_badge(&b.url, port),
                        "favicon": favicon_host_for(&b.url),
                        "icon": "globe"
                    }));
                }
            } else {
                let prefix = format!("{folder} / ");
                for f in folders.iter().chain(bms.iter().map(|b| &b.folder)) {
                    if let Some(rest) = f.strip_prefix(&prefix) {
                        if let Some(sub) = rest.split(" / ").next().map(str::trim).filter(|s| !s.is_empty()) {
                            let full = format!("{folder} / {sub}");
                            if !seen_subs.iter().any(|s| s == &full) {
                                seen_subs.push(full.clone());
                                items.push(json!({
                                    "id": format!("sub:{full}"),
                                    "label": sub,
                                    "shortcut": "›",
                                    "icon": "folder"
                                }));
                            }
                        }
                    }
                }
                let mut direct_cnt = 0usize;
                for b in bms.iter().filter(|b| b.folder == folder) {
                    direct_cnt += 1;
                    items.push(json!({
                        "id": format!("url:{}", b.url),
                        "label": b.title,
                        "shortcut": short_domain_badge(&b.url, port),
                        "favicon": favicon_host_for(&b.url),
                        "icon": "globe"
                    }));
                }
                if direct_cnt >= 2 {
                    items.push(json!({ "sep": true }));
                    items.push(json!({
                        "id": "open_all",
                        "label": if en { format!("Open all ({direct_cnt}) in tabs") } else { format!("Mở tất cả ({direct_cnt}) trong tab mới") },
                        "icon": "tab"
                    }));
                }
            }

            if items.is_empty() {
                items.push(json!({
                    "id": "manage",
                    "label": if en { "Manage bookmarks (empty folder)..." } else { "Thư mục trống — Quản lý dấu trang..." },
                    "icon": "star"
                }));
            }
            self.open_glass_menu("bm_folder", x, right, Value::Array(items), json!({ "folder": folder, "x": x, "right": right }));
        }

        fn visible_web_tab_indices(&self) -> Vec<usize> {
            let s = self.store.settings();
            let active_ws = if s.active_workspace.trim().is_empty() {
                "personal"
            } else {
                s.active_workspace.as_str()
            };
            let show_ws = s.show_workspaces;
            self.tabs
                .iter()
                .enumerate()
                .filter_map(|(i, t)| {
                    if !t.incognito && (t.is_home_pin || is_hub_route_url(&t.url, self.daemon_port)) {
                        return None;
                    }
                    if show_ws && !t.incognito {
                        let tw = if t.workspace.trim().is_empty() {
                            "personal"
                        } else {
                            t.workspace.as_str()
                        };
                        if tw != active_ws {
                            return None;
                        }
                    }
                    Some(i)
                })
                .collect()
        }

        fn close_tab(&mut self, id: &str) {
            self.close_link_peek();
            let active_ws = self.store.settings().active_workspace;
            let norm_ws = if active_ws.trim().is_empty() {
                "personal".to_string()
            } else {
                active_ws.clone()
            };
            let show_undo = |this: &Self, closed_title: String| {
                if closed_title.is_empty() {
                    return;
                }
                let s = this.store.settings();
                let cfg = json!({
                    "title": closed_title,
                    "lang": s.language,
                    "theme": this.effective_overlay_theme(&s.theme_mode),
                });
                if let Some(wv) = this.active_wv() {
                    let _ = wv.evaluate_script(&format!(
                        "window.__nb && window.__nb.showUndoCloseToast({cfg});"
                    ));
                }
            };

            if self.tabs.len() <= 1 {
                let mut undo_title = String::new();
                if !self.tabs[0].incognito && !is_internal_dest_url(&self.tabs[0].url, self.daemon_port) {
                    undo_title = self.tabs[0].title.clone();
                    self.closed_tabs.push(ClosedTabEntry {
                        url: self.tabs[0].url.clone(),
                        title: self.tabs[0].title.clone(),
                        workspace: self.tabs[0].workspace.clone(),
                        closed_ms: storage::now_epoch_ms(),
                    });
                    if self.closed_tabs.len() > 15 {
                        self.closed_tabs.remove(0);
                    }
                }
                let nt = self.newtab_url.clone();
                let keep_id = self.tabs[0].id.clone();
                adblock::clear_tab_media_urls(&keep_id);
                self.tab_wvs.remove(&keep_id);
                self.suspended_tabs.remove(&keep_id);
                let en_nt = self.store.settings().language == "en";
                let mut fresh = BrowserTab::new(
                    keep_id,
                    nt,
                    if en_nt { "New Tab".to_string() } else { "Tab mới".to_string() },
                    true,
                    false,
                );
                fresh.workspace = norm_ws;
                fresh.is_home_pin = true;
                self.tabs[0] = fresh;
                self.active_idx = 0;
                self.push_chrome_state();
                self.ensure_tab_webview(0);
                self.sync_visibility_and_bounds();
                self.save_session_now();
                self.push_chrome_state();
                show_undo(self, undo_title);
                trim_working_set_async();
                return;
            }

            if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
                let was_active = pos == self.active_idx;
                if self.split_pair.as_ref().is_some_and(|(l, r)| l == id || r == id) {
                    self.split_pair = None;
                }
                let removed = self.tabs.remove(pos);
                adblock::clear_tab_media_urls(&removed.id);
                self.tab_wvs.remove(&removed.id);
                self.suspended_tabs.remove(&removed.id);
                let mut undo_title = String::new();
                if !removed.incognito && !is_internal_dest_url(&removed.url, self.daemon_port) {
                    undo_title = removed.title.clone();
                    self.closed_tabs.push(ClosedTabEntry {
                        url: removed.url,
                        title: removed.title,
                        workspace: removed.workspace,
                        closed_ms: storage::now_epoch_ms(),
                    });
                    if self.closed_tabs.len() > 15 {
                        self.closed_tabs.remove(0);
                    }
                }

                let vis = self.visible_web_tab_indices();
                if vis.is_empty() {
                    // Closing the last visible web tab ALWAYS returns to Home (never Settings/Hub).
                    let port = self.daemon_port;
                    let mut pruned_ids: Vec<String> = Vec::new();
                    self.tabs.retain(|t| {
                        if !t.incognito && is_hub_route_url(&t.url, port) {
                            pruned_ids.push(t.id.clone());
                            false
                        } else {
                            true
                        }
                    });
                    for pid in &pruned_ids {
                        if self.split_pair.as_ref().is_some_and(|(l, r)| l == pid || r == pid) {
                            self.split_pair = None;
                        }
                        adblock::clear_tab_media_urls(pid);
                        self.tab_wvs.remove(pid);
                        self.suspended_tabs.remove(pid);
                    }
                    if let Some(home_pos) = self.tabs.iter().position(|t| {
                        !t.incognito
                            && t.is_home_pin
                            && t.url == self.newtab_url
                            && (t.workspace == norm_ws || t.workspace.trim().is_empty())
                    }) {
                        self.active_idx = home_pos;
                        self.tabs[home_pos].hibernated = false;
                    } else {
                        let hid = format!("t{}", self.next_tab_seq);
                        self.next_tab_seq += 1;
                        let en_nt = self.store.settings().language == "en";
                        let mut fresh = BrowserTab::new(
                            hid,
                            self.newtab_url.clone(),
                            if en_nt { "New Tab".to_string() } else { "Tab mới".to_string() },
                            true,
                            false,
                        );
                        fresh.workspace = norm_ws;
                        fresh.is_home_pin = true;
                        self.tabs.push(fresh);
                        self.active_idx = self.tabs.len() - 1;
                    }
                } else if was_active {
                    let target = vis
                        .iter()
                        .copied()
                        .find(|&i| i >= pos)
                        .or_else(|| vis.last().copied())
                        .unwrap();
                    self.active_idx = target;
                    self.tabs[self.active_idx].hibernated = false;
                } else {
                    if pos < self.active_idx {
                        self.active_idx -= 1;
                    }
                    if self.active_idx >= self.tabs.len() {
                        self.active_idx = *vis.last().unwrap();
                    }
                }

                self.push_chrome_state();
                self.ensure_tab_webview(self.active_idx);
                self.sync_visibility_and_bounds();
                if let Some(wv) = self.active_wv() {
                    adblock::set_webview_muted(wv, self.tabs[self.active_idx].muted);
                    let _ = wv.focus();
                }
                self.push_chrome_state();
                show_undo(self, undo_title);
                trim_working_set_async();
                self.save_session_now();
            }
        }

        fn close_other_tabs(&mut self, keep_id: &str) {
            if self.split_pair.as_ref().is_some_and(|(l, r)| l != keep_id && r != keep_id) {
                self.split_pair = None;
            }
            let kept: Vec<BrowserTab> = self
                .tabs
                .iter()
                .filter(|t| t.id == keep_id || t.pinned)
                .cloned()
                .collect();
            if let Some(keep_pos) = kept.iter().position(|t| t.id == keep_id) {
                let keep_ids: HashSet<String> = kept.iter().map(|t| t.id.clone()).collect();
                if self
                    .split_pair
                    .as_ref()
                    .is_some_and(|(l, r)| !keep_ids.contains(l) || !keep_ids.contains(r))
                {
                    self.split_pair = None;
                }
                self.tab_wvs.retain(|id, _| keep_ids.contains(id));
                self.suspended_tabs.retain(|id| keep_ids.contains(id));
                self.tabs = kept;
                self.active_idx = keep_pos;
                self.ensure_tab_webview(keep_pos);
                self.sync_visibility_and_bounds();
                trim_working_set_async();
                self.save_session_now();
                self.push_chrome_state();
            }
        }

        fn toggle_split_view(&mut self) {
            self.close_link_peek();
            self.dismiss_active_popovers();
            if self.active_split_pair().is_some() {
                self.split_pair = None;
                self.sync_visibility_and_bounds();
                self.push_chrome_state();
                return;
            }
            let cur_tab = self.active_tab().clone();
            let cur_is_web = !cur_tab.is_home_pin && !is_hub_route_url(&cur_tab.url, self.daemon_port);
            if cur_is_web {
                let cands = self.split_partner_candidates(&cur_tab.id);
                if let Some(&partner_idx) = cands.first() {
                    let partner_id = self.tabs[partner_idx].id.clone();
                    self.split_pair = Some((cur_tab.id, partner_id));
                } else {
                    let nt = if cur_tab.incognito {
                        self.incognito_url.clone()
                    } else {
                        self.newtab_url.clone()
                    };
                    self.open_tab_with_options(nt, cur_tab.incognito, true, true);
                    let right_id = self.active_tab().id.clone();
                    if cur_tab.id != right_id {
                        self.split_pair = Some((cur_tab.id, right_id));
                    }
                }
            } else {
                let mut vis: Vec<usize> = self
                    .visible_web_tab_indices()
                    .into_iter()
                    .filter(|&i| !self.tabs[i].incognito)
                    .collect();
                vis.sort_by(|&a, &b| self.tabs[b].last_active_ms.cmp(&self.tabs[a].last_active_ms));
                if vis.len() >= 2 {
                    let l_id = self.tabs[vis[0]].id.clone();
                    let r_id = self.tabs[vis[1]].id.clone();
                    self.active_idx = vis[0];
                    self.split_pair = Some((l_id, r_id));
                } else if vis.len() == 1 {
                    let l_id = self.tabs[vis[0]].id.clone();
                    self.active_idx = vis[0];
                    self.open_tab_with_options(self.newtab_url.clone(), false, true, true);
                    let r_id = self.active_tab().id.clone();
                    if l_id != r_id {
                        self.split_pair = Some((l_id, r_id));
                    }
                } else {
                    self.open_tab_with_options(self.newtab_url.clone(), false, false, true);
                    let l_id = self.active_tab().id.clone();
                    self.open_tab_with_options(self.newtab_url.clone(), false, true, true);
                    let r_id = self.active_tab().id.clone();
                    if l_id != r_id {
                        self.split_pair = Some((l_id, r_id));
                    }
                }
            }
            self.split_ratio = 0.5;
            self.ensure_split_bar_webview();
            self.sync_visibility_and_bounds();
            self.push_chrome_state();
        }

        fn split_with_tab(&mut self, target_id: &str) {
            let Some(target_pos) = self.tabs.iter().position(|t| t.id == target_id) else {
                return;
            };
            let target_tab = self.tabs[target_pos].clone();
            if target_tab.is_home_pin || is_hub_route_url(&target_tab.url, self.daemon_port) {
                return;
            }
            let cur_tab = self.active_tab().clone();
            let cur_is_web = !cur_tab.is_home_pin && !is_hub_route_url(&cur_tab.url, self.daemon_port);
            if let Some((l, r)) = self.active_split_pair() {
                if target_id == l || target_id == r {
                    self.switch_tab(target_id);
                    return;
                }
                let keep_id = cur_tab.id.clone();
                if keep_id == l {
                    self.split_pair = Some((l, target_id.to_string()));
                } else {
                    self.split_pair = Some((target_id.to_string(), r));
                }
                if let Some(p) = self.tabs.iter().position(|t| t.id == target_id) {
                    self.active_idx = p;
                }
                self.ensure_split_bar_webview();
                self.sync_visibility_and_bounds();
                self.push_chrome_state();
                return;
            }
            if cur_is_web && cur_tab.id != target_id && cur_tab.incognito == target_tab.incognito {
                self.split_pair = Some((cur_tab.id, target_id.to_string()));
                self.active_idx = target_pos;
                self.split_ratio = 0.5;
                self.ensure_split_bar_webview();
                self.sync_visibility_and_bounds();
                self.push_chrome_state();
            } else {
                self.active_idx = target_pos;
                self.toggle_split_view();
            }
        }

        fn open_link_in_split(&mut self, from_tab_id: &str, raw_url: String) {
            let s = self.store.settings();
            let norm = normalize_omnibox_input(&raw_url, self.daemon_port, &s);
            if norm.is_empty() {
                return;
            }
            let from_tab_opt = self.tabs.iter().find(|t| t.id == from_tab_id).cloned();
            let incog = from_tab_opt.as_ref().is_some_and(|t| t.incognito);
            if let Some((l, r)) = self.split_pair.clone() {
                if l == from_tab_id || r == from_tab_id {
                    let other_id = if l == from_tab_id { r } else { l };
                    if let Some(op) = self.tabs.iter().position(|t| t.id == other_id) {
                        self.active_idx = op;
                        self.navigate_active_tab(norm);
                        self.sync_visibility_and_bounds();
                        self.push_chrome_state();
                        return;
                    }
                }
            }
            let from_is_web = from_tab_opt
                .as_ref()
                .is_some_and(|t| !t.is_home_pin && !is_hub_route_url(&t.url, self.daemon_port));
            if from_is_web {
                if let Some(fp) = self.tabs.iter().position(|t| t.id == from_tab_id) {
                    self.active_idx = fp;
                }
                self.open_tab_with_options(norm, incog, true, true);
                let right_id = self.active_tab().id.clone();
                self.split_pair = Some((from_tab_id.to_string(), right_id));
            } else {
                self.open_tab_with_options(self.newtab_url.clone(), incog, false, true);
                let left_id = self.active_tab().id.clone();
                self.open_tab_with_options(norm, incog, true, true);
                let right_id = self.active_tab().id.clone();
                self.split_pair = Some((left_id, right_id));
            }
            self.split_ratio = 0.5;
            self.ensure_split_bar_webview();
            self.sync_visibility_and_bounds();
            self.push_chrome_state();
        }

        fn set_tab_group(&mut self, tid: &str, group: &str, color: &str) {
            if let Some(t) = self.tabs.iter_mut().find(|x| x.id == tid) {
                t.group = group.trim().to_string();
                t.group_color = if t.group.is_empty() {
                    String::new()
                } else {
                    color.trim().to_string()
                };
                if !t.group.is_empty() {
                    self.collapsed_groups.remove(&t.group);
                }
                self.save_session_now();
                self.push_chrome_state();
            }
        }

        fn toggle_group_collapse(&mut self, group: &str) {
            let g = group.trim();
            if g.is_empty() {
                return;
            }
            if !self.collapsed_groups.remove(g) {
                let active_id = self.active_tab().id.clone();
                if self.active_tab().group == g {
                    if let Some(other_pos) = self.tabs.iter().position(|t| t.id != active_id && t.group != g) {
                        self.switch_tab_by_index(other_pos);
                    }
                }
                self.collapsed_groups.insert(g.to_string());
            }
            self.push_chrome_state();
        }

        fn close_tabs_right(&mut self, tid: &str) {
            let Some(pos) = self.tabs.iter().position(|t| t.id == tid) else {
                return;
            };
            let active_id = self.active_tab().id.clone();
            let kept: Vec<BrowserTab> = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(i, t)| *i <= pos || t.pinned)
                .map(|(_, t)| t.clone())
                .collect();
            let keep_ids: HashSet<String> = kept.iter().map(|t| t.id.clone()).collect();
            if self
                .split_pair
                .as_ref()
                .is_some_and(|(l, r)| !keep_ids.contains(l) || !keep_ids.contains(r))
            {
                self.split_pair = None;
            }
            self.tab_wvs.retain(|id, _| keep_ids.contains(id));
            self.suspended_tabs.retain(|id| keep_ids.contains(id));
            self.tabs = kept;
            self.active_idx = self
                .tabs
                .iter()
                .position(|t| t.id == active_id)
                .unwrap_or_else(|| self.tabs.len().saturating_sub(1));
            self.ensure_tab_webview(self.active_idx);
            self.sync_visibility_and_bounds();
            trim_working_set_async();
            self.save_session_now();
            self.push_chrome_state();
        }

        fn close_duplicate_tabs(&mut self) {
            let port = self.daemon_port;
            let active_id = self.active_tab().id.clone();
            let mut seen = HashSet::new();
            let mut keep_ids = HashSet::new();
            for t in &self.tabs {
                let log = logical_nav_url(&t.url, port);
                if t.id == active_id || t.pinned || seen.insert(log) {
                    keep_ids.insert(t.id.clone());
                }
            }
            let closed_cnt = self.tabs.len().saturating_sub(keep_ids.len());
            if closed_cnt == 0 {
                return;
            }
            self.tabs.retain(|t| keep_ids.contains(&t.id));
            if self
                .split_pair
                .as_ref()
                .is_some_and(|(l, r)| !keep_ids.contains(l) || !keep_ids.contains(r))
            {
                self.split_pair = None;
            }
            self.tab_wvs.retain(|id, _| keep_ids.contains(id));
            self.suspended_tabs.retain(|id| keep_ids.contains(id));
            self.active_idx = self
                .tabs
                .iter()
                .position(|t| t.id == active_id)
                .unwrap_or(0);
            self.ensure_tab_webview(self.active_idx);
            self.sync_visibility_and_bounds();
            trim_working_set_async();
            self.save_session_now();
            let en = self.store.settings().language == "en";
            let msg = if en {
                format!("Closed {closed_cnt} duplicate tab(s)")
            } else {
                format!("Đã đóng {closed_cnt} tab trùng lặp")
            };
            self.show_page_toast(&msg);
            self.push_chrome_state();
        }

        fn hibernate_tab_now(&mut self, tid: &str) {
            if self.is_tab_in_split(tid) || self.active_tab().id == tid {
                return;
            }
            if let Some(t) = self.tabs.iter_mut().find(|x| x.id == tid) {
                self.tab_wvs.remove(tid);
                self.suspended_tabs.remove(tid);
                t.hibernated = true;
                t.suspended = false;
                t.wv_can_back = false;
                t.wv_can_forward = false;
                memory::trim_working_set();
                self.push_chrome_state();
            }
        }

        fn open_command_palette(&mut self) {
            self.ensure_tab_webview(self.active_idx);
            let s = self.store.settings();
            let tabs_j: Vec<Value> = self
                .tabs
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    json!({
                        "id": t.id,
                        "title": t.title,
                        "url": display_url_for(&t.url, self.daemon_port),
                        "active": i == self.active_idx,
                        "group": t.group,
                    })
                })
                .collect();
            let bms_j: Vec<Value> = self
                .store
                .bookmarks()
                .into_iter()
                .take(15)
                .map(|b| json!({ "title": b.title, "url": b.url }))
                .collect();
            let cfg = json!({
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
                "split_active": self.split_pair.is_some(),
                "sidebar_open": self.sidebar_open,
                "tabs": tabs_j,
                "bookmarks": bms_j,
            });
            if let Some(wv) = self.active_wv() {
                let _ = wv.focus();
                let _ = wv.evaluate_script(&format!(
                    "window.__nb && window.__nb.openCommandPalette({cfg});"
                ));
            }
        }

        fn open_site_info(&mut self) {
            self.ensure_tab_webview(self.active_idx);
            let Some(wv) = self.active_wv() else { return; };
            let cur_url = wv
                .url()
                .ok()
                .filter(|u| !u.is_empty() && u != "about:blank")
                .unwrap_or_else(|| self.active_tab().url.clone());
            let disp = display_url_for(&cur_url, self.daemon_port);
            let host = favicon_host_for(&cur_url);
            let clean_url = storage::strip_tracking_params(&cur_url);
            let s = self.store.settings();
            let allowlisted = !host.is_empty() && self.store.is_host_allowlisted(&host);
            let cfg = json!({
                "url": cur_url,
                "display_url": disp,
                "clean_url": clean_url,
                "host": host,
                "https": cur_url.starts_with("https://"),
                "internal": cur_url.starts_with(&format!("http://127.0.0.1:{}", self.daemon_port)),
                "doh_enabled": s.doh_enabled,
                "doh_label": s.doh_provider_label(),
                "anti_dpi": s.anti_dpi,
                "shield_enabled": self.shield_enabled.load(Ordering::Relaxed),
                "allowlisted": allowlisted,
                "blocked": self.blocked_count.load(Ordering::Relaxed),
                "theme": self.effective_overlay_theme(&s.theme_mode),
                "accent": s.accent_color,
                "lang": s.language,
            });
            let _ = wv.evaluate_script(&format!(
                "window.__nb && window.__nb.showSiteInfoPopover({cfg});"
            ));
        }

        fn toggle_pip(&self) {
            if let Some(wv) = self.active_wv() {
                let _ = wv.evaluate_script("window.__nb && window.__nb.togglePiP();");
            }
        }

        fn copy_clean_url(&self) {
            let cur_url = self
                .active_wv()
                .and_then(|wv| wv.url().ok())
                .filter(|u| !u.is_empty() && u != "about:blank")
                .unwrap_or_else(|| self.active_tab().url.clone());
            let clean = storage::strip_tracking_params(&cur_url);
            let en = self.store.settings().language == "en";
            if adblock::copy_text_to_clipboard(self.window.hwnd(), &clean) {
                self.show_page_toast(if en {
                    "Copied clean URL (trackers stripped)"
                } else {
                    "Đã chép URL sạch (đã xoá mã theo dõi)"
                });
            }
        }

        fn ensure_wait_poller(&mut self) {
            if self
                .wait_poll_active
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                let px = self.proxy.clone();
                let flag = Arc::clone(&self.wait_poll_active);
                let stop = Arc::clone(&self.stop);
                thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) && flag.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(90));
                        if stop.load(Ordering::Relaxed) || !flag.load(Ordering::Relaxed) {
                            break;
                        }
                        if px.send_event(AppEvent::PollWaits).is_err() {
                            break;
                        }
                    }
                    flag.store(false, Ordering::Relaxed);
                });
            }
        }

        fn scan_content_dom(&self) {
            let Some(wv) = self.active_wv() else { return; };
            let flag = if self.overlay_on { "true" } else { "false" };
            let _ = wv.evaluate_script(&format!("window.__nb && window.__nb.scan({flag});"));
        }

        fn handle_shortcut(&mut self, act: ShortcutAction) {
            match act {
                ShortcutAction::NewTab => {
                    let nt = self.newtab_url.clone();
                    self.open_new_tab(nt, false);
                }
                ShortcutAction::NewIncognitoTab => {
                    let iu = self.incognito_url.clone();
                    self.open_new_tab(iu, true);
                }
                ShortcutAction::CloseTab => {
                    let id = self.active_tab().id.clone();
                    self.close_tab(&id);
                }
                ShortcutAction::ReopenClosedTab => {
                    self.reopen_closed_at(0);
                }
                ShortcutAction::NextTab => {
                    let vis = self.visible_web_tab_indices();
                    if !vis.is_empty() {
                        let next = if let Some(p) = vis.iter().position(|&i| i == self.active_idx) {
                            vis[(p + 1) % vis.len()]
                        } else {
                            vis[0]
                        };
                        self.switch_tab_by_index(next);
                    }
                }
                ShortcutAction::PrevTab => {
                    let vis = self.visible_web_tab_indices();
                    if !vis.is_empty() {
                        let prev = if let Some(p) = vis.iter().position(|&i| i == self.active_idx) {
                            vis[(p + vis.len() - 1) % vis.len()]
                        } else {
                            *vis.last().unwrap()
                        };
                        self.switch_tab_by_index(prev);
                    }
                }
                ShortcutAction::SelectTabIndex(idx) => {
                    let vis = self.visible_web_tab_indices();
                    if let Some(&target) = vis.get(idx) {
                        self.switch_tab_by_index(target);
                    }
                }
                ShortcutAction::SelectLastTab => {
                    let vis = self.visible_web_tab_indices();
                    if let Some(&target) = vis.last() {
                        self.switch_tab_by_index(target);
                    }
                }
                ShortcutAction::FocusOmnibox => {
                    let _ = self.chrome_wv.focus();
                    let _ = self
                        .chrome_wv
                        .evaluate_script("window.__focusOmnibox && window.__focusOmnibox();");
                }
                ShortcutAction::Reload => {
                    self.reload_active_tab();
                }
                ShortcutAction::HardReload => {
                    if let Some(wv) = self.active_wv() {
                        adblock::hard_reload(wv);
                    } else {
                        self.reload_active_tab();
                    }
                }
                ShortcutAction::Print => {
                    if let Some(wv) = self.active_wv() {
                        let _ = wv.evaluate_script("window.print();");
                    }
                }
                ShortcutAction::ViewSource => {
                    let cur = self.active_wv().and_then(|wv| wv.url().ok()).unwrap_or_default();
                    if cur.starts_with("http://") || cur.starts_with("https://") {
                        let incog = self.active_tab().incognito;
                        self.open_tab_with_options(format!("view-source:{cur}"), incog, true, true);
                    }
                }
                ShortcutAction::FindStep(back) => {
                    let _ = self.chrome_wv.evaluate_script(&format!("window.__findStep && window.__findStep({back});"));
                }
                ShortcutAction::GoHome => {
                    let nt = self.newtab_url.clone();
                    self.navigate_active_tab(nt);
                }
                ShortcutAction::CloseWindow => {
                    if !self.boost_hide() {
                        let _ = self.proxy.send_event(AppEvent::QuitNow);
                    }
                }
                ShortcutAction::QuitApp => {
                    let _ = self.proxy.send_event(AppEvent::QuitNow);
                }
                ShortcutAction::Back => {
                    self.go_back_active_tab();
                }
                ShortcutAction::Forward => {
                    self.go_forward_active_tab();
                }
                ShortcutAction::OpenFindBar => {
                    let _ = self.chrome_wv.focus();
                    let _ = self
                        .chrome_wv
                        .evaluate_script("window.__openFindBar && window.__openFindBar();");
                }
                ShortcutAction::CloseFindBar => {
                    self.close_link_peek();
                    self.close_ext_popup();
                    if self.f11_fullscreen {
                        self.f11_fullscreen = false;
                        if !self.web_fullscreen {
                            self.window.set_fullscreen(None);
                        }
                        self.sync_visibility_and_bounds();
                    }
                    if self.active_tab().loading {
                        self.stop_active_tab_load();
                    }
                    let _ = self
                        .chrome_wv
                        .evaluate_script("window.__closeFindBar && window.__closeFindBar();");
                }
                ShortcutAction::ZoomIn => {
                    self.zoom = (((self.zoom + 0.1) * 10.0).round() / 10.0).min(2.5);
                    if let Some(wv) = self.active_wv() {
                        let _ = wv.zoom(self.zoom);
                    }
                    self.push_chrome_state();
                }
                ShortcutAction::ZoomOut => {
                    self.zoom = (((self.zoom - 0.1) * 10.0).round() / 10.0).max(0.5);
                    if let Some(wv) = self.active_wv() {
                        let _ = wv.zoom(self.zoom);
                    }
                    self.push_chrome_state();
                }
                ShortcutAction::ZoomReset => {
                    self.zoom = 1.0;
                    if let Some(wv) = self.active_wv() {
                        let _ = wv.zoom(1.0);
                    }
                    self.push_chrome_state();
                }
                ShortcutAction::ToggleFullscreen => {
                    self.f11_fullscreen = !self.f11_fullscreen;
                    if self.f11_fullscreen || self.web_fullscreen {
                        self.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
                    } else {
                        self.window.set_fullscreen(None);
                    }
                    self.sync_visibility_and_bounds();
                }
                ShortcutAction::ToggleDevTools => {
                    if let Some(wv) = self.active_wv() {
                        if wv.is_devtools_open() {
                            wv.close_devtools();
                        } else {
                            wv.open_devtools();
                        }
                    }
                }
                ShortcutAction::ToggleSidebar => {
                    self.sidebar_open = !self.sidebar_open;
                    self.sync_visibility_and_bounds();
                    if self.sidebar_open {
                        self.scan_content_dom();
                    }
                    self.push_chrome_state();
                }
                ShortcutAction::OpenSettings => self.open_internal_hub("settings"),
                ShortcutAction::OpenHistory => self.open_internal_hub("history"),
                ShortcutAction::OpenDownloads => self.open_internal_hub("downloads"),
                ShortcutAction::OpenBookmarks => self.open_internal_hub("bookmarks"),
                ShortcutAction::ToggleBookmark => {
                    self.open_bookmark_editor_current(52.0);
                }
                ShortcutAction::ToggleBookmarksBar => {
                    let mut s = self.store.settings();
                    s.show_bookmarks_bar = !s.show_bookmarks_bar;
                    self.store.update_settings(s);
                    self.sync_visibility_and_bounds();
                    self.push_chrome_state();
                }
                ShortcutAction::ClearBrowsingData => {
                    self.store.remove_history(None);
                    let proxy_cl = self.proxy.clone();
                    if let Some(wv) = self.first_normal_wv() {
                        adblock::clear_webview_browsing_data(wv, move || {
                            let _ = proxy_cl.send_event(AppEvent::HubSync("free_ram".to_string()));
                        });
                    }
                }
                ShortcutAction::CapturePage => {
                    self.open_capture_overlay();
                }
                ShortcutAction::ToggleReaderMode => {
                    self.toggle_reader_mode();
                }
                ShortcutAction::ToggleSplitView => {
                    self.toggle_split_view();
                }
                ShortcutAction::TogglePiP => {
                    self.toggle_pip();
                }
                ShortcutAction::OpenCommandPalette => {
                    self.open_command_palette();
                }
                ShortcutAction::CopyCleanUrl => {
                    self.copy_clean_url();
                }
            }
        }
    }

    let init_last_dl_id = store
        .downloads()
        .first()
        .map(|d| d.id.clone())
        .unwrap_or_default();
    let mut state = Some(AppState {
        window,
        _web_context: web_context,
        prof_dir: prof_dir_for_state,
        extra_web_contexts: HashMap::new(),
        chrome_wv,
        rail_wv,
        popover_win,
        popover_wv,
        popover_kind: None,
        omni_last_query: String::new(),
        omni_typed_query: String::new(),
        web_fullscreen: false,
        f11_fullscreen: false,
        tab_wvs: init_tab_wvs,
        suspended_tabs: HashSet::new(),
        sidebar_wv,
        proxy,
        store,
        browser_args,
        tabs: init_tabs,
        closed_tabs: Vec::new(),
        active_idx: init_active_idx,
        last_web_tab_id: None,
        next_tab_seq: init_next_seq,
        next_req_seq: 1,
        pending_live: HashMap::new(),
        pending_waits: HashMap::new(),
        wait_poll_active: Arc::new(AtomicBool::new(false)),
        pending_open: HashMap::new(),
        cooled_tabs: RefCell::new(HashSet::new()),
        agent_sessions: HashMap::new(),
        boost_hidden: false,
        spare_tab: None,
        last_tab_open_ms: 0,
        pending_chrome_probe: None,
        sidebar_open: false,
        overlay_on: false,
        zoom: boot_settings.default_zoom,
        newtab_url,
        incognito_url,
        daemon_port,
        shield_enabled,
        blocked_count,
        stop: Arc::clone(&stop),
        cursor_pos: (0.0, 0.0),
        last_valid_win_size: init_win_size,
        split_pair: None,
        split_bar_wv: None,
        split_ratio: 0.5,
        collapsed_groups: HashSet::new(),
        omni_items: Vec::new(),
        omni_cached_rows: Vec::new(),
        omni_sel: None,
        omni_x: 160.0,
        omni_width: 560.0,
        last_dl_id: init_last_dl_id,
        last_dl_page_refresh_ms: 0,
        ext_popup: None,
        peek_session: None,
        panel_bar_wv: None,
        panel_wvs: HashMap::new(),
        active_panel_id: None,
        panel_live_width: (boot_settings.web_panel_width as f64).clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH),
        anim_running: Arc::new(AtomicBool::new(false)),
        rail_width_override: None,
        rail_anim: None,
        panel_offset_x: 0.0,
        panel_anim: None,
        cws_installing: None,
        cached_mem: RefCell::new((storage::now_epoch_ms(), memory::read_process_memory())),
        last_adblock_push_ms: 0,
        last_layout_geom: (
            boot_settings.layout_mode.clone(),
            boot_settings.toolbar_density.clone(),
            boot_settings.show_bookmarks_bar,
            boot_settings.web_panel_width,
        ),
    });

    if let Some(ref mut st) = state {
        st.sync_visibility_and_bounds();
        st.push_chrome_state();
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        let Some(st) = state.as_mut() else {
            return;
        };

        if let Event::WindowEvent { window_id, .. } = &event {
            if *window_id != st.window.id() {
                if *window_id == st.popover_win.id()
                    && matches!(event, Event::WindowEvent { event: WindowEvent::Focused(false), .. })
                    && !adblock::is_app_foreground(
                        st.window.hwnd() as isize,
                        st.popover_win.hwnd() as isize,
                    )
                {
                    st.close_popover();
                }
                return;
            }
        }

        match event {
            Event::WindowEvent {
                event: WindowEvent::Resized(_),
                ..
            } => {
                st.close_popover();
                st.close_ext_popup();
                st.sync_visibility_and_bounds();
                st.push_chrome_state();
            }
            Event::WindowEvent {
                event: WindowEvent::Moved(_),
                ..
            } => {
                st.close_popover();
                st.close_ext_popup();
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(false),
                ..
            } => {
                if st.popover_kind.is_some()
                    && !adblock::is_cursor_or_focus_in_popover(st.popover_win.hwnd() as isize)
                {
                    st.close_popover();
                }
                if st.ext_popup.take().is_some() {
                    st.push_chrome_state();
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CursorMoved { position, .. },
                ..
            } => {
                let scale = st.window.scale_factor();
                let lx = position.x / scale;
                let ly = position.y / scale;
                st.cursor_pos = (lx, ly);
                if st.popover_kind.as_deref() == Some("tab_tip")
                    && lx > st.rail_width_for(st.last_valid_win_size.0) + 8.0
                    && !adblock::is_cursor_or_focus_in_popover(st.popover_win.hwnd() as isize)
                {
                    st.close_popover();
                }
                let size = st.window.inner_size().to_logical::<f64>(scale);
                let edge = if st.window.is_maximized() || st.window.fullscreen().is_some() {
                    EdgeHit::None
                } else {
                    detect_resize_edge(size.width, size.height, lx, ly, st.current_inset() + 2.0)
                };
                st.window.set_cursor_icon(match edge {
                    EdgeHit::Left | EdgeHit::Right => CursorIcon::EwResize,
                    EdgeHit::Top | EdgeHit::Bottom => CursorIcon::NsResize,
                    EdgeHit::TopLeft | EdgeHit::BottomRight => CursorIcon::NwseResize,
                    EdgeHit::TopRight | EdgeHit::BottomLeft => CursorIcon::NeswResize,
                    EdgeHit::None => CursorIcon::Default,
                });
            }
            Event::WindowEvent {
                event:
                    WindowEvent::MouseInput {
                        state: ElementState::Pressed,
                        button: MouseButton::Left,
                        ..
                    },
                ..
            } => {
                if !st.window.is_maximized() && st.window.fullscreen().is_none() {
                    let scale = st.window.scale_factor();
                    let size = st.window.inner_size().to_logical::<f64>(scale);
                    let (lx, ly) = st.cursor_pos;
                    let edge = detect_resize_edge(size.width, size.height, lx, ly, st.current_inset() + 2.0);
                    let dir = match edge {
                        EdgeHit::Left => Some(ResizeDirection::West),
                        EdgeHit::Right => Some(ResizeDirection::East),
                        EdgeHit::Top => Some(ResizeDirection::North),
                        EdgeHit::Bottom => Some(ResizeDirection::South),
                        EdgeHit::TopLeft => Some(ResizeDirection::NorthWest),
                        EdgeHit::TopRight => Some(ResizeDirection::NorthEast),
                        EdgeHit::BottomLeft => Some(ResizeDirection::SouthWest),
                        EdgeHit::BottomRight => Some(ResizeDirection::SouthEast),
                        EdgeHit::None => None,
                    };
                    if let Some(d) = dir {
                        let _ = st.window.drag_resize_window(d);
                    }
                }
            }
            Event::WindowEvent {
                event:
                    WindowEvent::MouseInput {
                        state: ElementState::Released,
                        button: MouseButton::Other(btn),
                        ..
                    },
                ..
            } => {
                if btn == 1 || btn == 4 {
                    st.go_back_active_tab();
                } else if btn == 2 || btn == 5 {
                    st.go_forward_active_tab();
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if st.boost_hide() {
                    return;
                }
                st.save_session_now();
                if st.store.sync_status().signed_in
                    && st.store.settings().auto_sync
                    && st.store.is_cloud_dirty()
                {
                    let _ = st.store.github_push_with_timeout(3);
                }
                st.stop.store(true, Ordering::Relaxed);
                state = None;
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(app_evt) => match app_evt {
                AppEvent::AnimTick => {
                    let now = storage::now_epoch_ms();
                    let mut layout_dirty = false;
                    let mut panel_only_dirty = false;

                    if let Some((from_w, to_w, start_ms, dur_ms)) = st.rail_anim {
                        let t = ((now.saturating_sub(start_ms)) as f64 / (dur_ms.max(1) as f64))
                            .clamp(0.0, 1.0);
                        let ease = 1.0 - (1.0 - t).powi(3);
                        if t >= 1.0 {
                            st.rail_anim = None;
                            st.rail_width_override = None;
                        } else {
                            st.rail_width_override = Some((from_w + (to_w - from_w) * ease).round());
                        }
                        layout_dirty = true;
                    }

                    if let Some((pid, from_dx, to_dx, start_ms, dur_ms, hide_on_end)) =
                        st.panel_anim.clone()
                    {
                        let t = ((now.saturating_sub(start_ms)) as f64 / (dur_ms.max(1) as f64))
                            .clamp(0.0, 1.0);
                        let ease = 1.0 - (1.0 - t).powi(3);
                        if t >= 1.0 {
                            st.panel_anim = None;
                            st.panel_offset_x = 0.0;
                            let _ = (pid, hide_on_end);
                        } else {
                            st.panel_offset_x = from_dx + (to_dx - from_dx) * ease;
                        }
                        panel_only_dirty = true;
                    }

                    if layout_dirty {
                        st.sync_visibility_and_bounds();
                    } else if panel_only_dirty {
                        st.sync_floating_panel_bounds();
                    }

                    if st.rail_anim.is_none() && st.panel_anim.is_none() {
                        st.anim_running.store(false, Ordering::Release);
                    }
                }
                AppEvent::TickRam => {
                    if st.popover_kind.as_deref() == Some("tab_tip")
                        && !adblock::is_cursor_or_focus_in_popover(st.popover_win.hwnd() as isize)
                        && st.cursor_pos.0 > st.rail_width_for(st.last_valid_win_size.0) + 8.0
                    {
                        st.close_popover();
                    }
                    st.cool_background_tabs();
                    st.prepare_spare_tab();
                    if is_hidden_mode() && !st.window.is_visible() {
                        let limit = idle_quit_ms();
                        let now = storage::now_epoch_ms();
                        let last = LAST_AGENT_MS.load(Ordering::Relaxed);
                        let busy = st.store.downloads().iter().any(|d| d.state == "in_progress");
                        if limit > 0 && last > 0 && now.saturating_sub(last) >= limit && !busy {
                            st.save_session_now();
                            std::process::exit(0);
                        }
                    }
                    st.hibernate_idle_tabs();
                    if st.store.should_auto_push() {
                        let st_bg = Arc::clone(&st.store);
                        let px_bg = st.proxy.clone();
                        thread::spawn(move || {
                            let _ = st_bg.github_push_with_timeout(10);
                            let _ = px_bg.send_event(AppEvent::HubSync("cloud_synced".to_string()));
                        });
                    }
                    st.push_chrome_state();
                }
                AppEvent::AdBlocked => {
                    let now_ms = storage::now_epoch_ms();
                    if now_ms.saturating_sub(st.last_adblock_push_ms) >= 400 {
                        st.last_adblock_push_ms = now_ms;
                        st.push_chrome_state();
                    }
                }
                AppEvent::AudioChanged { tab_id, playing } => {
                    if let Some(t) = st.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.playing_audio = playing;
                    }
                    st.push_chrome_state();
                }
                AppEvent::WebFullscreenChanged { tab_id, fullscreen } => {
                    if st.active_tab().id == tab_id {
                        st.web_fullscreen = fullscreen;
                        if st.web_fullscreen || st.f11_fullscreen {
                            st.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
                        } else {
                            st.window.set_fullscreen(None);
                        }
                        st.sync_visibility_and_bounds();
                    }
                }
                AppEvent::OmniSuggestReady { query, suggestions } => {
                    if query.is_empty() || query != st.omni_last_query {
                        return;
                    }
                    let s = st.store.settings();
                    let mut changed = false;
                    for sug in suggestions {
                        if st.omni_cached_rows.len() >= 8 {
                            break;
                        }
                        let url = s.search_url_for(&sug);
                        if st.omni_items.iter().any(|u| u == &url) {
                            continue;
                        }
                        st.omni_items.push(url.clone());
                        st.omni_cached_rows.push(json!({
                            "kind": "search",
                            "title": sug,
                            "hint": "",
                            "url": url,
                            "badge": "",
                            "tab_id": "",
                            "favicon": "",
                        }));
                        changed = true;
                    }
                    if changed {
                        let rows = st.omni_cached_rows.clone();
                        st.render_omnibox_popup(Some(Value::Array(rows)));
                    }
                }
                AppEvent::PopoverIpc(raw) => {
                    if let Ok(msg) = serde_json::from_str::<Value>(&raw) {
                        match msg["cmd"].as_str().unwrap_or("") {
                            "close_popover" => st.close_popover(),
                            "split_pick_tab" => {
                                let side = msg["side"].as_str().unwrap_or("left").to_string();
                                let picked = msg["tab_id"].as_str().unwrap_or("").to_string();
                                st.close_popover();
                                if let Some((l, r)) = st.active_split_pair() {
                                    let target_id = if picked == "__new__" {
                                        let cur_side_id = if side == "right" { &r } else { &l };
                                        let incog = st.tabs.iter().find(|t| &t.id == cur_side_id).is_some_and(|t| t.incognito);
                                        let nt = if incog { st.incognito_url.clone() } else { st.newtab_url.clone() };
                                        st.open_tab_with_options(nt, incog, true, true);
                                        st.active_tab().id.clone()
                                    } else {
                                        picked
                                    };
                                    if !target_id.is_empty() && st.tabs.iter().any(|t| t.id == target_id) {
                                        if side == "right" && target_id != l {
                                            st.split_pair = Some((l, target_id.clone()));
                                        } else if side != "right" && target_id != r {
                                            st.split_pair = Some((target_id.clone(), r));
                                        }
                                        if let Some(pos) = st.tabs.iter().position(|t| t.id == target_id) {
                                            st.active_idx = pos;
                                            st.tabs[pos].last_active_ms = storage::now_epoch_ms();
                                        }
                                        st.sync_visibility_and_bounds();
                                        if let Some(wv) = st.active_wv() {
                                            let _ = wv.focus();
                                        }
                                        st.push_chrome_state();
                                    }
                                }
                            }
                            "tab_tip_action" => {
                                let act = msg["action"].as_str().unwrap_or("");
                                let id = msg["id"].as_str().unwrap_or("").to_string();
                                st.close_popover();
                                if !id.is_empty() {
                                    match act {
                                        "close" => st.close_tab(&id),
                                        "mute" => st.toggle_mute_tab(&id),
                                        "switch" => st.switch_tab(&id),
                                        _ => {}
                                    }
                                }
                            }
                            "omni_pick" => {
                                let kind = msg["kind"].as_str().unwrap_or("");
                                let url = msg["url"].as_str().unwrap_or("");
                                let tab_id = msg["tab_id"].as_str().unwrap_or("");
                                let copy_val = msg["copy_val"].as_str().unwrap_or("");
                                st.omni_items.clear();
                                st.omni_cached_rows.clear();
                                st.omni_last_query.clear();
                                st.omni_sel = None;
                                st.close_popover();
                                if kind == "calc" && !copy_val.is_empty() {
                                    if adblock::copy_text_to_clipboard(st.window.hwnd(), copy_val) {
                                        let en = st.store.settings().language == "en";
                                        st.show_page_toast(&if en {
                                            format!("Copied result: {copy_val}")
                                        } else {
                                            format!("Đã chép kết quả: {copy_val}")
                                        });
                                    }
                                } else if kind == "tab" && !tab_id.is_empty() {
                                    st.switch_tab(tab_id);
                                } else if !url.is_empty() {
                                    let s = st.store.settings();
                                    let norm = normalize_omnibox_input(url, st.daemon_port, &s);
                                    if !norm.is_empty() {
                                        st.navigate_active_tab(norm);
                                    }
                                }
                            }
                            "ext_pop_action" => {
                                let act = msg["action"].as_str().unwrap_or("");
                                let id = msg["id"].as_str().unwrap_or("").trim().to_string();
                                match act {
                                    "cws" => {
                                        st.close_popover();
                                        st.open_new_tab(
                                            "https://chromewebstore.google.com/category/extensions".to_string(),
                                            false,
                                        );
                                    }
                                    "manage" => {
                                        st.close_popover();
                                        st.open_internal_hub("extensions");
                                    }
                                    "open" if !id.is_empty() => {
                                        st.close_popover();
                                        let anchor = (st.last_valid_win_size.0 - 150.0).max(240.0);
                                        st.toggle_extension_popup(&id, anchor);
                                    }
                                    "pin" if !id.is_empty() => {
                                        let pinned = msg["pinned"].as_bool().unwrap_or(true);
                                        st.store.set_extension_pinned(&id, pinned);
                                        let _ = st.proxy.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                                    }
                                    "toggle" if !id.is_empty() => {
                                        let enabled = msg["enabled"].as_bool().unwrap_or(true);
                                        let st_ext = Arc::clone(&st.store);
                                        let px_ext = st.proxy.clone();
                                        let id_cb = id.clone();
                                        let wv_ref = st.active_wv().unwrap_or(&st.chrome_wv);
                                        adblock::set_browser_extension_enabled_async(wv_ref, &id, enabled, move |res| {
                                            if res.is_ok() {
                                                st_ext.set_extension_enabled(&id_cb, enabled);
                                                let _ = px_ext.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                                            }
                                        });
                                    }
                                    _ => {}
                                }
                            }
                            "dl_pop_action" => {
                                let act = msg["action"].as_str().unwrap_or("");
                                let path = msg["path"].as_str().unwrap_or("");
                                match act {
                                    "open_file" if !path.is_empty() => {
                                        st.close_popover();
                                        let _ = adblock::shell_open_file(path);
                                    }
                                    "show_folder" if !path.is_empty() => {
                                        st.close_popover();
                                        let _ = adblock::shell_reveal_in_folder(path);
                                    }
                                    "open_hub" => {
                                        st.close_popover();
                                        st.open_internal_hub("downloads");
                                    }
                                    _ => {}
                                }
                            }
                            "workspace_action" => {
                                match msg["action"].as_str().unwrap_or("") {
                                    "switch" => {
                                        if let Some(id) = msg["id"].as_str() {
                                            st.switch_workspace(id);
                                        }
                                    }
                                    "create" => {
                                        if let Some(name) = msg["name"].as_str() {
                                            st.create_workspace(name);
                                        }
                                    }
                                    "delete" => {
                                        if let Some(id) = msg["id"].as_str() {
                                            st.delete_workspace(id);
                                        }
                                    }
                                    "manage" => {
                                        st.close_popover();
                                        st.open_settings_section("workspacesBlock");
                                    }
                                    _ => {}
                                }
                            }
                            "rc_action" => {
                                match msg["action"].as_str().unwrap_or("") {
                                    "reopen" => {
                                        let idx = msg["index"].as_u64().unwrap_or(0) as usize;
                                        st.reopen_closed_at(idx);
                                    }
                                    "clear" => {
                                        st.closed_tabs.clear();
                                        st.show_recently_closed_popover(false);
                                    }
                                    _ => {}
                                }
                            }
                            _ => {}
                        }
                    }
                }
                AppEvent::PeekIpc(raw) => {
                    if let Ok(msg) = serde_json::from_str::<Value>(&raw) {
                        match msg["cmd"].as_str().unwrap_or("") {
                            "peek_close" => st.close_link_peek(),
                            "peek_promote" => st.promote_link_peek(),
                            "peek_reload" => st.reload_link_peek(),
                            "show_tip" => {
                                let text = msg["text"].as_str().unwrap_or("");
                                let x = msg["x"].as_f64().unwrap_or(0.0);
                                let y = msg["y"].as_f64().unwrap_or(0.0);
                                let w = msg["w"].as_f64().unwrap_or(28.0);
                                let h = msg["h"].as_f64().unwrap_or(28.0);
                                st.show_tooltip_popover("peek", text, x, y, w, h);
                            }
                            "hide_tip" => st.hide_tooltip_popover(),
                            "copy_text" => {
                                if let Some(txt) = msg["text"].as_str().filter(|s| !s.is_empty()) {
                                    if adblock::copy_text_to_clipboard(st.window.hwnd(), txt) {
                                        if let Some(t) = msg["toast"].as_str().filter(|s| !s.is_empty()) {
                                            st.show_page_toast(t);
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                AppEvent::PanelBarIpc(raw) => {
                    if let Ok(msg) = serde_json::from_str::<Value>(&raw) {
                        match msg["cmd"].as_str().unwrap_or("") {
                            "panel_close" => st.close_web_panel(),
                            "panel_promote" => st.promote_web_panel(),
                            "panel_reload" => st.reload_web_panel(),
                            "panel_back" => {
                                if let Some(ref pid) = st.active_panel_id {
                                    if let Some(pwv) = st.panel_wvs.get(pid) {
                                        let _ = pwv.evaluate_script("history.back();");
                                    }
                                }
                            }
                            "panel_resize" => {
                                if let Some(w_req) = msg["width"].as_f64() {
                                    let (win_w, _) = st.last_valid_win_size;
                                    let inset = st.current_inset();
                                    let w = (win_w - inset * 2.0).max(320.0);
                                    let rail_w = st.rail_width_for(win_w);
                                    let max_w = (w - rail_w - 56.0).clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH);
                                    let clamped = w_req.clamp(PANEL_MIN_WIDTH, max_w);
                                    st.panel_live_width = clamped;
                                    st.sync_floating_panel_bounds();
                                    if msg["commit"].as_bool() == Some(true) {
                                        let mut s = st.store.settings();
                                        s.web_panel_width = clamped.round() as u32;
                                        st.store.update_settings(s);
                                    }
                                }
                            }
                            "show_tip" => {
                                let text = msg["text"].as_str().unwrap_or("");
                                let x = msg["x"].as_f64().unwrap_or(0.0);
                                let y = msg["y"].as_f64().unwrap_or(0.0);
                                let w = msg["w"].as_f64().unwrap_or(28.0);
                                let h = msg["h"].as_f64().unwrap_or(28.0);
                                st.show_tooltip_popover("panel_bar", text, x, y, w, h);
                            }
                            "hide_tip" => st.hide_tooltip_popover(),
                            "copy_text" => {
                                if let Some(txt) = msg["text"].as_str().filter(|s| !s.is_empty()) {
                                    if adblock::copy_text_to_clipboard(st.window.hwnd(), txt) {
                                        if let Some(t) = msg["toast"].as_str().filter(|s| !s.is_empty()) {
                                            st.show_page_toast(t);
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                AppEvent::SplitBarIpc(raw) => {
                    if let Ok(msg) = serde_json::from_str::<Value>(&raw) {
                        match msg["cmd"].as_str().unwrap_or("") {
                            "split_focus" => {
                                let side = msg["side"].as_str().unwrap_or("left");
                                if let Some((l, r)) = st.active_split_pair() {
                                    let tid = if side == "right" { r } else { l };
                                    if let Some(pos) = st.tabs.iter().position(|t| t.id == tid) {
                                        st.active_idx = pos;
                                        st.tabs[pos].last_active_ms = storage::now_epoch_ms();
                                        if let Some(wv) = st.active_wv() {
                                            let _ = wv.focus();
                                        }
                                        st.push_chrome_state();
                                    }
                                }
                            }
                            "split_swap" => {
                                if let Some((l, r)) = st.active_split_pair() {
                                    st.split_pair = Some((r, l));
                                    st.sync_visibility_and_bounds();
                                    st.push_chrome_state();
                                }
                            }
                            "split_resize" => {
                                if let Some(r) = msg["ratio"].as_f64() {
                                    st.split_ratio = r.clamp(0.24, 0.76);
                                    st.sync_visibility_and_bounds();
                                }
                            }
                            "split_keep_only" => {
                                let side = msg["side"].as_str().unwrap_or("left");
                                if let Some((l, r)) = st.active_split_pair() {
                                    let keep_id = if side == "right" { r } else { l };
                                    st.split_pair = None;
                                    if let Some(pos) = st.tabs.iter().position(|t| t.id == keep_id) {
                                        st.active_idx = pos;
                                        st.tabs[pos].last_active_ms = storage::now_epoch_ms();
                                    }
                                    st.sync_visibility_and_bounds();
                                    if let Some(wv) = st.active_wv() {
                                        let _ = wv.focus();
                                    }
                                    st.push_chrome_state();
                                }
                            }
                            "split_close_side" => {
                                let side = msg["side"].as_str().unwrap_or("right");
                                if let Some((l, r)) = st.active_split_pair() {
                                    let (close_id, keep_id) = if side == "right" { (r, l) } else { (l, r) };
                                    st.split_pair = None;
                                    let is_blank_nt = st.tabs.iter().find(|t| t.id == close_id).is_some_and(|t| {
                                        !t.is_home_pin && (t.url == st.newtab_url || t.url == st.incognito_url)
                                    });
                                    if let Some(pos) = st.tabs.iter().position(|t| t.id == keep_id) {
                                        st.active_idx = pos;
                                        st.tabs[pos].last_active_ms = storage::now_epoch_ms();
                                    }
                                    if is_blank_nt {
                                        st.close_tab(&close_id);
                                    } else {
                                        st.sync_visibility_and_bounds();
                                        if let Some(wv) = st.active_wv() {
                                            let _ = wv.focus();
                                        }
                                        st.push_chrome_state();
                                    }
                                }
                            }
                            "split_open_picker" => {
                                let side = msg["side"].as_str().unwrap_or("left");
                                let ax = msg["x"].as_f64().unwrap_or(240.0);
                                st.show_split_picker_popover(side, ax);
                            }
                            "show_tip" => {
                                let text = msg["text"].as_str().unwrap_or("");
                                let x = msg["x"].as_f64().unwrap_or(0.0);
                                let y = msg["y"].as_f64().unwrap_or(0.0);
                                let w = msg["w"].as_f64().unwrap_or(28.0);
                                let h = msg["h"].as_f64().unwrap_or(28.0);
                                st.show_tooltip_popover("split_bar", text, x, y, w, h);
                            }
                            "hide_tip" => st.hide_tooltip_popover(),
                            _ => {}
                        }
                    }
                }
                AppEvent::TabFocused(tab_id) => {
                    st.close_ext_popup();
                    if st
                        .active_split_pair()
                        .is_some_and(|(l, r)| l == tab_id || r == tab_id)
                        && st.active_tab().id != tab_id
                    {
                        if let Some(pos) = st.tabs.iter().position(|t| t.id == tab_id) {
                            st.active_idx = pos;
                            st.tabs[pos].last_active_ms = storage::now_epoch_ms();
                            st.push_chrome_state();
                        }
                    }
                }
                AppEvent::PageTranslateBatchReady {
                    tab_id,
                    batch_id,
                    ok,
                    segments,
                    lang_pair,
                } => {
                    if let Some(wv) = st.wv_for(&tab_id) {
                        let bid_j = serde_json::to_string(&batch_id).unwrap_or_else(|_| "\"\"".into());
                        let seg_j = serde_json::to_string(&segments).unwrap_or_else(|_| "[]".into());
                        let lp_j = serde_json::to_string(&lang_pair).unwrap_or_else(|_| "\"\"".into());
                        let _ = wv.evaluate_script(&format!(
                            "window.__nb && window.__nb.onPageTranslateBatch({bid_j}, {ok}, {seg_j}, {lp_j});"
                        ));
                    }
                }
                AppEvent::TranslateReady {
                    tab_id,
                    req_id,
                    ok,
                    translated,
                    lang_pair,
                    err,
                } => {
                    if let Some(wv) = st.wv_for(&tab_id).or_else(|| st.active_wv()) {
                        let req_j = serde_json::to_string(&req_id).unwrap_or_else(|_| "\"\"".into());
                        let tr_j = serde_json::to_string(&translated).unwrap_or_else(|_| "\"\"".into());
                        let lp_j = serde_json::to_string(&lang_pair).unwrap_or_else(|_| "\"\"".into());
                        let err_j = serde_json::to_string(&err).unwrap_or_else(|_| "\"\"".into());
                        let _ = wv.evaluate_script(&format!(
                            "window.__nb && window.__nb.onQuickTranslateResult({req_j}, {ok}, {tr_j}, {lp_j}, {err_j});"
                        ));
                    }
                }
                AppEvent::VideoToast { text } => {
                    st.show_page_toast(&text);
                }
                AppEvent::DownloadUpdated => {
                    let dls = st.store.downloads();
                    if let Some(first) = dls.first() {
                        if first.id != st.last_dl_id {
                            st.last_dl_id = first.id.clone();
                            st.show_downloads_popover(false);
                        } else if st.popover_kind.as_deref() == Some("downloads") {
                            st.show_downloads_popover(false);
                        }
                        let now_ms = storage::now_epoch_ms();
                        let should_refresh_page = first.state != "in_progress"
                            || now_ms.saturating_sub(st.last_dl_page_refresh_ms) >= 350;
                        if should_refresh_page {
                            st.last_dl_page_refresh_ms = now_ms;
                            for (t, wv) in st
                                .tabs
                                .iter()
                                .filter_map(|t| st.tab_wvs.get(&t.id).map(|w| (t, w)))
                            {
                                if t.url.contains("/downloads") {
                                    let _ = wv.evaluate_script(
                                        "if(window.loadState) window.loadState();",
                                    );
                                }
                            }
                        }
                    }
                    st.push_chrome_state();
                }
                AppEvent::CwsInstallProgress { ext_id, name, pct } => {
                    st.cws_installing = Some((ext_id, name, pct));
                    st.push_chrome_state();
                }
                AppEvent::ExtensionStaged { cws_id, res } => match res {
                    Ok(mut meta) => {
                        let ext_dir = PathBuf::from(&meta.path);
                        let st_ext = Arc::clone(&st.store);
                        let px_ext = st.proxy.clone();
                        let name_ok = meta.name.clone();
                        let en = st.store.settings().language == "en";
                        let wv_ref = st.active_wv().unwrap_or(&st.chrome_wv);
                        adblock::add_browser_extension_async(wv_ref, &ext_dir, move |add_res| {
                            match add_res {
                                Ok((id, rt_name, enabled)) => {
                                    meta.id = id;
                                    if meta.name.is_empty() && !rt_name.is_empty() {
                                        meta.name = rt_name;
                                    }
                                    meta.enabled = enabled;
                                    meta.pinned = true;
                                    let final_name = if meta.name.is_empty() {
                                        name_ok
                                    } else {
                                        meta.name.clone()
                                    };
                                    st_ext.upsert_extension(meta);
                                    let msg = if en {
                                        format!("ext_toast:Installed & pinned {final_name} to toolbar")
                                    } else {
                                        format!("ext_toast:Đã tự cài & ghim {final_name} lên thanh công cụ")
                                    };
                                    let _ = px_ext.send_event(AppEvent::HubSync(msg));
                                    if let Some(cid) = cws_id.clone() {
                                        let _ = px_ext.send_event(AppEvent::HubSync(format!(
                                            "cws_done_ok:{cid}"
                                        )));
                                    }
                                }
                                Err(err) => {
                                    let _ = px_ext.send_event(AppEvent::HubSync(
                                        format!("ext_toast:{err}"),
                                    ));
                                    if let Some(cid) = cws_id.clone() {
                                        let _ = px_ext.send_event(AppEvent::HubSync(format!(
                                            "cws_done_err:{cid}:{err}"
                                        )));
                                    }
                                }
                            }
                        });
                    }
                    Err(err) => {
                        st.cws_installing = None;
                        st.push_chrome_state();
                        st.show_page_toast(&err);
                        if let Some(ref cid) = cws_id {
                            st.notify_cws_install_result(cid, false, &err);
                        }
                    }
                }
                AppEvent::HubSync(kind) => match kind.as_str() {
                    "settings_changed" => {
                        st.sync_live_theme_and_settings();
                    }
                    "bookmarks_changed" | "free_ram" => {
                        st.push_chrome_state();
                    }
                    "hibernate_bg" => {
                        st.hibernate_background_now();
                    }
                    "go_home" => {
                        st.go_home();
                    }
                    "cloud_synced" => {
                        st.sync_live_theme_and_settings();
                        for (t, wv) in st.tabs.iter().filter_map(|t| st.tab_wvs.get(&t.id).map(|w| (t, w))) {
                            if t.url.contains("/sync") || t.url.contains("/settings") {
                                let _ = wv.evaluate_script("if(window.loadState) window.loadState();");
                            }
                        }
                    }
                    "cloud_auth_done" => {
                        let s = st.store.settings();
                        let sync = st.store.sync_status();
                        st.sync_live_theme_and_settings();
                        for wv in st.tab_wvs.values() {
                            let _ = wv.evaluate_script("if(window.loadState) window.loadState();");
                        }
                        if sync.signed_in {
                            let en = s.language == "en";
                            let msg = if en {
                                format!("Connected GitHub @{} · Auto-Sync active", sync.username)
                            } else {
                                format!("Đã đăng nhập GitHub @{} · Tự động đồng bộ đã bật", sync.username)
                            };
                            st.show_page_toast(&msg);
                        }
                    }
                    "restore_cloud_session" => {
                        if let Some(sess) = st.store.load_session() {
                            let s = st.store.settings();
                            let existing: HashSet<String> = st
                                .tabs
                                .iter()
                                .map(|t| logical_nav_url(&t.url, st.daemon_port))
                                .collect();
                            let mut added = 0usize;
                            for st_tab in &sess.tabs {
                                let norm = normalize_omnibox_input(
                                    &display_url_for(&st_tab.url, st.daemon_port),
                                    st.daemon_port,
                                    &s,
                                );
                                if norm.is_empty()
                                    || norm.ends_with("/sync")
                                    || norm.ends_with("/settings")
                                    || existing.contains(&logical_nav_url(&norm, st.daemon_port))
                                {
                                    continue;
                                }
                                let tid = format!("t{}", st.next_tab_seq);
                                st.next_tab_seq += 1;
                                let mut tab = BrowserTab::new(
                                    tid,
                                    norm,
                                    if st_tab.title.trim().is_empty() {
                                        if s.language == "en" { "New Tab".to_string() } else { "Tab mới".to_string() }
                                    } else {
                                        st_tab.title.clone()
                                    },
                                    false,
                                    false,
                                );
                                tab.pinned = st_tab.pinned;
                                tab.group = st_tab.group.clone();
                                tab.group_color = st_tab.group_color.clone();
                                tab.hibernated = true;
                                st.tabs.push(tab);
                                added += 1;
                            }
                            if added > 0 {
                                let last = st.tabs.len() - 1;
                                st.switch_tab_by_index(last);
                            }
                            st.push_chrome_state();
                        }
                    }
                    "inject_cookies" => {
                        let cookies = st.store.take_pending_cookies();
                        if let Some(wv) = st.first_normal_wv() {
                            adblock::inject_cdp_cookies(wv, &cookies);
                        }
                    }
                    "save_capture_dialog" => {
                        if let Some(cap) = st.store.get_capture() {
                            let default_name =
                                format!("nano-capture-{}.png", nano_browse::storage::now_epoch_ms());
                            let hwnd = st.window.hwnd();
                            if let Some(path) = adblock::show_save_png_dialog(hwnd, &default_name) {
                                if std::fs::write(&path, &cap.png_bytes).is_ok() {
                                    let ts = nano_browse::storage::now_epoch_ms();
                                    let fname = path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or(default_name);
                                    let sz = cap.png_bytes.len() as i64;
                                    st.store.upsert_download(nano_browse::storage::DownloadEntry {
                                        id: format!("dl_cap_{ts}"),
                                        file_name: fname,
                                        url: cap.source_url,
                                        path: path.to_string_lossy().to_string(),
                                        total_bytes: sz,
                                        received_bytes: sz,
                                        state: "completed".to_string(),
                                        started_ms: ts,
                                    });
                                }
                            }
                        }
                    }
                    "clear_browsing_data" => {
                        let proxy_cl = st.proxy.clone();
                        if let Some(wv) = st.first_normal_wv() {
                            adblock::clear_webview_browsing_data(wv, move || {
                                let _ = proxy_cl.send_event(AppEvent::HubSync("free_ram".to_string()));
                            });
                        }
                        memory::trim_working_set();
                        st.push_chrome_state();
                    }
                    "relaunch" => {
                        st.save_session_now();
                        if let Ok(mut exe) = std::env::current_exe() {
                            use std::os::windows::process::CommandExt;
                            const CREATE_NO_WINDOW: u32 = 0x08000000;
                            if exe
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.contains(".old"))
                            {
                                if let Some(primary) =
                                    exe.parent().map(|p| p.join("nano-browse.exe")).filter(|p| p.is_file())
                                {
                                    exe = primary;
                                }
                            }
                            let exe_s = exe.to_string_lossy();
                            let _ = Command::new("cmd.exe")
                                .args([
                                    "/C",
                                    &format!(
                                        "ping -n 2 127.0.0.1 >nul & start \"\" \"{exe_s}\" gui --url @restore"
                                    ),
                                ])
                                .creation_flags(CREATE_NO_WINDOW)
                                .spawn();
                        }
                        st.stop.store(true, Ordering::Relaxed);
                        state = None;
                        *control_flow = ControlFlow::Exit;
                    }
                    "pick_wallpaper_dialog" => {
                        let hwnd = st.window.hwnd();
                        if let Some(p) = adblock::show_open_wallpaper_dialog(hwnd) {
                            match st.store.install_wallpaper_from_path(&p) {
                                Ok(_) => {
                                    st.push_prefs_to_wv();
                                    for (t, wv) in st
                                        .tabs
                                        .iter()
                                        .filter_map(|t| st.tab_wvs.get(&t.id).map(|w| (t, w)))
                                    {
                                        if t.url == st.newtab_url || t.url.contains("/settings") {
                                            let _ = wv.evaluate_script(
                                                "if(window.loadWallpaper) window.loadWallpaper(); if(window.loadState) window.loadState();",
                                            );
                                        }
                                    }
                                    let en = st.store.settings().language == "en";
                                    st.show_page_toast(if en {
                                        "Wallpaper updated"
                                    } else {
                                        "Đã cập nhật hình nền mới"
                                    });
                                    st.push_chrome_state();
                                }
                                Err(err) => st.show_page_toast(&err),
                            }
                        }
                    }
                    "pick_ext_folder_dialog" => {
                        let hwnd = st.window.hwnd();
                        if let Some(p) = adblock::show_pick_extension_folder_dialog(hwnd) {
                            match st.store.stage_extension_source(&p) {
                                Ok(mut meta) => {
                                    let ext_dir = PathBuf::from(&meta.path);
                                    let st_ext = Arc::clone(&st.store);
                                    let px_ext = st.proxy.clone();
                                    let name_ok = meta.name.clone();
                                    let en_ext = st.store.settings().language == "en";
                                    let wv_ref = st.active_wv().unwrap_or(&st.chrome_wv);
                                    adblock::add_browser_extension_async(wv_ref, &ext_dir, move |res| {
                                        match res {
                                            Ok((id, rt_name, en)) => {
                                                meta.id = id;
                                                if meta.name.is_empty() && !rt_name.is_empty() {
                                                    meta.name = rt_name;
                                                }
                                                meta.enabled = en;
                                                st_ext.upsert_extension(meta);
                                                let _ = px_ext.send_event(AppEvent::HubSync(
                                                    if en_ext {
                                                        format!("ext_toast:Installed extension {name_ok}")
                                                    } else {
                                                        format!("ext_toast:Đã cài tiện ích {name_ok}")
                                                    },
                                                ));
                                            }
                                            Err(err) => {
                                                let _ = px_ext.send_event(AppEvent::HubSync(
                                                    format!("ext_toast:{err}"),
                                                ));
                                            }
                                        }
                                    });
                                }
                                Err(err) => st.show_page_toast(&err),
                            }
                        }
                    }
                    "pick_ext_package_dialog" => {
                        let hwnd = st.window.hwnd();
                        if let Some(p) = adblock::show_open_extension_package_dialog(hwnd) {
                            match st.store.stage_extension_source(&p) {
                                Ok(mut meta) => {
                                    let ext_dir = PathBuf::from(&meta.path);
                                    let st_ext = Arc::clone(&st.store);
                                    let px_ext = st.proxy.clone();
                                    let name_ok = meta.name.clone();
                                    let en_ext = st.store.settings().language == "en";
                                    let wv_ref = st.active_wv().unwrap_or(&st.chrome_wv);
                                    adblock::add_browser_extension_async(wv_ref, &ext_dir, move |res| {
                                        match res {
                                            Ok((id, rt_name, en)) => {
                                                meta.id = id;
                                                if meta.name.is_empty() && !rt_name.is_empty() {
                                                    meta.name = rt_name;
                                                }
                                                meta.enabled = en;
                                                st_ext.upsert_extension(meta);
                                                let _ = px_ext.send_event(AppEvent::HubSync(
                                                    if en_ext {
                                                        format!("ext_toast:Installed extension {name_ok}")
                                                    } else {
                                                        format!("ext_toast:Đã cài tiện ích {name_ok}")
                                                    },
                                                ));
                                            }
                                            Err(err) => {
                                                let _ = px_ext.send_event(AppEvent::HubSync(
                                                    format!("ext_toast:{err}"),
                                                ));
                                            }
                                        }
                                    });
                                }
                                Err(err) => st.show_page_toast(&err),
                            }
                        }
                    }
                    "extensions_changed" => {
                        if let Some((ref open_id, _)) = st.ext_popup {
                            let still_enabled = st
                                .store
                                .extensions()
                                .iter()
                                .any(|e| e.id == *open_id && e.enabled);
                            if !still_enabled {
                                st.ext_popup = None;
                            }
                        }
                        for (t, wv) in st
                            .tabs
                            .iter()
                            .filter_map(|t| st.tab_wvs.get(&t.id).map(|w| (t, w)))
                        {
                            if t.url.contains("/extensions") || t.url.contains("/settings") {
                                let _ = wv.evaluate_script(
                                    "if(window.loadState) window.loadState();",
                                );
                            }
                        }
                        if st.popover_kind.as_deref() == Some("extensions") {
                            st.show_extensions_popover(false);
                        }
                        st.push_chrome_state();
                    }
                    other => {
                        if let Some(ext_id) = other.strip_prefix("ext_disable_boot:") {
                            let id_s = ext_id.to_string();
                            let px_ext = st.proxy.clone();
                            adblock::set_browser_extension_enabled_async(
                                &st.chrome_wv,
                                &id_s,
                                false,
                                move |_| {
                                    let _ = px_ext.send_event(AppEvent::HubSync(
                                        "extensions_changed".to_string(),
                                    ));
                                },
                            );
                        } else if let Some(msg) = other.strip_prefix("ext_toast:") {
                            st.show_page_toast(msg);
                            for (t, wv) in st
                                .tabs
                                .iter()
                                .filter_map(|t| st.tab_wvs.get(&t.id).map(|w| (t, w)))
                            {
                                if t.url.contains("/extensions") || t.url.contains("/settings") {
                                    let _ = wv.evaluate_script(
                                        "if(window.loadState) window.loadState();",
                                    );
                                }
                            }
                            st.push_chrome_state();
                        } else if let Some(ext_id) = other.strip_prefix("ext_open_popup:") {
                            let anchor = (st.last_valid_win_size.0 - 150.0).max(240.0);
                            st.toggle_extension_popup(ext_id.trim(), anchor);
                        } else if let Some(ext_id) = other.strip_prefix("ext_open_options:") {
                            if let Some(ext) = st
                                .store
                                .extensions()
                                .into_iter()
                                .find(|e| e.id == ext_id.trim() && !e.options_path.trim().is_empty())
                            {
                                let u = format!(
                                    "chrome-extension://{}/{}",
                                    ext.id,
                                    ext.options_path.trim_start_matches('/')
                                );
                                st.open_new_tab(u, false);
                            }
                        } else if let Some(cid) = other.strip_prefix("cws_done_ok:") {
                            st.cws_installing = None;
                            st.notify_cws_install_result(cid, true, "");
                            st.push_chrome_state();
                        } else if let Some(rest) = other.strip_prefix("cws_done_err:") {
                            st.cws_installing = None;
                            if let Some((cid, err)) = rest.split_once(':') {
                                st.notify_cws_install_result(cid, false, err);
                            }
                            st.push_chrome_state();
                        } else {
                        let dl_pair = other
                            .strip_prefix("dl_pause:")
                            .map(|id| ("pause", id))
                            .or_else(|| other.strip_prefix("dl_resume:").map(|id| ("resume", id)))
                            .or_else(|| other.strip_prefix("dl_cancel:").map(|id| ("cancel", id)));
                        if let Some((cmd, dl_id)) = dl_pair {
                            if let Ok(new_state) = adblock::control_download_operation(dl_id, cmd) {
                                if let Some(mut entry) = st
                                    .store
                                    .downloads()
                                    .into_iter()
                                    .find(|d| d.id == dl_id)
                                {
                                    entry.state = new_state;
                                    st.store.upsert_download(entry);
                                }
                                for (t, wv) in st
                                    .tabs
                                    .iter()
                                    .filter_map(|t| st.tab_wvs.get(&t.id).map(|w| (t, w)))
                                {
                                    if t.url.contains("/downloads") {
                                        let _ = wv.evaluate_script(
                                            "if(window.loadState) window.loadState();",
                                        );
                                    }
                                }
                                st.push_chrome_state();
                            }
                        }
                        }
                    }
                },
                AppEvent::LiveReq(payload, reply) => {
                    let act = payload["action"].as_str().unwrap_or("").to_string();
                    if act != "window" && act != "quit" {
                        LAST_AGENT_MS.store(storage::now_epoch_ms(), Ordering::Relaxed);
                    }
                    if let Some(name) = payload["session"].as_str().filter(|s| !s.is_empty()) {
                        let has_tab = payload["tab"].as_str().is_some_and(|t| !t.is_empty());
                        if !has_tab && act != "sessions" {
                            let existing = st
                                .agent_sessions
                                .get(name)
                                .cloned()
                                .filter(|tid| st.tabs.iter().any(|t| &t.id == tid));
                            match existing {
                                Some(tid) => st.switch_tab(&tid),
                                None => {
                                    let nt = st.newtab_url.clone();
                                    st.open_new_tab(nt, false);
                                    let created = st.active_tab().id.clone();
                                    st.agent_sessions.insert(name.to_string(), created);
                                }
                            }
                        }
                    }
                    if let Some(tid) = payload["tab"].as_str() {
                        if !tid.is_empty() {
                            st.switch_tab(tid);
                        }
                    }
                    match act.as_str() {
                        "window" => {
                            let sub = payload["sub"].as_str().unwrap_or("status");
                            match sub {
                                "show" => {
                                    st.boost_show();
                                    st.window.set_visible(true);
                                    st.window.set_maximized(true);
                                    st.window.set_focus();
                                }
                                "hide" => st.window.set_visible(false),
                                _ => {}
                            }
                            let last = LAST_AGENT_MS.load(Ordering::Relaxed);
                            let _ = reply.send(Ok(json!({
                                "ok": true,
                                "visible": st.window.is_visible(),
                                "url": st.active_tab().url,
                                "hidden_mode": is_hidden_mode(),
                                "idle_ms": if last == 0 { u64::MAX } else { storage::now_epoch_ms().saturating_sub(last) },
                            })));
                        }
                        "sessions" => {
                            let sub = payload["sub"].as_str().unwrap_or("list");
                            let mut closed = Value::Null;
                            if sub == "close" {
                                if let Some(name) = payload["name"].as_str() {
                                    if let Some(tid) = st.agent_sessions.remove(name) {
                                        if st.tabs.iter().any(|t| t.id == tid) {
                                            if st.tabs.len() > 1 {
                                                st.close_tab(&tid);
                                            } else {
                                                let nt = st.newtab_url.clone();
                                                st.switch_tab(&tid);
                                                st.navigate_active_tab(nt);
                                            }
                                        }
                                        closed = Value::String(tid);
                                    }
                                }
                            }
                            st.agent_sessions.retain(|_, tid| st.tabs.iter().any(|t| &t.id == tid));
                            let list: serde_json::Map<String, Value> = st
                                .agent_sessions
                                .iter()
                                .map(|(k, tid)| {
                                    let url = st.tabs.iter().find(|t| &t.id == tid).map(|t| t.url.clone()).unwrap_or_default();
                                    (k.clone(), json!({ "tab": tid, "url": url }))
                                })
                                .collect();
                            let _ = reply.send(Ok(json!({ "ok": true, "closed": closed, "sessions": list })));
                        }
                        "dialogs" => {
                            match payload["sub"].as_str().unwrap_or("log") {
                                "accept" => adblock::set_dialog_policy(true, payload["text"].as_str().map(String::from)),
                                "dismiss" => adblock::set_dialog_policy(false, None),
                                _ => {}
                            }
                            let _ = reply.send(Ok(adblock::dialog_state(payload["clear"].as_bool().unwrap_or(false))));
                        }
                        "quit" => {
                            let _ = reply.send(Ok(json!({ "ok": true, "quitting": true })));
                            std::process::exit(0);
                        }
                        "tabs" => {
                            let sub = payload["sub"].as_str().unwrap_or("list");
                            let out = match sub {
                                "new" => {
                                    let nt = st.newtab_url.clone();
                                    st.open_new_tab(nt, false);
                                    let created = st.active_tab().id.clone();
                                    json!({
                                        "created": created,
                                        "tabs": st.tabs.iter().map(|t| json!({
                                            "id": t.id, "url": t.url, "title": t.title, "incognito": t.incognito
                                        })).collect::<Vec<_>>()
                                    })
                                }
                                "switch" => {
                                    let active = st.active_tab().id.clone();
                                    json!({
                                        "active": active,
                                        "tabs": st.tabs.iter().map(|t| json!({
                                            "id": t.id, "url": t.url, "title": t.title, "incognito": t.incognito
                                        })).collect::<Vec<_>>()
                                    })
                                }
                                "close" => {
                                    let id = payload["tab"]
                                        .as_str()
                                        .unwrap_or(st.active_tab().id.as_str())
                                        .to_string();
                                    st.close_tab(&id);
                                    let active = st.active_tab().id.clone();
                                    json!({
                                        "active": active,
                                        "tabs": st.tabs.iter().map(|t| json!({
                                            "id": t.id, "url": t.url, "title": t.title, "incognito": t.incognito
                                        })).collect::<Vec<_>>()
                                    })
                                }
                                _ => {
                                    let active = st.active_tab().id.clone();
                                    json!({
                                        "active": active,
                                        "tabs": st.tabs.iter().map(|t| json!({
                                            "id": t.id, "url": t.url, "title": t.title, "incognito": t.incognito
                                        })).collect::<Vec<_>>()
                                    })
                                }
                            };
                            let _ = reply.send(Ok(out));
                        }
                        "back" => {
                            st.go_back_active_tab();
                            let _ = reply.send(Ok(json!({ "ok": true, "url": st.active_tab().url })));
                        }
                        "forward" => {
                            st.go_forward_active_tab();
                            let _ = reply.send(Ok(json!({ "ok": true, "url": st.active_tab().url })));
                        }
                        "reload" => {
                            st.reload_active_tab();
                            let _ = reply.send(Ok(json!({ "ok": true, "url": st.active_tab().url })));
                        }
                        "open" => {
                            let raw_u = payload["url"].as_str().unwrap_or("");
                            let s = st.store.settings();
                            let target = normalize_omnibox_input(raw_u, st.daemon_port, &s);
                            if target.is_empty() {
                                let _ = reply.send(Err("Thiếu URL hợp lệ".to_string()));
                            } else {
                                let open_tid = st.active_tab().id.clone();
                                if let Some((_old_id, old_tx)) = st.pending_open.remove(&open_tid) {
                                    let _ = old_tx.send(Err("Bị thay thế bởi lệnh open mới".into()));
                                }
                                let req_id = st.alloc_req_id();
                                st.pending_open.insert(open_tid, (req_id, reply));
                                st.navigate_active_tab(target);
                                st.save_session_now();
                            }
                        }
                        "screenshot" => {
                            let full_page = payload["full_page"].as_bool().unwrap_or(false)
                                || payload["mode"].as_str() == Some("fullpage");
                            let annotate = payload["annotate"].as_bool().unwrap_or(false);
                            let save_path = payload["save_path"]
                                .as_str()
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty());
                            let after = if payload["open_ui"].as_bool().unwrap_or(false) {
                                "studio"
                            } else {
                                "live"
                            };
                            let req_id = st.alloc_req_id();
                            st.pending_live.insert(
                                req_id,
                                PendingLive {
                                    reply,
                                    save_path,
                                    annotate,
                                    annotated_count: 0,
                                },
                            );
                            if annotate {
                                if let Some(wv) = st.active_wv() {
                                    let px = st.proxy.clone();
                                    let tid = st.active_tab().id.clone();
                                    let after_s = after.to_string();
                                    if wv
                                        .evaluate_script_with_callback(
                                            "window.__nb ? window.__nb.setTempSomOverlay(true) : {ok:false,count:0}",
                                            move |res_json| {
                                                let count = serde_json::from_str::<Value>(&res_json)
                                                    .ok()
                                                    .and_then(|v| v["count"].as_u64())
                                                    .unwrap_or(0)
                                                    as usize;
                                                let _ = px.send_event(AppEvent::StartAnnotatedCapture {
                                                    req_id,
                                                    tab_id: tid.clone(),
                                                    full_page,
                                                    after: after_s.clone(),
                                                    count,
                                                });
                                            },
                                        )
                                        .is_err()
                                    {
                                        st.start_capture_mode(req_id, full_page, after);
                                    }
                                } else {
                                    st.start_capture_mode(req_id, full_page, after);
                                }
                            } else {
                                st.start_capture_mode(req_id, full_page, after);
                            }
                        }
                        "upload" => {
                            let selector = payload["target"]
                                .as_str()
                                .map(|s| s.trim())
                                .filter(|s| !s.is_empty())
                                .unwrap_or("input[type=\"file\"]")
                                .to_string();
                            let mut raw_files: Vec<String> = Vec::new();
                            if let Some(arr) = payload["files"].as_array() {
                                for item in arr {
                                    if let Some(s) = item.as_str() {
                                        let trimmed = s.trim();
                                        if !trimmed.is_empty() {
                                            raw_files.push(trimmed.to_string());
                                        }
                                    }
                                }
                            } else if let Some(s) = payload["files"]
                                .as_str()
                                .or_else(|| payload["file"].as_str())
                                .or_else(|| payload["path"].as_str())
                            {
                                let trimmed = s.trim();
                                if !trimmed.is_empty() {
                                    raw_files.push(trimmed.to_string());
                                }
                            }
                            if raw_files.is_empty() {
                                let _ = reply.send(Err("Thiếu tham số 'files' (mảng đường dẫn file cục bộ)".into()));
                            } else {
                                let mut clean_files = Vec::with_capacity(raw_files.len());
                                let mut missing: Option<String> = None;
                                for f in &raw_files {
                                    let p = std::path::Path::new(f);
                                    if !p.exists() {
                                        missing = Some(f.clone());
                                        break;
                                    }
                                    let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
                                    let s = abs.to_string_lossy().to_string();
                                    let clean = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
                                    clean_files.push(clean);
                                }
                                if let Some(m) = missing {
                                    let _ = reply.send(Err(format!("Không tìm thấy file cục bộ: {m}")));
                                } else if let Some(wv) = st.active_wv() {
                                    crate::adblock::upload_files_via_cdp(wv, &selector, clean_files, move |res| {
                                        let _ = reply.send(res);
                                    });
                                } else {
                                    let _ = reply.send(Err("Không có WebView đang hoạt động".into()));
                                }
                            }
                        }
                        "wait_for" => {
                            let wait_id = st.alloc_req_id();
                            let timeout_ms = payload["timeout_ms"]
                                .as_u64()
                                .unwrap_or(5_000)
                                .clamp(100, 28_000);
                            st.pending_waits.insert(
                                wait_id,
                                PendingWait {
                                    reply,
                                    tab_id: st.active_tab().id.clone(),
                                    pred: payload,
                                    deadline: std::time::Instant::now()
                                        + Duration::from_millis(timeout_ms),
                                    in_flight: false,
                                },
                            );
                            st.ensure_wait_poller();
                            let _ = st.proxy.send_event(AppEvent::PollWaits);
                        }
                        "hover" if st.active_wv().is_some() => {
                            let wv = st.active_wv().unwrap();
                            let hover_tid = st.active_tab().id.clone();
                            let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Value, String>>(1);
                            AppState::run_live_exec_on_webview(wv, "hover", &payload, tx);
                            let proxy = st.proxy.clone();
                            std::thread::spawn(move || match rx.recv_timeout(Duration::from_secs(20)) {
                                Ok(Ok(data)) => {
                                    let r = &data["rect"];
                                    let (x, y) = match (payload["x"].as_f64(), payload["y"].as_f64()) {
                                        (Some(x), Some(y)) => (x, y),
                                        _ => (
                                            r["x"].as_f64().unwrap_or(0.0) + r["w"].as_f64().unwrap_or(0.0) / 2.0,
                                            r["y"].as_f64().unwrap_or(0.0) + r["h"].as_f64().unwrap_or(0.0) / 2.0,
                                        ),
                                    };
                                    let _ = proxy.send_event(AppEvent::LiveHoverMove(hover_tid, x, y, data, reply));
                                }
                                Ok(Err(e)) => {
                                    let _ = reply.send(Err(e));
                                }
                                Err(_) => {
                                    let _ = reply.send(Err("hover timed out".into()));
                                }
                            });
                        }
                        "snapshot" | "click" | "hover" | "fill" | "type" | "press_key"
                        | "scroll" | "select" | "extract" | "markdown" | "eval"
                        | "console_logs" | "network_log" => {
                            if let Some(wv) = st.active_wv() {
                                let mut enriched = payload;
                                if let Some(obj) = enriched.as_object_mut() {
                                    obj.insert(
                                        "_ai_cursor".to_string(),
                                        Value::Bool(st.store.settings().ai_cursor_visual),
                                    );
                                }
                                AppState::run_live_exec_on_webview(wv, &act, &enriched, reply);
                            } else {
                                let _ = reply.send(Err("Không có WebView đang hoạt động".into()));
                            }
                        }
                        "extensions" => {
                            let sub = payload["sub"].as_str().unwrap_or("list");
                            let wv_ref = st.active_wv().unwrap_or(&st.chrome_wv);
                            match sub {
                                "install_path" => {
                                    let p_str = payload["path"].as_str().unwrap_or("").trim();
                                    match st.store.stage_extension_source(std::path::Path::new(p_str)) {
                                        Ok(mut meta) => {
                                            let ext_dir = PathBuf::from(&meta.path);
                                            let st_ext = Arc::clone(&st.store);
                                            let px_ext = st.proxy.clone();
                                            adblock::add_browser_extension_async(wv_ref, &ext_dir, move |res| {
                                                match res {
                                                    Ok((id, rt_name, en)) => {
                                                        meta.id = id;
                                                        if meta.name.is_empty() && !rt_name.is_empty() {
                                                            meta.name = rt_name;
                                                        }
                                                        meta.enabled = en;
                                                        let saved = st_ext.upsert_extension(meta);
                                                        let _ = px_ext.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                                                        let _ = reply.send(Ok(json!({
                                                            "ok": true,
                                                            "extension": saved,
                                                            "extensions": st_ext.extensions(),
                                                        })));
                                                    }
                                                    Err(e) => {
                                                        let _ = reply.send(Err(e));
                                                    }
                                                }
                                            });
                                        }
                                        Err(e) => {
                                            let _ = reply.send(Err(e));
                                        }
                                    }
                                }
                                "toggle" => {
                                    let id = payload["id"].as_str().unwrap_or("").trim().to_string();
                                    let id_cb = id.clone();
                                    let enabled = payload["enabled"].as_bool().unwrap_or(true);
                                    let st_ext = Arc::clone(&st.store);
                                    let px_ext = st.proxy.clone();
                                    adblock::set_browser_extension_enabled_async(wv_ref, &id, enabled, move |res| {
                                        match res {
                                            Ok(()) => {
                                                st_ext.set_extension_enabled(&id_cb, enabled);
                                                let _ = px_ext.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                                                let _ = reply.send(Ok(json!({
                                                    "ok": true,
                                                    "extensions": st_ext.extensions(),
                                                })));
                                            }
                                            Err(e) => {
                                                let _ = reply.send(Err(e));
                                            }
                                        }
                                    });
                                }
                                "remove" => {
                                    let id = payload["id"].as_str().unwrap_or("").trim().to_string();
                                    let id_cb = id.clone();
                                    let st_ext = Arc::clone(&st.store);
                                    let px_ext = st.proxy.clone();
                                    adblock::remove_browser_extension_async(wv_ref, &id, move |res| {
                                        match res {
                                            Ok(()) => {
                                                st_ext.remove_extension_record(&id_cb);
                                                let _ = px_ext.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                                                let _ = reply.send(Ok(json!({
                                                    "ok": true,
                                                    "extensions": st_ext.extensions(),
                                                })));
                                            }
                                            Err(e) => {
                                                let _ = reply.send(Err(e));
                                            }
                                        }
                                    });
                                }
                                _ => {
                                    let st_ext = Arc::clone(&st.store);
                                    adblock::list_browser_extensions_async(wv_ref, move |res| {
                                        if let Ok(live) = res {
                                            st_ext.sync_extension_runtime_list(&live);
                                        }
                                        let _ = reply.send(Ok(json!({
                                            "ok": true,
                                            "extensions": st_ext.extensions(),
                                        })));
                                    });
                                }
                            }
                        }
                        "chrome_probe" => {
                            if let Some(old_tx) = st.pending_chrome_probe.take() {
                                let _ = old_tx.send(Err("Superseded by new chrome_probe".into()));
                            }
                            st.pending_chrome_probe = Some(reply);
                            let _ = st.chrome_wv.evaluate_script(
                                "window.__probeTopEdge && window.__probeTopEdge();",
                            );
                        }
                        other => {
                            let _ = reply.send(Err(format!("Không hỗ trợ action live: {other}")));
                        }
                    }
                }
                AppEvent::NavError {
                    tab_id,
                    url,
                    error_status,
                    http_code,
                } => {
                    let err_prefix = format!("http://127.0.0.1:{}/error", st.daemon_port);
                    if url.starts_with(&err_prefix) {
                        return;
                    }
                    let has_back = st
                        .tabs
                        .iter()
                        .find(|t| t.id == tab_id)
                        .is_some_and(|t| t.nav_idx > 0);
                    let enc = url_encode_comp(&url);
                    let err_url = format!(
                        "http://127.0.0.1:{}/error?url={}&err={}&http={}&back={}",
                        st.daemon_port,
                        enc,
                        error_status,
                        http_code,
                        if has_back { 1 } else { 0 }
                    );
                    if http_code == 0 {
                        if let Some(tab) = st.tabs.iter_mut().find(|t| t.id == tab_id) {
                            let idx = tab.nav_idx;
                            if let Some(entry) = tab.nav_stack.get_mut(idx) {
                                entry.url = err_url.clone();
                            }
                            tab.pending_user_nav = true;
                            tab.nav_traversing = false;
                            tab.reloading = false;
                            tab.on_error_page = true;
                        }
                        if let Some(wv) = st.wv_for(&tab_id) {
                            let _ = wv.load_url(&err_url);
                        }
                    }
                }
                AppEvent::PdfDone { source_url, res } => {
                    let en = st.store.settings().language == "en";
                    match res.and_then(|b64| storage::decode_base64(&b64)) {
                        Ok(pdf_bytes) => {
                            let ts = storage::now_epoch_ms();
                            let default_name = format!("nano-page-{ts}.pdf");
                            let hwnd = st.window.hwnd();
                            if let Some(path) = adblock::show_save_pdf_dialog(hwnd, &default_name) {
                                if std::fs::write(&path, &pdf_bytes).is_ok() {
                                    let fname = path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or(default_name);
                                    let sz = pdf_bytes.len() as i64;
                                    st.store.upsert_download(nano_browse::storage::DownloadEntry {
                                        id: format!("dl_pdf_{ts}"),
                                        file_name: fname.clone(),
                                        url: source_url,
                                        path: path.to_string_lossy().to_string(),
                                        total_bytes: sz,
                                        received_bytes: sz,
                                        state: "completed".to_string(),
                                        started_ms: ts,
                                    });
                                    st.show_page_toast(&if en {
                                        format!("Saved PDF: {fname}")
                                    } else {
                                        format!("Đã lưu tệp PDF: {fname}")
                                    });
                                    st.push_chrome_state();
                                }
                            }
                        }
                        Err(e) => {
                            st.show_page_toast(&if en {
                                format!("PDF export failed: {e}")
                            } else {
                                format!("Xuất PDF thất bại: {e}")
                            });
                        }
                    }
                }
                AppEvent::CaptureDone {
                    req_id,
                    tab_id,
                    after,
                    mode,
                    source_url,
                    orig_y,
                    crop_rect,
                    res,
                } => {
                    if let Some(y) = orig_y {
                        if let Some(wv) = st.wv_for(&tab_id).or_else(|| st.active_wv()) {
                            let _ = wv.evaluate_script(&format!(
                                "window.__nb && window.__nb.finishCaptureScroll({y});"
                            ));
                        }
                    }
                    let en = st.store.settings().language == "en";
                    if mode == "region" {
                        if let (Ok(b64_raw), Some((left, top, width, height, vw, vh))) = (&res, crop_rect) {
                            let cfg = json!({
                                "b64": b64_raw,
                                "after": after,
                                "left": left,
                                "top": top,
                                "width": width,
                                "height": height,
                                "vw": vw,
                                "vh": vh,
                            });
                            if let Some(wv) = st.wv_for(&tab_id).or_else(|| st.active_wv()) {
                                let _ = wv.evaluate_script(&format!(
                                    "window.__nb && window.__nb.cropAndFinishCapture({cfg});"
                                ));
                            }
                            return;
                        }
                    }
                    let decoded = match res {
                        Ok(b64) => match storage::decode_base64(&b64) {
                            Ok(bytes) => Ok((b64, bytes)),
                            Err(e) => Err(e),
                        },
                        Err(e) => Err(e),
                    };
                    match decoded {
                        Ok((b64_raw, png_bytes)) => {
                            let (w, h) = storage::png_dimensions(&png_bytes);
                            let byte_len = png_bytes.len();
                            let ts = storage::now_epoch_ms();

                            if let Some(pending) = st.pending_live.remove(&req_id) {
                                if pending.annotate {
                                    if let Some(wv) = st.wv_for(&tab_id).or_else(|| st.active_wv()) {
                                        let _ = wv.evaluate_script(
                                            "window.__nb && window.__nb.setTempSomOverlay(false);",
                                        );
                                    }
                                }
                                let out_path = pending.save_path.unwrap_or_else(|| {
                                    let dl = std::env::var_os("USERPROFILE")
                                        .map(PathBuf::from)
                                        .unwrap_or_else(std::env::temp_dir)
                                        .join("Downloads");
                                    let _ = std::fs::create_dir_all(&dl);
                                    dl.join(format!("nano-capture-{ts}.png"))
                                        .to_string_lossy()
                                        .to_string()
                                });
                                let write_res = std::fs::write(&out_path, &png_bytes);
                                match write_res {
                                    Ok(()) => {
                                        let _ = pending.reply.send(Ok(json!({
                                            "ok": true,
                                            "mode": mode,
                                            "width": w,
                                            "height": h,
                                            "bytes": byte_len,
                                            "path": out_path,
                                            "source_url": source_url,
                                            "annotated": pending.annotate,
                                            "elements_annotated": pending.annotated_count,
                                        })));
                                    }
                                    Err(e) => {
                                        let _ = pending
                                            .reply
                                            .send(Err(format!("Không ghi được tệp PNG: {e}")));
                                    }
                                }
                            }

                            st.store.set_capture(CapturedImage {
                                png_bytes: png_bytes.clone(),
                                width: w,
                                height: h,
                                mode: mode.clone(),
                                source_url: source_url.clone(),
                                captured_ms: ts,
                            });

                            match after.as_str() {
                                "editor" => st.open_editor_with_capture(&b64_raw, w, h, &mode),
                                "studio" => st.open_internal_hub("capture"),
                                "copy" => {
                                    if adblock::copy_png_to_clipboard(st.window.hwnd(), &png_bytes) {
                                        st.show_page_toast(if en {
                                            "Copied capture to clipboard (Ctrl+V)"
                                        } else {
                                            "Đã sao chép ảnh vào Clipboard (Ctrl+V)"
                                        });
                                    } else {
                                        st.open_editor_with_capture(&b64_raw, w, h, &mode);
                                    }
                                }
                                "save" => st.save_png_with_dialog_and_toast(&png_bytes, source_url),
                                _ => {}
                            }
                        }
                        Err(err) => {
                            if let Some(pending) = st.pending_live.remove(&req_id) {
                                if pending.annotate {
                                    if let Some(wv) = st.wv_for(&tab_id).or_else(|| st.active_wv()) {
                                        let _ = wv.evaluate_script(
                                            "window.__nb && window.__nb.setTempSomOverlay(false);",
                                        );
                                    }
                                }
                                let _ = pending.reply.send(Err(err.clone()));
                            }
                            if after != "live" {
                                st.show_page_toast(&err);
                            }
                        }
                    }
                }
                AppEvent::StartAnnotatedCapture {
                    req_id,
                    tab_id: _tid,
                    full_page,
                    after,
                    count,
                } => {
                    if let Some(p) = st.pending_live.get_mut(&req_id) {
                        p.annotated_count = count;
                    }
                    st.start_capture_mode(req_id, full_page, &after);
                }
                AppEvent::QuitNow => {
                    st.save_session_now();
                    if st.store.sync_status().signed_in && st.store.settings().auto_sync && st.store.is_cloud_dirty() {
                        let _ = st.store.github_push_with_timeout(3);
                    }
                    st.stop.store(true, Ordering::Relaxed);
                    state = None;
                    *control_flow = ControlFlow::Exit;
                }
                AppEvent::LiveHoverMove(tid, x, y, data, reply) => {
                    if let Some(wv) = st.wv_for(&tid) {
                        adblock::cdp_mouse_move(wv, x, y, move || {
                            let _ = reply.send(Ok(data));
                        });
                    } else {
                        let _ = reply.send(Ok(data));
                    }
                }
                AppEvent::PollWaits => {
                    if st.pending_waits.is_empty() {
                        st.wait_poll_active.store(false, Ordering::Relaxed);
                        return;
                    }
                    let now = std::time::Instant::now();
                    let expired: Vec<u64> = st
                        .pending_waits
                        .iter()
                        .filter(|(_, w)| now >= w.deadline)
                        .map(|(&id, _)| id)
                        .collect();
                    for id in expired {
                        if let Some(w) = st.pending_waits.remove(&id) {
                            let _ = w.reply.send(Err(
                                "Hết thời gian chờ phần tử hoặc nội dung (wait_for timeout)"
                                    .to_string(),
                            ));
                        }
                    }
                    let active_ids: Vec<u64> = st
                        .pending_waits
                        .iter()
                        .filter(|(_, w)| !w.in_flight)
                        .map(|(&id, _)| id)
                        .collect();
                    for wid in active_ids {
                        let (tab_id, pred) = match st.pending_waits.get_mut(&wid) {
                            Some(w) => {
                                w.in_flight = true;
                                (w.tab_id.clone(), w.pred.clone())
                            }
                            None => continue,
                        };
                        let Some(wv) = st.wv_for(&tab_id).or_else(|| st.active_wv()) else {
                            if let Some(w) = st.pending_waits.get_mut(&wid) {
                                w.in_flight = false;
                            }
                            continue;
                        };
                        let pred_json = serde_json::to_string(&pred).unwrap_or_else(|_| "{}".into());
                        let script = format!(
                            "window.__nb ? window.__nb.checkWaitFor({pred_json}) : {{\"matched\":false}}"
                        );
                        let px = st.proxy.clone();
                        if wv
                            .evaluate_script_with_callback(&script, move |res_json| {
                                let _ = px.send_event(AppEvent::WaitCheckResult {
                                    wait_id: wid,
                                    res_json,
                                });
                            })
                            .is_err()
                        {
                            if let Some(w) = st.pending_waits.get_mut(&wid) {
                                w.in_flight = false;
                            }
                        }
                    }
                    if st.pending_waits.is_empty() {
                        st.wait_poll_active.store(false, Ordering::Relaxed);
                    }
                }
                AppEvent::WaitCheckResult { wait_id, res_json } => {
                    if let Some(w) = st.pending_waits.get_mut(&wait_id) {
                        w.in_flight = false;
                    }
                    if let Ok(v) = serde_json::from_str::<Value>(&res_json) {
                        if v["matched"].as_bool() == Some(true) {
                            if let Some(w) = st.pending_waits.remove(&wait_id) {
                                let _ = w.reply.send(Ok(v));
                            }
                        }
                    }
                    if st.pending_waits.is_empty() {
                        st.wait_poll_active.store(false, Ordering::Relaxed);
                    }
                }
                AppEvent::Shortcut(act) => {
                    st.handle_shortcut(act);
                }
                AppEvent::TitleChanged { tab_id, title } => {
                    if title == "__nb_ipc_wake__" {
                        if let Some(wv) = st.wv_for(&tab_id) {
                            let px = st.proxy.clone();
                            let tid = tab_id.clone();
                            let _ = wv.evaluate_script_with_callback(
                                "(() => { const q = window.__nbDrainIpc ? window.__nbDrainIpc() : []; if (document.title === '__nb_ipc_wake__' && typeof window.__nbRealTitle === 'string') { document.title = window.__nbRealTitle; } return q; })()",
                                move |res_json| {
                                    if let Ok(arr) = serde_json::from_str::<Vec<String>>(&res_json) {
                                        for raw_msg in arr {
                                            let _ = px.send_event(AppEvent::ContentIpc {
                                                tab_id: tid.clone(),
                                                raw: raw_msg,
                                            });
                                        }
                                    }
                                },
                            );
                        }
                        return;
                    }
                    let Some(pos) = st.tabs.iter().position(|t| t.id == tab_id) else {
                        st.sync_overlay_bar_meta(&tab_id, Some(&title), None);
                        return;
                    };
                    let port = st.daemon_port;
                    let (live_url, can_b, can_f) = st
                        .wv_for(&tab_id)
                        .map(|wv| {
                            (
                                wv.url().unwrap_or_default(),
                                adblock::webview_can_go_back(wv),
                                adblock::webview_can_go_forward(wv),
                            )
                        })
                        .unwrap_or_default();
                    let trimmed = title.trim();
                    let en_tt = st.store.settings().language == "en";
                    let clean = if trimmed.is_empty() {
                        if live_url == st.incognito_url {
                            if en_tt { "Incognito Tab".to_string() } else { "Tab ẩn danh".to_string() }
                        } else if live_url == st.newtab_url || st.tabs[pos].title.is_empty() {
                            if en_tt { "New Tab".to_string() } else { "Tab mới".to_string() }
                        } else {
                            return;
                        }
                    } else {
                        trimmed.to_string()
                    };
                    {
                        let tab = &mut st.tabs[pos];
                        tab.wv_can_back = can_b;
                        tab.wv_can_forward = can_f;
                        if tab.on_error_page
                            && (tab.loading || tab.reloading || tab.pending_user_nav)
                            && !live_url.contains("/error")
                        {
                            return;
                        }
                        if !live_url.is_empty()
                            && live_url != "about:blank"
                            && !tab.loading
                            && !tab.pending_user_nav
                            && !tab.nav_traversing
                            && !tab.reloading
                        {
                            let cur_log = tab
                                .nav_stack
                                .get(tab.nav_idx)
                                .map(|e| logical_nav_url(&e.url, port))
                                .unwrap_or_default();
                            if logical_nav_url(&live_url, port) != cur_log {
                                tab.nav_stack.truncate(tab.nav_idx + 1);
                                tab.nav_stack.push(NavEntry {
                                    url: live_url.clone(),
                                    title: clean.clone(),
                                });
                                tab.nav_idx = tab.nav_stack.len() - 1;
                                tab.url = live_url;
                            }
                        }
                        let idx = tab.nav_idx;
                        if let Some(entry) = tab.nav_stack.get_mut(idx) {
                            entry.title = clean.clone();
                        }
                        tab.title = clean.clone();
                    }
                    if pos == st.active_idx {
                        st.window.set_title(&format!("{clean} — NanoBrowse"));
                    }
                    st.push_chrome_state();
                }
                AppEvent::HistoryChanged { tab_id } => {
                    let Some(pos) = st.tabs.iter().position(|t| t.id == tab_id) else {
                        return;
                    };
                    let Some((live_url, can_b, can_f)) = st.wv_for(&tab_id).map(|wv| {
                        (
                            wv.url().unwrap_or_default(),
                            adblock::webview_can_go_back(wv),
                            adblock::webview_can_go_forward(wv),
                        )
                    }) else {
                        return;
                    };
                    let port = st.daemon_port;
                    let tab = &mut st.tabs[pos];
                    tab.wv_can_back = can_b;
                    tab.wv_can_forward = can_f;
                    if !live_url.is_empty() && live_url != "about:blank" {
                        let new_log = logical_nav_url(&live_url, port);
                        if tab.nav_traversing {
                            let matched_cur = tab
                                .nav_stack
                                .get(tab.nav_idx)
                                .is_some_and(|e| logical_nav_url(&e.url, port) == new_log);
                            if !matched_cur {
                                if let Some(found) = tab
                                    .nav_stack
                                    .iter()
                                    .position(|e| logical_nav_url(&e.url, port) == new_log)
                                {
                                    tab.nav_idx = found;
                                }
                            }
                            tab.nav_traversing = false;
                            tab.loading = false;
                        } else if !tab.pending_user_nav && !tab.reloading {
                            let cur_log = tab
                                .nav_stack
                                .get(tab.nav_idx)
                                .map(|e| logical_nav_url(&e.url, port))
                                .unwrap_or_default();
                            if new_log != cur_log {
                                if tab.nav_idx > 0
                                    && logical_nav_url(&tab.nav_stack[tab.nav_idx - 1].url, port)
                                        == new_log
                                {
                                    tab.nav_idx -= 1;
                                } else if tab.nav_idx + 1 < tab.nav_stack.len()
                                    && logical_nav_url(&tab.nav_stack[tab.nav_idx + 1].url, port)
                                        == new_log
                                {
                                    tab.nav_idx += 1;
                                } else {
                                    tab.nav_stack.truncate(tab.nav_idx + 1);
                                    tab.nav_stack.push(NavEntry {
                                        url: live_url.clone(),
                                        title: if tab.title.is_empty() {
                                            display_url_for(&live_url, port)
                                        } else {
                                            tab.title.clone()
                                        },
                                    });
                                    tab.nav_idx = tab.nav_stack.len() - 1;
                                }
                            }
                        }
                        tab.url = live_url.clone();
                        tab.on_error_page = extract_error_target_url(&live_url, port).is_some();
                    }
                    if pos == st.active_idx || st.is_tab_in_split(&tab_id) {
                        st.push_chrome_state();
                    }
                }
                AppEvent::PageLoad {
                    tab_id,
                    finished,
                    url,
                } => {
                    if !finished && url == "about:blank" {
                        return;
                    }
                    if !finished {
                        adblock::clear_tab_media_urls(&tab_id);
                        if (url.starts_with("http://") || url.starts_with("https://"))
                            && !url.starts_with(&format!("http://127.0.0.1:{}/", st.daemon_port))
                        {
                            if let Some(wv) = st.wv_for(&tab_id) {
                                adblock::set_web_page_canvas(wv);
                            }
                        }
                    }
                    let Some(pos) = st.tabs.iter().position(|t| t.id == tab_id) else {
                        if finished {
                            if let Some(wv) = st.wv_for(&tab_id) {
                                let s = st.store.settings();
                                let s_json = serde_json::to_value(&s).unwrap_or_else(|_| json!({}));
                                let _ = wv.evaluate_script(&format!(
                                    "window.__nbApplyLiveSettings && window.__nbApplyLiveSettings({s_json});"
                                ));
                            }
                            st.sync_overlay_bar_meta(&tab_id, None, Some(&url));
                        }
                        return;
                    };
                    let port = st.daemon_port;
                    let is_incog = st.tabs[pos].incognito;
                    let (can_b, can_f) = st
                        .wv_for(&tab_id)
                        .map(|wv| {
                            (
                                adblock::webview_can_go_back(wv),
                                adblock::webview_can_go_forward(wv),
                            )
                        })
                        .unwrap_or((st.tabs[pos].wv_can_back, st.tabs[pos].wv_can_forward));
                    let newtab_u = st.newtab_url.clone();
                    let mut restore_scroll_y = None;
                    {
                        let tab = &mut st.tabs[pos];
                        tab.url = url.clone();
                        if url != newtab_u && url != "about:blank" {
                            tab.is_home_pin = false;
                        }
                        tab.loading = !finished;
                        if !finished {
                            tab.reader_active = false;
                            tab.translate_active = false;
                        }
                        tab.wv_can_back = can_b;
                        tab.wv_can_forward = can_f;
                        if !finished {
                            if !tab.nav_traversing && !tab.reloading {
                                if tab.pending_user_nav {
                                    let idx = tab.nav_idx;
                                    if let Some(entry) = tab.nav_stack.get_mut(idx) {
                                        entry.url = url.clone();
                                    }
                                } else {
                                    let same_logical = tab
                                        .nav_stack
                                        .get(tab.nav_idx)
                                        .map(|e| {
                                            logical_nav_url(&e.url, port)
                                                == logical_nav_url(&url, port)
                                        })
                                        .unwrap_or(false);
                                    if same_logical {
                                        tab.reloading = true;
                                        let idx = tab.nav_idx;
                                        if let Some(entry) = tab.nav_stack.get_mut(idx) {
                                            entry.url = url.clone();
                                        }
                                    } else {
                                        tab.nav_stack.truncate(tab.nav_idx + 1);
                                        tab.nav_stack.push(NavEntry {
                                            url: url.clone(),
                                            title: display_url_for(&url, port),
                                        });
                                        tab.nav_idx = tab.nav_stack.len() - 1;
                                        tab.pending_user_nav = true;
                                    }
                                }
                            }
                        } else {
                            let idx = tab.nav_idx;
                            if let Some(entry) = tab.nav_stack.get_mut(idx) {
                                entry.url = url.clone();
                            }
                            tab.on_error_page = extract_error_target_url(&url, port).is_some();
                            tab.pending_user_nav = false;
                            tab.nav_traversing = false;
                            tab.reloading = false;
                            tab.hibernated = false;
                            tab.suspended = false;
                            tab.last_active_ms = storage::now_epoch_ms();
                            if tab.scroll_y > 10.0 {
                                restore_scroll_y = Some(tab.scroll_y.round());
                            }
                        }
                    }
                    if finished {
                        if !is_incog {
                            let title = st.tabs[pos].title.clone();
                            st.store.record_history(&title, &url);
                            st.save_session_now();
                        }
                        if let Some(wv) = st.wv_for(&tab_id) {
                            let s = st.store.settings();
                            let shield = st.shield_enabled.load(Ordering::Relaxed);
                            let cfg = json!({
                                "shield": shield,
                                "theme": s.theme_mode,
                                "lang": s.language,
                                "accent": s.accent_color,
                                "ai_cursor": s.ai_cursor_visual,
                                "selection_bar": s.selection_bar_enabled,
                                "video_dl_btn": s.video_dl_btn_enabled,
                                "network_boost": s.network_boost,
                            });
                            let _ = wv.evaluate_script(&format!(
                                "window.__nb && window.__nb.setPrefs({cfg});"
                            ));
                            if let Some(sy) = restore_scroll_y {
                                let _ = wv.evaluate_script(&format!(
                                    "setTimeout(() => window.scrollTo(0, {sy}), 60);"
                                ));
                            }
                            if pos == st.active_idx && !is_incog && s.autofill_enabled {
                                let creds = st.store.credentials_for_url(&url);
                                if !creds.is_empty() {
                                    let arr: Vec<Value> = creds
                                        .into_iter()
                                        .map(|(u, p)| json!({ "username": u, "password": p }))
                                        .collect();
                                    let arr_val = Value::Array(arr);
                                    let _ = wv.evaluate_script(&format!(
                                        "window.__nb && window.__nb.offerAutofill({arr_val});"
                                    ));
                                }
                            }
                        }
                        if pos == st.active_idx && (st.sidebar_open || st.overlay_on) {
                            st.scan_content_dom();
                        }
                        if url != st.newtab_url {
                            if let Some((_req_id, reply)) = st.pending_open.remove(&tab_id) {
                                if let Some(wv) = st.wv_for(&tab_id) {
                                    AppState::run_live_exec_on_webview(wv, "snapshot", &json!({}), reply);
                                } else {
                                    let _ = reply.send(Err("Không có WebView đang hoạt động".into()));
                                }
                            }
                        }
                    }
                    if pos == st.active_idx || finished || st.is_tab_in_split(&tab_id) {
                        st.push_chrome_state();
                    }
                }
                AppEvent::NewWindowReq { incognito, url } => {
                    if !url.trim().is_empty() {
                        if st.shield_enabled.load(Ordering::Relaxed)
                            && adblock::should_block_popup_url(&url)
                        {
                            st.blocked_count.fetch_add(1, Ordering::Relaxed);
                            st.push_chrome_state();
                            return;
                        }
                        st.open_tab_with_options(url, incognito, true, true);
                    }
                }
                AppEvent::ChromeIpc(raw) => {
                    if let Ok(msg) = serde_json::from_str::<Value>(&raw) {
                        match msg["cmd"].as_str().unwrap_or("") {
                            "drag_window" => {
                                st.close_popover();
                                st.close_ext_popup();
                                let _ = st.window.drag_window();
                            }
                            "win_min" | "minimize" => {
                                st.close_popover();
                                st.close_ext_popup();
                                st.window.set_minimized(true);
                            }
                            "win_max" | "toggle_maximize" => {
                                st.close_popover();
                                st.close_ext_popup();
                                st.window.set_maximized(!st.window.is_maximized());
                                st.sync_visibility_and_bounds();
                                st.push_chrome_state();
                            }
                            "win_close" | "close_window" if st.boost_hide() => {}
                            "win_close" | "close_window" => {
                                st.close_popover();
                                st.save_session_now();
                                if st.store.sync_status().signed_in
                                    && st.store.settings().auto_sync
                                    && st.store.is_cloud_dirty()
                                {
                                    let _ = st.store.github_push_with_timeout(3);
                                }
                                st.stop.store(true, Ordering::Relaxed);
                                state = None;
                                *control_flow = ControlFlow::Exit;
                            }
                            "dismiss_popover" => {
                                if st.popover_kind.is_some() {
                                    st.close_popover();
                                }
                            }
                            "show_tip" => {
                                st.show_tooltip_popover(
                                    msg["source"].as_str().unwrap_or("chrome"),
                                    msg["text"].as_str().unwrap_or(""),
                                    msg["x"].as_f64().unwrap_or(0.0),
                                    msg["y"].as_f64().unwrap_or(0.0),
                                    msg["w"].as_f64().unwrap_or(32.0),
                                    msg["h"].as_f64().unwrap_or(32.0),
                                );
                            }
                            "show_tab_tip" => {
                                st.show_tab_tip_popover(&msg);
                            }
                            "hide_tip" => {
                                st.hide_tooltip_popover();
                            }
                            "stop_load" => st.stop_active_tab_load(),
                            "zoom_reset" => st.handle_shortcut(ShortcutAction::ZoomReset),
                            "copy_text" => {
                                if let Some(txt) = msg["text"].as_str().filter(|s| !s.is_empty()) {
                                    if adblock::copy_text_to_clipboard(st.window.hwnd(), txt) {
                                        if let Some(t) = msg["toast"].as_str().filter(|s| !s.is_empty()) {
                                            st.show_page_toast(t);
                                        }
                                    }
                                }
                            }
                            "navigate" => {
                                let raw_u = msg["url"].as_str().unwrap_or("");
                                let s = st.store.settings();
                                let target = normalize_omnibox_input(raw_u, st.daemon_port, &s);
                                if !target.is_empty() {
                                    st.navigate_active_tab(target);
                                }
                            }
                            "open_tab_url" => {
                                let raw_u = msg["url"].as_str().unwrap_or("");
                                let s = st.store.settings();
                                let target = normalize_omnibox_input(raw_u, st.daemon_port, &s);
                                if !target.is_empty() {
                                    let incog = st.active_tab().incognito;
                                    st.open_new_tab(target, incog);
                                }
                            }
                            "find_in_page" => {
                                let q = serde_json::to_string(msg["query"].as_str().unwrap_or(""))
                                    .unwrap_or_else(|_| "\"\"".into());
                                let back = msg["backwards"].as_bool().unwrap_or(false);
                                if let Some(wv) = st.active_wv() {
                                    let _ = wv.evaluate_script(&format!(
                                        "window.__nb && window.__nb.find({q}, {back});"
                                    ));
                                }
                            }
                            "back" => {
                                st.go_back_active_tab();
                            }
                            "forward" => {
                                st.go_forward_active_tab();
                            }
                            "ctx_back" | "ctx_forward" => {
                                let is_back = msg["cmd"].as_str() == Some("ctx_back");
                                let port = st.daemon_port;
                                let en = st.store.settings().language == "en";
                                let tab = st.active_tab();
                                let mut items: Vec<Value> = if is_back {
                                    (0..tab.nav_idx)
                                        .rev()
                                        .take(12)
                                        .map(|i| {
                                            let e = &tab.nav_stack[i];
                                            json!({
                                                "id": i.to_string(),
                                                "label": e.title,
                                                "shortcut": short_domain_badge(&e.url, port),
                                                "favicon": favicon_host_for(&e.url),
                                                "icon": "back"
                                            })
                                        })
                                        .collect()
                                } else {
                                    ((tab.nav_idx + 1)..tab.nav_stack.len())
                                        .take(12)
                                        .map(|i| {
                                            let e = &tab.nav_stack[i];
                                            json!({
                                                "id": i.to_string(),
                                                "label": e.title,
                                                "shortcut": short_domain_badge(&e.url, port),
                                                "favicon": favicon_host_for(&e.url),
                                                "icon": "forward"
                                            })
                                        })
                                        .collect()
                                };
                                if !items.is_empty() && !tab.incognito {
                                    items.push(json!({ "sep": true }));
                                    items.push(json!({
                                        "id": "full_history",
                                        "label": if en { "Show full history" } else { "Xem toàn bộ nhật ký" },
                                        "shortcut": "Ctrl+H",
                                        "icon": "history"
                                    }));
                                }
                                if !items.is_empty() {
                                    st.open_glass_menu(
                                        "nav_history",
                                        msg["x"].as_f64().or(Some(10.0)),
                                        None,
                                        Value::Array(items),
                                        json!({}),
                                    );
                                }
                            }
                            "reload" => {
                                st.reload_active_tab();
                            }
                            "home" => {
                                let u = if st.active_tab().incognito {
                                    st.incognito_url.clone()
                                } else {
                                    st.newtab_url.clone()
                                };
                                st.navigate_active_tab(u);
                            }
                            "new_tab" => {
                                let nt = st.newtab_url.clone();
                                st.open_new_tab(nt, false);
                            }
                            "new_incognito" => {
                                let iu = st.incognito_url.clone();
                                st.open_new_tab(iu, true);
                            }
                            "switch_tab" => {
                                if let Some(id) = msg["id"].as_str() {
                                    st.switch_tab(id);
                                }
                            }
                            "close_tab" => {
                                if let Some(id) = msg["id"].as_str() {
                                    st.close_tab(id);
                                }
                            }
                            "open_settings" => st.handle_shortcut(ShortcutAction::OpenSettings),
                            "open_sync" => st.open_internal_hub("sync"),
                            "open_history" => st.handle_shortcut(ShortcutAction::OpenHistory),
                            "open_downloads" => st.handle_shortcut(ShortcutAction::OpenDownloads),
                            "open_bookmarks" => st.handle_shortcut(ShortcutAction::OpenBookmarks),
                            "go_home" => st.go_home(),
                            "open_recently_closed" => st.show_recently_closed_popover(true),
                            "open_workspaces_popover" => st.show_workspaces_popover(true),
                            "toggle_web_panel" => {
                                if let Some(pid) = msg["id"].as_str() {
                                    st.toggle_web_panel(pid);
                                }
                            }
                            "ctx_web_panel" => {
                                let pid = msg["id"].as_str().unwrap_or("").to_string();
                                if !pid.is_empty() {
                                    let en = st.store.settings().language == "en";
                                    let items = json!([
                                        { "id": "open_tab", "label": if en { "Open in new tab" } else { "Mở trong tab mới" }, "icon": "tab" },
                                        { "id": "manage_panels", "label": if en { "Customize Web Panels..." } else { "Tùy chỉnh Web Panels..." }, "icon": "settings" },
                                        { "sep": true },
                                        { "id": "unpin", "label": if en { "Remove from Web Panels" } else { "Bỏ khỏi Web Panel" }, "icon": "trash", "danger": true },
                                        { "id": "hide_panels", "label": if en { "Hide Web Panels bar" } else { "Ẩn thanh Web Panels" }, "icon": "eye_off", "danger": true }
                                    ]);
                                    st.open_glass_menu(
                                        "web_panel_ctx",
                                        msg["x"].as_f64(),
                                        None,
                                        items,
                                        json!({ "id": pid }),
                                    );
                                }
                            }
                            "ctx_workspaces" => {
                                let en = st.store.settings().language == "en";
                                let items = json!([
                                    { "id": "manage_workspaces", "label": if en { "Customize Workspaces..." } else { "Tùy chỉnh Không gian..." }, "icon": "settings" },
                                    { "sep": true },
                                    { "id": "hide_workspaces", "label": if en { "Hide Workspaces button" } else { "Ẩn nút Không gian" }, "icon": "eye_off", "danger": true }
                                ]);
                                st.open_glass_menu(
                                    "ws_ctx",
                                    msg["x"].as_f64(),
                                    None,
                                    items,
                                    json!({}),
                                );
                            }
                            "toggle_bookmark" => st.handle_shortcut(ShortcutAction::ToggleBookmark),
                            "star_click" => {
                                let off = msg["rightOffset"].as_f64().unwrap_or(52.0);
                                st.open_bookmark_editor_current(off);
                            }
                            "open_bm_folder" => {
                                let folder = msg["folder"].as_str().unwrap_or("");
                                if !folder.is_empty() {
                                    st.open_bookmark_folder_menu(folder, msg["x"].as_f64(), msg["right"].as_f64());
                                }
                            }
                            "open_bm_overflow" => {
                                if let Some(arr) = msg["items"].as_array() {
                                    let port = st.daemon_port;
                                    let items: Vec<Value> = arr
                                        .iter()
                                        .filter_map(|it| {
                                            let kind = it["kind"].as_str().unwrap_or("bm");
                                            if kind == "folder" {
                                                let fn_s = it["folder"].as_str().unwrap_or("");
                                                if fn_s.is_empty() { return None; }
                                                Some(json!({
                                                    "id": format!("sub:{fn_s}"),
                                                    "label": fn_s,
                                                    "shortcut": "›",
                                                    "icon": "folder"
                                                }))
                                            } else {
                                                let u = it["url"].as_str().unwrap_or("");
                                                if u.is_empty() { return None; }
                                                let lbl = it["title"].as_str().unwrap_or(u);
                                                Some(json!({
                                                    "id": format!("url:{u}"),
                                                    "label": lbl,
                                                    "shortcut": short_domain_badge(u, port),
                                                    "favicon": favicon_host_for(u),
                                                    "icon": "globe"
                                                }))
                                            }
                                        })
                                        .collect();
                                    if !items.is_empty() {
                                        st.open_glass_menu(
                                            "bm_folder",
                                            None,
                                            msg["right"].as_f64(),
                                            Value::Array(items),
                                            json!({ "right": msg["right"] }),
                                        );
                                    }
                                }
                            }
                            "ctx_bm_folder" => {
                                let folder = msg["folder"].as_str().unwrap_or("").to_string();
                                if !folder.is_empty() {
                                    let en = st.store.settings().language == "en";
                                    let items = if en {
                                        json!([
                                            { "id": "open_all", "label": "Open all bookmarks in tabs", "icon": "tab" },
                                            { "id": "manage", "label": "Bookmark manager...", "shortcut": "Ctrl+Shift+O", "icon": "star" },
                                            { "sep": true },
                                            { "id": "del_folder", "label": "Delete folder (keep items)", "icon": "trash", "danger": true }
                                        ])
                                    } else {
                                        json!([
                                            { "id": "open_all", "label": "Mở tất cả trong tab mới", "icon": "tab" },
                                            { "id": "manage", "label": "Quản lý dấu trang...", "shortcut": "Ctrl+Shift+O", "icon": "star" },
                                            { "sep": true },
                                            { "id": "del_folder", "label": "Xoá thư mục (giữ các trang)", "icon": "trash", "danger": true }
                                        ])
                                    };
                                    st.open_glass_menu(
                                        "bm_folder_ctx",
                                        msg["x"].as_f64(),
                                        None,
                                        items,
                                        json!({ "folder": folder }),
                                    );
                                }
                            }
                            "close_menu" => {
                                st.close_ext_popup();
                                st.dismiss_active_popovers();
                            }
                            "omni_query" => {
                                st.ext_popup = None;
                                let q = msg["query"].as_str().unwrap_or("");
                                let x = msg["x"].as_f64().unwrap_or(160.0);
                                let w = msg["width"].as_f64().unwrap_or(560.0);
                                st.update_omnibox_popup(q, x, w);
                            }
                            "omni_step" => {
                                let dir = msg["dir"].as_i64().unwrap_or(1) as i32;
                                if st.omni_items.is_empty() {
                                    if let Some(q) = msg["query"].as_str() {
                                        if !q.trim().is_empty() {
                                            let x = msg["x"].as_f64().unwrap_or(st.omni_x);
                                            let w = msg["width"].as_f64().unwrap_or(st.omni_width);
                                            st.update_omnibox_popup(q, x, w);
                                        }
                                    }
                                }
                                st.step_omnibox_popup(dir);
                            }
                            "omni_enter" => {
                                let picked = st.omni_sel.and_then(|i| st.omni_items.get(i)).cloned();
                                let raw_u = msg["raw"].as_str().unwrap_or("");
                                let s = st.store.settings();
                                let target = picked
                                    .unwrap_or_else(|| normalize_omnibox_input(raw_u, st.daemon_port, &s));
                                st.omni_items.clear();
                                st.omni_cached_rows.clear();
                                st.omni_last_query.clear();
                                st.omni_sel = None;
                                st.close_popover();
                                if let Some(copy_v) = target.strip_prefix("__copy__:") {
                                    if adblock::copy_text_to_clipboard(st.window.hwnd(), copy_v) {
                                        let en = s.language == "en";
                                        st.show_page_toast(&if en {
                                            format!("Copied result: {copy_v}")
                                        } else {
                                            format!("Đã chép kết quả: {copy_v}")
                                        });
                                    }
                                } else if let Some(tid) = target.strip_prefix("__tab__:") {
                                    st.switch_tab(tid);
                                } else if !target.is_empty() && msg["new_tab"].as_bool() == Some(true) {
                                    // Alt+Enter: open in a new tab (Chrome behaviour)
                                    let incog = st.active_tab().incognito;
                                    st.open_new_tab(target, incog);
                                } else if !target.is_empty() {
                                    st.navigate_active_tab(target);
                                }
                            }
                            "omni_close" => {
                                st.omni_items.clear();
                                st.omni_cached_rows.clear();
                                st.omni_last_query.clear();
                                st.omni_sel = None;
                                if st.popover_kind.as_deref() == Some("omnibox") {
                                    st.close_popover();
                                }
                            }
                            "cycle_rail_mode" => {
                                let win_w = st.last_valid_win_size.0;
                                let old_w = st.rail_width_for(win_w);
                                let mut s = st.store.settings();
                                s.layout_mode = match s.layout_mode.as_str() {
                                    "spatial" => "compact_rail".to_string(),
                                    "compact_rail" => "spatial".to_string(),
                                    _ => "spatial".to_string(),
                                };
                                st.store.update_settings(s);
                                st.close_popover();
                                st.rail_anim = None;
                                st.rail_width_override = None;
                                let _ = (win_w, old_w);
                                st.sync_visibility_and_bounds();
                                st.push_chrome_state();
                            }
                            "ctx_layout_mode" => {
                                let cur = st.store.settings().layout_mode;
                                let en = st.store.settings().language == "en";
                                let items = json!([
                                    { "id": "spatial", "label": if en { format!("{}Floating Glass Capsule (Opera Air)", if cur == "spatial" { "✓ " } else { "" }) } else { format!("{}Capsule kính mờ nổi (Opera Air)", if cur == "spatial" { "✓ " } else { "" }) }, "icon": "window" },
                                    { "id": "compact_rail", "label": if en { format!("{}Expanded Frosted Sidebar", if cur == "compact_rail" { "✓ " } else { "" }) } else { format!("{}Thanh bên kính mờ mở rộng", if cur == "compact_rail" { "✓ " } else { "" }) }, "icon": "pin" },
                                    { "id": "top_classic", "label": if en { format!("{}Classic Horizontal Tabs", if cur == "top_classic" { "✓ " } else { "" }) } else { format!("{}Thanh tab ngang cổ điển", if cur == "top_classic" { "✓ " } else { "" }) }, "icon": "tab" }
                                ]);
                                st.open_glass_menu("layout_mode", msg["x"].as_f64().or(Some(12.0)), None, items, json!({}));
                            }
                            "toggle_network_boost" => {
                                let mut s = st.store.settings();
                                s.network_boost = !s.network_boost;
                                let enabled = s.network_boost;
                                let en = s.language == "en";
                                st.store.update_settings(s);
                                st.push_prefs_to_wv();
                                st.push_chrome_state();
                                st.show_page_toast(if enabled {
                                    if en {
                                        "Turbo Network Boost ON (HTTP/3 QUIC + 65ms Preconnect)"
                                    } else {
                                        "Đã bật Buff mạng Turbo (HTTP/3 QUIC + Đoán liên kết)"
                                    }
                                } else if en {
                                    "Turbo Network Boost OFF"
                                } else {
                                    "Đã tắt Buff mạng Turbo"
                                });
                            }
                            "toggle_theme" => {
                                let mut s = st.store.settings();
                                let currently_light = st.effective_is_light(&s.theme_mode);
                                s.theme_mode = if currently_light {
                                    "dark".to_string()
                                } else {
                                    "light".to_string()
                                };
                                st.store.update_settings(s);
                                st.sync_live_theme_and_settings();
                            }
                            "translate_page" => {
                                let s = st.store.settings();
                                let cur_url = st
                                    .active_wv()
                                    .and_then(|wv| wv.url().ok())
                                    .filter(|u| !u.is_empty())
                                    .unwrap_or_else(|| st.active_tab().url.clone());
                                if cur_url.starts_with("http://") || cur_url.starts_with("https://") {
                                    let cfg = json!({
                                        "lang": s.language,
                                        "theme": s.theme_mode,
                                    });
                                    if let Some(wv) = st.active_wv() {
                                        let _ = wv.evaluate_script(&format!(
                                            "window.__nb && window.__nb.togglePageTranslate({cfg});"
                                        ));
                                    }
                                }
                            }
                            "toggle_pip" => st.toggle_pip(),
                            "toggle_reader" => st.toggle_reader_mode(),
                            "toggle_dl_popover" => {
                                st.show_downloads_popover(true);
                            }
                            "toggle_ext_popover" => {
                                st.show_extensions_popover(true);
                            }
                            "ext_toolbar_click" => {
                                let id = msg["id"].as_str().unwrap_or("").trim().to_string();
                                let x = msg["x"].as_f64().unwrap_or((st.last_valid_win_size.0 - 150.0).max(220.0));
                                if !id.is_empty() {
                                    st.toggle_extension_popup(&id, x);
                                }
                            }
                            "ext_toolbar_ctx" => {
                                st.close_ext_popup();
                                let id = msg["id"].as_str().unwrap_or("").trim().to_string();
                                if let Some(ext) = st.store.extensions().into_iter().find(|e| e.id == id) {
                                    let en = st.store.settings().language == "en";
                                    let mut items = vec![
                                        json!({ "id": "open", "label": if en { format!("Open {}", ext.name) } else { format!("Mở {}", ext.name) }, "icon": "tab" }),
                                        json!({ "id": "unpin", "label": if en { "Unpin from toolbar" } else { "Bỏ ghim khỏi thanh công cụ" }, "icon": "pin" }),
                                    ];
                                    if !ext.options_path.trim().is_empty() {
                                        items.push(json!({ "id": "options", "label": if en { "Extension options" } else { "Tuỳ chọn tiện ích" }, "icon": "inspect" }));
                                    }
                                    items.push(json!({ "id": "manage", "label": if en { "Manage extensions" } else { "Quản lý tiện ích..." }, "icon": "star" }));
                                    items.push(json!({ "sep": true }));
                                    items.push(json!({ "id": "remove", "label": if en { "Remove extension" } else { "Gỡ tiện ích" }, "icon": "trash", "danger": true }));
                                    st.open_glass_menu(
                                        "ext_toolbar_ctx",
                                        msg["x"].as_f64(),
                                        None,
                                        Value::Array(items),
                                        json!({ "id": id, "x": msg["x"].as_f64().unwrap_or(600.0) }),
                                    );
                                }
                            }
                            "reorder_tab" => {
                                if let Some(id) = msg["id"].as_str() {
                                    let to_idx = msg["to_index"].as_u64().unwrap_or(0) as usize;
                                    st.reorder_tab(id, to_idx);
                                }
                            }
                            "toggle_mute_tab" => {
                                if let Some(id) = msg["id"].as_str() {
                                    st.toggle_mute_tab(id);
                                }
                            }
                            "ctx_capture" => {
                                st.open_capture_overlay();
                            }
                            "open_capture_studio" => {
                                if let Some(cap) = st.store.get_capture() {
                                    let b64 = storage::encode_base64(&cap.png_bytes);
                                    st.open_editor_with_capture(&b64, cap.width, cap.height, &cap.mode);
                                } else {
                                    st.open_capture_overlay();
                                }
                            }
                            "ctx_bookmark" => {
                                let bm_id = msg["id"].as_str().map(|s| s.to_string());
                                let bm_url = msg["url"].as_str().unwrap_or("").to_string();
                                let en = st.store.settings().language == "en";
                                let items = if en {
                                    json!([
                                        { "id": "open_tab", "label": "Open in new tab", "icon": "tab" },
                                        { "id": "open_incog", "label": "Open in incognito tab", "icon": "shield" },
                                        { "sep": true },
                                        { "id": "edit", "label": "Edit bookmark...", "icon": "pin" },
                                        { "id": "manage", "label": "Bookmark manager...", "shortcut": "Ctrl+Shift+O", "icon": "star" },
                                        { "id": "remove", "label": "Remove bookmark", "icon": "trash", "danger": true }
                                    ])
                                } else {
                                    json!([
                                        { "id": "open_tab", "label": "Mở trong tab mới", "icon": "tab" },
                                        { "id": "open_incog", "label": "Mở trong tab ẩn danh", "icon": "shield" },
                                        { "sep": true },
                                        { "id": "edit", "label": "Chỉnh sửa & đổi thư mục...", "icon": "pin" },
                                        { "id": "manage", "label": "Quản lý dấu trang...", "shortcut": "Ctrl+Shift+O", "icon": "star" },
                                        { "id": "remove", "label": "Xoá dấu trang", "icon": "trash", "danger": true }
                                    ])
                                };
                                st.open_glass_menu(
                                    "bookmark",
                                    msg["x"].as_f64(),
                                    msg["right"].as_f64(),
                                    items,
                                    json!({ "id": bm_id, "url": bm_url }),
                                );
                            }
                            "ctx_bm_bar" => {
                                let en = st.store.settings().language == "en";
                                let items = if en {
                                    json!([
                                        { "id": "add_current", "label": "Bookmark current page", "shortcut": "Ctrl+D", "icon": "star" },
                                        { "id": "manage", "label": "Bookmark manager", "shortcut": "Ctrl+Shift+O", "icon": "folder" },
                                        { "sep": true },
                                        { "id": "hide_bar", "label": "Hide bookmarks bar", "shortcut": "Ctrl+Shift+B", "icon": "pin" }
                                    ])
                                } else {
                                    json!([
                                        { "id": "add_current", "label": "Lưu trang hiện tại", "shortcut": "Ctrl+D", "icon": "star" },
                                        { "id": "manage", "label": "Quản lý dấu trang", "shortcut": "Ctrl+Shift+O", "icon": "folder" },
                                        { "sep": true },
                                        { "id": "hide_bar", "label": "Ẩn thanh dấu trang", "shortcut": "Ctrl+Shift+B", "icon": "pin" }
                                    ])
                                };
                                st.open_glass_menu(
                                    "bm_bar",
                                    msg["x"].as_f64(),
                                    msg["right"].as_f64(),
                                    items,
                                    json!({}),
                                );
                            }
                            "ctx_tab" => {
                                let tid = msg["id"].as_str().unwrap_or("").to_string();
                                if tid.is_empty() {
                                    return;
                                }
                                let (is_pinned, is_muted, cur_grp) = st
                                    .tabs
                                    .iter()
                                    .find(|t| t.id == tid)
                                    .map(|t| (t.pinned, t.muted, t.group.clone()))
                                    .unwrap_or((false, false, String::new()));
                                let en = st.store.settings().language == "en";
                                let mut arr = if en {
                                    vec![
                                        json!({ "id": "new_tab", "label": "New tab", "shortcut": "Ctrl+T", "icon": "tab" }),
                                        json!({ "id": "duplicate", "label": "Duplicate tab", "icon": "copy" }),
                                        json!({ "id": "reload", "label": "Reload tab", "shortcut": "Ctrl+R", "icon": "reload" }),
                                        json!({ "id": "split_view", "label": "Split view with active tab", "shortcut": "Alt+S", "icon": "window" }),
                                        json!({ "sep": true }),
                                        json!({ "id": "pin", "label": if is_pinned { "Unpin tab" } else { "Pin tab" }, "icon": "pin" }),
                                        json!({ "id": "pin_web_panel", "label": "Pin as Side Web Panel", "icon": "window" }),
                                        json!({ "id": "mute", "label": if is_muted { "Unmute tab" } else { "Mute tab" }, "icon": if is_muted { "volume" } else { "mute" } }),
                                        json!({ "id": "sleep_tab", "label": "Sleep tab (0 MB RAM)", "icon": "ram" }),
                                        json!({ "sep": true }),
                                        json!({ "id": "grp:Work:#3b82f6", "label": "Group: Work (Blue)", "icon": "folder" }),
                                        json!({ "id": "grp:AI:#10b981", "label": "Group: AI (Green)", "icon": "folder" }),
                                        json!({ "id": "grp:Research:#f59e0b", "label": "Group: Research (Amber)", "icon": "folder" }),
                                        json!({ "id": "grp:Media:#ec4899", "label": "Group: Media (Pink)", "icon": "folder" }),
                                    ]
                                } else {
                                    vec![
                                        json!({ "id": "new_tab", "label": "Tab mới", "shortcut": "Ctrl+T", "icon": "tab" }),
                                        json!({ "id": "duplicate", "label": "Nhân đôi tab", "icon": "copy" }),
                                        json!({ "id": "reload", "label": "Tải lại tab", "shortcut": "Ctrl+R", "icon": "reload" }),
                                        json!({ "id": "split_view", "label": "Chia đôi màn hình (Split View)", "shortcut": "Alt+S", "icon": "window" }),
                                        json!({ "sep": true }),
                                        json!({ "id": "pin", "label": if is_pinned { "Bỏ ghim tab" } else { "Ghim tab" }, "icon": "pin" }),
                                        json!({ "id": "pin_web_panel", "label": "Ghim làm Web Panel bên trái", "icon": "window" }),
                                        json!({ "id": "mute", "label": if is_muted { "Bật tiếng tab" } else { "Tắt tiếng tab" }, "icon": if is_muted { "volume" } else { "mute" } }),
                                        json!({ "id": "sleep_tab", "label": "Ngủ đông tab (0 MB RAM)", "icon": "ram" }),
                                        json!({ "sep": true }),
                                        json!({ "id": "grp:Công việc:#3b82f6", "label": "Nhóm: Công việc (Xanh dương)", "icon": "folder" }),
                                        json!({ "id": "grp:AI:#10b981", "label": "Nhóm: AI (Xanh lá)", "icon": "folder" }),
                                        json!({ "id": "grp:Nghiên cứu:#f59e0b", "label": "Nhóm: Nghiên cứu (Vàng)", "icon": "folder" }),
                                        json!({ "id": "grp:Giải trí:#ec4899", "label": "Nhóm: Giải trí (Hồng)", "icon": "folder" }),
                                    ]
                                };
                                if !cur_grp.is_empty() {
                                    arr.push(json!({
                                        "id": "grp_clear",
                                        "label": if en { "Remove from group" } else { "Bỏ khỏi nhóm" },
                                        "icon": "close"
                                    }));
                                }
                                arr.push(json!({ "sep": true }));
                                arr.push(json!({
                                    "id": "close_right",
                                    "label": if en { "Close tabs to the right" } else { "Đóng các tab bên phải" },
                                    "icon": "close"
                                }));
                                arr.push(json!({
                                    "id": "close_dups",
                                    "label": if en { "Close duplicate tabs" } else { "Đóng các tab trùng lặp" },
                                    "icon": "copy"
                                }));
                                arr.push(json!({
                                    "id": "close_others",
                                    "label": if en { "Close other tabs" } else { "Đóng các tab khác" },
                                    "icon": "close"
                                }));
                                arr.push(json!({
                                    "id": "close_tab",
                                    "label": if en { "Close tab" } else { "Đóng tab" },
                                    "shortcut": "Ctrl+W",
                                    "icon": "trash",
                                    "danger": true
                                }));
                                let items = Value::Array(arr);
                                st.open_glass_menu(
                                    "tab",
                                    msg["x"].as_f64(),
                                    msg["right"].as_f64(),
                                    items,
                                    json!({ "id": tid }),
                                );
                            }
                            "open_site_info" => st.open_site_info(),
                            "open_command_palette" => st.open_command_palette(),
                            "toggle_split_view" => st.toggle_split_view(),
                            "split_with_tab" => {
                                if let Some(tid) = msg["id"].as_str() {
                                    st.split_with_tab(tid);
                                }
                            }
                            "exit_split_view" => {
                                if st.split_pair.is_some() {
                                    st.toggle_split_view();
                                }
                            }
                            "toggle_group_collapse" => {
                                if let Some(g) = msg["group"].as_str() {
                                    st.toggle_group_collapse(g);
                                }
                            }
                            "toggle_shield" => {
                                let next = !st.shield_enabled.load(Ordering::Relaxed);
                                st.shield_enabled.store(next, Ordering::Relaxed);
                                let mut s = st.store.settings();
                                s.shield_enabled = next;
                                st.store.update_settings(s);
                                let script = format!(
                                    "window.__nb && window.__nb.setShield({});",
                                    if next { "true" } else { "false" }
                                );
                                for wv in st.tab_wvs.values() {
                                    let _ = wv.evaluate_script(&script);
                                }
                                st.push_chrome_state();
                            }
                            "free_ram" => {
                                memory::trim_working_set();
                                st.push_chrome_state();
                            }
                            "chrome_tip" => {
                                let label = msg["label"].as_str().unwrap_or("");
                                if !label.is_empty() {
                                    let s = st.store.settings();
                                    let cfg = json!({
                                        "x": msg["x"].as_f64().unwrap_or(200.0),
                                        "label": label,
                                        "kbd": msg["kbd"].as_str().unwrap_or(""),
                                        "theme": st.effective_overlay_theme(&s.theme_mode),
                                    });
                                    if let Some(wv) = st.active_wv() {
                                        let _ = wv.evaluate_script(&format!(
                                            "window.__nb && window.__nb.showChromeTip({cfg});"
                                        ));
                                    }
                                }
                            }
                            "chrome_tip_hide" => {
                                if let Some(wv) = st.active_wv() {
                                    let _ = wv.evaluate_script(
                                        "window.__nb && window.__nb.hideChromeTip();",
                                    );
                                }
                            }
                            "chrome_probe_reply" => {
                                if let Some(tx) = st.pending_chrome_probe.take() {
                                    let _ = tx.send(Ok(msg));
                                }
                            }
                            "toggle_sidebar" => st.handle_shortcut(ShortcutAction::ToggleSidebar),
                            "toggle_overlay" => {
                                st.overlay_on = !st.overlay_on;
                                st.scan_content_dom();
                                st.push_chrome_state();
                            }
                            _ => {}
                        }
                    }
                }
                AppEvent::SidebarIpc(raw) => {
                    if let Ok(msg) = serde_json::from_str::<Value>(&raw) {
                        match msg["cmd"].as_str().unwrap_or("") {
                            "scan_dom" => st.scan_content_dom(),
                            "toggle_overlay" => {
                                st.overlay_on = !st.overlay_on;
                                st.scan_content_dom();
                            }
                            "click_ref" => {
                                if let (Some(rid), Some(wv)) = (msg["ref_id"].as_str(), st.active_wv()) {
                                    let rid_json = serde_json::to_string(rid).unwrap_or_default();
                                    let _ = wv.evaluate_script(&format!(
                                        "window.__nb && window.__nb.click({rid_json});"
                                    ));
                                }
                            }
                            "fill_ref" => {
                                if let (Some(rid), Some(val), Some(wv)) =
                                    (msg["ref_id"].as_str(), msg["value"].as_str(), st.active_wv())
                                {
                                    let rid_json = serde_json::to_string(rid).unwrap_or_default();
                                    let val_json = serde_json::to_string(val).unwrap_or_default();
                                    let _ = wv.evaluate_script(&format!(
                                        "window.__nb && window.__nb.fill({rid_json}, {val_json});"
                                    ));
                                }
                            }
                            "extract_md" => {
                                if let Some(wv) = st.active_wv() {
                                    let _ = wv.evaluate_script(
                                        "window.__nb && window.__nb.extractMarkdown();",
                                    );
                                }
                            }
                            "eval_js" => {
                                if let (Some(code), Some(wv)) = (msg["code"].as_str(), st.active_wv()) {
                                    let code_json = serde_json::to_string(code).unwrap_or_default();
                                    let _ = wv.evaluate_script(&format!(
                                        "window.__nb && window.__nb.evalAndReport({code_json});"
                                    ));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                AppEvent::ContentIpc { tab_id, raw } => {
                    if let Ok(msg) = serde_json::from_str::<Value>(&raw) {
                        match msg["cmd"].as_str().unwrap_or("") {
                            "open_bg_tab" => {
                                let raw_u = msg["url"].as_str().unwrap_or("").trim();
                                let switch_to = msg["switch"].as_bool().unwrap_or(false);
                                if !raw_u.is_empty() {
                                    let incog = st.tabs.iter().find(|t| t.id == tab_id).is_some_and(|t| t.incognito);
                                    st.open_tab_with_options(raw_u.to_string(), incog, true, switch_to);
                                }
                            }
                            "nav_mouse" => {
                                match msg["dir"].as_str().unwrap_or("") {
                                    "back" => st.go_back_active_tab(),
                                    "forward" => st.go_forward_active_tab(),
                                    _ => {}
                                }
                            }
                            "error_retry" => {
                                if let Some(pos) = st.tabs.iter().position(|t| t.id == tab_id) {
                                    if pos != st.active_idx {
                                        st.switch_tab_by_index(pos);
                                    }
                                }
                                st.reload_active_tab();
                            }
                            "error_back" => {
                                if let Some(pos) = st.tabs.iter().position(|t| t.id == tab_id) {
                                    if pos != st.active_idx {
                                        st.switch_tab_by_index(pos);
                                    }
                                }
                                st.go_back_active_tab();
                            }
                            "error_open_dns" => st.open_settings_section("sec-system"),
                            "scroll_pos" => {
                                let sy = msg["y"].as_f64().unwrap_or(0.0).max(0.0);
                                if let Some(t) = st.tabs.iter_mut().find(|t| t.id == tab_id) {
                                    t.scroll_y = sy;
                                }
                            }
                            "dom_scan" => {
                                let elems = &msg["elements"];
                                let _ = st.sidebar_wv.evaluate_script(&format!(
                                    "window.__setElements && window.__setElements({elems});"
                                ));
                            }
                            "page_markdown" => {
                                let md_json =
                                    serde_json::to_string(msg["markdown"].as_str().unwrap_or(""))
                                        .unwrap_or_else(|_| "\"\"".into());
                                let _ = st.sidebar_wv.evaluate_script(&format!(
                                    "window.__setMarkdown && window.__setMarkdown({md_json});"
                                ));
                            }
                            "eval_result" => {
                                let out_json =
                                    serde_json::to_string(msg["output"].as_str().unwrap_or(""))
                                        .unwrap_or_else(|_| "\"\"".into());
                                let _ = st.sidebar_wv.evaluate_script(&format!(
                                    "window.__setEvalResult && window.__setEvalResult({out_json});"
                                ));
                            }
                            "wheel_zoom" => {
                                let dir = msg["dir"].as_i64().unwrap_or(0);
                                if dir > 0 {
                                    st.handle_shortcut(ShortcutAction::ZoomIn);
                                } else if dir < 0 {
                                    st.handle_shortcut(ShortcutAction::ZoomOut);
                                }
                            }
                            "fullpage_ready" => {
                                let req_id = msg["req_id"].as_u64().unwrap_or(0);
                                let after = msg["after"]
                                    .as_str()
                                    .unwrap_or_else(|| {
                                        if msg["open_ui"].as_bool().unwrap_or(true) {
                                            "studio"
                                        } else {
                                            "live"
                                        }
                                    })
                                    .to_string();
                                let width = msg["width"].as_u64().unwrap_or(1280) as u32;
                                let height = msg["height"].as_u64().unwrap_or(800) as u32;
                                let orig_y = msg["orig_y"].as_f64();
                                let src_url = st
                                    .wv_for(&tab_id)
                                    .or_else(|| st.active_wv())
                                    .and_then(|wv| wv.url().ok())
                                    .unwrap_or_else(|| {
                                        st.tabs
                                            .iter()
                                            .find(|t| t.id == tab_id)
                                            .map(|t| t.url.clone())
                                            .unwrap_or_else(|| st.active_tab().url.clone())
                                    });
                                let proxy_cap = st.proxy.clone();
                                let cap_tid = tab_id.clone();
                                if let Some(wv) = st.wv_for(&tab_id).or_else(|| st.active_wv()) {
                                    adblock::capture_cdp_screenshot(
                                        wv,
                                        adblock::CaptureClip::FullPage { width, height },
                                        move |res| {
                                            let _ = proxy_cap.send_event(AppEvent::CaptureDone {
                                                req_id,
                                                tab_id: cap_tid,
                                                after,
                                                mode: "full_page".to_string(),
                                                source_url: src_url,
                                                orig_y,
                                                crop_rect: None,
                                                res,
                                            });
                                        },
                                    );
                                }
                            }
                            "store_cropped_capture" => {
                                if let Some(b64) = msg["b64"].as_str().filter(|s| !s.is_empty()) {
                                    if let Ok(bytes) = storage::decode_base64(b64) {
                                        let (w, h) = storage::png_dimensions(&bytes);
                                        let src_url = st
                                            .wv_for(&tab_id)
                                            .or_else(|| st.active_wv())
                                            .and_then(|wv| wv.url().ok())
                                            .unwrap_or_else(|| st.active_tab().url.clone());
                                        st.store.set_capture(CapturedImage {
                                            png_bytes: bytes,
                                            width: w,
                                            height: h,
                                            mode: "region".to_string(),
                                            source_url: src_url,
                                            captured_ms: storage::now_epoch_ms(),
                                        });
                                    }
                                }
                            }
                            "capture_overlay_action" => {
                                let mode = msg["mode"].as_str().unwrap_or("viewport");
                                let after = msg["after"].as_str().unwrap_or("editor");
                                match mode {
                                    "full_page" => {
                                        let req_id = st.alloc_req_id();
                                        st.start_capture_mode(req_id, true, after);
                                    }
                                    "region" => {
                                        let rl = msg["rect"]["left"].as_f64().unwrap_or(0.0);
                                        let rt = msg["rect"]["top"].as_f64().unwrap_or(0.0);
                                        let rw = msg["rect"]["width"].as_f64().unwrap_or(100.0);
                                        let rh = msg["rect"]["height"].as_f64().unwrap_or(100.0);
                                        let rvw = msg["rect"]["vw"].as_f64().unwrap_or(1280.0);
                                        let rvh = msg["rect"]["vh"].as_f64().unwrap_or(720.0);
                                        let req_id = st.alloc_req_id();
                                        st.start_region_capture(req_id, after, rl, rt, rw, rh, rvw, rvh);
                                    }
                                    "pdf" => {
                                        st.start_pdf_capture();
                                    }
                                    _ => {
                                        let req_id = st.alloc_req_id();
                                        st.start_capture_mode(req_id, false, after);
                                    }
                                }
                            }
                            "editor_export" => {
                                let act = msg["action"].as_str().unwrap_or("copy_close");
                                let en = st.store.settings().language == "en";
                                let edited_bytes = msg["b64"]
                                    .as_str()
                                    .filter(|s| !s.is_empty())
                                    .and_then(|s| storage::decode_base64(s).ok());
                                let cap_pair = if let Some(bytes) = edited_bytes {
                                    let (w, h) = storage::png_dimensions(&bytes);
                                    let src_url = st
                                        .wv_for(&tab_id)
                                        .or_else(|| st.active_wv())
                                        .and_then(|wv| wv.url().ok())
                                        .unwrap_or_else(|| st.active_tab().url.clone());
                                    st.store.set_capture(CapturedImage {
                                        png_bytes: bytes.clone(),
                                        width: w,
                                        height: h,
                                        mode: "edited".to_string(),
                                        source_url: src_url.clone(),
                                        captured_ms: storage::now_epoch_ms(),
                                    });
                                    Some((bytes, src_url))
                                } else {
                                    st.store
                                        .get_capture()
                                        .map(|c| (c.png_bytes, c.source_url))
                                };
                                if let Some((bytes, src_url)) = cap_pair {
                                    if act == "save" {
                                        st.save_png_with_dialog_and_toast(&bytes, src_url);
                                    } else if adblock::copy_png_to_clipboard(st.window.hwnd(), &bytes) {
                                        st.show_page_toast(if en {
                                            "Copied capture to clipboard (Ctrl+V)"
                                        } else {
                                            "Đã sao chép ảnh vào Clipboard (Ctrl+V)"
                                        });
                                    }
                                }
                            }
                            "menu_select" => {
                                let menu_id = msg["menu_id"].as_str().unwrap_or("");
                                let item_id = msg["item_id"].as_str().unwrap_or("");
                                let extra = &msg["extra"];
                                match (menu_id, item_id) {
                                    ("nav_history", "full_history") => {
                                        st.open_internal_hub("history");
                                    }
                                    ("nav_history", idx_str) => {
                                        if let Ok(idx) = idx_str.parse::<usize>() {
                                            st.jump_history_active_tab(idx);
                                        }
                                    }
                                    ("bookmark", "open_tab") => {
                                        if let Some(u) = extra["url"].as_str() {
                                            if !u.is_empty() {
                                                st.open_new_tab(u.to_string(), false);
                                            }
                                        }
                                    }
                                    ("bookmark", "open_incog") => {
                                        if let Some(u) = extra["url"].as_str() {
                                            if !u.is_empty() {
                                                st.open_new_tab(u.to_string(), true);
                                            }
                                        }
                                    }
                                    ("bookmark", "manage") => st.open_internal_hub("bookmarks"),
                                    ("bookmark", "edit") => {
                                        let bm_id = extra["id"].as_str().unwrap_or("");
                                        let bm_url = extra["url"].as_str().unwrap_or("");
                                        if let Some(item) = st
                                            .store
                                            .bookmarks()
                                            .into_iter()
                                            .find(|b| b.id == bm_id || b.url == bm_url)
                                        {
                                            st.open_bookmark_editor_for(&item, 52.0, false);
                                        }
                                    }
                                    ("bookmark", "remove") => {
                                        let bm_id = extra["id"].as_str();
                                        let bm_url = extra["url"].as_str().filter(|s| !s.is_empty());
                                        st.store.remove_bookmark(bm_id, bm_url);
                                        if st.active_tab().url == st.newtab_url
                                            || st.active_tab().url
                                                == format!(
                                                    "http://127.0.0.1:{}/bookmarks",
                                                    st.daemon_port
                                                )
                                        {
                                            if let Some(wv) = st.active_wv() {
                                                let _ = wv.reload();
                                            }
                                        }
                                        st.push_chrome_state();
                                    }
                                    ("bm_folder", "manage") | ("bm_folder_ctx", "manage") => {
                                        st.open_internal_hub("bookmarks");
                                    }
                                    ("bm_folder", "open_all") | ("bm_folder_ctx", "open_all") => {
                                        let folder = extra["folder"].as_str().unwrap_or("");
                                        if !folder.is_empty() {
                                            let urls: Vec<String> = st
                                                .store
                                                .bookmarks()
                                                .into_iter()
                                                .filter(|b| {
                                                    b.folder == folder
                                                        || b.folder.starts_with(&format!("{folder} / "))
                                                })
                                                .take(12)
                                                .map(|b| b.url)
                                                .collect();
                                            let incog = st.active_tab().incognito;
                                            for u in urls {
                                                st.open_new_tab(u, incog);
                                            }
                                        }
                                    }
                                    ("bm_folder_ctx", "del_folder") => {
                                        let folder = extra["folder"].as_str().unwrap_or("");
                                        if !folder.is_empty() {
                                            st.store.delete_bookmark_folder(folder, false);
                                            st.push_chrome_state();
                                        }
                                    }
                                    ("layout_mode", mode) => {
                                        if matches!(mode, "spatial" | "compact_rail" | "top_classic") {
                                            let mut s = st.store.settings();
                                            s.layout_mode = mode.to_string();
                                            st.store.update_settings(s);
                                            st.close_popover();
                                            st.rail_anim = None;
                                            st.rail_width_override = None;
                                            st.sync_visibility_and_bounds();
                                            st.push_chrome_state();
                                        }
                                    }
                                    ("ext_toolbar_ctx", "open") => {
                                        let id = extra["id"].as_str().unwrap_or("").to_string();
                                        let x = extra["x"].as_f64().unwrap_or((st.last_valid_win_size.0 - 150.0).max(220.0));
                                        if !id.is_empty() {
                                            st.toggle_extension_popup(&id, x);
                                        }
                                    }
                                    ("ext_toolbar_ctx", "unpin") => {
                                        let id = extra["id"].as_str().unwrap_or("");
                                        if !id.is_empty() {
                                            st.store.set_extension_pinned(id, false);
                                            let _ = st.proxy.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                                        }
                                    }
                                    ("ext_toolbar_ctx", "options") => {
                                        let id = extra["id"].as_str().unwrap_or("");
                                        if !id.is_empty() {
                                            let _ = st.proxy.send_event(AppEvent::HubSync(format!("ext_open_options:{id}")));
                                        }
                                    }
                                    ("ext_toolbar_ctx", "manage") => {
                                        st.open_internal_hub("extensions");
                                    }
                                    ("ext_toolbar_ctx", "remove") => {
                                        let id = extra["id"].as_str().unwrap_or("").to_string();
                                        if !id.is_empty() {
                                            let st_ext = Arc::clone(&st.store);
                                            let px_ext = st.proxy.clone();
                                            let id_cb = id.clone();
                                            let wv_ref = st.active_wv().unwrap_or(&st.chrome_wv);
                                            adblock::remove_browser_extension_async(wv_ref, &id, move |res| {
                                                if res.is_ok() {
                                                    st_ext.remove_extension_record(&id_cb);
                                                    let _ = px_ext.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                                                }
                                            });
                                        }
                                    }
                                    ("bm_folder", act_id) => {
                                        if let Some(sub) = act_id.strip_prefix("sub:") {
                                            st.open_bookmark_folder_menu(sub, extra["x"].as_f64(), extra["right"].as_f64());
                                        } else if let Some(u) = act_id.strip_prefix("url:") {
                                            if !u.is_empty() {
                                                st.navigate_active_tab(u.to_string());
                                            }
                                        }
                                    }
                                    ("bm_bar", "add_current") => {
                                        st.handle_shortcut(ShortcutAction::ToggleBookmark);
                                    }
                                    ("bm_bar", "manage") => {
                                        st.handle_shortcut(ShortcutAction::OpenBookmarks);
                                    }
                                    ("bm_bar", "hide_bar") => {
                                        st.handle_shortcut(ShortcutAction::ToggleBookmarksBar);
                                    }
                                    ("tab", "new_tab") => {
                                        let nt = st.newtab_url.clone();
                                        st.open_new_tab(nt, false);
                                    }
                                    ("tab", "duplicate") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            if let Some(tab) =
                                                st.tabs.iter().find(|t| t.id == tid).cloned()
                                            {
                                                st.open_new_tab(tab.url, tab.incognito);
                                            }
                                        }
                                    }
                                    ("tab", "reload") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            st.switch_tab(tid);
                                            st.reload_active_tab();
                                        }
                                    }
                                    ("tab", "close_others") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            st.close_other_tabs(tid);
                                        }
                                    }
                                    ("tab", "close_tab") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            st.close_tab(tid);
                                        }
                                    }
                                    ("tab", "pin") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            st.toggle_pin_tab(tid);
                                        }
                                    }
                                    ("tab", "pin_web_panel") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            st.pin_tab_as_web_panel(tid);
                                        }
                                    }
                                    ("web_panel_ctx", "open_tab") => {
                                        if let Some(pid) = extra["id"].as_str() {
                                            if let Some(p) = st.store.settings().web_panels.into_iter().find(|x| x.id == pid) {
                                                st.open_new_tab(p.url, false);
                                            }
                                        }
                                    }
                                    ("web_panel_ctx", "unpin") => {
                                        if let Some(pid) = extra["id"].as_str() {
                                            st.unpin_web_panel(pid);
                                        }
                                    }
                                    ("web_panel_ctx", "manage_panels") => {
                                        st.open_settings_section("webPanelsBlock");
                                    }
                                    ("web_panel_ctx", "hide_panels") => {
                                        let mut s = st.store.settings();
                                        s.show_web_panels = false;
                                        let en = s.language == "en";
                                        st.store.update_settings(s);
                                        st.close_web_panel();
                                        st.sync_live_theme_and_settings();
                                        st.show_page_toast(if en {
                                            "Web Panels hidden (re-enable in Settings -> Appearance)"
                                        } else {
                                            "Đã ẩn Web Panels (bật lại trong Cài đặt -> Giao diện)"
                                        });
                                    }
                                    ("ws_ctx", "manage_workspaces") => {
                                        st.open_settings_section("workspacesBlock");
                                    }
                                    ("ws_ctx", "hide_workspaces") => {
                                        let mut s = st.store.settings();
                                        s.show_workspaces = false;
                                        let en = s.language == "en";
                                        st.store.update_settings(s);
                                        st.close_popover();
                                        st.sync_live_theme_and_settings();
                                        st.show_page_toast(if en {
                                            "Workspaces button hidden (re-enable in Settings -> Appearance)"
                                        } else {
                                            "Đã ẩn nút Không gian (bật lại trong Cài đặt -> Giao diện)"
                                        });
                                    }
                                    ("tab", "mute") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            st.toggle_mute_tab(tid);
                                        }
                                    }
                                    ("tab", "split_view") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            st.split_with_tab(tid);
                                        }
                                    }
                                    ("tab", "sleep_tab") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            st.hibernate_tab_now(tid);
                                        }
                                    }
                                    ("tab", "close_right") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            st.close_tabs_right(tid);
                                        }
                                    }
                                    ("tab", "close_dups") => {
                                        st.close_duplicate_tabs();
                                    }
                                    ("tab", "grp_clear") => {
                                        if let Some(tid) = extra["id"].as_str() {
                                            st.set_tab_group(tid, "", "");
                                        }
                                    }
                                    ("tab", act_id) if act_id.starts_with("grp:") => {
                                        if let (Some(tid), Some(rest)) =
                                            (extra["id"].as_str(), act_id.strip_prefix("grp:"))
                                        {
                                            if let Some((grp_name, grp_col)) = rest.split_once(':') {
                                                st.set_tab_group(tid, grp_name, grp_col);
                                            }
                                        }
                                    }
                                    ("page_ctx", "paste") => {
                                        if let (Some(txt), Some(wv)) = (adblock::read_text_from_clipboard(st.window.hwnd()), st.active_wv()) {
                                            let t_json = serde_json::to_string(&txt).unwrap_or_else(|_| "\"\"".into());
                                            let _ = wv.evaluate_script(&format!(
                                                "window.__nb && window.__nb.insertPastedText({t_json});"
                                            ));
                                        }
                                    }
                                    ("page_ctx", "search_text") => {
                                        let t = extra["text"].as_str().unwrap_or("").trim();
                                        if !t.is_empty() {
                                            let u = st.store.settings().search_url_for(t);
                                            let incog = st.active_tab().incognito;
                                            st.open_new_tab(u, incog);
                                        }
                                    }
                                    ("page_ctx", "translate_text") => {
                                        let t = extra["text"].as_str().unwrap_or("").trim();
                                        if !t.is_empty() {
                                            let tl = if st.store.settings().language == "en" { "en" } else { "vi" };
                                            let enc = url_encode_comp(t);
                                            let u = format!("https://translate.google.com/?sl=auto&tl={tl}&text={enc}&op=translate");
                                            let incog = st.active_tab().incognito;
                                            st.open_new_tab(u, incog);
                                        }
                                    }
                                    ("page_ctx", "open_tab") => {
                                        if let Some(u) = extra["url"].as_str().filter(|s| !s.is_empty()) {
                                            st.open_new_tab(u.to_string(), false);
                                        }
                                    }
                                    ("page_ctx", "open_split") => {
                                        if let Some(u) = extra["url"].as_str().filter(|s| !s.is_empty()) {
                                            st.open_link_in_split(&tab_id, u.to_string());
                                        }
                                    }
                                    ("page_ctx", "link_peek") => {
                                        if let Some(u) = extra["url"].as_str().filter(|s| !s.is_empty()) {
                                            st.open_link_peek(u.to_string(), String::new());
                                        }
                                    }
                                    ("page_ctx", "open_incog") => {
                                        if let Some(u) = extra["url"].as_str().filter(|s| !s.is_empty()) {
                                            st.open_new_tab(u.to_string(), true);
                                        }
                                    }
                                    ("page_ctx", "copy_link") => {
                                        let en = st.store.settings().language == "en";
                                        if let Some(u) = extra["url"].as_str().filter(|s| !s.is_empty()) {
                                            if adblock::copy_text_to_clipboard(st.window.hwnd(), u) {
                                                st.show_page_toast(if en { "Link copied" } else { "Đã sao chép liên kết" });
                                            }
                                        }
                                    }
                                    ("page_ctx", "open_img") => {
                                        if let Some(u) = extra["img"].as_str().filter(|s| !s.is_empty()) {
                                            let incog = st.active_tab().incognito;
                                            st.open_new_tab(u.to_string(), incog);
                                        }
                                    }
                                    ("page_ctx", "copy_img_url") => {
                                        let en = st.store.settings().language == "en";
                                        if let Some(u) = extra["img"].as_str().filter(|s| !s.is_empty()) {
                                            if adblock::copy_text_to_clipboard(st.window.hwnd(), u) {
                                                st.show_page_toast(if en { "Image URL copied" } else { "Đã sao chép địa chỉ ảnh" });
                                            }
                                        }
                                    }
                                    ("page_ctx", "save_img") => {
                                        if let (Some(u), Some(wv)) = (extra["img"].as_str().filter(|s| !s.is_empty()), st.active_wv()) {
                                            let u_json = serde_json::to_string(u).unwrap_or_else(|_| "\"\"".into());
                                            let _ = wv.evaluate_script(&format!(
                                                "(() => {{ const a = document.createElement('a'); a.href = {u_json}; a.download = ''; a.rel = 'noopener'; document.body.appendChild(a); a.click(); a.remove(); }})();"
                                            ));
                                        }
                                    }
                                    ("page_ctx", "back") => st.go_back_active_tab(),
                                    ("page_ctx", "forward") => st.go_forward_active_tab(),
                                    ("page_ctx", "reload") => st.reload_active_tab(),
                                    ("page_ctx", "pdf") => st.start_pdf_capture(),
                                    ("page_ctx", "inspect") => {
                                        if let Some(wv) = st.active_wv() {
                                            wv.open_devtools();
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            "omni_pick" => {
                                let raw_u = msg["url"].as_str().unwrap_or("");
                                st.omni_items.clear();
                                st.omni_sel = None;
                                let s = st.store.settings();
                                let target = normalize_omnibox_input(raw_u, st.daemon_port, &s);
                                if !target.is_empty() {
                                    st.navigate_active_tab(target);
                                }
                            }
                            "dl_action" => {
                                let sub = msg["sub"].as_str().unwrap_or("");
                                let path = msg["path"].as_str().unwrap_or("");
                                match sub {
                                    "open" if !path.is_empty() => {
                                        if path.to_ascii_lowercase().ends_with(".crx") {
                                            spawn_stage_and_install_crx(
                                                Arc::clone(&st.store),
                                                st.proxy.clone(),
                                                PathBuf::from(path),
                                            );
                                        } else {
                                            let _ = Command::new("explorer.exe").arg(path).spawn();
                                        }
                                    }
                                    "folder" if !path.is_empty() => {
                                        let _ = Command::new("explorer.exe").arg(format!("/select,{path}")).spawn();
                                    }
                                    "all" => st.open_internal_hub("downloads"),
                                    _ => {}
                                }
                            }
                            "ext_pop_action" => {
                                let sub = msg["sub"].as_str().unwrap_or("");
                                let id = msg["id"].as_str().unwrap_or("").trim().to_string();
                                match sub {
                                    "manage" => st.open_internal_hub("extensions"),
                                    "store" => st.open_new_tab(
                                        "https://chromewebstore.google.com/category/extensions".to_string(),
                                        false,
                                    ),
                                    "pin" if !id.is_empty() => {
                                        let pinned = msg["pinned"].as_bool().unwrap_or(true);
                                        st.store.set_extension_pinned(&id, pinned);
                                        let _ = st.proxy.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                                    }
                                    "toggle" if !id.is_empty() => {
                                        let enabled = msg["enabled"].as_bool().unwrap_or(true);
                                        let st_ext = Arc::clone(&st.store);
                                        let px_ext = st.proxy.clone();
                                        let id_cb = id.clone();
                                        let wv_ref = st.active_wv().unwrap_or(&st.chrome_wv);
                                        adblock::set_browser_extension_enabled_async(wv_ref, &id, enabled, move |res| {
                                            if res.is_ok() {
                                                st_ext.set_extension_enabled(&id_cb, enabled);
                                                let _ = px_ext.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                                            }
                                        });
                                    }
                                    "popup" if !id.is_empty() => {
                                        let anchor = (st.last_valid_win_size.0 - 150.0).max(240.0);
                                        st.toggle_extension_popup(&id, anchor);
                                    }
                                    "options" if !id.is_empty() => {
                                        let _ = st.proxy.send_event(AppEvent::HubSync(format!("ext_open_options:{id}")));
                                    }
                                    "remove" if !id.is_empty() => {
                                        let st_ext = Arc::clone(&st.store);
                                        let px_ext = st.proxy.clone();
                                        let id_cb = id.clone();
                                        let wv_ref = st.active_wv().unwrap_or(&st.chrome_wv);
                                        adblock::remove_browser_extension_async(wv_ref, &id, move |res| {
                                            if res.is_ok() {
                                                st_ext.remove_extension_record(&id_cb);
                                                let _ = px_ext.send_event(AppEvent::HubSync("extensions_changed".to_string()));
                                            }
                                        });
                                    }
                                    _ => {}
                                }
                            }
                            "cws_install" => {
                                let ext_id =
                                    msg["id"].as_str().unwrap_or("").trim().to_ascii_lowercase();
                                let raw_name = msg["name"].as_str().unwrap_or("").trim();
                                let display_name = if raw_name.is_empty() {
                                    ext_id.clone()
                                } else {
                                    raw_name.chars().take(36).collect()
                                };
                                if let Some(real_url) = storage::build_webstore_crx_download_url(&ext_id) {
                                    let tmp_crx = st
                                        .store
                                        .extensions_dir()
                                        .join(format!("_cws_{ext_id}_{}.crx", storage::now_epoch_ms()));
                                    st.store.remove_broken_webstore_downloads(&ext_id);
                                    st.cws_installing = Some((ext_id.clone(), display_name.clone(), 0));
                                    st.push_chrome_state();
                                    let en = st.store.settings().language == "en";
                                    st.show_page_toast(&if en {
                                        format!("Installing {display_name}...")
                                    } else {
                                        format!("Đang tự động cài đặt {display_name}...")
                                    });

                                    let store_bg = Arc::clone(&st.store);
                                    let px_prog = st.proxy.clone();
                                    let px_stage = st.proxy.clone();
                                    let id_bg = ext_id.clone();
                                    let name_bg = display_name.clone();
                                    thread::spawn(move || {
                                        let dl_res = storage::download_url_to_temp_with_pct(
                                            &real_url,
                                            &tmp_crx,
                                            |recv, total| {
                                                let pct = if total > 0 {
                                                    ((recv.saturating_mul(100) / total).min(99)) as u8
                                                } else if recv > 0 {
                                                    45
                                                } else {
                                                    5
                                                };
                                                let _ = px_prog.send_event(AppEvent::CwsInstallProgress {
                                                    ext_id: id_bg.clone(),
                                                    name: name_bg.clone(),
                                                    pct,
                                                });
                                            },
                                        );
                                        match dl_res {
                                            Ok(saved_crx) => {
                                                let _ = px_stage.send_event(AppEvent::CwsInstallProgress {
                                                    ext_id: id_bg.clone(),
                                                    name: name_bg.clone(),
                                                    pct: 100,
                                                });
                                                let staged = store_bg.stage_extension_source(&saved_crx);
                                                let _ = std::fs::remove_file(&saved_crx);
                                                let _ = px_stage.send_event(AppEvent::ExtensionStaged {
                                                    cws_id: Some(id_bg),
                                                    res: staged,
                                                });
                                            }
                                            Err(err) => {
                                                let _ = std::fs::remove_file(&tmp_crx);
                                                let _ = px_stage.send_event(AppEvent::ExtensionStaged {
                                                    cws_id: Some(id_bg),
                                                    res: Err(err),
                                                });
                                            }
                                        }
                                    });
                                } else {
                                    st.notify_cws_install_result(&ext_id, false, "invalid_id");
                                }
                            }
                            "page_ctx_action" => {
                                if msg["action"].as_str() == Some("copy_text") {
                                    if let Some(txt) = msg["text"].as_str().filter(|s| !s.is_empty()) {
                                        adblock::copy_text_to_clipboard(st.window.hwnd(), txt);
                                    }
                                }
                            }
                            "bm_edit_action" => {
                                match msg["sub"].as_str().unwrap_or("") {
                                    "save" => {
                                        let id = msg["id"].as_str();
                                        let title = msg["title"].as_str().unwrap_or("");
                                        let url = msg["url"].as_str().unwrap_or("");
                                        let folder = msg["folder"].as_str().unwrap_or("");
                                        if !url.is_empty() {
                                            st.store.upsert_bookmark_by_id(id, title, url, folder);
                                            st.push_chrome_state();
                                        }
                                    }
                                    "create_folder" => {
                                        let name = msg["name"].as_str().unwrap_or("");
                                        if !name.trim().is_empty() {
                                            st.store.create_bookmark_folder(name);
                                            st.push_chrome_state();
                                        }
                                    }
                                    "delete" => {
                                        let id = msg["id"].as_str();
                                        let url = msg["url"].as_str().filter(|s| !s.is_empty());
                                        st.store.remove_bookmark(id, url);
                                        st.push_chrome_state();
                                    }
                                    "open_manager" => st.open_internal_hub("bookmarks"),
                                    _ => {}
                                }
                            }
                            "live_reply" => {
                                let req_id = msg["req_id"].as_u64().unwrap_or(0);
                                if let Some(pending) = st.pending_live.remove(&req_id) {
                                    if msg["ok"].as_bool().unwrap_or(false) {
                                        let _ = pending.reply.send(Ok(msg["data"].clone()));
                                    } else {
                                        let err = msg["error"]
                                            .as_str()
                                            .unwrap_or("Live action failed")
                                            .to_string();
                                        let _ = pending.reply.send(Err(err));
                                    }
                                }
                            }
                            "pane_focus" => {
                                st.close_ext_popup();
                                if st
                                    .active_split_pair()
                                    .is_some_and(|(l, r)| l == tab_id || r == tab_id)
                                    && st.active_tab().id != tab_id
                                {
                                    if let Some(pos) = st.tabs.iter().position(|t| t.id == tab_id) {
                                        st.active_idx = pos;
                                        st.tabs[pos].last_active_ms = storage::now_epoch_ms();
                                        st.push_chrome_state();
                                    }
                                }
                            }
                            "open_link_split" => {
                                let u = msg["url"].as_str().unwrap_or("").trim().to_string();
                                if !u.is_empty() {
                                    st.open_link_in_split(&tab_id, u);
                                }
                            }
                            "tab_tool_state" => {
                                let kind = msg["kind"].as_str().unwrap_or("");
                                let active = msg["active"].as_bool().unwrap_or(false);
                                if let Some(t) = st.tabs.iter_mut().find(|t| t.id == tab_id) {
                                    match kind {
                                        "reader" => t.reader_active = active,
                                        "pip" => t.pip_active = active,
                                        "translate" => t.translate_active = active,
                                        _ => {}
                                    }
                                    if st.active_tab().id == tab_id {
                                        st.push_chrome_state();
                                    }
                                }
                            }
                            "translate_dom_batch" => {
                                let batch_id = msg["batch_id"].as_str().unwrap_or("").to_string();
                                let tl = msg["target_lang"].as_str().unwrap_or("vi").to_string();
                                let segs: Vec<String> = msg["segments"]
                                    .as_array()
                                    .map(|a| {
                                        a.iter()
                                            .map(|v| v.as_str().unwrap_or("").to_string())
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                if !batch_id.is_empty() && !segs.is_empty() {
                                    let px = st.proxy.clone();
                                    let tid = tab_id.clone();
                                    thread::spawn(move || {
                                        const SEP: &str = "\n<<<98471>>>\n";
                                        let joined = segs.join(SEP);
                                        let mut out_segs: Vec<String> = Vec::new();
                                        let mut lang_pair = String::new();
                                        let mut ok = false;
                                        if let Ok((tr, lp)) = server::translate_text_snippet(&joined, &tl) {
                                            lang_pair = lp;
                                            let parts: Vec<String> = tr
                                                .split("<<<98471>>>")
                                                .map(|s| s.trim().to_string())
                                                .collect();
                                            if parts.len() == segs.len() {
                                                out_segs = parts;
                                                ok = true;
                                            }
                                        }
                                        if !ok {
                                            // Delimiter fallback: translate individually so alignment never drifts
                                            let mut fb = Vec::with_capacity(segs.len());
                                            for seg in &segs {
                                                match server::translate_text_snippet(seg, &tl) {
                                                    Ok((tr, lp)) => {
                                                        if lang_pair.is_empty() {
                                                            lang_pair = lp;
                                                        }
                                                        fb.push(tr);
                                                    }
                                                    Err(_) => fb.push(seg.clone()),
                                                }
                                            }
                                            out_segs = fb;
                                            ok = true;
                                        }
                                        let _ = px.send_event(AppEvent::PageTranslateBatchReady {
                                            tab_id: tid,
                                            batch_id,
                                            ok,
                                            segments: out_segs,
                                            lang_pair,
                                        });
                                    });
                                }
                            }
                            "toggle_site_shield" => {
                                let host = msg["host"].as_str().unwrap_or("").trim();
                                if !host.is_empty() {
                                    let allowlisted = st.store.toggle_allowlist_host(host);
                                    st.reload_active_tab();
                                    let en = st.store.settings().language == "en";
                                    st.show_page_toast(if allowlisted {
                                        if en { "Shield paused for this site" } else { "Đã tạm tắt Lá chắn cho trang này" }
                                    } else {
                                        if en { "Shield re-enabled for this site" } else { "Đã bật lại Lá chắn cho trang này" }
                                    });
                                    st.push_chrome_state();
                                }
                            }
                            "copy_text" => {
                                if let Some(txt) = msg["text"].as_str().filter(|s| !s.is_empty()) {
                                    if adblock::copy_text_to_clipboard(st.window.hwnd(), txt) {
                                        if let Some(t) = msg["toast"].as_str().filter(|s| !s.is_empty()) {
                                            st.show_page_toast(t);
                                        }
                                    }
                                }
                            }
                            "reopen_closed_tab" => {
                                let idx = msg["index"].as_u64().unwrap_or(0) as usize;
                                st.reopen_closed_at(idx);
                            }
                            "open_link_peek" => {
                                let u = msg["url"].as_str().unwrap_or("").trim().to_string();
                                let t = msg["title"].as_str().unwrap_or("").trim().to_string();
                                if !u.is_empty() {
                                    st.open_link_peek(u, t);
                                }
                            }
                            "peek_close" => {
                                st.close_link_peek();
                            }
                            "quick_translate_selection" => {
                                let req_id = msg["req_id"].as_str().unwrap_or("").to_string();
                                let text = msg["text"].as_str().unwrap_or("").trim().to_string();
                                if !req_id.is_empty() && !text.is_empty() {
                                    let tl = if st.store.settings().language == "en" { "en" } else { "vi" }.to_string();
                                    let px = st.proxy.clone();
                                    let tid = tab_id.clone();
                                    thread::spawn(move || {
                                        match server::translate_text_snippet(&text, &tl) {
                                            Ok((translated, pair)) => {
                                                let _ = px.send_event(AppEvent::TranslateReady {
                                                    tab_id: tid,
                                                    req_id,
                                                    ok: true,
                                                    translated,
                                                    lang_pair: pair,
                                                    err: String::new(),
                                                });
                                            }
                                            Err(err) => {
                                                let _ = px.send_event(AppEvent::TranslateReady {
                                                    tab_id: tid,
                                                    req_id,
                                                    ok: false,
                                                    translated: String::new(),
                                                    lang_pair: String::new(),
                                                    err,
                                                });
                                            }
                                        }
                                    });
                                }
                            }
                            "search_selection" => {
                                let t = msg["text"].as_str().unwrap_or("").trim();
                                if !t.is_empty() {
                                    let u = st.store.settings().search_url_for(t);
                                    let incog = st.active_tab().incognito;
                                    st.open_new_tab(u, incog);
                                }
                            }
                            "download_video" => {
                                let video_src = msg["video_src"].as_str().unwrap_or("").trim().to_string();
                                let page_url = msg["page_url"].as_str().unwrap_or("").trim().to_string();
                                let top_url = msg["top_url"].as_str().unwrap_or("").trim().to_string();
                                let title = msg["title"].as_str().unwrap_or("").trim().to_string();
                                let format = msg["format"].as_str().unwrap_or("mp4").trim().to_string();
                                let user_agent = msg["user_agent"].as_str().unwrap_or("").trim().to_string();
                                let sniffed = adblock::recent_tab_media_urls(&tab_id);
                                let en = st.store.settings().language == "en";
                                st.show_page_toast(if en {
                                    "Starting video download..."
                                } else {
                                    "Đang bắt đầu tải video..."
                                });
                                let store_dl = Arc::clone(&st.store);
                                let px_dl = st.proxy.clone();
                                if let Some(src_wv) = st.wv_for(&tab_id).or_else(|| st.active_wv()) {
                                    adblock::export_webview_cookies_async(src_wv, move |cookies| {
                                        spawn_universal_video_download(
                                            store_dl,
                                            px_dl,
                                            video_src,
                                            page_url,
                                            top_url,
                                            title,
                                            format,
                                            user_agent,
                                            sniffed,
                                            cookies,
                                            en,
                                        );
                                    });
                                } else {
                                    spawn_universal_video_download(
                                        store_dl,
                                        px_dl,
                                        video_src,
                                        page_url,
                                        top_url,
                                        title,
                                        format,
                                        user_agent,
                                        sniffed,
                                        Vec::new(),
                                        en,
                                    );
                                }
                            }
                            "cmd_palette_exec" => {
                                let cmd_id = msg["id"].as_str().unwrap_or("");
                                match cmd_id {
                                    id if id.starts_with("tab:") => {
                                        if let Some(tid) = id.strip_prefix("tab:") {
                                            st.switch_tab(tid);
                                        }
                                    }
                                    id if id.starts_with("url:") => {
                                        if let Some(u) = id.strip_prefix("url:") {
                                            let s = st.store.settings();
                                            let norm = normalize_omnibox_input(u, st.daemon_port, &s);
                                            if !norm.is_empty() {
                                                st.navigate_active_tab(norm);
                                            }
                                        }
                                    }
                                    "new_tab" => {
                                        let u = st.newtab_url.clone();
                                        st.open_new_tab(u, false);
                                    }
                                    "new_incog" => {
                                        let u = st.incognito_url.clone();
                                        st.open_new_tab(u, true);
                                    }
                                    "toggle_split" => st.toggle_split_view(),
                                    "toggle_sidebar" => st.handle_shortcut(ShortcutAction::ToggleSidebar),
                                    "toggle_bm_bar" => st.handle_shortcut(ShortcutAction::ToggleBookmarksBar),
                                    "toggle_reader" => st.toggle_reader_mode(),
                                    "toggle_pip" => st.toggle_pip(),
                                    "copy_clean_url" => st.copy_clean_url(),
                                    "open_settings" => st.open_internal_hub("settings"),
                                    "open_history" => st.open_internal_hub("history"),
                                    "open_downloads" => st.open_internal_hub("downloads"),
                                    "open_bookmarks" => st.open_internal_hub("bookmarks"),
                                    "open_sync" => st.open_internal_hub("sync"),
                                    "open_capture" => st.open_capture_overlay(),
                                    "close_dups" => st.close_duplicate_tabs(),
                                    "free_ram" => st.hibernate_background_now(),
                                    "pick_wallpaper" => {
                                        let _ = st.proxy.send_event(AppEvent::HubSync("pick_wallpaper_dialog".into()));
                                    }
                                    _ => {}
                                }
                            }
                            _ => {}
                        }
                    }
                }
            },
            _ => {}
        }
    });

    #[allow(unreachable_code)]
    Ok(())
}
