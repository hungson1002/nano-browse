use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn host_default_app_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("NanoBrowse")
}

#[cfg(target_os = "windows")]
#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: *mut c_void,
        lp_operation: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show_cmd: i32,
    ) -> isize;
}

/// Opens a local file with its default OS handler without flashing a console window.
pub fn launch_local_file(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let file_w: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            ) > 32
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        false
    }
}

pub fn default_app_data_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("NANOBROWSE_DATA_DIR") {
        let trimmed = custom.to_string_lossy().trim().to_string();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    host_default_app_data_dir()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BrowserSettings {
    pub hardware_accel: bool,
    pub doh_enabled: bool,
    pub doh_provider: String,
    pub doh_custom_url: String,
    pub shield_enabled: bool,
    pub memory_saver: bool,
    /// Closing the window keeps NanoBrowse running hidden (like Edge "Startup boost"): reopening is instant.
    #[serde(default = "default_true")]
    pub startup_boost: bool,
    pub show_bookmarks_bar: bool,
    pub search_engine: String,
    #[serde(default = "default_startup_mode")]
    pub startup_mode: String,
    pub startup_custom_url: String,
    pub default_zoom: f64,
    pub theme_mode: String,
    pub language: String,
    pub tab_snooze_minutes: u32,
    #[serde(default = "default_true")]
    pub autofill_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_sync: bool,
    #[serde(default = "default_true")]
    pub anti_dpi: bool,
    #[serde(default = "default_true")]
    pub network_boost: bool,
    #[serde(default = "default_wallpaper_mode")]
    pub wallpaper_mode: String,
    #[serde(default = "default_wallpaper_preset")]
    pub wallpaper_preset: String,
    #[serde(default)]
    pub wallpaper_url: String,
    #[serde(default)]
    pub wallpaper_file: String,
    #[serde(default)]
    pub wallpaper_mime: String,
    #[serde(default = "default_wallpaper_dim")]
    pub wallpaper_dim: u8,
    #[serde(default)]
    pub wallpaper_blur: u8,
    #[serde(default = "default_accent_color")]
    pub accent_color: String,
    #[serde(default = "default_toolbar_density")]
    pub toolbar_density: String,
    #[serde(default = "default_layout_mode")]
    pub layout_mode: String,
    #[serde(default = "default_true")]
    pub nt_show_clock: bool,
    #[serde(default = "default_true")]
    pub nt_clock_24h: bool,
    #[serde(default)]
    pub nt_greeting: String,
    #[serde(default = "default_true")]
    pub nt_show_shortcuts: bool,
    #[serde(default)]
    pub nt_show_recent: bool,
    #[serde(default = "default_true")]
    pub nt_show_status: bool,
    #[serde(default)]
    pub cdp_enabled: bool,
    #[serde(default = "default_cdp_port")]
    pub cdp_port: u16,
    #[serde(default = "default_true")]
    pub ai_cursor_visual: bool,
    #[serde(default)]
    pub allowlisted_hosts: Vec<String>,
    #[serde(default = "default_update_repo")]
    pub update_repo: String,
    #[serde(default = "default_true")]
    pub selection_bar_enabled: bool,
    #[serde(default = "default_true")]
    pub video_dl_btn_enabled: bool,
    #[serde(default = "default_true")]
    pub show_web_panels: bool,
    #[serde(default = "default_true")]
    pub show_workspaces: bool,
    #[serde(default = "default_web_panel_width")]
    pub web_panel_width: u32,
    #[serde(default = "default_web_panels")]
    pub web_panels: Vec<WebPanelConfig>,
    #[serde(default = "default_workspaces")]
    pub workspaces: Vec<WorkspaceConfig>,
    #[serde(default = "default_workspace_id")]
    pub active_workspace: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPanelConfig {
    pub id: String,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceConfig {
    pub id: String,
    pub name: String,
    pub color: String,
}

pub fn default_web_panels() -> Vec<WebPanelConfig> {
    vec![
        WebPanelConfig {
            id: "wp_translate".to_string(),
            title: "Google Dịch".to_string(),
            url: "https://translate.google.com".to_string(),
        },
        WebPanelConfig {
            id: "wp_chatgpt".to_string(),
            title: "ChatGPT".to_string(),
            url: "https://chatgpt.com".to_string(),
        },
        WebPanelConfig {
            id: "wp_ytmusic".to_string(),
            title: "YouTube Music".to_string(),
            url: "https://music.youtube.com".to_string(),
        },
    ]
}

pub fn default_workspaces() -> Vec<WorkspaceConfig> {
    vec![
        WorkspaceConfig {
            id: "personal".to_string(),
            name: "Cá nhân".to_string(),
            color: "#38bdf8".to_string(),
        },
        WorkspaceConfig {
            id: "work".to_string(),
            name: "Công việc".to_string(),
            color: "#3b82f6".to_string(),
        },
        WorkspaceConfig {
            id: "dev".to_string(),
            name: "Dev".to_string(),
            color: "#10b981".to_string(),
        },
    ]
}

pub fn default_workspace_id() -> String {
    "personal".to_string()
}

pub fn normalize_user_url(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    let lower = t.to_ascii_lowercase();
    if lower.contains("://")
        || lower.starts_with("about:")
        || lower.starts_with("data:")
        || lower.starts_with("mailto:")
        || lower.starts_with("javascript:")
        || lower.starts_with("file:")
    {
        return t.to_string();
    }
    if lower == "localhost"
        || lower.starts_with("localhost:")
        || lower.starts_with("localhost/")
        || lower.starts_with("127.0.0.1")
        || lower.starts_with("[::1]")
    {
        format!("http://{t}")
    } else {
        format!("https://{t}")
    }
}

pub fn smart_title_from_url(url: &str) -> String {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host_full = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_ascii_lowercase();
    if host_full.is_empty() {
        return trimmed.to_string();
    }
    match host_full.as_str() {
        "tiktok.com" => "TikTok".to_string(),
        "youtube.com" | "youtu.be" => "YouTube".to_string(),
        "music.youtube.com" => "YouTube Music".to_string(),
        "github.com" => "GitHub".to_string(),
        "chatgpt.com" | "openai.com" => "ChatGPT".to_string(),
        "facebook.com" | "fb.com" => "Facebook".to_string(),
        "google.com" => "Google".to_string(),
        "translate.google.com" => "Google Dịch".to_string(),
        "zalo.me" | "chat.zalo.me" => "Zalo".to_string(),
        "notion.so" | "notion.site" => "Notion".to_string(),
        "figma.com" => "Figma".to_string(),
        "spotify.com" | "open.spotify.com" => "Spotify".to_string(),
        "x.com" | "twitter.com" => "X".to_string(),
        "instagram.com" => "Instagram".to_string(),
        "reddit.com" => "Reddit".to_string(),
        "claude.ai" => "Claude".to_string(),
        _ => {
            let root = host_full.split('.').next().unwrap_or(&host_full);
            let mut chars = root.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => host_full,
            }
        }
    }
}

pub fn sanitize_mojibake_settings(s: &mut BrowserSettings) -> bool {
    let mut changed = false;
    let has_mojibake = |txt: &str| {
        txt.contains("á»")
            || txt.contains("Ă¡")
            || txt.contains("Ă¢")
            || txt.contains("Ă´")
            || txt.contains("Ã¡")
            || txt.contains("Ã¢")
            || txt.contains("Ã´")
            || txt.contains("Æ°")
    };
    for wp in &mut s.web_panels {
        if wp.id == "wp_translate" && has_mojibake(&wp.title) {
            wp.title = "Google Dịch".to_string();
            changed = true;
        }
    }
    for ws in &mut s.workspaces {
        if ws.id == "personal" && has_mojibake(&ws.name) {
            ws.name = "Cá nhân".to_string();
            changed = true;
        } else if ws.id == "work" && has_mojibake(&ws.name) {
            ws.name = "Công việc".to_string();
            changed = true;
        }
    }
    if !s.workspaces.iter().any(|w| w.id == "personal") {
        s.workspaces.insert(
            0,
            WorkspaceConfig {
                id: "personal".to_string(),
                name: "Cá nhân".to_string(),
                color: "#38bdf8".to_string(),
            },
        );
        changed = true;
    }
    if !s.workspaces.iter().any(|w| w.id == s.active_workspace) {
        s.active_workspace = default_workspace_id();
        changed = true;
    }
    changed
}

fn default_true() -> bool {
    true
}

fn default_web_panel_width() -> u32 {
    440
}

fn default_wallpaper_mode() -> String {
    "preset".to_string()
}

fn default_wallpaper_preset() -> String {
    "obsidian".to_string()
}

fn default_startup_mode() -> String {
    "newtab".to_string()
}

fn default_wallpaper_dim() -> u8 {
    0
}

fn default_accent_color() -> String {
    "#3b82f6".to_string()
}

fn default_toolbar_density() -> String {
    "comfortable".to_string()
}

fn default_layout_mode() -> String {
    "spatial".to_string()
}

fn default_cdp_port() -> u16 {
    9222
}

fn default_update_repo() -> String {
    "hungson1002/nano-browse".to_string()
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            hardware_accel: true,
            doh_enabled: true, // Enabled by default per user preference
            doh_provider: "cloudflare".to_string(),
            doh_custom_url: String::new(),
            shield_enabled: true,
            memory_saver: true,
            startup_boost: true,
            show_bookmarks_bar: true,
            search_engine: "google".to_string(),
            startup_mode: default_startup_mode(),
            startup_custom_url: "https://www.google.com".to_string(),
            default_zoom: 1.0,
            theme_mode: "system".to_string(),
            language: "vi".to_string(),
            tab_snooze_minutes: 0,
            autofill_enabled: true,
            auto_sync: true,
            anti_dpi: true,
            network_boost: true,
            wallpaper_mode: default_wallpaper_mode(),
            wallpaper_preset: default_wallpaper_preset(),
            wallpaper_url: String::new(),
            wallpaper_file: String::new(),
            wallpaper_mime: String::new(),
            wallpaper_dim: default_wallpaper_dim(),
            wallpaper_blur: 0,
            accent_color: default_accent_color(),
            toolbar_density: default_toolbar_density(),
            layout_mode: default_layout_mode(),
            nt_show_clock: true,
            nt_clock_24h: true,
            nt_greeting: String::new(),
            nt_show_shortcuts: true,
            nt_show_recent: false,
            nt_show_status: true,
            cdp_enabled: false,
            cdp_port: default_cdp_port(),
            ai_cursor_visual: true,
            allowlisted_hosts: Vec::new(),
            update_repo: default_update_repo(),
            selection_bar_enabled: true,
            video_dl_btn_enabled: true,
            show_web_panels: true,
            show_workspaces: true,
            web_panel_width: default_web_panel_width(),
            web_panels: default_web_panels(),
            workspaces: default_workspaces(),
            active_workspace: default_workspace_id(),
        }
    }
}

impl BrowserSettings {
    pub fn resolved_doh_template(&self) -> String {
        match self.doh_provider.as_str() {
            "cloudflare" => "https://cloudflare-dns.com/dns-query".to_string(),
            "cloudflare_malware" => "https://security.cloudflare-dns.com/dns-query".to_string(),
            "cloudflare_family" => "https://family.cloudflare-dns.com/dns-query".to_string(),
            "google" => "https://dns.google/dns-query".to_string(),
            "adguard" => "https://dns.adguard-dns.com/dns-query".to_string(),
            "quad9" => "https://dns.quad9.net/dns-query".to_string(),
            "custom" => {
                let t = self.doh_custom_url.trim();
                if t.starts_with("https://") {
                    t.to_string()
                } else {
                    "https://cloudflare-dns.com/dns-query".to_string()
                }
            }
            _ => "https://cloudflare-dns.com/dns-query".to_string(),
        }
    }

    pub fn doh_provider_label(&self) -> &'static str {
        if !self.doh_enabled {
            return "Tắt (System DNS)";
        }
        match self.doh_provider.as_str() {
            "cloudflare" => "Cloudflare 1.1.1.1",
            "cloudflare_malware" => "Cloudflare Security",
            "cloudflare_family" => "Cloudflare Family",
            "google" => "Google DNS",
            "adguard" => "AdGuard DNS",
            "quad9" => "Quad9 DNS",
            "custom" => "DoH Tuỳ chỉnh",
            _ => "Cloudflare 1.1.1.1",
        }
    }

    pub fn search_url_for(&self, query: &str) -> String {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        ser.append_pair("q", query);
        let qs = ser.finish();
        match self.search_engine.as_str() {
            "duckduckgo" => format!("https://duckduckgo.com/?{qs}"),
            "brave" => format!("https://search.brave.com/search?{qs}"),
            "bing" => format!("https://www.bing.com/search?{qs}"),
            "startpage" => format!("https://www.startpage.com/sp/search?{qs}"),
            _ => format!("https://www.google.com/search?{qs}"),
        }
    }

    pub fn doh_ip_endpoints(&self) -> Vec<String> {
        match self.doh_provider.as_str() {
            "cloudflare_malware" => vec![
                "https://1.1.1.2/dns-query".to_string(),
                "https://1.0.0.2/dns-query".to_string(),
                "https://1.1.1.1/dns-query".to_string(),
            ],
            "cloudflare_family" => vec![
                "https://1.1.1.3/dns-query".to_string(),
                "https://1.0.0.3/dns-query".to_string(),
            ],
            "google" => vec![
                "https://8.8.8.8/dns-query".to_string(),
                "https://8.8.4.4/dns-query".to_string(),
                "https://1.1.1.1/dns-query".to_string(),
            ],
            "quad9" => vec![
                "https://9.9.9.9/dns-query".to_string(),
                "https://149.112.112.112/dns-query".to_string(),
                "https://1.1.1.1/dns-query".to_string(),
            ],
            "adguard" => vec![
                "https://94.140.14.14/dns-query".to_string(),
                "https://94.140.15.15/dns-query".to_string(),
                "https://1.1.1.1/dns-query".to_string(),
            ],
            "custom" => {
                let t = self.doh_custom_url.trim();
                if t.starts_with("https://") {
                    vec![
                        t.to_string(),
                        "https://1.1.1.1/dns-query".to_string(),
                        "https://8.8.8.8/dns-query".to_string(),
                    ]
                } else {
                    vec![
                        "https://1.1.1.1/dns-query".to_string(),
                        "https://1.0.0.1/dns-query".to_string(),
                        "https://8.8.8.8/dns-query".to_string(),
                    ]
                }
            }
            _ => vec![
                "https://1.1.1.1/dns-query".to_string(),
                "https://1.0.0.1/dns-query".to_string(),
                "https://8.8.8.8/dns-query".to_string(),
            ],
        }
    }

    pub fn build_browser_args(&self) -> String {
        self.build_browser_args_with_tunnel(None, None)
    }

    fn build_base_browser_args(&self, cdp_port: Option<u16>) -> Vec<String> {
        let mut features =
            "ParallelDownloading,BackForwardCache,EncryptedClientHello,AsyncDns,HappyEyeballsV3"
                .to_string();
        if self.network_boost {
            features.push_str(",LazyImageLoading,LazyFrameLoading");
        }
        let mut args = vec![
            "--enable-quic".to_string(),
            "--enable-smooth-scrolling".to_string(),
            format!("--enable-features={features}"),
            "--disable-blink-features=AutomationControlled".to_string(),
            "--disable-background-networking".to_string(),
            "--disable-component-update".to_string(),
            "--disable-domain-reliability".to_string(),
            "--disable-sync".to_string(),
            "--disable-translate".to_string(),
            "--no-default-browser-check".to_string(),
            "--no-first-run".to_string(),
            "--disk-cache-size=536870912".to_string(),
            "--media-cache-size=134217728".to_string(),
        ];
        if self.memory_saver {
            args.push("--renderer-process-limit=8".to_string());
        } else {
            args.push("--renderer-process-limit=12".to_string());
        }
        if self.hardware_accel {
            args.push("--enable-gpu-rasterization".to_string());
            args.push("--enable-zero-copy".to_string());
        } else {
            args.push("--disable-gpu".to_string());
            args.push("--disable-gpu-compositing".to_string());
        }
        if self.doh_enabled {
            args.push("--built-in-dns-client-enabled".to_string());
        }
        if let Some(port) = cdp_port.filter(|&p| p > 0) {
            args.push(format!("--remote-debugging-port={port}"));
            args.push("--remote-allow-origins=*".to_string());
        }
        args
    }

    pub fn build_browser_args_with_tunnel(
        &self,
        tunnel_port: Option<u16>,
        cdp_port: Option<u16>,
    ) -> String {
        let mut args = self.build_base_browser_args(cdp_port);
        if let Some(port) = tunnel_port {
            args.push(format!("--proxy-server=127.0.0.1:{port}"));
            args.push(
                "--proxy-bypass-list=<-loopback>;localhost;127.0.0.1;[::1];192.168.0.0/16;10.0.0.0/8;172.16.0.0/12;*.local".to_string(),
            );
        }
        args.join(" ")
    }

    pub fn build_browser_args_with_pac_and_cdp(
        &self,
        pac_url: Option<&str>,
        cdp_port: Option<u16>,
    ) -> String {
        let mut args = self.build_base_browser_args(cdp_port);
        if let Some(pac) = pac_url.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(format!("--proxy-pac-url={pac}"));
        }
        args.join(" ")
    }

    pub fn restart_required_vs(&self, boot: &BrowserSettings) -> bool {
        self.hardware_accel != boot.hardware_accel
            || self.memory_saver != boot.memory_saver
            || self.cdp_enabled != boot.cdp_enabled
            || (self.cdp_enabled && self.cdp_port != boot.cdp_port)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookmarkItem {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub created_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    pub visited_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadEntry {
    pub id: String,
    pub file_name: String,
    pub url: String,
    pub path: String,
    pub total_bytes: i64,
    pub received_bytes: i64,
    pub state: String, // "in_progress" | "completed" | "interrupted"
    pub started_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DohTestResult {
    pub ok: bool,
    pub endpoint: String,
    pub latency_ms: u64,
    pub resolved_ips: Vec<String>,
    pub status_code: u16,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub group_color: String,
    #[serde(default = "default_workspace_id")]
    pub workspace: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSession {
    pub tabs: Vec<SavedTab>,
    pub active_idx: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickNote {
    pub id: String,
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub updated_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledExtension {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_mv3")]
    pub manifest_version: u32,
    pub path: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub pinned: bool,
    #[serde(default)]
    pub icon_rel_path: String,
    #[serde(default)]
    pub popup_path: String,
    #[serde(default)]
    pub options_path: String,
    #[serde(default)]
    pub installed_ms: u64,
}

fn default_mv3() -> u32 {
    3
}

#[derive(Debug, Clone)]
pub struct CapturedImage {
    pub png_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub mode: String,
    pub source_url: String,
    pub captured_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExternalBrowserProfile {
    pub id: String,
    pub browser: String,
    pub profile_dir_name: String,
    pub profile_label: String,
    pub path: String,
    pub has_bookmarks: bool,
    pub has_history: bool,
    pub has_logins: bool,
    pub has_cookies: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedLoginRecord {
    id: String,
    origin: String,
    username: String,
    password_dpapi_b64: String,
    updated_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SavedLoginView {
    pub id: String,
    pub origin: String,
    pub host: String,
    pub username: String,
    pub updated_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportedCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: String,
    pub expires: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ExternalSyncSummary {
    pub added_bookmarks: usize,
    pub updated_bookmarks: usize,
    pub added_history: usize,
    pub imported_logins: usize,
    pub imported_cookies: usize,
    pub cookies_locked: bool,
    pub skipped_v20: usize,
    pub source_browser_name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncAccount {
    pub provider: String,
    pub username: String,
    pub avatar_url: String,
    pub github_token: String,
    pub gist_id: String,
    pub onedrive_path: String,
    pub last_sync_ms: u64,
    pub e2ee_passphrase_dpapi_b64: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceFlowStatusView {
    pub state: String, // "pending" | "authorized" | "expired" | "error"
    pub user_code: String,
    pub verification_uri: String,
    pub expires_at_ms: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
struct DeviceFlowState {
    flow_id: u64,
    state: String,
    user_code: String,
    verification_uri: String,
    expires_at_ms: u64,
    error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TabRuntimeStats {
    pub total_tabs: usize,
    pub hot_webviews: usize,
    pub suspended_tabs: usize,
    pub hibernated_tabs: usize,
    pub pinned_tabs: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncStatusView {
    pub signed_in: bool,
    pub provider: String,
    pub username: String,
    pub avatar_url: String,
    pub gist_id: String,
    pub onedrive_available: bool,
    pub onedrive_path: String,
    pub last_sync_ms: u64,
    pub auto_sync: bool,
    pub gh_cli_available: bool,
    pub syncing: bool,
    pub dirty: bool,
    pub last_error: Option<String>,
    pub synced_tabs_count: usize,
    pub synced_logins_count: usize,
    pub e2ee_enabled: bool,
    pub e2ee_locked: bool,
    pub device_flow: Option<DeviceFlowStatusView>,
}

fn default_bookmarks() -> Vec<BookmarkItem> {
    let ts = now_epoch_ms();
    vec![
        BookmarkItem {
            id: "bm_1".into(),
            title: "Google".into(),
            url: "https://www.google.com".into(),
            folder: String::new(),
            created_ms: ts,
        },
        BookmarkItem {
            id: "bm_2".into(),
            title: "YouTube".into(),
            url: "https://www.youtube.com".into(),
            folder: String::new(),
            created_ms: ts,
        },
        BookmarkItem {
            id: "bm_3".into(),
            title: "GitHub".into(),
            url: "https://github.com".into(),
            folder: String::new(),
            created_ms: ts,
        },
        BookmarkItem {
            id: "bm_5".into(),
            title: "ChatGPT".into(),
            url: "https://chatgpt.com".into(),
            folder: String::new(),
            created_ms: ts,
        },
    ]
}

fn migrate_legacy_seed_bookmarks(
    bookmarks: &mut Vec<BookmarkItem>,
    folders: &mut Vec<String>,
) -> bool {
    const LEGACY_PRESET_FOLDERS: [&str; 5] = ["Công cụ", "Giải trí", "Tin tức", "AI", "Học tập"];
    let seed_items: Vec<&BookmarkItem> = bookmarks
        .iter()
        .filter(|b| matches!(b.id.as_str(), "bm_1" | "bm_2" | "bm_3" | "bm_4" | "bm_5" | "bm_6"))
        .collect();
    let all_legacy_seed = !bookmarks.is_empty() && seed_items.len() == bookmarks.len();
    let seed_batch = seed_items.len() >= 5
        && seed_items.windows(2).all(|w| w[0].created_ms == w[1].created_ms);
    let has_old_preset_folder = seed_items
        .iter()
        .any(|b| LEGACY_PRESET_FOLDERS.contains(&b.folder.as_str()))
        || seed_items
            .iter()
            .any(|b| (b.id == "bm_4" && b.url.contains("vnexpress")) || (b.id == "bm_6" && b.url.contains("wikipedia")));
    if !((all_legacy_seed || seed_batch) && has_old_preset_folder) {
        return false;
    }
    bookmarks.retain(|b| {
        !(b.id == "bm_4" && b.url.contains("vnexpress"))
            && !(b.id == "bm_6" && b.url.contains("wikipedia"))
    });
    for b in bookmarks.iter_mut() {
        if matches!(b.id.as_str(), "bm_1" | "bm_2" | "bm_3" | "bm_5")
            && LEGACY_PRESET_FOLDERS.contains(&b.folder.as_str())
        {
            b.folder.clear();
        }
    }
    folders.retain(|f| {
        !LEGACY_PRESET_FOLDERS.contains(&f.as_str())
            || bookmarks.iter().any(|b| b.folder == *f)
    });
    true
}

fn read_json_or<T: for<'de> Deserialize<'de>>(path: &Path, default_fn: impl FnOnce() -> T) -> T {
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<T>(&raw).unwrap_or_else(|_| default_fn()),
        Err(_) => default_fn(),
    }
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json_str) = serde_json::to_string_pretty(value) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, json_str.as_bytes()).is_ok() {
            if fs::rename(&tmp, path).is_err() {
                let _ = fs::write(path, json_str.as_bytes());
                let _ = fs::remove_file(&tmp);
            }
        }
    }
}

pub struct BrowserStore {
    root: PathBuf,
    settings: Mutex<BrowserSettings>,
    bookmarks: Mutex<Vec<BookmarkItem>>,
    bookmark_folders: Mutex<Vec<String>>,
    history: Mutex<Vec<HistoryEntry>>,
    downloads: Mutex<Vec<DownloadEntry>>,
    saved_logins: Mutex<Vec<SavedLoginRecord>>,
    pending_cookies: Mutex<Vec<ImportedCookie>>,
    sync_account: Mutex<SyncAccount>,
    last_capture: Mutex<Option<CapturedImage>>,
    last_saved_session: Mutex<Option<SavedSession>>,
    cloud_session: Mutex<Option<SavedSession>>,
    cloud_dirty_ms: AtomicU64,
    last_auto_push_ms: AtomicU64,
    sync_in_flight: AtomicBool,
    last_sync_error: Mutex<Option<String>>,
    device_flow: Mutex<Option<DeviceFlowState>>,
    device_flow_seq: AtomicU64,
    tab_stats: Mutex<TabRuntimeStats>,
    notes: Mutex<Vec<QuickNote>>,
    extensions: Mutex<Vec<InstalledExtension>>,
    active_cdp_port: AtomicU16,
    allowlist_non_empty: AtomicBool,
    e2ee_locked: AtomicBool,
    pending_e2ee_vault: Mutex<Option<Value>>,
    startup_snapshot: BrowserSettings,
}

impl Default for BrowserStore {
    fn default() -> Self {
        Self::new_in_dir(default_app_data_dir())
    }
}

impl BrowserStore {
    pub fn load_default() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn new_in_dir(root: PathBuf) -> Self {
        let _ = fs::create_dir_all(&root);
        let settings_path = root.join("settings.json");
        let bookmarks_path = root.join("bookmarks.json");
        let history_path = root.join("history.json");
        let downloads_path = root.join("downloads.json");

        let settings: BrowserSettings = if settings_path.exists() {
            let mut loaded = read_json_or(&settings_path, BrowserSettings::default);
            if sanitize_mojibake_settings(&mut loaded) {
                write_json_atomic(&settings_path, &loaded);
            }
            loaded
        } else {
            let def = BrowserSettings::default();
            write_json_atomic(&settings_path, &def);
            def
        };

        let mut bookmarks: Vec<BookmarkItem> = if bookmarks_path.exists() {
            read_json_or(&bookmarks_path, Vec::new)
        } else {
            let def = default_bookmarks();
            write_json_atomic(&bookmarks_path, &def);
            def
        };

        let history: Vec<HistoryEntry> = read_json_or(&history_path, Vec::new);
        let mut downloads: Vec<DownloadEntry> = read_json_or(&downloads_path, Vec::new);
        let before_dl = downloads.len();
        downloads.retain(|d| {
            !(d.url.contains("permanently-removed.invalid")
                && d.received_bytes == 0
                && d.state != "completed")
        });
        if downloads.len() != before_dl {
            write_json_atomic(&downloads_path, &downloads);
        }
        let mut bookmark_folders: Vec<String> = read_json_or(&root.join("bookmark_folders.json"), Vec::new);
        if migrate_legacy_seed_bookmarks(&mut bookmarks, &mut bookmark_folders) {
            write_json_atomic(&bookmarks_path, &bookmarks);
            write_json_atomic(&root.join("bookmark_folders.json"), &bookmark_folders);
        }
        let mut saved_logins: Vec<SavedLoginRecord> = read_json_or(&root.join("vault_logins.json"), Vec::new);
        let before_dedup = saved_logins.len();
        saved_logins = dedup_saved_logins(saved_logins);
        if saved_logins.len() != before_dedup {
            write_json_atomic(&root.join("vault_logins.json"), &saved_logins);
        }
        let sync_account: SyncAccount = read_json_or(&root.join("sync_account.json"), SyncAccount::default);
        let init_session: Option<SavedSession> = fs::read_to_string(root.join("session.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<SavedSession>(&raw).ok())
            .filter(|s| !s.tabs.is_empty());
        let notes: Vec<QuickNote> = read_json_or(&root.join("notes.json"), Vec::new);
        let mut extensions: Vec<InstalledExtension> =
            read_json_or(&root.join("extensions.json"), Vec::new);
        let before_ext = extensions.len();
        extensions.retain(|x| !x.path.trim().is_empty());
        let mut ext_dirty = extensions.len() != before_ext;
        for ext in &mut extensions {
            if ext.icon_rel_path.trim().is_empty() {
                if let Ok(refreshed) = read_extension_manifest_meta(Path::new(&ext.path)) {
                    if !refreshed.icon_rel_path.is_empty() {
                        ext.icon_rel_path = refreshed.icon_rel_path;
                        ext_dirty = true;
                    }
                }
            }
        }
        if ext_dirty {
            write_json_atomic(&root.join("extensions.json"), &extensions);
        }
        let pending_e2ee_vault: Option<Value> = fs::read_to_string(root.join("pending_e2ee_vault.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .filter(|v| v.is_object());
        let e2ee_locked = pending_e2ee_vault.is_some();

        let allowlist_non_empty = !settings.allowlisted_hosts.is_empty();
        Self {
            root,
            startup_snapshot: settings.clone(),
            settings: Mutex::new(settings),
            bookmarks: Mutex::new(bookmarks),
            bookmark_folders: Mutex::new(bookmark_folders),
            history: Mutex::new(history),
            downloads: Mutex::new(downloads),
            saved_logins: Mutex::new(saved_logins),
            pending_cookies: Mutex::new(Vec::new()),
            sync_account: Mutex::new(sync_account),
            last_capture: Mutex::new(None),
            last_saved_session: Mutex::new(init_session),
            cloud_session: Mutex::new(None),
            cloud_dirty_ms: AtomicU64::new(0),
            last_auto_push_ms: AtomicU64::new(0),
            sync_in_flight: AtomicBool::new(false),
            last_sync_error: Mutex::new(None),
            device_flow: Mutex::new(None),
            device_flow_seq: AtomicU64::new(1),
            tab_stats: Mutex::new(TabRuntimeStats::default()),
            notes: Mutex::new(notes),
            extensions: Mutex::new(extensions),
            active_cdp_port: AtomicU16::new(0),
            allowlist_non_empty: AtomicBool::new(allowlist_non_empty),
            e2ee_locked: AtomicBool::new(e2ee_locked),
            pending_e2ee_vault: Mutex::new(pending_e2ee_vault),
        }
    }

    pub fn set_tab_stats(&self, stats: TabRuntimeStats) {
        *self.tab_stats.lock().unwrap() = stats;
    }

    pub fn tab_stats(&self) -> TabRuntimeStats {
        self.tab_stats.lock().unwrap().clone()
    }

    pub fn mark_cloud_dirty(&self) {
        let now = now_epoch_ms().max(1);
        let _ = self
            .cloud_dirty_ms
            .compare_exchange(0, now, Ordering::Relaxed, Ordering::Relaxed);
    }

    pub fn is_cloud_dirty(&self) -> bool {
        self.cloud_dirty_ms.load(Ordering::Relaxed) > 0
    }

    pub fn should_auto_push(&self) -> bool {
        let signed_in = {
            let acc = self.sync_account.lock().unwrap();
            acc.provider == "github" && !acc.github_token.is_empty() && !acc.username.is_empty()
        };
        if !signed_in || !self.settings.lock().unwrap().auto_sync {
            return false;
        }
        if self.sync_in_flight.load(Ordering::Relaxed) {
            return false;
        }
        let dirty_ms = self.cloud_dirty_ms.load(Ordering::Relaxed);
        if dirty_ms == 0 {
            return false;
        }
        let now = now_epoch_ms();
        now.saturating_sub(dirty_ms) >= 4_500
            && now.saturating_sub(self.last_auto_push_ms.load(Ordering::Relaxed)) >= 10_000
    }

    pub fn root_dir(&self) -> &Path {
        &self.root
    }

    pub fn startup_snapshot(&self) -> &BrowserSettings {
        &self.startup_snapshot
    }

    pub fn settings(&self) -> BrowserSettings {
        self.settings.lock().unwrap().clone()
    }

    pub fn update_settings(&self, mut next: BrowserSettings) -> BrowserSettings {
        next.default_zoom = next.default_zoom.clamp(0.5, 2.5);
        next.doh_custom_url = next.doh_custom_url.trim().to_string();
        next.startup_custom_url = next.startup_custom_url.trim().to_string();
        next.wallpaper_dim = next.wallpaper_dim.min(85);
        next.wallpaper_blur = next.wallpaper_blur.min(24);
        next.wallpaper_url = next.wallpaper_url.trim().to_string();
        next.nt_greeting = next.nt_greeting.trim().chars().take(80).collect();
        next.toolbar_density = if next.toolbar_density == "compact" {
            "compact".to_string()
        } else {
            "comfortable".to_string()
        };
        let ac = next.accent_color.trim().to_string();
        let valid_hex = ac.len() == 7
            && ac.starts_with('#')
            && ac[1..].bytes().all(|b| b.is_ascii_hexdigit());
        next.accent_color = if valid_hex {
            ac.to_ascii_lowercase()
        } else {
            default_accent_color()
        };
        if next.cdp_port == 0 {
            next.cdp_port = default_cdp_port();
        }
        next.allowlisted_hosts = next
            .allowlisted_hosts
            .iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .fold(Vec::new(), |mut acc, h| {
                if !acc.contains(&h) {
                    acc.push(h);
                }
                acc
            });
        self.allowlist_non_empty
            .store(!next.allowlisted_hosts.is_empty(), Ordering::Relaxed);
        {
            let mut guard = self.settings.lock().unwrap();
            *guard = next.clone();
        }
        write_json_atomic(&self.root.join("settings.json"), &next);
        self.mark_cloud_dirty();
        next
    }

    pub fn bookmarks(&self) -> Vec<BookmarkItem> {
        self.bookmarks.lock().unwrap().clone()
    }

    pub fn bookmark_folders(&self) -> Vec<String> {
        let saved = self.bookmark_folders.lock().unwrap().clone();
        let bms = self.bookmarks.lock().unwrap();
        let mut out: Vec<String> = Vec::new();
        for f in saved {
            let t = f.trim().to_string();
            if !t.is_empty() && !out.iter().any(|x| x == &t) {
                out.push(t);
            }
        }
        for b in bms.iter() {
            let t = b.folder.trim().to_string();
            if !t.is_empty() && !out.iter().any(|x| x == &t) {
                out.push(t);
            }
        }
        out
    }

    pub fn create_bookmark_folder(&self, name: &str) -> Vec<String> {
        let clean = name.trim().to_string();
        if !clean.is_empty() {
            let mut guard = self.bookmark_folders.lock().unwrap();
            if !guard.iter().any(|x| x == &clean) {
                guard.push(clean);
                write_json_atomic(&self.root.join("bookmark_folders.json"), &*guard);
                drop(guard);
                self.mark_cloud_dirty();
            }
        }
        self.bookmark_folders()
    }

    pub fn rename_bookmark_folder(&self, old_name: &str, new_name: &str) {
        let old_t = old_name.trim();
        let new_t = new_name.trim();
        if old_t.is_empty() || new_t.is_empty() || old_t == new_t {
            return;
        }
        {
            let mut fguard = self.bookmark_folders.lock().unwrap();
            for item in fguard.iter_mut() {
                if item == old_t {
                    *item = new_t.to_string();
                } else if let Some(rest) = item.strip_prefix(&format!("{old_t} / ")) {
                    *item = format!("{new_t} / {rest}");
                }
            }
            write_json_atomic(&self.root.join("bookmark_folders.json"), &*fguard);
        }
        {
            let mut bguard = self.bookmarks.lock().unwrap();
            let prefix = format!("{old_t} / ");
            for b in bguard.iter_mut() {
                if b.folder == old_t {
                    b.folder = new_t.to_string();
                } else if let Some(rest) = b.folder.strip_prefix(&prefix) {
                    b.folder = format!("{new_t} / {rest}");
                }
            }
            write_json_atomic(&self.root.join("bookmarks.json"), &*bguard);
        }
        self.mark_cloud_dirty();
    }

    pub fn delete_bookmark_folder(&self, name: &str, delete_items: bool) {
        let target = name.trim();
        if target.is_empty() {
            return;
        }
        let prefix = format!("{target} / ");
        {
            let mut fguard = self.bookmark_folders.lock().unwrap();
            fguard.retain(|f| f != target && !f.starts_with(&prefix));
            write_json_atomic(&self.root.join("bookmark_folders.json"), &*fguard);
        }
        {
            let mut bguard = self.bookmarks.lock().unwrap();
            if delete_items {
                bguard.retain(|b| b.folder != target && !b.folder.starts_with(&prefix));
            } else {
                for b in bguard.iter_mut() {
                    if b.folder == target || b.folder.starts_with(&prefix) {
                        b.folder.clear();
                    }
                }
            }
            write_json_atomic(&self.root.join("bookmarks.json"), &*bguard);
        }
        self.mark_cloud_dirty();
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        let norm = url.trim().trim_end_matches('/');
        if norm.is_empty() {
            return false;
        }
        self.bookmarks
            .lock()
            .unwrap()
            .iter()
            .any(|b| b.url.trim().trim_end_matches('/') == norm)
    }

    pub fn add_bookmark(&self, title: &str, url: &str, folder: &str) -> BookmarkItem {
        self.upsert_bookmark_by_id(None, title, url, folder)
    }

    pub fn upsert_bookmark_by_id(
        &self,
        id: Option<&str>,
        title: &str,
        url: &str,
        folder: &str,
    ) -> BookmarkItem {
        let clean_url = normalize_user_url(url);
        let clean_folder = folder.trim().to_string();
        let clean_title = if title.trim().is_empty() {
            smart_title_from_url(&clean_url)
        } else {
            title.trim().to_string()
        };
        if !clean_folder.is_empty() {
            let mut fguard = self.bookmark_folders.lock().unwrap();
            if !fguard.iter().any(|x| x == &clean_folder) {
                fguard.push(clean_folder.clone());
                write_json_atomic(&self.root.join("bookmark_folders.json"), &*fguard);
            }
        }
        let mut guard = self.bookmarks.lock().unwrap();
        let norm = clean_url.trim_end_matches('/');
        let pos = id
            .filter(|s| !s.trim().is_empty())
            .and_then(|tid| guard.iter().position(|b| b.id == tid))
            .or_else(|| guard.iter().position(|b| b.url.trim().trim_end_matches('/') == norm));
        if let Some(i) = pos {
            guard[i].title = clean_title;
            guard[i].url = clean_url;
            guard[i].folder = clean_folder;
            let out = guard[i].clone();
            write_json_atomic(&self.root.join("bookmarks.json"), &*guard);
            drop(guard);
            self.mark_cloud_dirty();
            return out;
        }
        let item = BookmarkItem {
            id: format!("bm_{}", now_epoch_ms()),
            title: clean_title,
            url: clean_url,
            folder: clean_folder,
            created_ms: now_epoch_ms(),
        };
        guard.push(item.clone());
        write_json_atomic(&self.root.join("bookmarks.json"), &*guard);
        drop(guard);
        self.mark_cloud_dirty();
        item
    }

    pub fn toggle_bookmark(&self, title: &str, url: &str) -> bool {
        let norm = url.trim().trim_end_matches('/').to_string();
        let added = {
            let mut guard = self.bookmarks.lock().unwrap();
            if let Some(pos) = guard
                .iter()
                .position(|b| b.url.trim().trim_end_matches('/') == norm)
            {
                guard.remove(pos);
                write_json_atomic(&self.root.join("bookmarks.json"), &*guard);
                false
            } else {
                let item = BookmarkItem {
                    id: format!("bm_{}", now_epoch_ms()),
                    title: if title.trim().is_empty() {
                        url.trim().to_string()
                    } else {
                        title.trim().to_string()
                    },
                    url: url.trim().to_string(),
                    folder: String::new(),
                    created_ms: now_epoch_ms(),
                };
                guard.push(item);
                write_json_atomic(&self.root.join("bookmarks.json"), &*guard);
                true
            }
        };
        self.mark_cloud_dirty();
        added
    }

    pub fn remove_bookmark(&self, id: Option<&str>, url: Option<&str>) {
        let mut changed = false;
        {
            let mut guard = self.bookmarks.lock().unwrap();
            let before = guard.len();
            guard.retain(|b| {
                if let Some(target_id) = id {
                    if b.id == target_id {
                        return false;
                    }
                }
                if let Some(target_url) = url {
                    if b.url.trim_end_matches('/') == target_url.trim().trim_end_matches('/') {
                        return false;
                    }
                }
                true
            });
            if guard.len() != before {
                changed = true;
                write_json_atomic(&self.root.join("bookmarks.json"), &*guard);
            }
        }
        if changed {
            self.mark_cloud_dirty();
        }
    }

    pub fn history(&self) -> Vec<HistoryEntry> {
        self.history.lock().unwrap().clone()
    }

    pub fn record_history(&self, title: &str, url: &str) {
        let trimmed = url.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("http://127.0.0.1")
            || trimmed.starts_with("http://localhost")
            || trimmed.starts_with("nano://")
            || trimmed.starts_with("about:")
            || trimmed.starts_with("data:")
        {
            return;
        }
        let clean_title = if title.trim().is_empty() {
            trimmed.to_string()
        } else {
            title.trim().to_string()
        };
        let ts = now_epoch_ms();
        let mut guard = self.history.lock().unwrap();
        if let Some(first) = guard.first_mut() {
            if first.url == trimmed {
                first.title = clean_title;
                first.visited_ms = ts;
                write_json_atomic(&self.root.join("history.json"), &*guard);
                drop(guard);
                self.mark_cloud_dirty();
                return;
            }
        }
        guard.insert(
            0,
            HistoryEntry {
                id: format!("h_{ts}"),
                title: clean_title,
                url: trimmed.to_string(),
                visited_ms: ts,
            },
        );
        if guard.len() > 500 {
            guard.truncate(500);
        }
        write_json_atomic(&self.root.join("history.json"), &*guard);
        drop(guard);
        self.mark_cloud_dirty();
    }

    pub fn remove_history(&self, id: Option<&str>) {
        let mut guard = self.history.lock().unwrap();
        match id {
            Some(target) if !target.is_empty() => guard.retain(|h| h.id != target),
            _ => guard.clear(),
        }
        write_json_atomic(&self.root.join("history.json"), &*guard);
    }

    pub fn downloads(&self) -> Vec<DownloadEntry> {
        self.downloads.lock().unwrap().clone()
    }

    pub fn default_user_downloads_dir(&self) -> PathBuf {
        let dir = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .map(|p| p.join("Downloads"))
            .unwrap_or_else(|| self.root.join("downloads"));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    pub fn upsert_download_progress(&self, entry: DownloadEntry, persist_disk: bool) {
        let mut guard = self.downloads.lock().unwrap();
        if let Some(pos) = guard.iter().position(|d| d.id == entry.id) {
            guard[pos] = entry;
        } else {
            guard.insert(0, entry);
            if guard.len() > 200 {
                guard.truncate(200);
            }
        }
        if persist_disk {
            write_json_atomic(&self.root.join("downloads.json"), &*guard);
        }
    }

    pub fn upsert_download(&self, entry: DownloadEntry) {
        self.upsert_download_progress(entry, true);
    }

    pub fn remove_broken_webstore_downloads(&self, hint: &str) {
        let needle = hint.trim().to_ascii_lowercase();
        let mut guard = self.downloads.lock().unwrap();
        let before = guard.len();
        guard.retain(|d| {
            if d.state == "completed" {
                return true;
            }
            let is_dead_cws = d.url.contains("permanently-removed.invalid") && d.received_bytes == 0;
            if is_dead_cws {
                return false;
            }
            if !needle.is_empty()
                && d.received_bytes == 0
                && matches!(d.state.as_str(), "interrupted" | "paused")
                && (d.file_name.to_ascii_lowercase().contains(&needle)
                    || d.url.to_ascii_lowercase().contains(&needle))
            {
                return false;
            }
            true
        });
        if guard.len() != before {
            write_json_atomic(&self.root.join("downloads.json"), &*guard);
        }
    }

    pub fn remove_downloads(&self, id: Option<&str>) {
        let mut guard = self.downloads.lock().unwrap();
        match id {
            Some(target) if !target.is_empty() => guard.retain(|d| d.id != target),
            _ => guard.retain(|d| d.state == "in_progress"),
        }
        write_json_atomic(&self.root.join("downloads.json"), &*guard);
    }

    pub fn save_session(&self, tabs: &[SavedTab], active_idx: usize) {
        let filtered: Vec<SavedTab> = tabs
            .iter()
            .filter(|t| {
                let u = t.url.trim();
                !u.is_empty() && !u.ends_with("/capture")
            })
            .cloned()
            .collect();
        if filtered.is_empty() {
            return;
        }
        let session = SavedSession {
            active_idx: active_idx.min(filtered.len() - 1),
            tabs: filtered,
        };
        let changed = {
            let mut last = self.last_saved_session.lock().unwrap();
            if last.as_ref() == Some(&session) {
                false
            } else {
                *last = Some(session.clone());
                true
            }
        };
        if changed {
            write_json_atomic(&self.root.join("session.json"), &session);
            self.mark_cloud_dirty();
        }
    }

    pub fn load_session(&self) -> Option<SavedSession> {
        let path = self.root.join("session.json");
        let raw = fs::read_to_string(&path).ok()?;
        let parsed: SavedSession = serde_json::from_str(&raw).ok()?;
        if parsed.tabs.is_empty() {
            None
        } else {
            Some(parsed)
        }
    }

    pub fn set_capture(&self, img: CapturedImage) {
        *self.last_capture.lock().unwrap() = Some(img);
    }

    pub fn get_capture(&self) -> Option<CapturedImage> {
        self.last_capture.lock().unwrap().clone()
    }

    pub fn import_bookmarks_html(&self, html: &str) -> usize {
        let mut entries: Vec<(String, String, String)> = Vec::new();
        let mut folder_stack: Vec<String> = Vec::new();
        let lower = html.to_ascii_lowercase();
        let mut pos = 0usize;
        while pos < html.len() {
            let next_a = lower[pos..].find("<a ");
            let next_h3 = lower[pos..].find("<h3");
            let next_dl_end = lower[pos..].find("</dl>");
            let min_rel = [next_a, next_h3, next_dl_end]
                .into_iter()
                .flatten()
                .min();
            let Some(rel) = min_rel else {
                break;
            };
            let tag_start = pos + rel;
            if Some(rel) == next_dl_end {
                if !folder_stack.is_empty() {
                    folder_stack.pop();
                }
                pos = tag_start + 5;
                continue;
            }
            if Some(rel) == next_h3 {
                let Some(rel_gt) = html[tag_start..].find('>') else {
                    break;
                };
                let after_gt = tag_start + rel_gt + 1;
                let end_h3 = lower[after_gt..]
                    .find("</h3>")
                    .map(|i| after_gt + i)
                    .unwrap_or(after_gt);
                let fname = html[after_gt..end_h3].trim().to_string();
                let fl = fname.to_ascii_lowercase();
                if !fname.is_empty()
                    && !matches!(fl.as_str(), "bookmarks bar" | "thanh dấu trang" | "favorites bar")
                {
                    folder_stack.push(fname);
                } else if folder_stack.is_empty() {
                    folder_stack.push(String::new());
                }
                pos = (end_h3 + 5).min(html.len());
                continue;
            }
            let Some(rel_gt) = html[tag_start..].find('>') else {
                break;
            };
            let attrs = &html[tag_start..tag_start + rel_gt];
            let attrs_lower = &lower[tag_start..tag_start + rel_gt];
            let after_gt = tag_start + rel_gt + 1;
            let end_a = lower[after_gt..]
                .find("</a>")
                .map(|i| after_gt + i)
                .unwrap_or(after_gt);
            let title = html[after_gt..end_a].trim().to_string();

            if let Some(href_pos) = attrs_lower.find("href=") {
                let val_part = attrs[href_pos + 5..].trim_start();
                let url = if let Some(q) = val_part.chars().next().filter(|c| *c == '"' || *c == '\'') {
                    let rest = &val_part[1..];
                    rest.split(q).next().unwrap_or("").trim().to_string()
                } else {
                    val_part.split_whitespace().next().unwrap_or("").to_string()
                };
                if url.starts_with("http://") || url.starts_with("https://") {
                    let folder_path: String = folder_stack
                        .iter()
                        .filter(|s| !s.is_empty())
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" / ");
                    entries.push((title, url, folder_path));
                }
            }
            pos = end_a.max(after_gt);
        }
        let (added, _) = self.upsert_imported_bookmarks(entries, true);
        added
    }

    pub fn import_from_installed_browsers(&self) -> Result<(usize, Vec<String>), String> {
        let profiles = self.discover_external_profiles();
        let mut total_added = 0usize;
        let mut sources = Vec::new();
        for p in profiles {
            if !p.has_bookmarks {
                continue;
            }
            if let Ok(sum) = self.sync_from_external_profile(&p.path, true, false, false, false, false) {
                if sum.added_bookmarks > 0 || sum.updated_bookmarks > 0 {
                    total_added += sum.added_bookmarks;
                    sources.push(p.browser);
                }
            }
        }
        if sources.is_empty() && total_added == 0 {
            Err("Không tìm thấy dấu trang mới từ Edge, Chrome hoặc Opera trên máy.".to_string())
        } else {
            Ok((total_added, sources))
        }
    }

    pub fn upsert_imported_bookmarks(
        &self,
        entries: Vec<(String, String, String)>,
        overwrite_flat_folder: bool,
    ) -> (usize, usize) {
        if entries.is_empty() {
            return (0, 0);
        }
        let mut added = 0usize;
        let mut updated = 0usize;
        let mut folders_seen: Vec<String> = Vec::new();
        {
            let mut guard = self.bookmarks.lock().unwrap();
            let mut existing_idx: std::collections::HashMap<String, usize> = guard
                .iter()
                .enumerate()
                .map(|(i, b)| (b.url.trim().trim_end_matches('/').to_string(), i))
                .collect();
            let base_ts = now_epoch_ms();
            for (idx, (title, url, folder)) in entries.into_iter().enumerate() {
                let norm = url.trim().trim_end_matches('/').to_string();
                if norm.is_empty() {
                    continue;
                }
                let clean_folder = folder.trim().to_string();
                if !clean_folder.is_empty() && !folders_seen.iter().any(|x| x == &clean_folder) {
                    folders_seen.push(clean_folder.clone());
                }
                if let Some(&pos) = existing_idx.get(&norm) {
                    if overwrite_flat_folder && !clean_folder.is_empty() {
                        let cur_f = guard[pos].folder.as_str();
                        let is_flat = cur_f.is_empty()
                            || matches!(
                                cur_f,
                                "Default"
                                    | "Microsoft Edge"
                                    | "Google Chrome"
                                    | "Opera GX"
                                    | "Opera"
                                    | "Cốc Cốc"
                                    | "Brave"
                                    | "Đã nhập"
                                    | "Cloud Sync"
                            )
                            || cur_f.starts_with("Profile ");
                        if is_flat && cur_f != clean_folder {
                            guard[pos].folder = clean_folder;
                            if !title.trim().is_empty() {
                                guard[pos].title = title;
                            }
                            updated += 1;
                        }
                    }
                    continue;
                }
                existing_idx.insert(norm, guard.len());
                guard.push(BookmarkItem {
                    id: format!("bm_imp_{base_ts}_{idx}"),
                    title: if title.trim().is_empty() { url.clone() } else { title },
                    url,
                    folder: clean_folder,
                    created_ms: base_ts,
                });
                added += 1;
            }
            if added > 0 || updated > 0 {
                write_json_atomic(&self.root.join("bookmarks.json"), &*guard);
            }
        }
        if !folders_seen.is_empty() {
            let mut fguard = self.bookmark_folders.lock().unwrap();
            let mut changed = false;
            for f in folders_seen {
                if !fguard.iter().any(|x| x == &f) {
                    fguard.push(f);
                    changed = true;
                }
            }
            if changed {
                write_json_atomic(&self.root.join("bookmark_folders.json"), &*fguard);
            }
        }
        if added > 0 || updated > 0 {
            self.mark_cloud_dirty();
        }
        (added, updated)
    }

    pub fn discover_external_profiles(&self) -> Vec<ExternalBrowserProfile> {
        let local_app = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let roaming = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);

        let user_data_roots = [
            ("Opera GX", roaming.join("Opera Software\\Opera GX Stable")),
            ("Opera", roaming.join("Opera Software\\Opera Stable")),
            ("Google Chrome", local_app.join("Google\\Chrome\\User Data")),
            ("Microsoft Edge", local_app.join("Microsoft\\Edge\\User Data")),
            ("Cốc Cốc", local_app.join("CocCoc\\Browser\\User Data")),
            ("Brave", local_app.join("BraveSoftware\\Brave-Browser\\User Data")),
        ];

        let mut out = Vec::new();
        for (browser_name, root_dir) in &user_data_roots {
            if !root_dir.exists() {
                continue;
            }
            let info_cache: Value = fs::read_to_string(root_dir.join("Local State"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .map(|v: Value| v["profile"]["info_cache"].clone())
                .unwrap_or(Value::Null);

            // Check both nested profiles (Default, Profile *) and direct profile root (older Opera)
            let mut dirs_to_check: Vec<(String, PathBuf)> = Vec::new();
            if root_dir.join("Bookmarks").exists() || root_dir.join("History").exists() {
                dirs_to_check.push(("Default".to_string(), root_dir.clone()));
            }
            if let Ok(rd) = fs::read_dir(root_dir) {
                let mut subs: Vec<(String, PathBuf)> = rd
                    .flatten()
                    .filter(|e| e.path().is_dir())
                    .filter_map(|e| {
                        let name = e.file_name().to_string_lossy().to_string();
                        if name == "Default" || name.starts_with("Profile ") {
                            Some((name, e.path()))
                        } else {
                            None
                        }
                    })
                    .collect();
                subs.sort_by(|a, b| a.0.cmp(&b.0));
                dirs_to_check.extend(subs);
            }

            for (dir_name, prof_path) in dirs_to_check {
                let has_bm = prof_path.join("Bookmarks").exists();
                let has_hist = prof_path.join("History").exists();
                let has_logins = prof_path.join("Login Data").exists();
                let has_cookies =
                    prof_path.join("Network").join("Cookies").exists() || prof_path.join("Cookies").exists();
                if !has_bm && !has_hist && !has_logins && !has_cookies {
                    continue;
                }
                let custom_name = info_cache[&dir_name]["name"]
                    .as_str()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let profile_label = custom_name.unwrap_or_else(|| dir_name.clone());
                let id = format!("{}::{}", browser_name, dir_name);
                if out.iter().any(|p: &ExternalBrowserProfile| p.path == prof_path.to_string_lossy()) {
                    continue;
                }
                out.push(ExternalBrowserProfile {
                    id,
                    browser: browser_name.to_string(),
                    profile_dir_name: dir_name,
                    profile_label,
                    path: prof_path.to_string_lossy().to_string(),
                    has_bookmarks: has_bm,
                    has_history: has_hist,
                    has_logins,
                    has_cookies,
                });
            }
        }
        out
    }

    pub fn saved_logins_view(&self) -> Vec<SavedLoginView> {
        self.saved_logins
            .lock()
            .unwrap()
            .iter()
            .map(|r| SavedLoginView {
                id: r.id.clone(),
                origin: r.origin.clone(),
                host: extract_url_host(&r.origin),
                username: r.username.clone(),
                updated_ms: r.updated_ms,
            })
            .collect()
    }

    pub fn upsert_saved_login(&self, origin: &str, username: &str, password: &str) -> Result<(), String> {
        let orig = origin.trim().to_string();
        let user = username.trim().to_string();
        if orig.is_empty() || user.is_empty() || password.is_empty() {
            return Err("Thiếu origin, tài khoản hoặc mật khẩu.".to_string());
        }
        let enc_b64 = dpapi_encrypt(password.as_bytes())
            .ok_or_else(|| "Không thể mã hoá mật khẩu bằng Windows DPAPI.".to_string())?;
        let ts = now_epoch_ms();
        let host = extract_url_host(&orig);
        {
            let mut guard = self.saved_logins.lock().unwrap();
            if let Some(existing) = guard.iter_mut().find(|r| {
                (!host.is_empty() && extract_url_host(&r.origin) == host || r.origin == orig)
                    && r.username.eq_ignore_ascii_case(&user)
            }) {
                existing.password_dpapi_b64 = enc_b64;
                existing.updated_ms = ts;
                if orig.len() < existing.origin.len() {
                    existing.origin = orig;
                }
            } else {
                let next_idx = guard.len();
                guard.push(SavedLoginRecord {
                    id: format!("lg_{ts}_{next_idx}"),
                    origin: orig,
                    username: user,
                    password_dpapi_b64: enc_b64,
                    updated_ms: ts,
                });
            }
            *guard = dedup_saved_logins(std::mem::take(&mut *guard));
            write_json_atomic(&self.root.join("vault_logins.json"), &*guard);
        }
        self.mark_cloud_dirty();
        Ok(())
    }

    pub fn remove_saved_login(&self, id: Option<&str>) {
        let mut guard = self.saved_logins.lock().unwrap();
        match id {
            Some(tid) if !tid.trim().is_empty() => guard.retain(|x| x.id != tid),
            _ => guard.clear(),
        }
        write_json_atomic(&self.root.join("vault_logins.json"), &*guard);
        drop(guard);
        self.mark_cloud_dirty();
    }

    pub fn reset_synced_data_to_default(&self) {
        {
            let mut bguard = self.bookmarks.lock().unwrap();
            *bguard = default_bookmarks();
            write_json_atomic(&self.root.join("bookmarks.json"), &*bguard);
        }
        {
            let mut fguard = self.bookmark_folders.lock().unwrap();
            fguard.clear();
            write_json_atomic(&self.root.join("bookmark_folders.json"), &*fguard);
        }
        {
            let mut hguard = self.history.lock().unwrap();
            hguard.clear();
            write_json_atomic(&self.root.join("history.json"), &*hguard);
        }
        {
            let mut lguard = self.saved_logins.lock().unwrap();
            lguard.clear();
            write_json_atomic(&self.root.join("vault_logins.json"), &*lguard);
        }
        self.pending_cookies.lock().unwrap().clear();
        {
            let mut sguard = self.sync_account.lock().unwrap();
            *sguard = SyncAccount::default();
            write_json_atomic(&self.root.join("sync_account.json"), &*sguard);
        }
    }

    pub fn credentials_for_url(&self, page_url: &str) -> Vec<(String, String)> {
        let host = extract_url_host(page_url);
        if host.is_empty() {
            return Vec::new();
        }
        let guard = self.saved_logins.lock().unwrap();
        let mut out = Vec::new();
        for rec in guard.iter() {
            let rec_host = extract_url_host(&rec.origin);
            if rec_host.is_empty() {
                continue;
            }
            if host == rec_host
                || host.ends_with(&format!(".{rec_host}"))
                || rec_host.ends_with(&format!(".{host}"))
            {
                if let Some(pw_bytes) = dpapi_decrypt(&rec.password_dpapi_b64) {
                    if let Ok(pw) = String::from_utf8(pw_bytes) {
                        if !pw.is_empty() {
                            out.push((rec.username.clone(), pw));
                        }
                    }
                }
            }
        }
        out
    }

    pub fn take_pending_cookies(&self) -> Vec<ImportedCookie> {
        std::mem::take(&mut *self.pending_cookies.lock().unwrap())
    }

    pub fn sync_from_external_profile(
        &self,
        profile_path: &str,
        import_bookmarks: bool,
        import_history: bool,
        import_logins: bool,
        import_cookies: bool,
        close_source_browser: bool,
    ) -> Result<ExternalSyncSummary, String> {
        let p = Path::new(profile_path);
        if !p.exists() {
            return Err("Thư mục hồ sơ trình duyệt không tồn tại.".to_string());
        }

        let (browser_name, proc_exe) = infer_browser_meta(p);
        let mut summary = ExternalSyncSummary {
            source_browser_name: browser_name,
            ..ExternalSyncSummary::default()
        };

        if import_bookmarks {
            let bm_file = p.join("Bookmarks");
            if bm_file.exists() {
                if let Ok(raw) = fs::read_to_string(&bm_file) {
                    if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                        let entries = collect_chromium_bookmarks_tree(&val);
                        let (added_bm, updated_bm) =
                            self.upsert_imported_bookmarks(entries, true);
                        summary.added_bookmarks = added_bm;
                        summary.updated_bookmarks = updated_bm;
                    }
                }
            }
        }

        if import_history {
            let hist_file = p.join("History");
            if hist_file.exists() {
                let rows = read_chromium_history_sqlite(&hist_file)?;
                let mut guard = self.history.lock().unwrap();
                let mut seen: std::collections::HashSet<String> =
                    guard.iter().map(|h| h.url.clone()).collect();
                for (url, title, visited_ms) in rows {
                    if !url.starts_with("http://") && !url.starts_with("https://") {
                        continue;
                    }
                    if seen.contains(&url) {
                        continue;
                    }
                    seen.insert(url.clone());
                    guard.push(HistoryEntry {
                        id: format!("h_imp_{}_{}", visited_ms, summary.added_history),
                        title: if title.is_empty() { url.clone() } else { title },
                        url,
                        visited_ms,
                    });
                    summary.added_history += 1;
                }
                guard.sort_by(|a, b| b.visited_ms.cmp(&a.visited_ms));
                if guard.len() > 500 {
                    guard.truncate(500);
                }
                if summary.added_history > 0 {
                    write_json_atomic(&self.root.join("history.json"), &*guard);
                }
            }
        }

        let master_key = if import_logins || import_cookies {
            read_chromium_master_key(p)
        } else {
            None
        };

        if import_logins {
            let login_db = p.join("Login Data");
            if login_db.exists() {
                let (rows, v20_cnt) = read_chromium_logins_sqlite(&login_db, master_key.as_deref())?;
                summary.skipped_v20 += v20_cnt;
                let mut guard = self.saved_logins.lock().unwrap();
                let ts = now_epoch_ms();
                for (idx, (origin, username, password)) in rows.into_iter().enumerate() {
                    let Some(enc_b64) = dpapi_encrypt(password.as_bytes()) else {
                        continue;
                    };
                    let host = extract_url_host(&origin);
                    if let Some(existing) = guard.iter_mut().find(|r| {
                        (!host.is_empty() && extract_url_host(&r.origin) == host || r.origin == origin)
                            && r.username.eq_ignore_ascii_case(&username)
                    }) {
                        existing.password_dpapi_b64 = enc_b64;
                        existing.updated_ms = ts;
                        if origin.len() < existing.origin.len() {
                            existing.origin = origin;
                        }
                    } else {
                        guard.push(SavedLoginRecord {
                            id: format!("lg_{ts}_{idx}"),
                            origin,
                            username,
                            password_dpapi_b64: enc_b64,
                            updated_ms: ts,
                        });
                    }
                    summary.imported_logins += 1;
                }
                *guard = dedup_saved_logins(std::mem::take(&mut *guard));
                if summary.imported_logins > 0 {
                    write_json_atomic(&self.root.join("vault_logins.json"), &*guard);
                }
            }
            if summary.imported_logins > 0 {
                self.mark_cloud_dirty();
            }
        }

        if import_cookies {
            let ck_net = p.join("Network").join("Cookies");
            let ck_root = p.join("Cookies");
            let cookie_db = if ck_net.exists() {
                Some(ck_net)
            } else if ck_root.exists() {
                Some(ck_root)
            } else {
                None
            };
            if let Some(cdb) = cookie_db {
                if close_source_browser && !proc_exe.is_empty() {
                    close_browser_to_unlock_cookies(&cdb, proc_exe);
                }
                match read_chromium_cookies_sqlite(&cdb, master_key.as_deref()) {
                    Ok((cookies, v20_cnt)) => {
                        summary.skipped_v20 += v20_cnt;
                        summary.imported_cookies = cookies.len();
                        if !cookies.is_empty() {
                            let mut pq = self.pending_cookies.lock().unwrap();
                            pq.extend(cookies);
                        }
                    }
                    Err(CookieReadErr::Locked) => {
                        summary.cookies_locked = true;
                    }
                    Err(CookieReadErr::Other) => {}
                }
            }
        }

        Ok(summary)
    }

    pub fn github_token(&self) -> Option<String> {
        let tok = self.sync_account.lock().unwrap().github_token.clone();
        if tok.trim().is_empty() {
            None
        } else {
            Some(tok)
        }
    }

    pub fn sync_status(&self) -> SyncStatusView {
        let acc = self.sync_account.lock().unwrap().clone();
        let onedrive_file = detect_onedrive_sync_file();
        let auto_sync = self.settings.lock().unwrap().auto_sync;
        let last_error = self.last_sync_error.lock().unwrap().clone();
        let synced_tabs_count = self
            .cloud_session
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.tabs.len())
            .unwrap_or(0);
        let device_flow = self.device_flow.lock().unwrap().as_ref().map(|d| DeviceFlowStatusView {
            state: d.state.clone(),
            user_code: d.user_code.clone(),
            verification_uri: d.verification_uri.clone(),
            expires_at_ms: d.expires_at_ms,
            error: d.error.clone(),
        });
        let synced_logins_count = self.saved_logins.lock().unwrap().len();
        let e2ee_enabled = !acc.e2ee_passphrase_dpapi_b64.is_empty();
        let e2ee_locked = self.e2ee_locked.load(Ordering::Relaxed);
        SyncStatusView {
            signed_in: !acc.github_token.is_empty() && !acc.username.is_empty(),
            provider: acc.provider,
            username: acc.username,
            avatar_url: acc.avatar_url,
            gist_id: acc.gist_id,
            onedrive_available: onedrive_file.is_some(),
            onedrive_path: onedrive_file
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or(acc.onedrive_path),
            last_sync_ms: acc.last_sync_ms,
            auto_sync,
            gh_cli_available: detect_gh_cli_available(),
            syncing: self.sync_in_flight.load(Ordering::Relaxed),
            dirty: self.is_cloud_dirty(),
            last_error,
            synced_tabs_count,
            synced_logins_count,
            e2ee_enabled,
            e2ee_locked,
            device_flow,
        }
    }

    fn get_e2ee_passphrase(&self) -> Option<String> {
        let b64 = self
            .sync_account
            .lock()
            .unwrap()
            .e2ee_passphrase_dpapi_b64
            .clone();
        if b64.trim().is_empty() {
            return None;
        }
        let raw = dpapi_decrypt(&b64)?;
        let s = String::from_utf8(raw).ok()?;
        if s.trim().is_empty() {
            None
        } else {
            Some(s)
        }
    }

    fn export_plain_logins(&self) -> Vec<Value> {
        self.saved_logins
            .lock()
            .unwrap()
            .iter()
            .filter_map(|r| {
                let pw = dpapi_decrypt(&r.password_dpapi_b64)
                    .and_then(|b| String::from_utf8(b).ok())?;
                if pw.is_empty() {
                    return None;
                }
                Some(json!({
                    "id": r.id,
                    "origin": r.origin,
                    "username": r.username,
                    "password": pw,
                    "updated_ms": r.updated_ms,
                }))
            })
            .collect()
    }

    fn merge_plain_logins(&self, items: &[Value]) -> usize {
        if items.is_empty() {
            return 0;
        }
        let mut added_or_updated = 0usize;
        let mut guard = self.saved_logins.lock().unwrap();
        let ts = now_epoch_ms();
        for (idx, it) in items.iter().enumerate() {
            let origin = it["origin"].as_str().unwrap_or("").trim().to_string();
            let username = it["username"].as_str().unwrap_or("").trim().to_string();
            let password = it["password"].as_str().unwrap_or("");
            if origin.is_empty() || username.is_empty() || password.is_empty() {
                continue;
            }
            let updated_ms = it["updated_ms"].as_u64().unwrap_or(ts);
            let Some(enc_b64) = dpapi_encrypt(password.as_bytes()) else {
                continue;
            };
            let host = extract_url_host(&origin);
            if let Some(existing) = guard.iter_mut().find(|r| {
                (!host.is_empty() && extract_url_host(&r.origin) == host || r.origin == origin)
                    && r.username.eq_ignore_ascii_case(&username)
            }) {
                if updated_ms >= existing.updated_ms {
                    existing.password_dpapi_b64 = enc_b64;
                    existing.updated_ms = updated_ms;
                    if origin.len() < existing.origin.len() {
                        existing.origin = origin;
                    }
                    added_or_updated += 1;
                }
            } else {
                let id = it["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("lg_e2ee_{ts}_{idx}"));
                guard.push(SavedLoginRecord {
                    id,
                    origin,
                    username,
                    password_dpapi_b64: enc_b64,
                    updated_ms,
                });
                added_or_updated += 1;
            }
        }
        if added_or_updated > 0 {
            *guard = dedup_saved_logins(std::mem::take(&mut *guard));
            write_json_atomic(&self.root.join("vault_logins.json"), &*guard);
        }
        added_or_updated
    }

    fn merge_notes(&self, remote: Vec<QuickNote>) -> usize {
        if remote.is_empty() {
            return 0;
        }
        let mut guard = self.notes.lock().unwrap();
        let mut changed = 0usize;
        for rn in remote {
            if rn.id.trim().is_empty() {
                continue;
            }
            if let Some(local) = guard.iter_mut().find(|n| n.id == rn.id) {
                if rn.updated_ms > local.updated_ms {
                    *local = rn;
                    changed += 1;
                }
            } else {
                guard.push(rn);
                changed += 1;
            }
        }
        if changed > 0 {
            guard.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms));
            guard.truncate(200);
            write_json_atomic(&self.root.join("notes.json"), &*guard);
        }
        changed
    }

    fn apply_e2ee_vault(&self, pass: &str, env: &Value) -> Result<(usize, usize), String> {
        let dec = decrypt_e2ee_json(pass, env)?;
        let logins_cnt = dec["logins"]
            .as_array()
            .map(|arr| self.merge_plain_logins(arr))
            .unwrap_or(0);
        let notes_cnt = serde_json::from_value::<Vec<QuickNote>>(dec["notes"].clone())
            .map(|v| self.merge_notes(v))
            .unwrap_or(0);
        *self.pending_e2ee_vault.lock().unwrap() = None;
        let _ = fs::remove_file(self.root.join("pending_e2ee_vault.json"));
        self.e2ee_locked.store(false, Ordering::Relaxed);
        Ok((logins_cnt, notes_cnt))
    }

    pub fn set_e2ee_passphrase(&self, passphrase: &str) -> Result<(usize, usize), String> {
        let pass = passphrase.trim();
        if pass.chars().count() < 6 {
            return Err("Mật khẩu khoá E2EE cần ít nhất 6 ký tự.".to_string());
        }
        let pending = self.pending_e2ee_vault.lock().unwrap().clone();
        let unlocked = if let Some(ref env) = pending {
            self.apply_e2ee_vault(pass, env)?
        } else {
            (0, 0)
        };
        let enc_b64 = dpapi_encrypt(pass.as_bytes())
            .ok_or_else(|| "Không bảo vệ được mật khẩu khoá bằng Windows DPAPI.".to_string())?;
        {
            let mut guard = self.sync_account.lock().unwrap();
            guard.e2ee_passphrase_dpapi_b64 = enc_b64;
            write_json_atomic(&self.root.join("sync_account.json"), &*guard);
        }
        self.mark_cloud_dirty();
        Ok(unlocked)
    }

    pub fn clear_e2ee_passphrase(&self) -> SyncStatusView {
        {
            let mut guard = self.sync_account.lock().unwrap();
            guard.e2ee_passphrase_dpapi_b64.clear();
            write_json_atomic(&self.root.join("sync_account.json"), &*guard);
        }
        self.sync_status()
    }

    pub fn export_sync_bundle(&self) -> Value {
        let hist: Vec<HistoryEntry> = self.history().into_iter().take(250).collect();
        let notes = self.notes();
        let (notes_plain, e2ee_vault) = if let Some(pass) = self.get_e2ee_passphrase() {
            let payload = json!({
                "logins": self.export_plain_logins(),
                "notes": notes,
            });
            match encrypt_e2ee_json(&pass, &payload) {
                Ok(env) => (Vec::new(), env),
                Err(_) => (notes, Value::Null),
            }
        } else {
            (notes, Value::Null)
        };
        json!({
            "version": 3,
            "exported_ms": now_epoch_ms(),
            "settings": self.settings(),
            "bookmarks": self.bookmarks(),
            "bookmark_folders": self.bookmark_folders(),
            "session": self.load_session(),
            "history": hist,
            "notes": notes_plain,
            "e2ee_vault": e2ee_vault,
        })
    }

    pub fn import_sync_bundle(&self, bundle: &Value) -> Result<(usize, usize), String> {
        if !bundle.is_object() {
            return Err("Tệp đồng bộ JSON không hợp lệ.".to_string());
        }
        if let Ok(s) = serde_json::from_value::<BrowserSettings>(bundle["settings"].clone()) {
            let saved = {
                let mut clean = s;
                clean.default_zoom = clean.default_zoom.clamp(0.5, 2.5);
                clean.doh_custom_url = clean.doh_custom_url.trim().to_string();
                clean.startup_custom_url = clean.startup_custom_url.trim().to_string();
                *self.settings.lock().unwrap() = clean.clone();
                write_json_atomic(&self.root.join("settings.json"), &clean);
                clean
            };
            let prof = self.root.join("webview_profile");
            apply_webview_local_state(&prof, &saved);
        }
        if let Ok(folders) = serde_json::from_value::<Vec<String>>(bundle["bookmark_folders"].clone()) {
            let mut fguard = self.bookmark_folders.lock().unwrap();
            let mut changed = false;
            for f in folders {
                let t = f.trim().to_string();
                if !t.is_empty() && !fguard.iter().any(|x| x == &t) {
                    fguard.push(t);
                    changed = true;
                }
            }
            if changed {
                write_json_atomic(&self.root.join("bookmark_folders.json"), &*fguard);
            }
        }
        let mut added_bm = 0usize;
        if let Ok(bms) = serde_json::from_value::<Vec<BookmarkItem>>(bundle["bookmarks"].clone()) {
            let entries: Vec<(String, String, String)> = bms
                .into_iter()
                .map(|b| (b.title, b.url, b.folder))
                .collect();
            let (added, _) = self.upsert_imported_bookmarks(entries, true);
            added_bm = added;
        }
        if let Ok(remote_hist) = serde_json::from_value::<Vec<HistoryEntry>>(bundle["history"].clone()) {
            let mut hguard = self.history.lock().unwrap();
            let mut by_url: std::collections::HashMap<String, HistoryEntry> =
                std::collections::HashMap::new();
            for item in hguard.drain(..).chain(remote_hist.into_iter()) {
                let u = item.url.trim().to_string();
                if !u.starts_with("http://") && !u.starts_with("https://") {
                    continue;
                }
                match by_url.get(&u) {
                    Some(prev) if prev.visited_ms >= item.visited_ms => {}
                    _ => {
                        by_url.insert(u, item);
                    }
                }
            }
            let mut merged: Vec<HistoryEntry> = by_url.into_values().collect();
            merged.sort_by(|a, b| b.visited_ms.cmp(&a.visited_ms));
            merged.truncate(500);
            *hguard = merged;
            write_json_atomic(&self.root.join("history.json"), &*hguard);
        }
        let mut tabs_cnt = 0usize;
        if let Ok(sess) = serde_json::from_value::<SavedSession>(bundle["session"].clone()) {
            if !sess.tabs.is_empty() {
                tabs_cnt = sess.tabs.len();
                *self.cloud_session.lock().unwrap() = Some(sess.clone());
                if !self.root.join("session.json").exists() {
                    write_json_atomic(&self.root.join("session.json"), &sess);
                    *self.last_saved_session.lock().unwrap() = Some(sess);
                }
            }
        }
        if let Ok(remote_notes) = serde_json::from_value::<Vec<QuickNote>>(bundle["notes"].clone()) {
            self.merge_notes(remote_notes);
        }
        if bundle["e2ee_vault"].is_object() {
            if let Some(pass) = self.get_e2ee_passphrase() {
                if self.apply_e2ee_vault(&pass, &bundle["e2ee_vault"]).is_err() {
                    *self.pending_e2ee_vault.lock().unwrap() = Some(bundle["e2ee_vault"].clone());
                    write_json_atomic(&self.root.join("pending_e2ee_vault.json"), &bundle["e2ee_vault"]);
                    self.e2ee_locked.store(true, Ordering::Relaxed);
                }
            } else {
                *self.pending_e2ee_vault.lock().unwrap() = Some(bundle["e2ee_vault"].clone());
                write_json_atomic(&self.root.join("pending_e2ee_vault.json"), &bundle["e2ee_vault"]);
                self.e2ee_locked.store(true, Ordering::Relaxed);
            }
        } else {
            *self.pending_e2ee_vault.lock().unwrap() = None;
            let _ = fs::remove_file(self.root.join("pending_e2ee_vault.json"));
            self.e2ee_locked.store(false, Ordering::Relaxed);
        }
        Ok((added_bm, tabs_cnt))
    }

    pub fn restore_cloud_session_to_disk(&self) -> Option<SavedSession> {
        let sess = self.cloud_session.lock().unwrap().clone()?;
        if sess.tabs.is_empty() {
            return None;
        }
        self.save_session(&sess.tabs, sess.active_idx);
        Some(sess)
    }

    pub fn github_login(&self, token: &str) -> Result<SyncStatusView, String> {
        let tok = token.trim().to_string();
        if tok.len() < 10 {
            return Err("Token GitHub không hợp lệ.".to_string());
        }
        let agent = build_tls_agent(10);
        let mut user_resp = agent
            .get("https://api.github.com/user")
            .header("User-Agent", "NanoBrowse/0.1")
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", &format!("Bearer {tok}"))
            .call()
            .map_err(|e| format!("Không kết nối được GitHub: {e}"))?;
        let status = user_resp.status().as_u16();
        let scopes_hdr = user_resp
            .headers()
            .get("X-OAuth-Scopes")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body_txt = user_resp.body_mut().read_to_string().unwrap_or_default();
        if status != 200 {
            return Err(format!("Đăng nhập GitHub thất bại (HTTP {status}). Hãy kiểm tra Token có quyền gist."));
        }
        if !scopes_hdr.is_empty()
            && !scopes_hdr
                .split(',')
                .any(|s| s.trim().eq_ignore_ascii_case("gist"))
        {
            return Err("Token GitHub chưa được cấp quyền `gist`.".to_string());
        }
        let user_json: Value = serde_json::from_str(&body_txt).unwrap_or(Value::Null);
        let username = user_json["login"].as_str().unwrap_or("").to_string();
        if username.is_empty() {
            return Err("Không đọc được tên tài khoản GitHub.".to_string());
        }
        let avatar_url = user_json["avatar_url"].as_str().unwrap_or("").to_string();

        // Try discovering existing nano-browse-sync.json private gist
        let mut found_gist = String::new();
        if let Ok(mut gresp) = agent
            .get("https://api.github.com/gists?per_page=30")
            .header("User-Agent", "NanoBrowse/0.1")
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", &format!("Bearer {tok}"))
            .call()
        {
            if gresp.status().as_u16() == 200 {
                let gtxt = gresp.body_mut().read_to_string().unwrap_or_default();
                if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&gtxt) {
                    for g in arr {
                        if g["files"]["nano-browse-sync.json"].is_object() {
                            found_gist = g["id"].as_str().unwrap_or("").to_string();
                            break;
                        }
                    }
                }
            }
        }

        {
            let mut acc = self.sync_account.lock().unwrap();
            acc.provider = "github".to_string();
            acc.username = username;
            acc.avatar_url = avatar_url;
            acc.github_token = tok;
            acc.gist_id = found_gist;
            write_json_atomic(&self.root.join("sync_account.json"), &*acc);
        }
        *self.last_sync_error.lock().unwrap() = None;
        Ok(self.sync_status())
    }

    pub fn github_logout(&self) -> SyncStatusView {
        {
            let mut acc = self.sync_account.lock().unwrap();
            *acc = SyncAccount::default();
            write_json_atomic(&self.root.join("sync_account.json"), &*acc);
        }
        *self.cloud_session.lock().unwrap() = None;
        *self.device_flow.lock().unwrap() = None;
        *self.last_sync_error.lock().unwrap() = None;
        self.cloud_dirty_ms.store(0, Ordering::Relaxed);
        self.sync_status()
    }

    pub fn github_push(&self) -> Result<SyncStatusView, String> {
        self.github_push_with_timeout(12)
    }

    pub fn github_push_with_timeout(&self, timeout_secs: u64) -> Result<SyncStatusView, String> {
        struct SyncFlightGuard<'a>(&'a AtomicBool);
        impl Drop for SyncFlightGuard<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Relaxed);
            }
        }

        let acc = self.sync_account.lock().unwrap().clone();
        if acc.github_token.is_empty() {
            return Err("Bạn chưa đăng nhập tài khoản GitHub.".to_string());
        }
        if self
            .sync_in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Ok(self.sync_status());
        }
        let _guard = SyncFlightGuard(&self.sync_in_flight);

        let res = (|| -> Result<SyncStatusView, String> {
            let content =
                serde_json::to_string_pretty(&self.export_sync_bundle()).unwrap_or_default();
            let payload = json!({
                "description": "NanoBrowse Encrypted Sync Profile",
                "public": false,
                "files": {
                    "nano-browse-sync.json": { "content": content }
                }
            })
            .to_string();

            let agent = build_tls_agent(timeout_secs.max(2));
            let mut resp = if acc.gist_id.is_empty() {
                agent
                    .post("https://api.github.com/gists")
                    .header("User-Agent", "NanoBrowse/0.1")
                    .header("Accept", "application/vnd.github+json")
                    .header("Authorization", &format!("Bearer {}", acc.github_token))
                    .header("Content-Type", "application/json")
                    .send(payload.as_bytes())
                    .map_err(|e| format!("Lỗi đẩy dữ liệu lên GitHub Gist: {e}"))?
            } else {
                agent
                    .patch(&format!("https://api.github.com/gists/{}", acc.gist_id))
                    .header("User-Agent", "NanoBrowse/0.1")
                    .header("Accept", "application/vnd.github+json")
                    .header("Authorization", &format!("Bearer {}", acc.github_token))
                    .header("Content-Type", "application/json")
                    .send(payload.as_bytes())
                    .map_err(|e| format!("Lỗi cập nhật GitHub Gist: {e}"))?
            };

            let status = resp.status().as_u16();
            let body = resp.body_mut().read_to_string().unwrap_or_default();
            if status >= 400 {
                return Err(format!("GitHub trả về HTTP {status}: {body}"));
            }
            let val: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let new_id = val["id"].as_str().unwrap_or(&acc.gist_id).to_string();
            let now = now_epoch_ms();
            {
                let mut guard = self.sync_account.lock().unwrap();
                guard.gist_id = new_id;
                guard.last_sync_ms = now;
                write_json_atomic(&self.root.join("sync_account.json"), &*guard);
            }
            self.cloud_dirty_ms.store(0, Ordering::Relaxed);
            self.last_auto_push_ms.store(now, Ordering::Relaxed);
            *self.last_sync_error.lock().unwrap() = None;
            Ok(self.sync_status())
        })();

        if let Err(ref e) = res {
            self.last_auto_push_ms.store(now_epoch_ms(), Ordering::Relaxed);
            *self.last_sync_error.lock().unwrap() = Some(e.clone());
        }
        res
    }

    pub fn github_pull(&self) -> Result<(SyncStatusView, usize), String> {
        let acc = self.sync_account.lock().unwrap().clone();
        if acc.github_token.is_empty() {
            return Err("Bạn chưa đăng nhập tài khoản GitHub.".to_string());
        }
        if acc.gist_id.is_empty() {
            return Err("Chưa có bản đồng bộ nào trên Gist. Hãy bấm 'Đồng bộ ngay' trước.".to_string());
        }
        let agent = build_tls_agent(12);
        let mut resp = agent
            .get(&format!("https://api.github.com/gists/{}", acc.gist_id))
            .header("User-Agent", "NanoBrowse/0.1")
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", &format!("Bearer {}", acc.github_token))
            .call()
            .map_err(|e| format!("Không tải được Gist: {e}"))?;
        let status = resp.status().as_u16();
        let raw = resp.body_mut().read_to_string().unwrap_or_default();
        if status >= 400 {
            return Err(format!("GitHub trả về HTTP {status}"));
        }
        let val: Value = serde_json::from_str(&raw).map_err(|e| format!("JSON lỗi: {e}"))?;
        let content_str = val["files"]["nano-browse-sync.json"]["content"]
            .as_str()
            .ok_or_else(|| "Không tìm thấy nano-browse-sync.json trong Gist".to_string())?;
        let bundle: Value =
            serde_json::from_str(content_str).map_err(|e| format!("Dữ liệu Gist lỗi: {e}"))?;
        let (added_bm, _) = self.import_sync_bundle(&bundle)?;
        {
            let mut guard = self.sync_account.lock().unwrap();
            guard.last_sync_ms = now_epoch_ms();
            write_json_atomic(&self.root.join("sync_account.json"), &*guard);
        }
        *self.last_sync_error.lock().unwrap() = None;
        Ok((self.sync_status(), added_bm))
    }

    pub fn github_pull_and_merge(&self) -> Result<(SyncStatusView, usize), String> {
        let mut gist_id = self.sync_account.lock().unwrap().gist_id.clone();
        let tok = self.sync_account.lock().unwrap().github_token.clone();
        if tok.is_empty() {
            return Err("Chưa đăng nhập GitHub.".to_string());
        }
        if gist_id.is_empty() {
            let agent = build_tls_agent(10);
            if let Ok(mut gresp) = agent
                .get("https://api.github.com/gists?per_page=30")
                .header("User-Agent", "NanoBrowse/0.1")
                .header("Accept", "application/vnd.github+json")
                .header("Authorization", &format!("Bearer {tok}"))
                .call()
            {
                if gresp.status().as_u16() == 200 {
                    let gtxt = gresp.body_mut().read_to_string().unwrap_or_default();
                    if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&gtxt) {
                        for g in arr {
                            if g["files"]["nano-browse-sync.json"].is_object() {
                                gist_id = g["id"].as_str().unwrap_or("").to_string();
                                break;
                            }
                        }
                    }
                }
            }
            if !gist_id.is_empty() {
                let mut acc = self.sync_account.lock().unwrap();
                acc.gist_id = gist_id.clone();
                write_json_atomic(&self.root.join("sync_account.json"), &*acc);
            }
        }
        if gist_id.is_empty() {
            return Ok((self.sync_status(), 0));
        }
        self.github_pull()
    }

    pub fn start_github_device_flow(
        store: &Arc<Self>,
        on_event: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    ) -> Result<DeviceFlowStatusView, String> {
        const GITHUB_DEVICE_CLIENT_ID: &str = "178c6fc778ccc68e1d6a";
        let mut form = url::form_urlencoded::Serializer::new(String::new());
        form.append_pair("client_id", GITHUB_DEVICE_CLIENT_ID);
        form.append_pair("scope", "gist");
        let body_str = form.finish();

        let agent = build_tls_agent(10);
        let mut resp = agent
            .post("https://github.com/login/device/code")
            .header("User-Agent", "NanoBrowse/0.1")
            .header("Accept", "application/json")
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send(body_str.as_bytes())
            .map_err(|e| format!("Không khởi tạo được đăng nhập GitHub: {e}"))?;
        let status = resp.status().as_u16();
        let raw = resp.body_mut().read_to_string().unwrap_or_default();
        if status >= 400 {
            return Err(format!("GitHub OAuth trả về HTTP {status}: {raw}"));
        }
        let val: Value =
            serde_json::from_str(&raw).map_err(|e| format!("Phản hồi GitHub OAuth lỗi: {e}"))?;
        let device_code = val["device_code"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let user_code = val["user_code"].as_str().unwrap_or("").to_string();
        let verification_uri = val["verification_uri"]
            .as_str()
            .unwrap_or("https://github.com/login/device")
            .to_string();
        let expires_in = val["expires_in"].as_u64().unwrap_or(900);
        let interval = val["interval"].as_u64().unwrap_or(5).max(5);
        if device_code.is_empty() || user_code.is_empty() {
            return Err("GitHub OAuth không trả về mã xác nhận hợp lệ.".to_string());
        }

        let flow_id = store.device_flow_seq.fetch_add(1, Ordering::Relaxed);
        let expires_at_ms = now_epoch_ms().saturating_add(expires_in * 1000);
        {
            let mut df = store.device_flow.lock().unwrap();
            *df = Some(DeviceFlowState {
                flow_id,
                state: "pending".to_string(),
                user_code: user_code.clone(),
                verification_uri: verification_uri.clone(),
                expires_at_ms,
                error: None,
            });
        }

        let view = DeviceFlowStatusView {
            state: "pending".to_string(),
            user_code,
            verification_uri,
            expires_at_ms,
            error: None,
        };

        let store_bg = Arc::clone(store);
        std::thread::spawn(move || {
            let mut wait_secs = interval;
            loop {
                std::thread::sleep(Duration::from_secs(wait_secs));
                let still_active = {
                    let guard = store_bg.device_flow.lock().unwrap();
                    matches!(
                        guard.as_ref(),
                        Some(d) if d.flow_id == flow_id && d.state == "pending"
                    )
                };
                if !still_active {
                    break;
                }
                if now_epoch_ms() >= expires_at_ms {
                    let mut guard = store_bg.device_flow.lock().unwrap();
                    if let Some(d) = guard.as_mut() {
                        if d.flow_id == flow_id {
                            d.state = "expired".to_string();
                            d.error = Some("Mã xác nhận đã hết hạn.".to_string());
                        }
                    }
                    break;
                }

                let mut f = url::form_urlencoded::Serializer::new(String::new());
                f.append_pair("client_id", GITHUB_DEVICE_CLIENT_ID);
                f.append_pair("device_code", &device_code);
                f.append_pair("grant_type", "urn:ietf:params:oauth:grant-type:device_code");
                let payload = f.finish();

                let poll_agent = build_tls_agent(10);
                let resp = poll_agent
                    .post("https://github.com/login/oauth/access_token")
                    .header("User-Agent", "NanoBrowse/0.1")
                    .header("Accept", "application/json")
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .send(payload.as_bytes());
                let Ok(mut r) = resp else {
                    continue;
                };
                let body = r.body_mut().read_to_string().unwrap_or_default();
                let Ok(v) = serde_json::from_str::<Value>(&body) else {
                    continue;
                };
                if let Some(tok) = v["access_token"].as_str().filter(|s| !s.is_empty()) {
                    match store_bg.github_login(tok) {
                        Ok(_) => {
                            let _ = store_bg.github_pull_and_merge();
                            let _ = store_bg.github_push();
                            {
                                let mut guard = store_bg.device_flow.lock().unwrap();
                                *guard = None;
                            }
                            if let Some(ref cb) = on_event {
                                cb("cloud_auth_done");
                            }
                        }
                        Err(e) => {
                            let mut guard = store_bg.device_flow.lock().unwrap();
                            if let Some(d) = guard.as_mut() {
                                if d.flow_id == flow_id {
                                    d.state = "error".to_string();
                                    d.error = Some(e);
                                }
                            }
                        }
                    }
                    break;
                }
                match v["error"].as_str().unwrap_or("") {
                    "authorization_pending" => continue,
                    "slow_down" => {
                        wait_secs = wait_secs.saturating_add(5);
                        continue;
                    }
                    "expired_token" | "access_denied" => {
                        let msg = v["error_description"]
                            .as_str()
                            .unwrap_or("Người dùng đã huỷ hoặc mã hết hạn.")
                            .to_string();
                        let mut guard = store_bg.device_flow.lock().unwrap();
                        if let Some(d) = guard.as_mut() {
                            if d.flow_id == flow_id {
                                d.state = "error".to_string();
                                d.error = Some(msg);
                            }
                        }
                        break;
                    }
                    _ => continue,
                }
            }
        });

        Ok(view)
    }

    pub fn cancel_github_device_flow(&self) -> SyncStatusView {
        *self.device_flow.lock().unwrap() = None;
        self.sync_status()
    }

    pub fn connect_github_via_cli(&self) -> Result<SyncStatusView, String> {
        let gh_bin = find_gh_cli_binary().unwrap_or_else(|| PathBuf::from("gh"));
        let out = {
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                std::process::Command::new(&gh_bin)
                    .args(["auth", "token"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
            }
            #[cfg(not(target_os = "windows"))]
            {
                std::process::Command::new(&gh_bin)
                    .args(["auth", "token"])
                    .output()
            }
        }
        .map_err(|_| "Không tìm thấy công cụ `gh` trên máy.".to_string())?;

        if !out.status.success() {
            return Err("Tài khoản `gh` chưa đăng nhập trên máy. Hãy bấm 'Đăng nhập bằng GitHub'.".to_string());
        }
        let tok = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if tok.is_empty() {
            return Err("Không lấy được token từ `gh auth token`.".to_string());
        }
        self.github_login(&tok)?;
        let _ = self.github_pull_and_merge();
        self.github_push()
    }

    pub fn onedrive_sync(&self, direction: &str) -> Result<(SyncStatusView, usize), String> {
        let path = detect_onedrive_sync_file()
            .ok_or_else(|| "Không phát hiện thư mục OneDrive trên máy Windows này.".to_string())?;
        if direction == "push" {
            let bundle = self.export_sync_bundle();
            write_json_atomic(&path, &bundle);
            {
                let mut guard = self.sync_account.lock().unwrap();
                guard.last_sync_ms = now_epoch_ms();
                guard.onedrive_path = path.to_string_lossy().to_string();
                write_json_atomic(&self.root.join("sync_account.json"), &*guard);
            }
            Ok((self.sync_status(), 0))
        } else {
            let raw = fs::read_to_string(&path)
                .map_err(|_| "Chưa có tệp đồng bộ trên OneDrive. Hãy bấm 'Lưu lên OneDrive' trước.".to_string())?;
            let bundle: Value =
                serde_json::from_str(&raw).map_err(|e| format!("Tệp OneDrive JSON lỗi: {e}"))?;
            let (added_bm, _) = self.import_sync_bundle(&bundle)?;
            {
                let mut guard = self.sync_account.lock().unwrap();
                guard.last_sync_ms = now_epoch_ms();
                guard.onedrive_path = path.to_string_lossy().to_string();
                write_json_atomic(&self.root.join("sync_account.json"), &*guard);
            }
            Ok((self.sync_status(), added_bm))
        }
    }

    pub fn set_active_cdp_port(&self, port: u16) {
        self.active_cdp_port.store(port, Ordering::Relaxed);
    }

    pub fn active_cdp_port(&self) -> u16 {
        self.active_cdp_port.load(Ordering::Relaxed)
    }

    pub fn has_allowlisted_hosts(&self) -> bool {
        self.allowlist_non_empty.load(Ordering::Relaxed)
    }

    pub fn is_host_allowlisted(&self, host: &str) -> bool {
        let h = host.trim().to_ascii_lowercase();
        if h.is_empty() {
            return false;
        }
        let guard = self.settings.lock().unwrap();
        guard.allowlisted_hosts.iter().any(|entry| {
            let e = entry.trim().to_ascii_lowercase();
            h == e || h.ends_with(&format!(".{e}"))
        })
    }

    pub fn toggle_allowlist_host(&self, host: &str) -> bool {
        let clean = host.trim().to_ascii_lowercase();
        if clean.is_empty() {
            return false;
        }
        let mut next = self.settings();
        let added = if let Some(pos) = next.allowlisted_hosts.iter().position(|x| x == &clean) {
            next.allowlisted_hosts.remove(pos);
            false
        } else {
            next.allowlisted_hosts.push(clean);
            true
        };
        self.update_settings(next);
        added
    }

    pub fn notes(&self) -> Vec<QuickNote> {
        self.notes.lock().unwrap().clone()
    }

    pub fn upsert_note(
        &self,
        id: Option<&str>,
        title: &str,
        content: &str,
        url: &str,
    ) -> QuickNote {
        let now = now_epoch_ms();
        let target_id = id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("note_{now}"));
        let note = QuickNote {
            id: target_id.clone(),
            title: if title.trim().is_empty() {
                "Ghi chú nhanh".to_string()
            } else {
                title.trim().chars().take(120).collect()
            },
            content: content.to_string(),
            url: url.trim().to_string(),
            updated_ms: now,
        };
        let mut guard = self.notes.lock().unwrap();
        if let Some(existing) = guard.iter_mut().find(|n| n.id == target_id) {
            *existing = note.clone();
        } else {
            guard.insert(0, note.clone());
        }
        guard.truncate(200);
        write_json_atomic(&self.root.join("notes.json"), &*guard);
        drop(guard);
        self.mark_cloud_dirty();
        note
    }

    pub fn delete_note(&self, id: &str) -> bool {
        let mut guard = self.notes.lock().unwrap();
        let before = guard.len();
        guard.retain(|n| n.id != id);
        let changed = guard.len() != before;
        if changed {
            write_json_atomic(&self.root.join("notes.json"), &*guard);
            drop(guard);
            self.mark_cloud_dirty();
        }
        changed
    }

    pub fn extensions(&self) -> Vec<InstalledExtension> {
        self.extensions.lock().unwrap().clone()
    }

    pub fn extensions_dir(&self) -> PathBuf {
        self.root.join("extensions")
    }

    pub fn stage_extension_source(&self, src: &Path) -> Result<InstalledExtension, String> {
        if !src.exists() {
            return Err("Đường dẫn tiện ích mở rộng không tồn tại.".to_string());
        }
        let target_dir = if src.is_dir() {
            src.to_path_buf()
        } else if src
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("manifest.json"))
        {
            src.parent()
                .ok_or_else(|| "Không xác định được thư mục chứa manifest.json".to_string())?
                .to_path_buf()
        } else {
            let ext_lower = src
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let dest = self
                .extensions_dir()
                .join(format!("ext_{}", now_epoch_ms()));
            let mut crx_pubkey_b64: Option<String> = None;
            if ext_lower == "crx" {
                let bytes = fs::read(src).map_err(|e| format!("Không đọc được tệp .crx: {e}"))?;
                crx_pubkey_b64 = extract_crx_public_key_b64(&bytes);
                let zip_slice = strip_crx_header(&bytes)?;
                let tmp_zip = self
                    .extensions_dir()
                    .join(format!("_tmp_{}.zip", now_epoch_ms()));
                let _ = fs::create_dir_all(self.extensions_dir());
                fs::write(&tmp_zip, zip_slice)
                    .map_err(|e| format!("Không ghi được tệp ZIP tạm: {e}"))?;
                let unpack_res = extract_zip_archive(&tmp_zip, &dest);
                let _ = fs::remove_file(&tmp_zip);
                unpack_res?;
            } else if ext_lower == "zip" {
                extract_zip_archive(src, &dest)?;
            } else {
                return Err("Chỉ hỗ trợ thư mục Unpacked (manifest.json), .zip hoặc .crx".to_string());
            }
            let manifest_dir = if dest.join("manifest.json").is_file() {
                dest
            } else if let Some(inner) = find_nested_manifest_dir(&dest) {
                inner
            } else {
                let _ = fs::remove_dir_all(&dest);
                return Err("Gói tiện ích không chứa manifest.json hợp lệ.".to_string());
            };
            if let Some(key_b64) = crx_pubkey_b64 {
                let mf_path = manifest_dir.join("manifest.json");
                if let Ok(raw) = fs::read_to_string(&mf_path) {
                    if let Ok(mut val) = serde_json::from_str::<Value>(&raw) {
                        if let Some(obj) = val.as_object_mut() {
                            if obj.get("key").and_then(|v| v.as_str()).is_none_or(|s| s.trim().is_empty()) {
                                obj.insert("key".to_string(), Value::String(key_b64));
                                if let Ok(updated) = serde_json::to_string_pretty(&val) {
                                    let _ = fs::write(&mf_path, updated);
                                }
                            }
                        }
                    }
                }
            }
            manifest_dir
        };

        read_extension_manifest_meta(&target_dir)
    }

    pub fn upsert_extension(&self, mut ext: InstalledExtension) -> InstalledExtension {
        let mut guard = self.extensions.lock().unwrap();
        let norm_path = normalize_ext_path_key(&ext.path);
        if let Some(pos) = guard.iter().position(|x| {
            x.id == ext.id || (!norm_path.is_empty() && normalize_ext_path_key(&x.path) == norm_path)
        }) {
            if ext.icon_rel_path.is_empty() {
                ext.icon_rel_path = guard[pos].icon_rel_path.clone();
            }
            ext.pinned = guard[pos].pinned;
            guard[pos] = ext.clone();
        } else {
            guard.insert(0, ext.clone());
        }
        write_json_atomic(&self.root.join("extensions.json"), &*guard);
        ext
    }

    pub fn set_extension_pinned(&self, id: &str, pinned: bool) -> bool {
        let mut guard = self.extensions.lock().unwrap();
        if let Some(x) = guard.iter_mut().find(|x| x.id == id) {
            x.pinned = pinned;
            write_json_atomic(&self.root.join("extensions.json"), &*guard);
            return true;
        }
        false
    }

    pub fn resolve_extension_icon_file(&self, id: &str) -> Option<(PathBuf, &'static str)> {
        let guard = self.extensions.lock().unwrap();
        let ext = guard.iter().find(|x| x.id == id)?;
        let base = PathBuf::from(&ext.path);
        let rel = if !ext.icon_rel_path.trim().is_empty() {
            ext.icon_rel_path.trim().to_string()
        } else {
            read_extension_manifest_meta(&base).ok()?.icon_rel_path
        };
        if rel.is_empty() {
            return None;
        }
        let full = base.join(rel.trim_start_matches('/'));
        if !full.is_file() {
            return None;
        }
        let mime = match full
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "svg" => "image/svg+xml",
            "webp" => "image/webp",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "ico" => "image/x-icon",
            _ => "image/png",
        };
        Some((full, mime))
    }

    pub fn set_extension_enabled(&self, id: &str, enabled: bool) -> bool {
        let mut guard = self.extensions.lock().unwrap();
        if let Some(x) = guard.iter_mut().find(|x| x.id == id) {
            x.enabled = enabled;
            write_json_atomic(&self.root.join("extensions.json"), &*guard);
            return true;
        }
        false
    }

    pub fn remove_extension_record(&self, id: &str) -> bool {
        let mut removed_path: Option<String> = None;
        {
            let mut guard = self.extensions.lock().unwrap();
            let before = guard.len();
            guard.retain(|x| {
                if x.id == id {
                    removed_path = Some(x.path.clone());
                    false
                } else {
                    true
                }
            });
            if guard.len() == before {
                return false;
            }
            write_json_atomic(&self.root.join("extensions.json"), &*guard);
        }
        if let Some(p_str) = removed_path {
            let p = Path::new(&p_str);
            let ext_root = self.extensions_dir();
            if p.starts_with(&ext_root) {
                let _ = fs::remove_dir_all(p);
            }
        }
        true
    }

    pub fn sync_extension_runtime_list(&self, live: &[(String, String, bool)]) {
        let mut guard = self.extensions.lock().unwrap();
        let mut changed = false;
        for (id, name, enabled) in live {
            if let Some(existing) = guard.iter_mut().find(|x| x.id == *id) {
                if existing.enabled != *enabled {
                    existing.enabled = *enabled;
                    changed = true;
                }
                if existing.name.is_empty() && !name.is_empty() {
                    existing.name = name.clone();
                    changed = true;
                }
            }
        }
        if changed {
            write_json_atomic(&self.root.join("extensions.json"), &*guard);
        }
    }

    pub fn wallpaper_dir(&self) -> PathBuf {
        self.root.join("wallpapers")
    }

    pub fn active_wallpaper_path(&self) -> Option<(PathBuf, String)> {
        let s = self.settings();
        let fname = s.wallpaper_file.trim();
        if fname.is_empty()
            || fname.contains("..")
            || fname.contains('/')
            || fname.contains('\\')
        {
            return None;
        }
        let path = self.wallpaper_dir().join(fname);
        if path.is_file() {
            let mime = if s.wallpaper_mime.trim().is_empty() {
                wallpaper_mime_for_ext(
                    path.extension().and_then(|e| e.to_str()).unwrap_or(""),
                )
                .to_string()
            } else {
                s.wallpaper_mime
            };
            Some((path, mime))
        } else {
            None
        }
    }

    fn apply_saved_wallpaper_meta(
        &self,
        fname: &str,
        ext: &str,
        mime: &str,
    ) -> BrowserSettings {
        let dir = self.wallpaper_dir();
        if let Ok(entries) = fs::read_dir(&dir) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.file_name().and_then(|n| n.to_str()) != Some(fname) {
                    let _ = fs::remove_file(p);
                }
            }
        }
        let mode = if is_video_wallpaper_ext(ext) {
            "video"
        } else {
            "image"
        };
        let mut next = self.settings();
        if next.wallpaper_mode == "preset" && next.wallpaper_dim == 0 {
            next.wallpaper_dim = 20;
        }
        next.wallpaper_mode = mode.to_string();
        next.wallpaper_file = fname.to_string();
        next.wallpaper_mime = mime.to_string();
        self.update_settings(next)
    }

    pub fn save_wallpaper_bytes(
        &self,
        ext_hint: &str,
        bytes: &[u8],
        mime_hint: Option<&str>,
    ) -> Result<BrowserSettings, String> {
        if bytes.is_empty() {
            return Err("Tệp hình nền trống".to_string());
        }
        let ext = normalize_wallpaper_ext(ext_hint, mime_hint)
            .ok_or_else(|| "Định dạng hình nền chưa hỗ trợ (hỗ trợ mp4, webm, ogg, mov, gif, png, jpg, webp, avif, svg)".to_string())?;
        let dir = self.wallpaper_dir();
        fs::create_dir_all(&dir).map_err(|e| format!("Không tạo được thư mục wallpapers: {e}"))?;
        let fname = format!("wp_{}.{}", now_epoch_ms(), ext);
        let dst = dir.join(&fname);
        fs::write(&dst, bytes).map_err(|e| format!("Không ghi được tệp hình nền: {e}"))?;
        let mime = mime_hint
            .filter(|m| !m.trim().is_empty() && *m != "application/octet-stream")
            .unwrap_or_else(|| wallpaper_mime_for_ext(&ext));
        Ok(self.apply_saved_wallpaper_meta(&fname, &ext, mime))
    }

    pub fn install_wallpaper_from_path(&self, src: &Path) -> Result<BrowserSettings, String> {
        if !src.is_file() {
            return Err("Không tìm thấy tệp hình nền đã chọn".to_string());
        }
        let ext_raw = src.extension().and_then(|e| e.to_str()).unwrap_or("");
        let ext = normalize_wallpaper_ext(ext_raw, None)
            .ok_or_else(|| "Định dạng tệp chưa hỗ trợ. Hãy chọn MP4, WebM, GIF, PNG, JPG, WebP hoặc SVG.".to_string())?;
        let dir = self.wallpaper_dir();
        fs::create_dir_all(&dir).map_err(|e| format!("Không tạo được thư mục wallpapers: {e}"))?;
        let fname = format!("wp_{}.{}", now_epoch_ms(), ext);
        let dst = dir.join(&fname);
        fs::copy(src, &dst).map_err(|e| format!("Không sao chép được hình nền: {e}"))?;
        let mime = wallpaper_mime_for_ext(&ext);
        Ok(self.apply_saved_wallpaper_meta(&fname, &ext, mime))
    }

    pub fn reset_wallpaper(&self) -> BrowserSettings {
        let dir = self.wallpaper_dir();
        if let Ok(entries) = fs::read_dir(&dir) {
            for ent in entries.flatten() {
                let _ = fs::remove_file(ent.path());
            }
        }
        let mut next = self.settings();
        next.wallpaper_mode = default_wallpaper_mode();
        next.wallpaper_preset = default_wallpaper_preset();
        next.wallpaper_url.clear();
        next.wallpaper_file.clear();
        next.wallpaper_mime.clear();
        next.wallpaper_dim = default_wallpaper_dim();
        next.wallpaper_blur = 0;
        self.update_settings(next)
    }
}

fn is_video_wallpaper_ext(ext: &str) -> bool {
    matches!(ext, "mp4" | "webm" | "ogg" | "ogv" | "mov" | "m4v")
}

fn normalize_wallpaper_ext(ext_hint: &str, mime_hint: Option<&str>) -> Option<String> {
    let clean = ext_hint
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    let cand = match clean.as_str() {
        "jpeg" => "jpg",
        other if matches!(
            other,
            "mp4" | "webm" | "ogg" | "ogv" | "mov" | "m4v" | "gif" | "png" | "jpg" | "webp" | "avif" | "svg"
        ) => other,
        _ => match mime_hint.unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "video/mp4" => "mp4",
            "video/webm" => "webm",
            "video/ogg" => "ogg",
            "video/quicktime" => "mov",
            "image/gif" => "gif",
            "image/png" => "png",
            "image/jpeg" | "image/jpg" => "jpg",
            "image/webp" => "webp",
            "image/avif" => "avif",
            "image/svg+xml" => "svg",
            _ => return None,
        },
    };
    Some(cand.to_string())
}

fn wallpaper_mime_for_ext(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogg" | "ogv" => "video/ogg",
        "mov" => "video/quicktime",
        "gif" => "image/gif",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// Strips common tracking/marketing query parameters while keeping functional parameters and URL fragments intact.
pub fn strip_tracking_params(raw: &str) -> String {
    let trimmed = raw.trim();
    let Ok(mut u) = url::Url::parse(trimmed) else {
        return trimmed.to_string();
    };
    if u.query().is_none() {
        return trimmed.to_string();
    }
    const BLOCKED_KEYS: &[&str] = &[
        "fbclid", "gclid", "dclid", "gbraid", "wbraid", "mc_cid", "mc_eid", "igshid",
        "si", "ref_src", "_hsenc", "_hsmi", "mkt_tok", "yclid", "spm",
    ];
    let kept: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| {
            let kl = k.to_ascii_lowercase();
            !kl.starts_with("utm_") && !BLOCKED_KEYS.contains(&kl.as_str())
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        u.set_query(None);
    } else {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in kept {
            ser.append_pair(&k, &v);
        }
        let q = ser.finish();
        u.set_query(Some(&q));
    }
    u.to_string()
}

fn detect_onedrive_sync_file() -> Option<PathBuf> {
    let od = std::env::var_os("OneDrive")
        .or_else(|| std::env::var_os("OneDriveConsumer"))
        .or_else(|| std::env::var_os("OneDriveCommercial"))
        .map(PathBuf::from)?;
    if od.exists() {
        Some(od.join("Apps").join("NanoBrowse").join("nano-browse-sync.json"))
    } else {
        None
    }
}

fn find_gh_cli_binary() -> Option<PathBuf> {
    let exe_name = if cfg!(target_os = "windows") { "gh.exe" } else { "gh" };
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let default_win = Path::new(r"C:\Program Files\GitHub CLI\gh.exe");
        if default_win.is_file() {
            return Some(default_win.to_path_buf());
        }
    }
    None
}

fn detect_gh_cli_available() -> bool {
    static GH_CLI_AVAIL: OnceLock<bool> = OnceLock::new();
    *GH_CLI_AVAIL.get_or_init(|| find_gh_cli_binary().is_some())
}

fn build_tls_agent(timeout_secs: u64) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build()
        .new_agent()
}

#[cfg(target_os = "windows")]
fn read_chromium_history_sqlite(hist_path: &Path) -> Result<Vec<(String, String, u64)>, String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
        fn GetProcAddress(hmodule: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
    }

    let tmp = std::env::temp_dir().join(format!("nb_hist_{}.db", now_epoch_ms()));
    fs::copy(hist_path, &tmp).map_err(|e| format!("Không sao chép được tệp History: {e}"))?;

    let res = (|| -> Result<Vec<(String, String, u64)>, String> {
        let dll_w: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
        let hmod = unsafe { LoadLibraryW(dll_w.as_ptr()) };
        if hmod.is_null() {
            return Err("Không nạp được winsqlite3.dll của Windows".to_string());
        }

        unsafe {
            let p_open = GetProcAddress(hmod, b"sqlite3_open_v2\0".as_ptr());
            let p_prep = GetProcAddress(hmod, b"sqlite3_prepare_v2\0".as_ptr());
            let p_step = GetProcAddress(hmod, b"sqlite3_step\0".as_ptr());
            let p_text = GetProcAddress(hmod, b"sqlite3_column_text\0".as_ptr());
            let p_i64 = GetProcAddress(hmod, b"sqlite3_column_int64\0".as_ptr());
            let p_fin = GetProcAddress(hmod, b"sqlite3_finalize\0".as_ptr());
            let p_close = GetProcAddress(hmod, b"sqlite3_close\0".as_ptr());
            if p_open.is_null()
                || p_prep.is_null()
                || p_step.is_null()
                || p_text.is_null()
                || p_i64.is_null()
                || p_fin.is_null()
                || p_close.is_null()
            {
                return Err("Thiếu hàm SQLite trong winsqlite3.dll".to_string());
            }

            let open_v2: extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int =
                std::mem::transmute(p_open);
            let prepare_v2: extern "C" fn(
                *mut c_void,
                *const c_char,
                c_int,
                *mut *mut c_void,
                *mut *const c_char,
            ) -> c_int = std::mem::transmute(p_prep);
            let step: extern "C" fn(*mut c_void) -> c_int = std::mem::transmute(p_step);
            let col_text: extern "C" fn(*mut c_void, c_int) -> *const u8 =
                std::mem::transmute(p_text);
            let col_i64: extern "C" fn(*mut c_void, c_int) -> i64 = std::mem::transmute(p_i64);
            let finalize: extern "C" fn(*mut c_void) -> c_int = std::mem::transmute(p_fin);
            let close: extern "C" fn(*mut c_void) -> c_int = std::mem::transmute(p_close);

            let c_path = CString::new(tmp.to_string_lossy().as_bytes())
                .map_err(|_| "Đường dẫn History chứa byte 0".to_string())?;
            let mut db: *mut c_void = std::ptr::null_mut();
            // SQLITE_OPEN_READONLY = 1
            if open_v2(c_path.as_ptr(), &mut db, 1, std::ptr::null()) != 0 || db.is_null() {
                return Err("Không mở được SQLite History".to_string());
            }

            let sql = CString::new(
                "SELECT url, title, last_visit_time FROM urls WHERE hidden = 0 ORDER BY last_visit_time DESC LIMIT 300",
            )
            .unwrap();
            let mut stmt: *mut c_void = std::ptr::null_mut();
            let mut rows = Vec::new();
            if prepare_v2(db, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) == 0
                && !stmt.is_null()
            {
                // SQLITE_ROW = 100
                while step(stmt) == 100 {
                    let u_ptr = col_text(stmt, 0);
                    let t_ptr = col_text(stmt, 1);
                    let webkit_us = col_i64(stmt, 2);
                    let url = if u_ptr.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(u_ptr as *const c_char)
                            .to_string_lossy()
                            .to_string()
                    };
                    let title = if t_ptr.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(t_ptr as *const c_char)
                            .to_string_lossy()
                            .to_string()
                    };
                    // Convert Chrome WebKit microseconds since 1601-01-01 to Unix ms since 1970-01-01
                    let unix_ms = if webkit_us > 11_644_473_600_000_000 {
                        ((webkit_us as u64) / 1000).saturating_sub(11_644_473_600_000)
                    } else {
                        now_epoch_ms()
                    };
                    if !url.is_empty() {
                        rows.push((url, title, unix_ms));
                    }
                }
                let _ = finalize(stmt);
            }
            let _ = close(db);
            Ok(rows)
        }
    })();

    let _ = fs::remove_file(&tmp);
    res
}

#[cfg(not(target_os = "windows"))]
fn read_chromium_history_sqlite(_hist_path: &Path) -> Result<Vec<(String, String, u64)>, String> {
    Ok(Vec::new())
}

enum CookieReadErr {
    Locked,
    Other,
}

fn extract_url_host(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    let rest = lower.split("://").nth(1).unwrap_or(&lower);
    let host_port = rest.split('/').next().unwrap_or("");
    host_port
        .split(':')
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_string()
}

pub fn collect_chromium_bookmarks_tree(val: &Value) -> Vec<(String, String, String)> {
    fn walk_node(node: &Value, folder: &str, out: &mut Vec<(String, String, String)>) {
        let kind = node["type"].as_str().unwrap_or("");
        if kind == "url" {
            if let Some(url) = node["url"].as_str() {
                if url.starts_with("http://") || url.starts_with("https://") {
                    let name = node["name"].as_str().unwrap_or(url).trim().to_string();
                    out.push((name, url.to_string(), folder.to_string()));
                }
            }
            return;
        }
        if let Some(children) = node["children"].as_array() {
            for ch in children {
                let ch_type = ch["type"].as_str().unwrap_or("");
                if ch_type == "folder" {
                    let sub_name = ch["name"].as_str().unwrap_or("").trim();
                    let next_folder = if sub_name.is_empty() {
                        folder.to_string()
                    } else if folder.is_empty() {
                        sub_name.to_string()
                    } else {
                        format!("{folder} / {sub_name}")
                    };
                    walk_node(ch, &next_folder, out);
                } else {
                    walk_node(ch, folder, out);
                }
            }
        }
    }

    let mut out = Vec::new();
    let Some(roots) = val["roots"].as_object() else {
        return out;
    };
    if let Some(bar) = roots.get("bookmark_bar") {
        walk_node(bar, "", &mut out);
    }
    if let Some(other) = roots.get("other") {
        walk_node(other, "Bookmark khác", &mut out);
    }
    if let Some(synced) = roots.get("synced") {
        walk_node(synced, "Di động", &mut out);
    }
    if let Some(custom_root) = roots.get("custom_root").and_then(|v| v.as_object()) {
        if let Some(user_root) = custom_root.get("userRoot") {
            walk_node(user_root, "Bookmark khác", &mut out);
        }
        if let Some(speed) = custom_root.get("speedDial") {
            walk_node(speed, "Quay số nhanh", &mut out);
        }
        if let Some(pin) = custom_root.get("pinboard") {
            walk_node(pin, "Pinboard", &mut out);
        }
        if let Some(unsorted) = custom_root.get("unsorted") {
            walk_node(unsorted, "Bookmark khác", &mut out);
        }
        // Explicitly ignore `trash` and `unsyncedPinboard`.
    }
    out
}

#[cfg(target_os = "windows")]
mod win_crypto {
    use super::*;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[repr(C)]
    struct BcryptAuthModeInfo {
        cb_size: u32,
        dw_info_version: u32,
        pb_nonce: *const u8,
        cb_nonce: u32,
        pb_auth_data: *const u8,
        cb_auth_data: u32,
        pb_tag: *mut u8,
        cb_tag: u32,
        pb_mac_context: *const u8,
        cb_mac_context: u32,
        cb_aad: u32,
        cb_data: u64,
        dw_flags: u32,
    }

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *const c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *const c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptOpenAlgorithmProvider(
            ph_algorithm: *mut *mut c_void,
            psz_alg_id: *const u16,
            psz_implementation: *const u16,
            dw_flags: u32,
        ) -> i32;
        fn BCryptSetProperty(
            h_object: *mut c_void,
            psz_property: *const u16,
            pb_input: *const u8,
            cb_input: u32,
            dw_flags: u32,
        ) -> i32;
        fn BCryptGenerateSymmetricKey(
            h_algorithm: *mut c_void,
            ph_key: *mut *mut c_void,
            pb_key_object: *mut u8,
            cb_key_object: u32,
            pb_secret: *const u8,
            cb_secret: u32,
            dw_flags: u32,
        ) -> i32;
        fn BCryptDecrypt(
            h_key: *mut c_void,
            pb_input: *const u8,
            cb_input: u32,
            p_padding_info: *mut c_void,
            pb_iv: *mut u8,
            cb_iv: u32,
            pb_output: *mut u8,
            cb_output: u32,
            pcb_result: *mut u32,
            dw_flags: u32,
        ) -> i32;
        fn BCryptDestroyKey(h_key: *mut c_void) -> i32;
        fn BCryptCloseAlgorithmProvider(h_algorithm: *mut c_void, dw_flags: u32) -> i32;
    }

    pub fn dpapi_protect(plain: &[u8]) -> Option<Vec<u8>> {
        if plain.is_empty() {
            return Some(Vec::new());
        }
        let mut buf = plain.to_vec();
        let in_blob = DataBlob {
            cb_data: buf.len() as u32,
            pb_data: buf.as_mut_ptr(),
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                0x1,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pb_data.is_null() {
            return None;
        }
        let res = unsafe {
            let s = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec();
            let _ = LocalFree(out_blob.pb_data as *mut c_void);
            s
        };
        Some(res)
    }

    pub fn dpapi_unprotect(cipher: &[u8]) -> Option<Vec<u8>> {
        if cipher.is_empty() {
            return Some(Vec::new());
        }
        let mut buf = cipher.to_vec();
        let in_blob = DataBlob {
            cb_data: buf.len() as u32,
            pb_data: buf.as_mut_ptr(),
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                0x1,
                &mut out_blob,
            )
        };
        if ok == 0 || out_blob.pb_data.is_null() {
            return None;
        }
        let res = unsafe {
            let s = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec();
            let _ = LocalFree(out_blob.pb_data as *mut c_void);
            s
        };
        Some(res)
    }

    pub fn aes_256_gcm_decrypt(key: &[u8], nonce: &[u8], ct: &[u8], tag: &[u8]) -> Option<Vec<u8>> {
        let alg_w: Vec<u16> = "AES\0".encode_utf16().collect();
        let prop_w: Vec<u16> = "ChainingMode\0".encode_utf16().collect();
        let gcm_w: Vec<u16> = "ChainingModeGCM\0".encode_utf16().collect();
        unsafe {
            let mut h_alg: *mut c_void = std::ptr::null_mut();
            if BCryptOpenAlgorithmProvider(&mut h_alg, alg_w.as_ptr(), std::ptr::null(), 0) != 0
                || h_alg.is_null()
            {
                return None;
            }
            let mode_bytes =
                std::slice::from_raw_parts(gcm_w.as_ptr() as *const u8, gcm_w.len() * 2);
            if BCryptSetProperty(
                h_alg,
                prop_w.as_ptr(),
                mode_bytes.as_ptr(),
                mode_bytes.len() as u32,
                0,
            ) != 0
            {
                let _ = BCryptCloseAlgorithmProvider(h_alg, 0);
                return None;
            }
            let mut h_key: *mut c_void = std::ptr::null_mut();
            if BCryptGenerateSymmetricKey(
                h_alg,
                &mut h_key,
                std::ptr::null_mut(),
                0,
                key.as_ptr(),
                key.len() as u32,
                0,
            ) != 0
                || h_key.is_null()
            {
                let _ = BCryptCloseAlgorithmProvider(h_alg, 0);
                return None;
            }
            let mut tag_buf = tag.to_vec();
            let mut auth = BcryptAuthModeInfo {
                cb_size: std::mem::size_of::<BcryptAuthModeInfo>() as u32,
                dw_info_version: 1,
                pb_nonce: nonce.as_ptr(),
                cb_nonce: nonce.len() as u32,
                pb_auth_data: std::ptr::null(),
                cb_auth_data: 0,
                pb_tag: tag_buf.as_mut_ptr(),
                cb_tag: tag_buf.len() as u32,
                pb_mac_context: std::ptr::null(),
                cb_mac_context: 0,
                cb_aad: 0,
                cb_data: 0,
                dw_flags: 0,
            };
            let mut plain = vec![0u8; ct.len()];
            let mut written: u32 = 0;
            let status = BCryptDecrypt(
                h_key,
                ct.as_ptr(),
                ct.len() as u32,
                &mut auth as *mut _ as *mut c_void,
                std::ptr::null_mut(),
                0,
                plain.as_mut_ptr(),
                plain.len() as u32,
                &mut written,
                0,
            );
            let _ = BCryptDestroyKey(h_key);
            let _ = BCryptCloseAlgorithmProvider(h_alg, 0);
            if status == 0 {
                plain.truncate(written as usize);
                Some(plain)
            } else {
                None
            }
        }
    }

    pub fn random_bytes(len: usize) -> Option<Vec<u8>> {
        if len == 0 {
            return Some(Vec::new());
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
            fn GetProcAddress(hmodule: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
        }
        unsafe {
            let dll_w: Vec<u16> = "bcrypt.dll\0".encode_utf16().collect();
            let hmod = LoadLibraryW(dll_w.as_ptr());
            if hmod.is_null() {
                return None;
            }
            let p_rand = GetProcAddress(hmod, b"BCryptGenRandom\0".as_ptr());
            if p_rand.is_null() {
                return None;
            }
            let gen_random: unsafe extern "system" fn(*mut c_void, *mut u8, u32, u32) -> i32 =
                std::mem::transmute(p_rand);
            let mut buf = vec![0u8; len];
            // BCRYPT_USE_SYSTEM_PREFERRED_RNG = 0x00000002
            if gen_random(std::ptr::null_mut(), buf.as_mut_ptr(), len as u32, 0x0000_0002) == 0 {
                Some(buf)
            } else {
                None
            }
        }
    }

    pub fn pbkdf2_sha256(passphrase: &[u8], salt: &[u8], iterations: u64) -> Option<[u8; 32]> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
            fn GetProcAddress(hmodule: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
        }
        let alg_w: Vec<u16> = "SHA256\0".encode_utf16().collect();
        unsafe {
            let dll_w: Vec<u16> = "bcrypt.dll\0".encode_utf16().collect();
            let hmod = LoadLibraryW(dll_w.as_ptr());
            if hmod.is_null() {
                return None;
            }
            let p_kdf = GetProcAddress(hmod, b"BCryptDeriveKeyPBKDF2\0".as_ptr());
            if p_kdf.is_null() {
                return None;
            }
            let derive_pbkdf2: unsafe extern "system" fn(
                *mut c_void,
                *const u8,
                u32,
                *const u8,
                u32,
                u64,
                *mut u8,
                u32,
                u32,
            ) -> i32 = std::mem::transmute(p_kdf);
            let mut h_alg: *mut c_void = std::ptr::null_mut();
            // BCRYPT_ALG_HANDLE_HMAC_FLAG = 0x00000008
            if BCryptOpenAlgorithmProvider(&mut h_alg, alg_w.as_ptr(), std::ptr::null(), 0x0000_0008)
                != 0
                || h_alg.is_null()
            {
                return None;
            }
            let mut out = [0u8; 32];
            let st = derive_pbkdf2(
                h_alg,
                passphrase.as_ptr(),
                passphrase.len() as u32,
                salt.as_ptr(),
                salt.len() as u32,
                iterations,
                out.as_mut_ptr(),
                32,
                0,
            );
            let _ = BCryptCloseAlgorithmProvider(h_alg, 0);
            if st == 0 {
                Some(out)
            } else {
                None
            }
        }
    }

    pub fn aes_256_gcm_encrypt(key: &[u8], nonce: &[u8], plain: &[u8]) -> Option<(Vec<u8>, [u8; 16])> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
            fn GetProcAddress(hmodule: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
        }
        let alg_w: Vec<u16> = "AES\0".encode_utf16().collect();
        let prop_w: Vec<u16> = "ChainingMode\0".encode_utf16().collect();
        let gcm_w: Vec<u16> = "ChainingModeGCM\0".encode_utf16().collect();
        unsafe {
            let dll_w: Vec<u16> = "bcrypt.dll\0".encode_utf16().collect();
            let hmod = LoadLibraryW(dll_w.as_ptr());
            if hmod.is_null() {
                return None;
            }
            let p_enc = GetProcAddress(hmod, b"BCryptEncrypt\0".as_ptr());
            if p_enc.is_null() {
                return None;
            }
            let bcrypt_encrypt: unsafe extern "system" fn(
                *mut c_void,
                *const u8,
                u32,
                *mut c_void,
                *mut u8,
                u32,
                *mut u8,
                u32,
                *mut u32,
                u32,
            ) -> i32 = std::mem::transmute(p_enc);
            let mut h_alg: *mut c_void = std::ptr::null_mut();
            if BCryptOpenAlgorithmProvider(&mut h_alg, alg_w.as_ptr(), std::ptr::null(), 0) != 0
                || h_alg.is_null()
            {
                return None;
            }
            let mode_bytes =
                std::slice::from_raw_parts(gcm_w.as_ptr() as *const u8, gcm_w.len() * 2);
            if BCryptSetProperty(
                h_alg,
                prop_w.as_ptr(),
                mode_bytes.as_ptr(),
                mode_bytes.len() as u32,
                0,
            ) != 0
            {
                let _ = BCryptCloseAlgorithmProvider(h_alg, 0);
                return None;
            }
            let mut h_key: *mut c_void = std::ptr::null_mut();
            if BCryptGenerateSymmetricKey(
                h_alg,
                &mut h_key,
                std::ptr::null_mut(),
                0,
                key.as_ptr(),
                key.len() as u32,
                0,
            ) != 0
                || h_key.is_null()
            {
                let _ = BCryptCloseAlgorithmProvider(h_alg, 0);
                return None;
            }
            let mut tag_buf = [0u8; 16];
            let mut auth = BcryptAuthModeInfo {
                cb_size: std::mem::size_of::<BcryptAuthModeInfo>() as u32,
                dw_info_version: 1,
                pb_nonce: nonce.as_ptr(),
                cb_nonce: nonce.len() as u32,
                pb_auth_data: std::ptr::null(),
                cb_auth_data: 0,
                pb_tag: tag_buf.as_mut_ptr(),
                cb_tag: tag_buf.len() as u32,
                pb_mac_context: std::ptr::null(),
                cb_mac_context: 0,
                cb_aad: 0,
                cb_data: 0,
                dw_flags: 0,
            };
            let mut ct = vec![0u8; plain.len().max(1)];
            let mut written: u32 = 0;
            let status = bcrypt_encrypt(
                h_key,
                plain.as_ptr(),
                plain.len() as u32,
                &mut auth as *mut _ as *mut c_void,
                std::ptr::null_mut(),
                0,
                ct.as_mut_ptr(),
                ct.len() as u32,
                &mut written,
                0,
            );
            let _ = BCryptDestroyKey(h_key);
            let _ = BCryptCloseAlgorithmProvider(h_alg, 0);
            if status == 0 {
                ct.truncate(written as usize);
                Some((ct, tag_buf))
            } else {
                None
            }
        }
    }
}

pub fn encrypt_e2ee_json(passphrase: &str, value: &Value) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        let pass = passphrase.as_bytes();
        let salt = win_crypto::random_bytes(16)
            .ok_or_else(|| "Không tạo được salt ngẫu nhiên.".to_string())?;
        let nonce = win_crypto::random_bytes(12)
            .ok_or_else(|| "Không tạo được nonce ngẫu nhiên.".to_string())?;
        const ITERS: u64 = 100_000;
        let key = win_crypto::pbkdf2_sha256(pass, &salt, ITERS)
            .ok_or_else(|| "Không dẫn xuất được khoá PBKDF2.".to_string())?;
        let plain = serde_json::to_vec(value).map_err(|e| e.to_string())?;
        let (ct, tag) = win_crypto::aes_256_gcm_encrypt(&key, &nonce, &plain)
            .ok_or_else(|| "Không mã hoá được AES-256-GCM.".to_string())?;
        Ok(json!({
            "v": 1,
            "kdf": "pbkdf2-sha256",
            "iter": ITERS,
            "salt": encode_base64(&salt),
            "nonce": encode_base64(&nonce),
            "ct": encode_base64(&ct),
            "tag": encode_base64(&tag),
        }))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (passphrase, value);
        Err("E2EE CNG chỉ hỗ trợ Windows.".to_string())
    }
}

pub fn decrypt_e2ee_json(passphrase: &str, env: &Value) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        let salt = decode_base64(env["salt"].as_str().unwrap_or(""))?;
        let nonce = decode_base64(env["nonce"].as_str().unwrap_or(""))?;
        let ct = decode_base64(env["ct"].as_str().unwrap_or(""))?;
        let tag = decode_base64(env["tag"].as_str().unwrap_or(""))?;
        let iters = env["iter"].as_u64().unwrap_or(100_000).clamp(10_000, 1_000_000);
        if salt.len() < 8 || nonce.len() != 12 || tag.len() != 16 {
            return Err("Gói dữ liệu E2EE không hợp lệ.".to_string());
        }
        let key = win_crypto::pbkdf2_sha256(passphrase.as_bytes(), &salt, iters)
            .ok_or_else(|| "Không dẫn xuất được khoá giải mã PBKDF2.".to_string())?;
        let plain = win_crypto::aes_256_gcm_decrypt(&key, &nonce, &ct, &tag)
            .ok_or_else(|| "Mật khẩu E2EE không đúng hoặc dữ liệu đã bị thay đổi.".to_string())?;
        serde_json::from_slice::<Value>(&plain).map_err(|e| format!("Lỗi đọc dữ liệu đã giải mã: {e}"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (passphrase, env);
        Err("E2EE CNG chỉ hỗ trợ Windows.".to_string())
    }
}

pub fn dpapi_encrypt(plain: &[u8]) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        win_crypto::dpapi_protect(plain).map(|b| encode_base64(&b))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = plain;
        None
    }
}

pub fn dpapi_decrypt(b64: &str) -> Option<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        let raw = decode_base64(b64).ok()?;
        win_crypto::dpapi_unprotect(&raw)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = b64;
        None
    }
}

#[cfg(target_os = "windows")]
fn read_chromium_master_key(prof_path: &Path) -> Option<Vec<u8>> {
    let ls = [Some(prof_path.join("Local State")), prof_path.parent().map(|d| d.join("Local State"))]
        .into_iter()
        .flatten()
        .find(|p| p.exists())?;
    let raw = fs::read_to_string(ls).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let b64 = val["os_crypt"]["encrypted_key"].as_str()?;
    let decoded = decode_base64(b64).ok()?;
    let without_prefix = decoded.strip_prefix(b"DPAPI")?;
    win_crypto::dpapi_unprotect(without_prefix)
}

#[cfg(not(target_os = "windows"))]
fn read_chromium_master_key(_prof_path: &Path) -> Option<Vec<u8>> {
    None
}

#[cfg(target_os = "windows")]
fn decrypt_chromium_blob(blob: &[u8], master_key: Option<&[u8]>) -> Result<Vec<u8>, &'static str> {
    if blob.is_empty() {
        return Ok(Vec::new());
    }
    if blob.starts_with(b"v20") {
        return Err("v20");
    }
    if (blob.starts_with(b"v10") || blob.starts_with(b"v11")) && blob.len() >= 31 {
        let key = master_key.ok_or("no_key")?;
        let nonce = &blob[3..15];
        let ct = &blob[15..blob.len() - 16];
        let tag = &blob[blob.len() - 16..];
        return win_crypto::aes_256_gcm_decrypt(key, nonce, ct, tag).ok_or("gcm_fail");
    }
    win_crypto::dpapi_unprotect(blob).ok_or("dpapi_fail")
}

#[cfg(target_os = "windows")]
fn read_chromium_logins_sqlite(
    db_path: &Path,
    master_key: Option<&[u8]>,
) -> Result<(Vec<(String, String, String)>, usize), String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
        fn GetProcAddress(hmodule: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
    }
    let tmp = std::env::temp_dir().join(format!("nb_login_{}.db", now_epoch_ms()));
    fs::copy(db_path, &tmp).map_err(|e| format!("Không đọc được Login Data: {e}"))?;

    let mut skipped_v20 = 0usize;
    let res = (|| -> Result<Vec<(String, String, String)>, String> {
        let dll_w: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
        let hmod = unsafe { LoadLibraryW(dll_w.as_ptr()) };
        if hmod.is_null() {
            return Err("Không nạp được winsqlite3.dll".to_string());
        }
        unsafe {
            let p_open = GetProcAddress(hmod, b"sqlite3_open_v2\0".as_ptr());
            let p_prep = GetProcAddress(hmod, b"sqlite3_prepare_v2\0".as_ptr());
            let p_step = GetProcAddress(hmod, b"sqlite3_step\0".as_ptr());
            let p_text = GetProcAddress(hmod, b"sqlite3_column_text\0".as_ptr());
            let p_blob = GetProcAddress(hmod, b"sqlite3_column_blob\0".as_ptr());
            let p_bytes = GetProcAddress(hmod, b"sqlite3_column_bytes\0".as_ptr());
            let p_fin = GetProcAddress(hmod, b"sqlite3_finalize\0".as_ptr());
            let p_close = GetProcAddress(hmod, b"sqlite3_close\0".as_ptr());
            if p_open.is_null()
                || p_prep.is_null()
                || p_step.is_null()
                || p_text.is_null()
                || p_blob.is_null()
                || p_bytes.is_null()
                || p_fin.is_null()
                || p_close.is_null()
            {
                return Err("Thiếu hàm SQLite trong winsqlite3.dll".to_string());
            }
            let open_v2: extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int =
                std::mem::transmute(p_open);
            let prepare_v2: extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int =
                std::mem::transmute(p_prep);
            let step: extern "C" fn(*mut c_void) -> c_int = std::mem::transmute(p_step);
            let col_text: extern "C" fn(*mut c_void, c_int) -> *const u8 = std::mem::transmute(p_text);
            let col_blob: extern "C" fn(*mut c_void, c_int) -> *const u8 = std::mem::transmute(p_blob);
            let col_bytes: extern "C" fn(*mut c_void, c_int) -> c_int = std::mem::transmute(p_bytes);
            let finalize: extern "C" fn(*mut c_void) -> c_int = std::mem::transmute(p_fin);
            let close: extern "C" fn(*mut c_void) -> c_int = std::mem::transmute(p_close);

            let c_path = CString::new(tmp.to_string_lossy().as_bytes())
                .map_err(|_| "Đường dẫn Login Data không hợp lệ".to_string())?;
            let mut db: *mut c_void = std::ptr::null_mut();
            if open_v2(c_path.as_ptr(), &mut db, 1, std::ptr::null()) != 0 || db.is_null() {
                return Err("Không mở được SQLite Login Data".to_string());
            }
            let sql = CString::new(
                "SELECT origin_url, username_value, password_value FROM logins WHERE blacklisted_by_user = 0 LIMIT 400",
            ).unwrap();
            let mut stmt: *mut c_void = std::ptr::null_mut();
            let mut rows = Vec::new();
            if prepare_v2(db, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) == 0
                && !stmt.is_null()
            {
                while step(stmt) == 100 {
                    let o_ptr = col_text(stmt, 0);
                    let u_ptr = col_text(stmt, 1);
                    let p_ptr = col_blob(stmt, 2);
                    let p_len = col_bytes(stmt, 2).max(0) as usize;
                    let origin = if o_ptr.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(o_ptr as *const c_char).to_string_lossy().to_string()
                    };
                    let user = if u_ptr.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(u_ptr as *const c_char).to_string_lossy().to_string()
                    };
                    let blob = if p_ptr.is_null() || p_len == 0 {
                        &[]
                    } else {
                        std::slice::from_raw_parts(p_ptr, p_len)
                    };
                    if origin.is_empty() || user.is_empty() || blob.is_empty() {
                        continue;
                    }
                    match decrypt_chromium_blob(blob, master_key) {
                        Ok(plain) => {
                            if let Ok(pw) = String::from_utf8(plain) {
                                if !pw.is_empty() {
                                    rows.push((origin, user, pw));
                                }
                            }
                        }
                        Err("v20") => skipped_v20 += 1,
                        Err(_) => {}
                    }
                }
                let _ = finalize(stmt);
            }
            let _ = close(db);
            Ok(rows)
        }
    })();

    let _ = fs::remove_file(&tmp);
    res.map(|r| (r, skipped_v20))
}

#[cfg(not(target_os = "windows"))]
fn read_chromium_logins_sqlite(
    _db_path: &Path,
    _master_key: Option<&[u8]>,
) -> Result<(Vec<(String, String, String)>, usize), String> {
    Ok((Vec::new(), 0))
}

#[cfg(target_os = "windows")]
fn read_chromium_cookies_sqlite(
    db_path: &Path,
    master_key: Option<&[u8]>,
) -> Result<(Vec<ImportedCookie>, usize), CookieReadErr> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
        fn GetProcAddress(hmodule: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
    }
    let tmp = std::env::temp_dir().join(format!("nb_ck_{}.db", now_epoch_ms()));
    if fs::copy(db_path, &tmp).is_err() {
        return Err(CookieReadErr::Locked);
    }

    let mut skipped_v20 = 0usize;
    let res = (|| -> Result<Vec<ImportedCookie>, String> {
        let dll_w: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
        let hmod = unsafe { LoadLibraryW(dll_w.as_ptr()) };
        if hmod.is_null() {
            return Err("no winsqlite3".to_string());
        }
        unsafe {
            let p_open = GetProcAddress(hmod, b"sqlite3_open_v2\0".as_ptr());
            let p_prep = GetProcAddress(hmod, b"sqlite3_prepare_v2\0".as_ptr());
            let p_step = GetProcAddress(hmod, b"sqlite3_step\0".as_ptr());
            let p_text = GetProcAddress(hmod, b"sqlite3_column_text\0".as_ptr());
            let p_blob = GetProcAddress(hmod, b"sqlite3_column_blob\0".as_ptr());
            let p_bytes = GetProcAddress(hmod, b"sqlite3_column_bytes\0".as_ptr());
            let p_i64 = GetProcAddress(hmod, b"sqlite3_column_int64\0".as_ptr());
            let p_fin = GetProcAddress(hmod, b"sqlite3_finalize\0".as_ptr());
            let p_close = GetProcAddress(hmod, b"sqlite3_close\0".as_ptr());
            if p_open.is_null()
                || p_prep.is_null()
                || p_step.is_null()
                || p_text.is_null()
                || p_blob.is_null()
                || p_bytes.is_null()
                || p_i64.is_null()
                || p_fin.is_null()
                || p_close.is_null()
            {
                return Err("missing sqlite exports".to_string());
            }
            let open_v2: extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int =
                std::mem::transmute(p_open);
            let prepare_v2: extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int =
                std::mem::transmute(p_prep);
            let step: extern "C" fn(*mut c_void) -> c_int = std::mem::transmute(p_step);
            let col_text: extern "C" fn(*mut c_void, c_int) -> *const u8 = std::mem::transmute(p_text);
            let col_blob: extern "C" fn(*mut c_void, c_int) -> *const u8 = std::mem::transmute(p_blob);
            let col_bytes: extern "C" fn(*mut c_void, c_int) -> c_int = std::mem::transmute(p_bytes);
            let col_i64: extern "C" fn(*mut c_void, c_int) -> i64 = std::mem::transmute(p_i64);
            let finalize: extern "C" fn(*mut c_void) -> c_int = std::mem::transmute(p_fin);
            let close: extern "C" fn(*mut c_void) -> c_int = std::mem::transmute(p_close);

            let c_path = CString::new(tmp.to_string_lossy().as_bytes()).map_err(|_| "bad path".to_string())?;
            let mut db: *mut c_void = std::ptr::null_mut();
            if open_v2(c_path.as_ptr(), &mut db, 1, std::ptr::null()) != 0 || db.is_null() {
                return Err("open failed".to_string());
            }

            let mut meta_ver: i64 = 0;
            let vsql = CString::new("SELECT value FROM meta WHERE key = 'version'").unwrap();
            let mut vstmt: *mut c_void = std::ptr::null_mut();
            if prepare_v2(db, vsql.as_ptr(), -1, &mut vstmt, std::ptr::null_mut()) == 0
                && !vstmt.is_null()
            {
                if step(vstmt) == 100 {
                    meta_ver = col_i64(vstmt, 0);
                }
                let _ = finalize(vstmt);
            }

            let sql = CString::new(
                "SELECT host_key, name, path, value, encrypted_value, is_secure, is_httponly, samesite, expires_utc FROM cookies ORDER BY last_access_utc DESC LIMIT 4000",
            ).unwrap();
            let mut stmt: *mut c_void = std::ptr::null_mut();
            let mut rows = Vec::new();
            if prepare_v2(db, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) == 0
                && !stmt.is_null()
            {
                while step(stmt) == 100 {
                    let h_ptr = col_text(stmt, 0);
                    let n_ptr = col_text(stmt, 1);
                    let p_ptr = col_text(stmt, 2);
                    let v_ptr = col_text(stmt, 3);
                    let e_ptr = col_blob(stmt, 4);
                    let e_len = col_bytes(stmt, 4).max(0) as usize;
                    let is_sec = col_i64(stmt, 5) != 0;
                    let is_http = col_i64(stmt, 6) != 0;
                    let ss_i = col_i64(stmt, 7);
                    let exp_us = col_i64(stmt, 8);

                    let domain = if h_ptr.is_null() { String::new() } else { CStr::from_ptr(h_ptr as *const c_char).to_string_lossy().to_string() };
                    let name = if n_ptr.is_null() { String::new() } else { CStr::from_ptr(n_ptr as *const c_char).to_string_lossy().to_string() };
                    let path = if p_ptr.is_null() { "/".to_string() } else { CStr::from_ptr(p_ptr as *const c_char).to_string_lossy().to_string() };
                    let plain_v = if v_ptr.is_null() { String::new() } else { CStr::from_ptr(v_ptr as *const c_char).to_string_lossy().to_string() };

                    if domain.is_empty() || name.is_empty() {
                        continue;
                    }
                    let val = if !plain_v.is_empty() {
                        plain_v
                    } else if !e_ptr.is_null() && e_len > 0 {
                        let blob = std::slice::from_raw_parts(e_ptr, e_len);
                        match decrypt_chromium_blob(blob, master_key) {
                            Ok(dec) => {
                                // Chrome/Chromium cookie DB v24+ prepends a 32-byte SHA-256 domain hash
                                let sliced = if meta_ver >= 24 && dec.len() >= 32 {
                                    &dec[32..]
                                } else {
                                    &dec[..]
                                };
                                match String::from_utf8(sliced.to_vec()) {
                                    Ok(s) => s,
                                    Err(_) => continue,
                                }
                            }
                            Err("v20") => {
                                skipped_v20 += 1;
                                continue;
                            }
                            Err(_) => continue,
                        }
                    } else {
                        continue;
                    };

                    let same_site = match ss_i {
                        0 if is_sec => "None".to_string(),
                        1 => "Lax".to_string(),
                        2 => "Strict".to_string(),
                        _ => String::new(),
                    };
                    let expires = if exp_us > 11_644_473_600_000_000 {
                        ((exp_us - 11_644_473_600_000_000) as f64) / 1_000_000.0
                    } else {
                        0.0
                    };
                    let now_s = (now_epoch_ms() / 1000) as f64;
                    if expires > 0.0 && expires < now_s {
                        continue;
                    }
                    rows.push(ImportedCookie {
                        name,
                        value: val,
                        domain,
                        path,
                        secure: is_sec,
                        http_only: is_http,
                        same_site,
                        expires,
                    });
                }
                let _ = finalize(stmt);
            }
            let _ = close(db);
            Ok(rows)
        }
    })();

    let _ = fs::remove_file(&tmp);
    res.map(|r| (r, skipped_v20)).map_err(|_| CookieReadErr::Other)
}

#[cfg(not(target_os = "windows"))]
fn read_chromium_cookies_sqlite(
    _db_path: &Path,
    _master_key: Option<&[u8]>,
) -> Result<(Vec<ImportedCookie>, usize), CookieReadErr> {
    Ok((Vec::new(), 0))
}

fn dedup_saved_logins(records: Vec<SavedLoginRecord>) -> Vec<SavedLoginRecord> {
    let mut out: Vec<SavedLoginRecord> = Vec::with_capacity(records.len());
    for rec in records {
        let host = extract_url_host(&rec.origin);
        let user_l = rec.username.to_ascii_lowercase();
        if let Some(pos) = out.iter().position(|x| {
            (!host.is_empty() && extract_url_host(&x.origin) == host || x.origin == rec.origin)
                && x.username.to_ascii_lowercase() == user_l
        }) {
            if rec.updated_ms >= out[pos].updated_ms {
                out[pos] = rec;
            }
        } else {
            out.push(rec);
        }
    }
    out
}

fn infer_browser_meta(prof_path: &Path) -> (String, &'static str) {
    let s = prof_path.to_string_lossy().to_ascii_lowercase();
    if s.contains("opera gx") {
        ("Opera GX".to_string(), "opera.exe")
    } else if s.contains("opera") {
        ("Opera".to_string(), "opera.exe")
    } else if s.contains("chrome") {
        ("Google Chrome".to_string(), "chrome.exe")
    } else if s.contains("edge") {
        ("Microsoft Edge".to_string(), "msedge.exe")
    } else if s.contains("coccoc") {
        ("Cốc Cốc".to_string(), "browser.exe")
    } else if s.contains("brave") {
        ("Brave".to_string(), "brave.exe")
    } else {
        ("Trình duyệt khác".to_string(), "")
    }
}

fn close_browser_to_unlock_cookies(cookie_db: &Path, proc_exe: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let probe = std::env::temp_dir().join(format!("nb_ck_probe_{}.db", now_epoch_ms()));
        let can_copy = |p: &Path| fs::copy(p, &probe).map(|_| { let _ = fs::remove_file(&probe); }).is_ok();
        if can_copy(cookie_db) {
            return;
        }
        let _ = Command::new("taskkill.exe")
            .args(["/IM", proc_exe])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        for step in 0..10 {
            std::thread::sleep(Duration::from_millis(250));
            if can_copy(cookie_db) {
                return;
            }
            if step == 4 {
                let _ = Command::new("taskkill.exe")
                    .args(["/F", "/IM", proc_exe])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (cookie_db, proc_exe);
    }
}

/// Encodes raw bytes as RFC 4648 Base64 without line breaks.
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        out.push(if chunk.len() > 1 { TABLE[((b1 & 0x0F) << 2) | (b2 >> 6)] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[b2 & 0x3F] as char } else { '=' });
    }
    out
}

/// Decodes an RFC 4648 Base64 string (tolerating whitespace/newlines) into raw bytes.
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err("Ký tự Base64 không hợp lệ".to_string()),
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

/// Reads PNG `(width, height)` from the `IHDR` chunk if valid.
pub fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        (w, h)
    } else {
        (0, 0)
    }
}

/// Writes WebView2 Chromium `EBWebView/Local State` DoH & GPU preferences prior to WebContext creation.
pub fn apply_webview_local_state(profile_root: &Path, settings: &BrowserSettings) {
    let eb_dir = profile_root.join("EBWebView");
    let _ = fs::create_dir_all(&eb_dir);
    let local_state_path = eb_dir.join("Local State");

    let mut root_obj: Map<String, Value> = fs::read_to_string(&local_state_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let doh_mode = if settings.doh_enabled { "secure" } else { "off" };
    let doh_templates = if settings.doh_enabled {
        settings.resolved_doh_template()
    } else {
        String::new()
    };

    root_obj.insert(
        "dns_over_https".to_string(),
        json!({
            "mode": doh_mode,
            "templates": doh_templates,
        }),
    );
    root_obj.insert(
        "async_dns".to_string(),
        json!({
            "enabled": settings.doh_enabled,
        }),
    );
    root_obj.insert(
        "hardware_acceleration_mode".to_string(),
        json!({
            "enabled": settings.hardware_accel,
        }),
    );

    if let Ok(serialized) = serde_json::to_string(&Value::Object(root_obj)) {
        let tmp = eb_dir.join("Local State.tmp");
        if fs::write(&tmp, serialized.as_bytes()).is_ok() {
            if fs::rename(&tmp, &local_state_path).is_err() {
                let _ = fs::write(&local_state_path, serialized.as_bytes());
                let _ = fs::remove_file(&tmp);
            }
        }
    }
}

/// Performs a live RFC 8484 DNS-over-HTTPS query (`A cloudflare.com`) and measures TLS+DNS roundtrip latency.
pub fn test_doh_resolver(template_url: &str) -> DohTestResult {
    let endpoint = template_url.trim().replace("{?dns}", "");
    if !endpoint.starts_with("https://") {
        return DohTestResult {
            ok: false,
            endpoint,
            latency_ms: 0,
            resolved_ips: Vec::new(),
            status_code: 0,
            error: Some("URL truy vấn DoH phải bắt đầu bằng https://".to_string()),
        };
    }

    // Use direct IP-literal query URL when testing built-in providers so poisoned OS DNS never stalls the probe.
    let target_url = if endpoint.contains("security.cloudflare-dns.com") {
        "https://1.1.1.2/dns-query"
    } else if endpoint.contains("family.cloudflare-dns.com") {
        "https://1.1.1.3/dns-query"
    } else if endpoint.contains("cloudflare-dns.com") {
        "https://1.1.1.1/dns-query"
    } else if endpoint.contains("dns.google") {
        "https://8.8.8.8/dns-query"
    } else if endpoint.contains("dns.quad9.net") {
        "https://9.9.9.9/dns-query"
    } else if endpoint.contains("adguard-dns.com") {
        "https://94.140.14.14/dns-query"
    } else {
        endpoint.as_str()
    };

    // Standard RFC 1035 wire-format DNS query for `cloudflare.com` IN A
    let query_pkt: &[u8] = &[
        0xAB, 0xCD, // ID
        0x01, 0x00, // Standard query + RD=1
        0x00, 0x01, // QDCOUNT = 1
        0x00, 0x00, // ANCOUNT = 0
        0x00, 0x00, // NSCOUNT = 0
        0x00, 0x00, // ARCOUNT = 0
        10, b'c', b'l', b'o', b'u', b'd', b'f', b'l', b'a', b'r', b'e', 3, b'c', b'o', b'm', 0,
        0x00, 0x01, // QTYPE = A (1)
        0x00, 0x01, // QCLASS = IN (1)
    ];

    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let agent = Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(6)))
        .build()
        .new_agent();

    let t0 = Instant::now();
    let resp = agent
        .post(target_url)
        .header("Content-Type", "application/dns-message")
        .header("Accept", "application/dns-message")
        .send(query_pkt);

    match resp {
        Ok(mut r) => {
            let status = r.status().as_u16();
            let mut buf = Vec::with_capacity(512);
            let _ = r.body_mut().as_reader().take(4096).read_to_end(&mut buf);
            let latency_ms = t0.elapsed().as_millis() as u64;
            if status != 200 || buf.len() < 12 {
                return DohTestResult {
                    ok: false,
                    endpoint,
                    latency_ms,
                    resolved_ips: Vec::new(),
                    status_code: status,
                    error: Some(format!("Máy chủ DoH trả về HTTP {status}")),
                };
            }
            let rcode = buf[3] & 0x0F;
            let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
            let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
            let ips = parse_dns_a_records(&buf, qdcount, ancount);
            DohTestResult {
                ok: rcode == 0 && !ips.is_empty(),
                endpoint,
                latency_ms,
                resolved_ips: ips,
                status_code: status,
                error: if rcode != 0 {
                    Some(format!("DNS RCODE = {rcode}"))
                } else {
                    None
                },
            }
        }
        Err(e) => DohTestResult {
            ok: false,
            endpoint,
            latency_ms: t0.elapsed().as_millis() as u64,
            resolved_ips: Vec::new(),
            status_code: 0,
            error: Some(format!("Không kết nối được tới máy chủ DoH: {e}")),
        },
    }
}

fn skip_dns_name(pkt: &[u8], mut offset: usize) -> Option<usize> {
    let mut jumps = 0;
    while offset < pkt.len() {
        let len = pkt[offset];
        if len == 0 {
            return Some(offset + 1);
        }
        if (len & 0xC0) == 0xC0 {
            return if offset + 2 <= pkt.len() {
                Some(offset + 2)
            } else {
                None
            };
        }
        offset += 1 + (len as usize);
        jumps += 1;
        if jumps > 64 {
            return None;
        }
    }
    None
}

fn parse_dns_a_records(pkt: &[u8], qdcount: usize, ancount: usize) -> Vec<String> {
    let mut ips = Vec::new();
    let mut off = 12usize;
    for _ in 0..qdcount {
        let Some(next) = skip_dns_name(pkt, off) else {
            return ips;
        };
        if next + 4 > pkt.len() {
            return ips;
        }
        off = next + 4;
    }
    for _ in 0..ancount {
        let Some(next) = skip_dns_name(pkt, off) else {
            break;
        };
        if next + 10 > pkt.len() {
            break;
        }
        let rtype = u16::from_be_bytes([pkt[next], pkt[next + 1]]);
        let rdlen = u16::from_be_bytes([pkt[next + 8], pkt[next + 9]]) as usize;
        let rdata_start = next + 10;
        let rdata_end = rdata_start + rdlen;
        if rdata_end > pkt.len() {
            break;
        }
        if rtype == 1 && rdlen == 4 {
            ips.push(format!(
                "{}.{}.{}.{}",
                pkt[rdata_start],
                pkt[rdata_start + 1],
                pkt[rdata_start + 2],
                pkt[rdata_start + 3]
            ));
        }
        off = rdata_end;
    }
    ips
}

fn normalize_ext_path_key(p: &str) -> String {
    p.trim().replace('\\', "/").to_ascii_lowercase()
}

#[cfg(target_os = "windows")]
fn sha256_digest(data: &[u8]) -> Option<[u8; 32]> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptOpenAlgorithmProvider(
            ph_algorithm: *mut *mut c_void,
            psz_alg_id: *const u16,
            psz_implementation: *const u16,
            dw_flags: u32,
        ) -> i32;
        fn BCryptCreateHash(
            h_algorithm: *mut c_void,
            ph_hash: *mut *mut c_void,
            pb_hash_object: *mut u8,
            cb_hash_object: u32,
            pb_secret: *const u8,
            cb_secret: u32,
            dw_flags: u32,
        ) -> i32;
        fn BCryptHashData(
            h_hash: *mut c_void,
            pb_input: *const u8,
            cb_input: u32,
            dw_flags: u32,
        ) -> i32;
        fn BCryptFinishHash(
            h_hash: *mut c_void,
            pb_output: *mut u8,
            cb_output: u32,
            dw_flags: u32,
        ) -> i32;
        fn BCryptDestroyHash(h_hash: *mut c_void) -> i32;
        fn BCryptCloseAlgorithmProvider(h_algorithm: *mut c_void, dw_flags: u32) -> i32;
    }

    let alg_w: Vec<u16> = "SHA256\0".encode_utf16().collect();
    unsafe {
        let mut h_alg: *mut c_void = std::ptr::null_mut();
        if BCryptOpenAlgorithmProvider(&mut h_alg, alg_w.as_ptr(), std::ptr::null(), 0) != 0
            || h_alg.is_null()
        {
            return None;
        }
        let mut h_hash: *mut c_void = std::ptr::null_mut();
        let mut out = [0u8; 32];
        let ok = BCryptCreateHash(
            h_alg,
            &mut h_hash,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            0,
            0,
        ) == 0
            && !h_hash.is_null()
            && BCryptHashData(h_hash, data.as_ptr(), data.len() as u32, 0) == 0
            && BCryptFinishHash(h_hash, out.as_mut_ptr(), 32, 0) == 0;
        if !h_hash.is_null() {
            let _ = BCryptDestroyHash(h_hash);
        }
        let _ = BCryptCloseAlgorithmProvider(h_alg, 0);
        ok.then_some(out)
    }
}

#[cfg(not(target_os = "windows"))]
fn sha256_digest(_data: &[u8]) -> Option<[u8; 32]> {
    None
}

fn read_pb_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() && shift < 64 {
        let b = buf[*pos];
        *pos += 1;
        val |= ((b & 0x7f) as u64) << shift;
        if (b & 0x80) == 0 {
            return Some(val);
        }
        shift += 7;
    }
    None
}

fn read_pb_bytes<'a>(buf: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let len = read_pb_varint(buf, pos)? as usize;
    let end = pos.checked_add(len)?;
    if end > buf.len() {
        return None;
    }
    let slice = &buf[*pos..end];
    *pos = end;
    Some(slice)
}

fn skip_pb_field(buf: &[u8], pos: &mut usize, wire_type: u64) -> Option<()> {
    match wire_type {
        0 => {
            read_pb_varint(buf, pos)?;
            Some(())
        }
        1 => {
            *pos = pos.checked_add(8)?;
            (*pos <= buf.len()).then_some(())
        }
        2 => {
            read_pb_bytes(buf, pos)?;
            Some(())
        }
        5 => {
            *pos = pos.checked_add(4)?;
            (*pos <= buf.len()).then_some(())
        }
        _ => None,
    }
}

/// Extracts the developer's DER SubjectPublicKeyInfo (base64) from a CRX2 or CRX3 header
/// so unpacked extensions retain their authentic Chrome Web Store extension ID.
pub fn extract_crx_public_key_b64(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 16 || !bytes.starts_with(b"Cr24") {
        return None;
    }
    let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if ver == 2 {
        let pub_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        let end = 16usize.checked_add(pub_len)?;
        if end <= bytes.len() && pub_len > 0 {
            return Some(encode_base64(&bytes[16..end]));
        }
        return None;
    }
    if ver != 3 {
        return None;
    }
    let hdr_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    let hdr_end = 12usize.checked_add(hdr_len)?;
    if hdr_end > bytes.len() {
        return None;
    }
    let hdr = &bytes[12..hdr_end];
    let mut pos = 0usize;
    let mut pubkeys: Vec<&[u8]> = Vec::new();
    let mut target_crx_id: Option<&[u8]> = None;

    while pos < hdr.len() {
        let Some(tag) = read_pb_varint(hdr, &mut pos) else {
            break;
        };
        let field_num = tag >> 3;
        let wire_type = tag & 7;
        if wire_type == 2 && matches!(field_num, 2 | 3) {
            if let Some(sub) = read_pb_bytes(hdr, &mut pos) {
                let mut sp = 0usize;
                while sp < sub.len() {
                    let Some(st) = read_pb_varint(sub, &mut sp) else {
                        break;
                    };
                    let sfn = st >> 3;
                    let swt = st & 7;
                    if sfn == 1 && swt == 2 {
                        if let Some(pk) = read_pb_bytes(sub, &mut sp) {
                            if !pk.is_empty() {
                                pubkeys.push(pk);
                            }
                        }
                    } else if skip_pb_field(sub, &mut sp, swt).is_none() {
                        break;
                    }
                }
            }
        } else if wire_type == 2 && field_num == 10000 {
            if let Some(sub) = read_pb_bytes(hdr, &mut pos) {
                let mut sp = 0usize;
                while sp < sub.len() {
                    let Some(st) = read_pb_varint(sub, &mut sp) else {
                        break;
                    };
                    let sfn = st >> 3;
                    let swt = st & 7;
                    if sfn == 1 && swt == 2 {
                        if let Some(cid) = read_pb_bytes(sub, &mut sp) {
                            if cid.len() == 16 {
                                target_crx_id = Some(cid);
                            }
                        }
                    } else if skip_pb_field(sub, &mut sp, swt).is_none() {
                        break;
                    }
                }
            }
        } else if skip_pb_field(hdr, &mut pos, wire_type).is_none() {
            break;
        }
    }

    if let Some(cid) = target_crx_id {
        for pk in &pubkeys {
            if let Some(digest) = sha256_digest(pk) {
                if &digest[..16] == cid {
                    return Some(encode_base64(pk));
                }
            }
        }
    }
    pubkeys.last().map(|pk| encode_base64(pk))
}

pub fn strip_crx_header(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.len() < 16 {
        return Err("Tệp .crx quá ngắn hoặc bị hỏng.".to_string());
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return Ok(bytes);
    }
    if !bytes.starts_with(b"Cr24") {
        return Err("Định dạng .crx không hợp lệ (thiếu chữ ký Cr24).".to_string());
    }
    let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let zip_start = match ver {
        3 => {
            let hdr_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            12usize.checked_add(hdr_len).ok_or_else(|| "CRX3 header overflow".to_string())?
        }
        2 => {
            let pub_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            let sig_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
            16usize
                .checked_add(pub_len)
                .and_then(|v| v.checked_add(sig_len))
                .ok_or_else(|| "CRX2 header overflow".to_string())?
        }
        _ => return Err(format!("Không hỗ trợ phiên bản CRX v{ver}")),
    };
    if zip_start + 4 > bytes.len() || !bytes[zip_start..].starts_with(b"PK\x03\x04") {
        return Err("Không tìm thấy dữ liệu ZIP bên trong tệp .crx.".to_string());
    }
    Ok(&bytes[zip_start..])
}

fn extract_zip_archive(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Không tạo được thư mục giải nén tiện ích: {e}"))?;
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let tar_out = Command::new("tar.exe")
            .args([
                "-xf",
                &zip_path.to_string_lossy(),
                "-C",
                &dest_dir.to_string_lossy(),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if tar_out.as_ref().is_ok_and(|o| o.status.success()) {
            return Ok(());
        }
        let zip_s = zip_path.to_string_lossy().replace('\'', "''");
        let dst_s = dest_dir.to_string_lossy().replace('\'', "''");
        let ps = format!("Expand-Archive -LiteralPath '{zip_s}' -DestinationPath '{dst_s}' -Force");
        let ps_out = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Không chạy được giải nén ZIP: {e}"))?;
        if ps_out.status.success() {
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&ps_out.stderr).trim().to_string();
            Err(if err.is_empty() {
                "Giải nén tệp tiện ích thất bại.".to_string()
            } else {
                err
            })
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (zip_path, dest_dir);
        Err("Chỉ hỗ trợ giải nén extension trên Windows".to_string())
    }
}

fn find_nested_manifest_dir(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_dir() && p.join("manifest.json").is_file() {
            return Some(p);
        }
    }
    None
}

fn resolve_ext_locale_msg(dir: &Path, default_locale: &str, raw: &str) -> String {
    let trimmed = raw.trim();
    if !(trimmed.starts_with("__MSG_") && trimmed.ends_with("__")) {
        return trimmed.to_string();
    }
    let key = &trimmed[6..trimmed.len() - 2];
    let mut locales: Vec<&str> = Vec::new();
    if !default_locale.trim().is_empty() {
        locales.push(default_locale.trim());
    }
    for cand in ["en", "en_US", "vi"] {
        if !locales.contains(&cand) {
            locales.push(cand);
        }
    }
    for loc in locales {
        let msg_path = dir.join("_locales").join(loc).join("messages.json");
        if let Ok(raw_msg) = fs::read_to_string(&msg_path) {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw_msg) {
                if let Some(m) = map
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .and_then(|(_, v)| v["message"].as_str())
                {
                    if !m.trim().is_empty() {
                        return m.trim().to_string();
                    }
                }
            }
        }
    }
    trimmed.to_string()
}

fn pick_manifest_icon_rel(dir: &Path, val: &Value) -> String {
    let check = |raw: &str| -> Option<String> {
        let clean = raw.trim().trim_start_matches('/').replace('\\', "/");
        if clean.is_empty() || clean.contains("..") {
            return None;
        }
        dir.join(&clean).is_file().then_some(clean)
    };
    let from_field = |node: &Value, sizes: &[&str]| -> Option<String> {
        if let Some(s) = node.as_str() {
            return check(s);
        }
        if let Some(obj) = node.as_object() {
            for sz in sizes {
                if let Some(s) = obj.get(*sz).and_then(|v| v.as_str()) {
                    if let Some(ok) = check(s) {
                        return Some(ok);
                    }
                }
            }
            for v in obj.values() {
                if let Some(s) = v.as_str() {
                    if let Some(ok) = check(s) {
                        return Some(ok);
                    }
                }
            }
        }
        None
    };

    from_field(&val["action"]["default_icon"], &["32", "48", "24", "20", "64", "16", "128"])
        .or_else(|| {
            from_field(
                &val["browser_action"]["default_icon"],
                &["32", "48", "24", "20", "64", "16", "128"],
            )
        })
        .or_else(|| from_field(&val["icons"], &["32", "48", "64", "128", "16"]))
        .unwrap_or_default()
}

pub fn read_extension_manifest_meta(dir: &Path) -> Result<InstalledExtension, String> {
    let mf_path = dir.join("manifest.json");
    if !mf_path.is_file() {
        return Err("Thư mục tiện ích thiếu tệp manifest.json.".to_string());
    }
    let raw = fs::read_to_string(&mf_path)
        .map_err(|e| format!("Không đọc được manifest.json: {e}"))?;
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("manifest.json không hợp lệ: {e}"))?;
    let def_loc = val["default_locale"].as_str().unwrap_or("en");
    let raw_name = val["name"].as_str().unwrap_or("Unnamed Extension");
    let name = resolve_ext_locale_msg(dir, def_loc, raw_name);
    let raw_desc = val["description"].as_str().unwrap_or("");
    let description = resolve_ext_locale_msg(dir, def_loc, raw_desc);
    let version = val["version"].as_str().unwrap_or("1.0").to_string();
    let manifest_version = val["manifest_version"].as_u64().unwrap_or(3) as u32;
    let popup_path = val["action"]["default_popup"]
        .as_str()
        .or_else(|| val["browser_action"]["default_popup"].as_str())
        .or_else(|| val["page_action"]["default_popup"].as_str())
        .unwrap_or("")
        .trim_start_matches('/')
        .to_string();
    let options_path = val["options_ui"]["page"]
        .as_str()
        .or_else(|| val["options_page"].as_str())
        .unwrap_or("")
        .trim_start_matches('/')
        .to_string();
    let icon_rel_path = pick_manifest_icon_rel(dir, &val);
    let canon = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut clean_path = canon.to_string_lossy().to_string();
    if let Some(stripped) = clean_path.strip_prefix(r"\\?\") {
        clean_path = stripped.to_string();
    }
    Ok(InstalledExtension {
        id: format!("pending_{}", now_epoch_ms()),
        name,
        version,
        description,
        manifest_version,
        path: clean_path,
        enabled: true,
        pinned: true,
        icon_rel_path,
        popup_path,
        options_path,
        installed_ms: now_epoch_ms(),
    })
}

#[cfg(target_os = "windows")]
const EMBEDDED_APP_ICO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/nano-browse.ico"));

#[cfg(target_os = "windows")]
fn fnv1a_32_hex(bytes: &[u8]) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("{h:08x}")
}

/// Writes a content-hashed standalone `.ico` beside `exe_path` so Windows 11 Explorer/Taskbar never serves a stale icon cache.
#[cfg(target_os = "windows")]
pub fn ensure_installed_icon_file(exe_path: &Path) -> String {
    let hash = fnv1a_32_hex(EMBEDDED_APP_ICO);
    let fname = format!("nano-browse-{hash}.ico");
    let target_dir = match exe_path.parent() {
        Some(d) if !d.join(".git").exists() => d.to_path_buf(),
        _ => default_app_data_dir(),
    };
    let _ = fs::create_dir_all(&target_dir);
    let ico_path = target_dir.join(&fname);
    let need_write = fs::metadata(&ico_path)
        .map(|m| m.len() != EMBEDDED_APP_ICO.len() as u64)
        .unwrap_or(true);
    if !need_write || fs::write(&ico_path, EMBEDDED_APP_ICO).is_ok() {
        if let Ok(rd) = fs::read_dir(&target_dir) {
            for ent in rd.flatten() {
                let n = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if n.starts_with("nano-browse-") && n.ends_with(".ico") && n != fname {
                    let _ = fs::remove_file(ent.path());
                }
            }
        }
        return format!("{},0", ico_path.display());
    }
    format!("{},0", exe_path.display())
}

/// Creates `.lnk` application shortcuts for NanoBrowse on the Windows Desktop & Start Menu.
pub fn create_windows_shortcuts(exe_path: &Path) -> Result<Vec<String>, String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = exe_path;
        return Err("Chỉ hỗ trợ Windows".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let exe_s = exe_path.to_string_lossy().replace('\'', "''");
        let ico_s = ensure_installed_icon_file(exe_path).replace('\'', "''");
        let work_s = exe_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_string_lossy()
            .replace('\'', "''");
        let ps = format!(
            "$ws = New-Object -ComObject WScript.Shell; \
             $dirs = @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs')); \
             $made = @(); \
             foreach ($d in $dirs) {{ \
               if ($d -and (Test-Path $d)) {{ \
                 $lnkPath = Join-Path $d 'NanoBrowse.lnk'; \
                 $s = $ws.CreateShortcut($lnkPath); \
                 $s.TargetPath = '{exe_s}'; \
                 $s.WorkingDirectory = '{work_s}'; \
                 $s.IconLocation = '{ico_s}'; \
                 $s.Description = 'NanoBrowse Ultra-Light Browser'; \
                 $s.Save(); \
                 $made += $lnkPath; \
               }} \
             }}; \
             $tbPin = Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar\\NanoBrowse.lnk'; \
             if (Test-Path $tbPin) {{ \
               $s2 = $ws.CreateShortcut($tbPin); \
               $s2.TargetPath = '{exe_s}'; \
               $s2.IconLocation = '{ico_s}'; \
               $s2.Save(); \
             }}; \
             Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class NbShellIcon {{ [DllImport(\"shell32.dll\", CharSet=CharSet.Unicode)] public static extern void SHChangeNotify(int ev, uint flags, IntPtr i1, IntPtr i2); }}' -ErrorAction SilentlyContinue; \
             try {{ [NbShellIcon]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero); }} catch {{}}; \
             $made -join '|'"
        );
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Không chạy được PowerShell tạo shortcut: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let paths: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .trim()
            .split('|')
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect();
        Ok(paths)
    }
}

/// Registers NanoBrowse in `HKCU` for HTTP/HTTPS & document associations (zero UAC) and opens Default Apps.
pub fn register_windows_default_browser(exe_path: &Path) -> Result<(), String> {
    register_windows_default_browser_internal(exe_path, true)
}

fn register_windows_default_browser_internal(exe_path: &Path, open_settings: bool) -> Result<(), String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (exe_path, open_settings);
        return Err("Chỉ hỗ trợ Windows".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let exe_s = exe_path.to_string_lossy().replace('\'', "''");
        let cmd_val = format!("\"{}\" \"%1\"", exe_s);
        let ico_val = ensure_installed_icon_file(exe_path).replace('\'', "''");
        let ps = format!(
            "$ErrorActionPreference='Stop'; \
             $cmd = '{cmd_val}'; $ico = '{ico_val}'; \
             New-Item -Path 'HKCU:\\Software\\Classes\\NanoBrowseHTML\\DefaultIcon' -Force | Out-Null; \
             Set-ItemProperty -Path 'HKCU:\\Software\\Classes\\NanoBrowseHTML' -Name '(Default)' -Value 'NanoBrowse Document'; \
             Set-ItemProperty -Path 'HKCU:\\Software\\Classes\\NanoBrowseHTML\\DefaultIcon' -Name '(Default)' -Value $ico; \
             New-Item -Path 'HKCU:\\Software\\Classes\\NanoBrowseHTML\\shell\\open\\command' -Force | Out-Null; \
             Set-ItemProperty -Path 'HKCU:\\Software\\Classes\\NanoBrowseHTML\\shell\\open\\command' -Name '(Default)' -Value $cmd; \
             $cap = 'HKCU:\\Software\\Clients\\StartMenuInternet\\NanoBrowse\\Capabilities'; \
             New-Item -Path \"$cap\\URLAssociations\" -Force | Out-Null; \
             New-Item -Path \"$cap\\FileAssociations\" -Force | Out-Null; \
             Set-ItemProperty -Path 'HKCU:\\Software\\Clients\\StartMenuInternet\\NanoBrowse' -Name '(Default)' -Value 'NanoBrowse'; \
             Set-ItemProperty -Path $cap -Name 'ApplicationName' -Value 'NanoBrowse'; \
             Set-ItemProperty -Path $cap -Name 'ApplicationIcon' -Value $ico; \
             Set-ItemProperty -Path $cap -Name 'ApplicationDescription' -Value 'Ultra-fast, lightweight private browser'; \
             Set-ItemProperty -Path \"$cap\\URLAssociations\" -Name 'http' -Value 'NanoBrowseHTML'; \
             Set-ItemProperty -Path \"$cap\\URLAssociations\" -Name 'https' -Value 'NanoBrowseHTML'; \
             foreach ($ext in @('.htm','.html','.pdf','.svg','.webp')) {{ Set-ItemProperty -Path \"$cap\\FileAssociations\" -Name $ext -Value 'NanoBrowseHTML'; }}; \
             New-Item -Path 'HKCU:\\Software\\Clients\\StartMenuInternet\\NanoBrowse\\shell\\open\\command' -Force | Out-Null; \
             Set-ItemProperty -Path 'HKCU:\\Software\\Clients\\StartMenuInternet\\NanoBrowse\\shell\\open\\command' -Name '(Default)' -Value ('\"' + '{exe_s}' + '\"'); \
             New-Item -Path 'HKCU:\\Software\\RegisteredApplications' -Force | Out-Null; \
             Set-ItemProperty -Path 'HKCU:\\Software\\RegisteredApplications' -Name 'NanoBrowse' -Value 'Software\\Clients\\StartMenuInternet\\NanoBrowse\\Capabilities'"
        );
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Không đăng ký được trình duyệt mặc định: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        if open_settings {
            let _ = Command::new("explorer.exe")
                .arg("ms-settings:defaultapps?registeredAppUser=NanoBrowse")
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemInstallStatus {
    pub installed: bool,
    pub install_dir: String,
    pub installed_exe: String,
    pub current_exe: String,
    pub version: String,
}

pub fn installed_program_exe_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Programs").join("NanoBrowse").join("nano-browse.exe")
}

pub fn system_install_status() -> SystemInstallStatus {
    let target = installed_program_exe_path();
    let dir = target
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let cur = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    SystemInstallStatus {
        installed: target.is_file(),
        install_dir: dir,
        installed_exe: target.to_string_lossy().to_string(),
        current_exe: cur,
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// Removes any leftover `.old.exe` left behind by an atomic self-update.
pub fn cleanup_old_update_binary() {
    if let Ok(cur) = std::env::current_exe() {
        let old = cur.with_extension("old.exe");
        if old.exists() {
            let _ = fs::remove_file(old);
        }
    }
}

/// Installs NanoBrowse per-user into `%LOCALAPPDATA%\Programs\NanoBrowse\nano-browse.exe`,
/// registers Uninstall / Add-Remove Programs + PATH + browser capabilities + shortcuts.
pub fn install_to_windows_system(
    create_shortcuts: bool,
    open_default_apps: bool,
    launch_after: bool,
) -> Result<SystemInstallStatus, String> {
    install_to_windows_system_with_progress(
        create_shortcuts,
        open_default_apps,
        launch_after,
        |_, _| {},
    )
}

/// Same as `install_to_windows_system` but emits `(percent, status_message)` progress ticks for GUI Setup Wizard.
pub fn install_to_windows_system_with_progress<F>(
    create_shortcuts: bool,
    open_default_apps: bool,
    launch_after: bool,
    mut on_step: F,
) -> Result<SystemInstallStatus, String>
where
    F: FnMut(u8, &str),
{
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (create_shortcuts, open_default_apps, launch_after, &mut on_step);
        return Err("Chỉ hỗ trợ cài đặt trên Windows.".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        on_step(12, "Đang chuẩn bị thư mục ứng dụng...");
        let cur = std::env::current_exe().map_err(|e| format!("Không xác định được exe: {e}"))?;
        let target = installed_program_exe_path();
        let install_dir = target
            .parent()
            .ok_or_else(|| "Thiếu thư mục cài đặt.".to_string())?;
        fs::create_dir_all(install_dir)
            .map_err(|e| format!("Không tạo được thư mục {}: {e}", install_dir.display()))?;

        on_step(36, "Đang sao chép tệp ứng dụng NanoBrowse...");
        let same_path = fs::canonicalize(&cur).ok() == fs::canonicalize(&target).ok();
        if !same_path {
            let tmp = target.with_extension(format!("staging.{}.exe", now_epoch_ms()));
            fs::copy(&cur, &tmp)
                .map_err(|e| format!("Không chép được tệp cài đặt: {e}"))?;
            if target.exists() {
                let old = target.with_extension(format!("old.{}.exe", now_epoch_ms()));
                if fs::rename(&target, &old).is_err() {
                    let _ = fs::remove_file(&tmp);
                    return Err("Tệp NanoBrowse đang chạy tại thư mục cài đặt. Hãy đóng rồi thử lại.".to_string());
                }
                // Opportunistically clean up unlocked older backups
                if let Ok(rd) = fs::read_dir(install_dir) {
                    for ent in rd.flatten() {
                        let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
                        if name.contains(".old") && name.ends_with(".exe") {
                            let _ = fs::remove_file(ent.path());
                        }
                    }
                }
            }
            fs::rename(&tmp, &target)
                .map_err(|e| format!("Không hoàn tất chép exe đích: {e}"))?;
        }

        on_step(68, "Đang đăng ký ứng dụng Windows & biến PATH...");
        let dir_s = install_dir.to_string_lossy().replace('\'', "''");
        let exe_s = target.to_string_lossy().replace('\'', "''");
        let ico_s = ensure_installed_icon_file(&target).replace('\'', "''");
        let ver_s = env!("CARGO_PKG_VERSION");
        let ps = format!(
            "$ErrorActionPreference='Stop'; \
             $un = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\NanoBrowse'; \
             New-Item -Path $un -Force | Out-Null; \
             Set-ItemProperty -Path $un -Name 'DisplayName' -Value 'NanoBrowse Browser'; \
             Set-ItemProperty -Path $un -Name 'DisplayVersion' -Value '{ver_s}'; \
             Set-ItemProperty -Path $un -Name 'Publisher' -Value 'NanoBrowse'; \
             Set-ItemProperty -Path $un -Name 'DisplayIcon' -Value '{ico_s}'; \
             Set-ItemProperty -Path $un -Name 'InstallLocation' -Value '{dir_s}'; \
             Set-ItemProperty -Path $un -Name 'UninstallString' -Value ('\"' + '{exe_s}' + '\" uninstall'); \
             Set-ItemProperty -Path $un -Name 'NoModify' -Type DWord -Value 1; \
             Set-ItemProperty -Path $un -Name 'NoRepair' -Type DWord -Value 1; \
             $p = [Environment]::GetEnvironmentVariable('Path', 'User'); \
             $parts = @(); if ($p) {{ $parts = $p -split ';' | Where-Object {{ $_ -ne '' }} }}; \
             if (-not ($parts -contains '{dir_s}')) {{ \
               [Environment]::SetEnvironmentVariable('Path', (($parts + '{dir_s}') -join ';'), 'User'); \
             }}"
        );
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Không ghi được Registry cài đặt: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }

        on_step(84, "Đang đăng ký giao thức trình duyệt...");
        let _ = register_windows_default_browser_internal(&target, open_default_apps);
        if create_shortcuts {
            on_step(93, "Đang tạo lối tắt Desktop & Start Menu...");
            let _ = create_windows_shortcuts(&target);
        }
        if launch_after && !same_path {
            let _ = Command::new(&target)
                .arg("gui")
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        on_step(100, "Cài đặt hoàn tất!");
        Ok(system_install_status())
    }
}

/// Removes NanoBrowse per-user Registry entries, Desktop/Start Menu shortcuts, and installed binary.
pub fn uninstall_from_windows_system() -> Result<(), String> {
    #[cfg(not(target_os = "windows"))]
    {
        return Err("Chỉ hỗ trợ gỡ cài đặt trên Windows.".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let target = installed_program_exe_path();
        let install_dir = target
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let dir_s = install_dir.replace('\'', "''");
        let ps = format!(
            "Remove-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\NanoBrowse' -Recurse -Force -ErrorAction SilentlyContinue; \
             Remove-Item -Path 'HKCU:\\Software\\Clients\\StartMenuInternet\\NanoBrowse' -Recurse -Force -ErrorAction SilentlyContinue; \
             Remove-Item -Path 'HKCU:\\Software\\Classes\\NanoBrowseHTML' -Recurse -Force -ErrorAction SilentlyContinue; \
             Remove-ItemProperty -Path 'HKCU:\\Software\\RegisteredApplications' -Name 'NanoBrowse' -ErrorAction SilentlyContinue; \
             foreach ($d in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) {{ \
               if ($d) {{ Remove-Item -Path (Join-Path $d 'NanoBrowse.lnk') -Force -ErrorAction SilentlyContinue }} \
             }}; \
             $p = [Environment]::GetEnvironmentVariable('Path', 'User'); \
             if ($p) {{ \
               $clean = ($p -split ';' | Where-Object {{ $_ -and ($_ -ne '{dir_s}') }}) -join ';'; \
               [Environment]::SetEnvironmentVariable('Path', $clean, 'User'); \
             }}"
        );
        let _ = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if !install_dir.is_empty() {
            let _ = Command::new("cmd.exe")
                .args([
                    "/C",
                    &format!("ping -n 2 127.0.0.1 >nul & rmdir /S /Q \"{install_dir}\""),
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        Ok(())
    }
}

/// Copies the current self-contained executable into a standalone `nano-browse-setup.exe` file.
pub fn export_standalone_installer(dest_dir: Option<&Path>) -> Result<String, String> {
    let cur = std::env::current_exe().map_err(|e| format!("Không tìm thấy exe hiện tại: {e}"))?;
    let base_dir = dest_dir.map(|p| p.to_path_buf()).unwrap_or_else(|| {
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("Downloads")
    });
    fs::create_dir_all(&base_dir)
        .map_err(|e| format!("Không tạo được thư mục xuất bộ cài: {e}"))?;
    let out_path = base_dir.join("nano-browse-setup.exe");
    fs::copy(&cur, &out_path)
        .map_err(|e| format!("Không xuất được nano-browse-setup.exe: {e}"))?;
    Ok(out_path.to_string_lossy().to_string())
}

fn parse_semver_tuple(raw: &str) -> (u64, u64, u64) {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or(trimmed);
    let mut parts = core.split('.').map(|s| s.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// Compares two semantic version strings (`v0.1.0` vs `0.2.0`).
pub fn compare_semver(a: &str, b: &str) -> std::cmp::Ordering {
    parse_semver_tuple(a).cmp(&parse_semver_tuple(b))
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub ok: bool,
    pub repo: String,
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub asset_name: String,
    pub download_url: String,
    pub release_url: String,
    pub release_notes: String,
    pub error: Option<String>,
}

pub fn check_github_release_update(repo: &str, github_token: Option<&str>) -> UpdateCheckResult {
    let trimmed = repo.trim().trim_matches('/');
    let clean_repo = if trimmed.is_empty() {
        "nanobrowse/nano-browse"
    } else {
        trimmed
    };
    let cur = env!("CARGO_PKG_VERSION").to_string();
    if !clean_repo.contains('/') || clean_repo.contains(char::is_whitespace) {
        return UpdateCheckResult {
            ok: false,
            repo: clean_repo.to_string(),
            current_version: cur.clone(),
            latest_version: cur,
            update_available: false,
            asset_name: String::new(),
            download_url: String::new(),
            release_url: String::new(),
            release_notes: String::new(),
            error: Some("Repo GitHub phải có dạng owner/repo (ví dụ: owner/nano-browse).".to_string()),
        };
    }
    let url = format!("https://api.github.com/repos/{clean_repo}/releases/latest");
    let agent = build_tls_agent(10);
    let mut req = agent
        .get(&url)
        .header("User-Agent", "NanoBrowse-Updater/0.1")
        .header("Accept", "application/vnd.github+json");
    if let Some(tok) = github_token.filter(|t| !t.trim().is_empty()) {
        req = req.header("Authorization", &format!("Bearer {}", tok.trim()));
    }
    let mut resp = match req.call() {
        Ok(r) => r,
        Err(e) => {
            return UpdateCheckResult {
                ok: false,
                repo: clean_repo.to_string(),
                current_version: cur.clone(),
                latest_version: cur,
                update_available: false,
                asset_name: String::new(),
                download_url: String::new(),
                release_url: String::new(),
                release_notes: String::new(),
                error: Some(format!("Không kết nối được GitHub Releases: {e}")),
            };
        }
    };
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    if status == 404 {
        return UpdateCheckResult {
            ok: true,
            repo: clean_repo.to_string(),
            current_version: cur.clone(),
            latest_version: cur,
            update_available: false,
            asset_name: String::new(),
            download_url: String::new(),
            release_url: format!("https://github.com/{clean_repo}/releases"),
            release_notes: String::new(),
            error: None,
        };
    }
    if status >= 400 {
        return UpdateCheckResult {
            ok: false,
            repo: clean_repo.to_string(),
            current_version: cur.clone(),
            latest_version: cur,
            update_available: false,
            asset_name: String::new(),
            download_url: String::new(),
            release_url: String::new(),
            release_notes: String::new(),
            error: Some(format!("GitHub API trả về HTTP {status}")),
        };
    }
    let val: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let tag = val["tag_name"].as_str().unwrap_or(&cur).to_string();
    let latest_clean = tag.trim_start_matches(['v', 'V']).to_string();
    let update_available = compare_semver(&cur, &tag) == std::cmp::Ordering::Less;
    let release_url = val["html_url"].as_str().unwrap_or("").to_string();
    let release_notes = val["body"].as_str().unwrap_or("").chars().take(600).collect();

    let mut asset_name = String::new();
    let mut download_url = String::new();
    if let Some(assets) = val["assets"].as_array() {
        for a in assets {
            let n = a["name"].as_str().unwrap_or("");
            let dl = a["browser_download_url"].as_str().unwrap_or("");
            if n.to_ascii_lowercase().ends_with(".exe") && !dl.is_empty() {
                asset_name = n.to_string();
                download_url = dl.to_string();
                if n.to_ascii_lowercase().contains("nano-browse") {
                    break;
                }
            }
        }
    }

    UpdateCheckResult {
        ok: true,
        repo: clean_repo.to_string(),
        current_version: cur,
        latest_version: latest_clean,
        update_available,
        asset_name,
        download_url,
        release_url,
        release_notes,
        error: None,
    }
}

/// Downloads a Windows PE binary from `download_url` and swaps it into `current_exe()` atomically.
pub fn download_and_stage_update(
    download_url: &str,
    github_token: Option<&str>,
) -> Result<String, String> {
    let url = download_url.trim();
    if !url.starts_with("https://") {
        return Err("URL cập nhật phải dùng giao thức HTTPS an toàn.".to_string());
    }
    let agent = build_tls_agent(90);
    let mut req = agent.get(url).header("User-Agent", "NanoBrowse-Updater/0.1");
    if let Some(tok) = github_token.filter(|t| !t.trim().is_empty()) {
        req = req.header("Authorization", &format!("Bearer {}", tok.trim()));
    }
    let mut resp = req
        .call()
        .map_err(|e| format!("Không tải được bản cập nhật: {e}"))?;
    let status = resp.status().as_u16();
    if status >= 400 {
        return Err(format!("Máy chủ tải xuống trả về HTTP {status}"));
    }
    const MAX_UPDATE_BYTES: u64 = 128 * 1024 * 1024;
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_UPDATE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Lỗi đọc dữ liệu cập nhật: {e}"))?;
    if (bytes.len() as u64) > MAX_UPDATE_BYTES {
        return Err("Tệp cập nhật vượt quá giới hạn 128 MiB.".to_string());
    }
    if bytes.len() < 512 * 1024 || !bytes.starts_with(b"MZ") {
        return Err("Tệp tải về không phải tệp thực thi Windows PE (.exe) hợp lệ.".to_string());
    }

    let cur = std::env::current_exe().map_err(|e| format!("Không xác định được exe hiện tại: {e}"))?;
    let new_path = cur.with_extension("new.exe");
    let old_path = cur.with_extension("old.exe");
    fs::write(&new_path, &bytes)
        .map_err(|e| format!("Không ghi được tệp cập nhật mới: {e}"))?;
    let _ = fs::remove_file(&old_path);
    if let Err(e) = fs::rename(&cur, &old_path) {
        let _ = fs::remove_file(&new_path);
        return Err(format!("Không thể thay thế tệp đang chạy: {e}"));
    }
    if let Err(e) = fs::rename(&new_path, &cur) {
        let _ = fs::rename(&old_path, &cur);
        return Err(format!("Không đổi tên được bản cập nhật mới: {e}"));
    }
    Ok(cur.to_string_lossy().to_string())
}

fn is_valid_crx_ext_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// Builds Google's official Chrome Web Store CRX download endpoint directly from a 32-character extension ID.
pub fn build_webstore_crx_download_url(ext_id: &str) -> Option<String> {
    let id = ext_id.trim().to_ascii_lowercase();
    if !is_valid_crx_ext_id(&id) {
        return None;
    }
    let mut target = url::Url::parse("https://clients2.google.com/service/update2/crx").ok()?;
    let x_val = format!("id={id}&installsource=ondemand&uc");
    {
        let mut qp = target.query_pairs_mut();
        qp.append_pair("response", "redirect");
        qp.append_pair("os", "win");
        qp.append_pair("arch", "x64");
        qp.append_pair("prod", "chromiumcrx");
        qp.append_pair("prodchannel", "");
        qp.append_pair("prodversion", "131.0.6778.205");
        qp.append_pair("lang", "en-US");
        qp.append_pair("acceptformat", "crx2,crx3");
        qp.append_pair("x", &x_val);
    }
    Some(target.to_string())
}

/// Rewrites Edge WebView2's blocked Chrome Web Store URL (`permanently-removed.invalid`) to Google's CRX download endpoint.
pub fn rewrite_webstore_crx_url(raw_url: &str) -> Option<(String, Option<String>)> {
    let parsed = url::Url::parse(raw_url.trim()).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host != "permanently-removed.invalid" {
        return None;
    }

    let mut response = "redirect".to_string();
    let mut os = "win".to_string();
    let mut arch = "x64".to_string();
    let mut prod = "chromiumcrx".to_string();
    let mut prodchannel = String::new();
    let mut prodversion = "131.0.6778.205".to_string();
    let mut lang = "en-US".to_string();
    let mut x_param = String::new();
    let mut ext_id: Option<String> = None;

    for (k, v) in parsed.query_pairs() {
        let val = v.into_owned();
        match k.as_ref() {
            "response" if !val.is_empty() => response = val,
            "os" if !val.is_empty() => os = val,
            "arch" if !val.is_empty() => arch = val,
            "prod" if !val.is_empty() => prod = val,
            "prodchannel" => prodchannel = val,
            "prodversion" if !val.is_empty() => prodversion = val,
            "lang" if !val.is_empty() => lang = val,
            "id" if is_valid_crx_ext_id(&val) => ext_id = Some(val),
            "x" if !val.is_empty() => {
                for part in val.split('&') {
                    if let Some((xk, xv)) = part.split_once('=') {
                        if xk == "id" && is_valid_crx_ext_id(xv) {
                            ext_id = Some(xv.to_string());
                        }
                    }
                }
                x_param = val;
            }
            _ => {}
        }
    }

    if x_param.is_empty() {
        if let Some(ref id) = ext_id {
            x_param = format!("id={id}&installsource=ondemand&uc");
        }
    }

    let mut target = url::Url::parse("https://clients2.google.com/service/update2/crx").ok()?;
    {
        let mut qp = target.query_pairs_mut();
        qp.append_pair("response", &response);
        qp.append_pair("os", &os);
        qp.append_pair("arch", &arch);
        qp.append_pair("prod", &prod);
        qp.append_pair("prodchannel", &prodchannel);
        qp.append_pair("prodversion", &prodversion);
        qp.append_pair("lang", &lang);
        // Strip puffin delta format so Google serves a full self-contained CRX2/CRX3 package.
        qp.append_pair("acceptformat", "crx2,crx3");
        if !x_param.is_empty() {
            qp.append_pair("x", &x_param);
        }
    }

    Some((target.to_string(), ext_id))
}

fn build_streaming_download_agent() -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .timeout_recv_body(None)
        .timeout_global(None)
        .build()
        .new_agent()
}

/// Streams a remote file to `dest_path`, emitting throttled progress updates to `store` and `on_tick`.
pub fn download_url_to_path_with_progress<F>(
    store: &BrowserStore,
    dl_id: &str,
    file_name: &str,
    download_url: &str,
    dest_path: &Path,
    cancel_flag: Option<&AtomicBool>,
    persist_store: bool,
    on_tick: F,
) -> Result<DownloadEntry, String>
where
    F: Fn(),
{
    download_url_to_path_with_progress_referer(
        store,
        dl_id,
        file_name,
        download_url,
        None,
        dest_path,
        cancel_flag,
        persist_store,
        on_tick,
    )
}

pub fn download_url_to_path_with_progress_referer<F>(
    store: &BrowserStore,
    dl_id: &str,
    file_name: &str,
    download_url: &str,
    referer: Option<&str>,
    dest_path: &Path,
    cancel_flag: Option<&AtomicBool>,
    persist_store: bool,
    on_tick: F,
) -> Result<DownloadEntry, String>
where
    F: Fn(),
{
    download_url_to_path_with_headers(
        store,
        dl_id,
        file_name,
        download_url,
        referer,
        None,
        None,
        dest_path,
        cancel_flag,
        persist_store,
        on_tick,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn download_url_to_path_with_headers<F>(
    store: &BrowserStore,
    dl_id: &str,
    file_name: &str,
    download_url: &str,
    referer: Option<&str>,
    cookie: Option<&str>,
    user_agent: Option<&str>,
    dest_path: &Path,
    cancel_flag: Option<&AtomicBool>,
    persist_store: bool,
    on_tick: F,
) -> Result<DownloadEntry, String>
where
    F: Fn(),
{
    let started_ms = now_epoch_ms();
    let path_str = dest_path.to_string_lossy().to_string();
    let part_path = dest_path.with_file_name(format!("{file_name}.part"));
    if let Some(parent) = dest_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let make_entry = |total_bytes: i64, received_bytes: i64, state: &str| DownloadEntry {
        id: dl_id.to_string(),
        file_name: file_name.to_string(),
        url: download_url.to_string(),
        path: path_str.clone(),
        total_bytes,
        received_bytes,
        state: state.to_string(),
        started_ms,
    };

    let fail_with = |err_msg: String, total_bytes: i64, received_bytes: i64| -> Result<DownloadEntry, String> {
        let _ = fs::remove_file(&part_path);
        if persist_store {
            store.upsert_download_progress(make_entry(total_bytes, received_bytes, "interrupted"), true);
            on_tick();
        }
        Err(err_msg)
    };

    if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
        return fail_with("Đã hủy tải xuống.".to_string(), 0, 0);
    }

    let ua = user_agent
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36");
    let agent = build_streaming_download_agent();
    let mut req = agent.get(download_url).header("User-Agent", ua);
    if let Some(ref_url) = referer.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("Referer", ref_url);
    }
    if let Some(ck) = cookie.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("Cookie", ck);
    }
    let mut resp = match req.call() {
        Ok(r) => r,
        Err(e) => return fail_with(format!("Không thể tải tệp: {e}"), 0, 0),
    };

    let status = resp.status().as_u16();
    if status >= 400 {
        return fail_with(format!("Máy chủ tải xuống trả về HTTP {status}"), 0, 0);
    }

    let total_bytes: i64 = resp
        .headers()
        .get("content-length")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0);

    if persist_store {
        store.upsert_download_progress(make_entry(total_bytes, 0, "in_progress"), true);
        on_tick();
    }

    let file = match fs::File::create(&part_path) {
        Ok(f) => f,
        Err(e) => return fail_with(format!("Không tạo được tệp tạm: {e}"), total_bytes, 0),
    };
    let mut writer = BufWriter::with_capacity(64 * 1024, file);
    let mut reader = resp.body_mut().as_reader();
    let mut buf = [0u8; 32 * 1024];
    let mut received_bytes: i64 = 0;
    let mut last_tick = Instant::now();
    let mut last_disk = Instant::now();

    loop {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
            drop(writer);
            return fail_with("Đã hủy tải xuống.".to_string(), total_bytes, received_bytes);
        }

        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(writer);
                return fail_with(format!("Lỗi đọc dữ liệu tải xuống: {e}"), total_bytes, received_bytes);
            }
        };

        if let Err(e) = writer.write_all(&buf[..n]) {
            drop(writer);
            return fail_with(format!("Lỗi ghi tệp tải xuống: {e}"), total_bytes, received_bytes);
        }
        received_bytes += n as i64;

        if persist_store && last_tick.elapsed() >= Duration::from_millis(100) {
            let persist_now = last_disk.elapsed() >= Duration::from_millis(1500);
            store.upsert_download_progress(
                make_entry(total_bytes, received_bytes, "in_progress"),
                persist_now,
            );
            last_tick = Instant::now();
            if persist_now {
                last_disk = Instant::now();
            }
            on_tick();
        }
    }

    if let Err(e) = writer.flush() {
        drop(writer);
        return fail_with(format!("Lỗi lưu tệp tải xuống: {e}"), total_bytes, received_bytes);
    }
    drop(writer);

    if dest_path.exists() {
        let _ = fs::remove_file(dest_path);
    }
    if let Err(e) = fs::rename(&part_path, dest_path) {
        return fail_with(format!("Không thể hoàn tất tệp tải xuống: {e}"), total_bytes, received_bytes);
    }

    let final_total = if total_bytes > 0 { total_bytes } else { received_bytes };
    let final_entry = make_entry(final_total, received_bytes, "completed");
    if persist_store {
        store.upsert_download_progress(final_entry.clone(), true);
        on_tick();
    }
    Ok(final_entry)
}

/// Streams a remote URL silently into `dest_path` without cluttering `downloads.json`, emitting `(received, total)` ticks.
pub fn download_url_to_temp_with_pct<F>(
    download_url: &str,
    dest_path: &Path,
    on_progress: F,
) -> Result<PathBuf, String>
where
    F: Fn(u64, u64),
{
    if let Some(parent) = dest_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let part_path = dest_path.with_extension("crx.part");
    let agent = build_streaming_download_agent();
    let mut resp = agent
        .get(download_url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .call()
        .map_err(|e| format!("Không thể tải tiện ích: {e}"))?;
    let status = resp.status().as_u16();
    if status >= 400 {
        return Err(format!("Máy chủ Chrome Web Store trả về HTTP {status}"));
    }
    let total_bytes: u64 = resp
        .headers()
        .get("content-length")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);

    let file = fs::File::create(&part_path)
        .map_err(|e| format!("Không tạo được tệp tạm tiện ích: {e}"))?;
    let mut writer = BufWriter::with_capacity(64 * 1024, file);
    let mut reader = resp.body_mut().as_reader();
    let mut buf = [0u8; 32 * 1024];
    let mut received: u64 = 0;
    let mut last_emit = Instant::now();
    on_progress(0, total_bytes);

    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(writer);
                let _ = fs::remove_file(&part_path);
                return Err(format!("Lỗi đọc dữ liệu tiện ích: {e}"));
            }
        };
        if let Err(e) = writer.write_all(&buf[..n]) {
            drop(writer);
            let _ = fs::remove_file(&part_path);
            return Err(format!("Lỗi ghi dữ liệu tiện ích: {e}"));
        }
        received += n as u64;
        if last_emit.elapsed() >= Duration::from_millis(120) {
            on_progress(received, total_bytes);
            last_emit = Instant::now();
        }
    }

    if let Err(e) = writer.flush() {
        drop(writer);
        let _ = fs::remove_file(&part_path);
        return Err(format!("Lỗi lưu tệp tiện ích: {e}"));
    }
    drop(writer);

    if dest_path.exists() {
        let _ = fs::remove_file(dest_path);
    }
    if let Err(e) = fs::rename(&part_path, dest_path) {
        let _ = fs::remove_file(&part_path);
        return Err(format!("Không thể hoàn tất tệp tiện ích: {e}"));
    }
    on_progress(received, total_bytes.max(received));
    Ok(dest_path.to_path_buf())
}

#[cfg(test)]
mod data_dir_tests {
    use super::*;

    #[test]
    fn nanobrowse_data_dir_env_overrides_default_but_keeps_host_dir() {
        let host = host_default_app_data_dir();
        assert!(host.ends_with("NanoBrowse"));
        let prev = std::env::var_os("NANOBROWSE_DATA_DIR");
        let custom = std::env::temp_dir().join("nb_unit_test_data_dir");
        unsafe {
            std::env::set_var("NANOBROWSE_DATA_DIR", &custom);
        }
        assert_eq!(default_app_data_dir(), custom);
        assert_eq!(host_default_app_data_dir(), host);
        unsafe {
            match prev {
                Some(v) => std::env::set_var("NANOBROWSE_DATA_DIR", v),
                None => std::env::remove_var("NANOBROWSE_DATA_DIR"),
            }
        }
    }
}
