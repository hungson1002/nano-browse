use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Once, OnceLock};

use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, BrowserExtensionEnableCompletedHandler,
    BrowserExtensionRemoveCompletedHandler, BytesReceivedChangedEventHandler,
    CallDevToolsProtocolMethodCompletedHandler, ClearBrowsingDataCompletedHandler,
    ContainsFullScreenElementChangedEventHandler, DownloadStartingEventHandler,
    FocusChangedEventHandler, HistoryChangedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler, NavigationCompletedEventHandler,
    ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
    ScriptDialogOpeningEventHandler, StateChangedEventHandler, TrySuspendCompletedHandler,
    WebResourceRequestedEventHandler,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w};
use wry::{WebView, WebViewExtWindows};

use nano_browse::storage::{BrowserStore, DownloadEntry, now_epoch_ms};

#[repr(C)]
struct WinPoint {
    x: i32,
    y: i32,
}

#[repr(C)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetKeyState(n_virt_key: i32) -> i16;
    fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn RegisterClipboardFormatW(lpsz_format: *const u16) -> u32;
    fn SetClipboardData(u_format: u32, h_mem: *mut c_void) -> *mut c_void;
    fn GetClipboardData(u_format: u32) -> *mut c_void;
    fn ClientToScreen(hwnd: *mut c_void, lp_point: *mut WinPoint) -> i32;
    fn GetCursorPos(lp_point: *mut WinPoint) -> i32;
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowRect(hwnd: *mut c_void, lp_rect: *mut WinRect) -> i32;
    fn GetClientRect(hwnd: *mut c_void, lp_rect: *mut WinRect) -> i32;
    fn GetWindowLongPtrW(hwnd: *mut c_void, index: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: *mut c_void, index: i32, new_long: isize) -> isize;
    fn ShowWindow(hwnd: *mut c_void, n_cmd_show: i32) -> i32;
    fn SetWindowRgn(hwnd: *mut c_void, hrgn: *mut c_void, b_redraw: i32) -> i32;
    fn SetWindowPos(
        hwnd: *mut c_void,
        hwnd_insert_after: *mut c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        u_flags: u32,
    ) -> i32;
    fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
    fn GetSystemMetricsForDpi(n_index: i32, dpi: u32) -> i32;
    fn LoadImageW(
        h_inst: *mut c_void,
        name: *const u16,
        u_type: u32,
        cx: i32,
        cy: i32,
        fu_load: u32,
    ) -> *mut c_void;
    fn SetClassLongPtrW(hwnd: *mut c_void, n_index: i32, dw_new_long: isize) -> isize;
    fn SendMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> isize;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
    fn GetProcAddress(hmodule: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
    fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
    fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(h_mem: *mut c_void) -> i32;
    fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
    fn GlobalSize(h_mem: *mut c_void) -> usize;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: *mut c_void,
        dw_attribute: u32,
        pv_attribute: *const c_void,
        cb_attribute: u32,
    ) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn DeleteObject(ho: *mut c_void) -> i32;
    fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> *mut c_void;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(pv: *const c_void);
}

#[repr(C)]
#[allow(non_snake_case)]
struct OpenFileNameW {
    lStructSize: u32,
    hwndOwner: *mut c_void,
    hInstance: *mut c_void,
    lpstrFilter: *const u16,
    lpstrCustomFilter: *mut u16,
    nMaxCustFilter: u32,
    nFilterIndex: u32,
    lpstrFile: *mut u16,
    nMaxFile: u32,
    lpstrFileTitle: *mut u16,
    nMaxFileTitle: u32,
    lpstrInitialDir: *const u16,
    lpstrTitle: *const u16,
    Flags: u32,
    nFileOffset: u16,
    nFileExtension: u16,
    lpstrDefExt: *const u16,
    lCustData: isize,
    lpfnHook: *const c_void,
    lpTemplateName: *const u16,
    pvReserved: *mut c_void,
    dwReserved: u32,
    FlagsEx: u32,
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetSaveFileNameW(lpofn: *mut OpenFileNameW) -> i32;
    fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
}

#[repr(C)]
#[allow(non_snake_case)]
struct BrowseInfoW {
    hwndOwner: *mut c_void,
    pidlRoot: *const c_void,
    pszDisplayName: *mut u16,
    lpszTitle: *const u16,
    ulFlags: u32,
    lpfn: *const c_void,
    lParam: isize,
    iImage: i32,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHBrowseForFolderW(lpbi: *mut BrowseInfoW) -> *mut c_void;
    fn SHGetPathFromIDListW(pidl: *const c_void, psz_path: *mut u16) -> i32;
    fn ShellExecuteW(
        hwnd: *mut c_void,
        lp_operation: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show_cmd: i32,
    ) -> isize;
    fn SHGetPropertyStoreForWindow(
        hwnd: *mut c_void,
        riid: *const WinGuid,
        ppv: *mut *mut c_void,
    ) -> i32;
}

#[repr(C)]
struct WinGuid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct WinPropertyKey {
    fmtid: WinGuid,
    pid: u32,
}

#[repr(C)]
struct WinPropVariantLpwstr {
    vt: u16,
    w_reserved1: u16,
    w_reserved2: u16,
    w_reserved3: u16,
    pwsz_val: *const u16,
    pad: u64,
}

#[repr(C)]
struct IPropertyStoreVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const WinGuid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_at: unsafe extern "system" fn(*mut c_void, u32, *mut WinPropertyKey) -> i32,
    get_value: unsafe extern "system" fn(*mut c_void, *const WinPropertyKey, *mut c_void) -> i32,
    set_value: unsafe extern "system" fn(*mut c_void, *const WinPropertyKey, *const WinPropVariantLpwstr) -> i32,
    commit: unsafe extern "system" fn(*mut c_void) -> i32,
}

/// Applies DPI-matched embedded PE `RT_GROUP_ICON` (#1) to both class (`GCLP_HICON*`) and window (`WM_SETICON`),
/// and binds `PKEY_AppUserModel_RelaunchIconResource` directly on the HWND so Windows 11 Taskbar never serves a stale or undersized icon.
pub fn apply_win11_taskbar_icon(hwnd: isize, icon_res_loc: &str) {
    if hwnd == 0 {
        return;
    }
    const IMAGE_ICON: u32 = 1;
    const LR_SHARED: u32 = 0x8000;
    const SM_CXICON: i32 = 11;
    const SM_CXSMICON: i32 = 49;
    const GCLP_HICON: i32 = -14;
    const GCLP_HICONSM: i32 = -34;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const VT_LPWSTR: u16 = 31;

    unsafe {
        let h = hwnd as *mut c_void;
        let hinst = GetModuleHandleW(std::ptr::null());
        if !hinst.is_null() {
            let mut dpi = GetDpiForWindow(h);
            if dpi == 0 {
                dpi = 96;
            }
            let cx_big = GetSystemMetricsForDpi(SM_CXICON, dpi).max(32);
            let cx_sm = GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16);
            let h_big = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, cx_big, cx_big, LR_SHARED);
            if !h_big.is_null() {
                SetClassLongPtrW(h, GCLP_HICON, h_big as isize);
                SendMessageW(h, WM_SETICON, ICON_BIG, h_big as isize);
            }
            let h_sm = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, cx_sm, cx_sm, LR_SHARED);
            if !h_sm.is_null() {
                SetClassLongPtrW(h, GCLP_HICONSM, h_sm as isize);
                SendMessageW(h, WM_SETICON, ICON_SMALL, h_sm as isize);
            }
        }

        let trimmed = icon_res_loc.trim();
        if !trimmed.is_empty() {
            let iid_prop_store = WinGuid {
                data1: 0x886D_8EEB,
                data2: 0x8CF2,
                data3: 0x4446,
                data4: [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
            };
            let pkey_relaunch_icon = WinPropertyKey {
                fmtid: WinGuid {
                    data1: 0x9F4C_2855,
                    data2: 0x9F79,
                    data3: 0x4B39,
                    data4: [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
                },
                pid: 3,
            };
            let mut store_ptr: *mut c_void = std::ptr::null_mut();
            let hr = SHGetPropertyStoreForWindow(h, &iid_prop_store, &mut store_ptr);
            if hr == 0 && !store_ptr.is_null() {
                let vtbl_ptr = *(store_ptr as *const *const IPropertyStoreVtbl);
                if !vtbl_ptr.is_null() {
                    let vtbl = &*vtbl_ptr;
                    let wide: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
                    let pv = WinPropVariantLpwstr {
                        vt: VT_LPWSTR,
                        w_reserved1: 0,
                        w_reserved2: 0,
                        w_reserved3: 0,
                        pwsz_val: wide.as_ptr(),
                        pad: 0,
                    };
                    let _ = (vtbl.set_value)(store_ptr, &pkey_relaunch_icon, &pv);
                    let _ = (vtbl.commit)(store_ptr);
                    let _ = (vtbl.release)(store_ptr);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum ShortcutAction {
    NewTab,
    NewIncognitoTab,
    CloseTab,
    ReopenClosedTab,
    NextTab,
    PrevTab,
    SelectTabIndex(usize),
    SelectLastTab,
    FocusOmnibox,
    Reload,
    Back,
    Forward,
    OpenFindBar,
    CloseFindBar,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleFullscreen,
    ToggleDevTools,
    ToggleSidebar,
    OpenSettings,
    OpenHistory,
    OpenDownloads,
    OpenBookmarks,
    ToggleBookmark,
    ToggleBookmarksBar,
    ClearBrowsingData,
    CapturePage,
    ToggleReaderMode,
    ToggleSplitView,
    TogglePiP,
    OpenCommandPalette,
    CopyCleanUrl,
    HardReload,
    Print,
    ViewSource,
    FindStep(bool),
    CloseWindow,
    QuitApp,
    GoHome,
}

const ALLOWLIST_DOMAINS: &[&str] = &[
    "127.0.0.1",
    "localhost",
    "challenges.cloudflare.com",
    "recaptcha.net",
    "www.recaptcha.net",
    "gstatic.com",
    "googleapis.com",
    "hcaptcha.com",
    "js.hcaptcha.com",
    "accounts.google.com",
    "github.com",
    "githubusercontent.com",
    "microsoftonline.com",
    "live.com",
    "appleid.apple.com",
    "stripe.com",
    "paypal.com",
    "sentry.io",
    "bugsnag.com",
    "jsdelivr.net",
    "cdnjs.cloudflare.com",
    "unpkg.com",
    "cloudflareinsights.com",
];

const BLOCKED_DOMAINS: &[&str] = &[
    // Global Ad Exchanges, SSPs & RTB Networks
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "adservice.google.com.vn",
    "2mdn.net",
    "adnxs.com",
    "rubiconproject.com",
    "pubmatic.com",
    "openx.net",
    "criteo.com",
    "criteo.net",
    "casalemedia.com",
    "indexexchange.com",
    "smartadserver.com",
    "adsrvr.org",
    "teads.tv",
    "taboola.com",
    "outbrain.com",
    "mgid.com",
    "revcontent.com",
    "zemanta.com",
    "sharethrough.com",
    "3lift.com",
    "triplelift.com",
    "bidswitch.net",
    "media.net",
    "medianet.com",
    "yieldmo.com",
    "sovrn.com",
    "lijit.com",
    "gumgum.com",
    "kargo.com",
    "spotxchange.com",
    "springserve.com",
    "connatix.com",
    "primis.tech",
    "aniview.com",
    "vidoomy.com",
    "seedtag.com",
    "rtbhouse.com",
    "creativecdn.com",
    "flashtalking.com",
    "serving-sys.com",
    "innovid.com",
    "amazon-adsystem.com",
    "moatads.com",
    "doubleverify.com",
    "adsafeprotected.com",
    "adthrive.com",
    "mediavine.com",
    "nitropay.com",
    "freestar.io",
    "ezoic.net",
    "ezodn.com",
    "snigelweb.com",
    "playwire.com",
    "vntsm.com",
    "adform.net",
    "adroll.com",
    "adcolony.com",
    "applovin.com",
    "chartboost.com",
    "unityads.unity3d.com",
    "vungle.com",
    "inmobi.com",
    "mopub.com",
    "smaato.net",
    "pubnation.com",
    "buysellads.com",
    "carbonads.com",
    "carbonads.net",
    "srv.carbonads.net",
    "ethicalads.io",
    "appnexus.com",
    "contextweb.com",
    "sonobi.com",
    "conversantmedia.com",
    "dotomi.com",
    "emxdgt.com",
    "improveDigital.com",
    "improvedigital.com",
    "rhythmone.com",
    "undertone.com",
    "verizonmedia.com",
    "yahoo.com/sdarla",
    "adtechus.com",
    "advertising.com",
    "admixer.net",
    "adkernel.com",
    "adserver.com",
    "zedo.com",
    // Popunders, Streaming, Manga & Redirect Networks
    "popads.net",
    "popcash.net",
    "propellerads.com",
    "propellerclick.com",
    "onclickads.net",
    "onclkds.com",
    "onclickperformance.com",
    "adsterra.com",
    "adsterratech.com",
    "highperformanceformat.com",
    "profitablecpmrate.com",
    "effectivegatecpm.com",
    "topcreativeformat.com",
    "alwingulla.com",
    "hilltopads.net",
    "hilltopads.com",
    "evadav.com",
    "galaksion.com",
    "clickadu.com",
    "clickadilla.com",
    "mondiad.com",
    "richads.com",
    "rollerads.com",
    "adcash.com",
    "a-ads.com",
    "coinzilla.com",
    "exoclick.com",
    "exosrv.com",
    "magsrv.com",
    "realsrv.com",
    "tsyndicate.com",
    "trafficstars.com",
    "trafficjunky.net",
    "juicyads.com",
    "ero-advertising.com",
    "plugrush.com",
    "adxpansion.com",
    "pushground.com",
    "notix.io",
    "propush.me",
    "acint.net",
    "bidvertiser.com",
    "infolinks.com",
    "zeropark.com",
    "voluum.com",
    "bemob.com",
    "popmyads.com",
    "clickaine.com",
    "admaven.com",
    "ad-maven.com",
    "dolohen.com",
    "bidgear.com",
    "monetag.com",
    "glize.com",
    "trafficforce.com",
    "adtng.com",
    "betterbannercloud.com",
    "tsyndicate.net",
    "rtmark.net",
    "pushengage.com",
    "webpushs.com",
    "izooto.com",
    "gravitec.net",
    "revive-adserver.net",
    // Vietnamese Ad Networks (ABPVN) & APAC Ad Servers
    "admicro.vn",
    "media1.admicro.vn",
    "lg1.logging.admicro.vn",
    "adtima.vn",
    "adtimaserver.vn",
    "eclick.vn",
    "ants.vn",
    "novanet.vn",
    "yomedia.vn",
    "ambientplatform.vn",
    "adbro.me",
    "urekamedia.com",
    "clevernet.vn",
    "dable.io",
    "api.dable.io",
    "popin.cc",
    "innity.com",
    "innity.net",
    "geniee.jp",
    "genieesspv.jp",
    "gssprt.jp",
    "microad.jp",
    "microad.net",
    "adsota.com",
    "vietad.vn",
    "polyad.net",
    "lavanetwork.net",
    "adop.cc",
    "tenmax.io",
    "anymind360.com",
    "blueseed.tv",
    "vietbuzzad.com",
    "adpia.vn",
    "accesstrade.vn",
    "masoffer.com",
    "chinadigitals.com",
    // Analytics, Telemetry, Beacons & Session Replay Trackers
    "google-analytics.com",
    "googletagmanager.com",
    "hotjar.com",
    "hotjar.io",
    "clarity.ms",
    "mc.yandex.ru",
    "yandex.ru",
    "mixpanel.com",
    "amplitude.com",
    "segment.io",
    "segment.com",
    "fullstory.com",
    "mouseflow.com",
    "luckyorange.com",
    "crazyegg.com",
    "smartlook.com",
    "heapanalytics.com",
    "scorecardresearch.com",
    "quantserve.com",
    "chartbeat.com",
    "omtrdc.net",
    "demdex.net",
    "krxd.net",
    "bluekai.com",
    "tapad.com",
    "mathtag.com",
    "rlcdn.com",
    "liadm.com",
    "id5-sync.com",
    "crwdcntrl.net",
    "lotame.com",
    "eyeota.net",
    "agkn.com",
    "turn.com",
    "exelator.com",
    "pendo.io",
    "logrocket.com",
    "contentsquare.net",
    "cquotient.com",
    "permutive.com",
    "bounceexchange.com",
    "wunderkind.co",
    "privy.com",
    "klaviyo.com",
    "optimizely.com",
    "abtasty.com",
    "vwo.com",
    "visualwebsiteoptimizer.com",
    "mouseflow.net",
    "kissmetrics.com",
    "woopra.com",
    "statcounter.com",
    "histats.com",
    "pingdom.net",
    "chartbeat.net",
    "newrelic.com",
    "bam.nr-data.net",
    "js-agent.newrelic.com",
    "adlightning.com",
    "confiant-integrations.net",
    "prebid.org",
    // Heavy Session-Replay, Heatmap & Vietnamese Ad-Network Bandwidth Hogs
    "hotjar.com",
    "clarity.ms",
    "fullstory.com",
    "mouseflow.com",
    "luckyorange.com",
    "crazyegg.com",
    "taboola.com",
    "outbrain.com",
    "criteo.com",
    "criteo.net",
    "mgid.com",
    "admicro.vn",
    "ants.vn",
    "eclick.vn",
    "novanet.vn",
    "ambientplatform.vn",
    "openx.net",
    "casalemedia.com",
    "moatads.com",
    "adsrvr.org",
    "teads.tv",
    "popcash.net",
    "propellerads.com",
];

fn allowlist_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| ALLOWLIST_DOMAINS.iter().copied().collect())
}

fn blocked_domain_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        BLOCKED_DOMAINS
            .iter()
            .filter(|d| !d.contains('/'))
            .copied()
            .collect()
    })
}

fn extract_host_lower(uri_lower: &str) -> &str {
    let rest = uri_lower.split("://").nth(1).unwrap_or(uri_lower);
    let authority = rest.split('/').next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if host_port.starts_with('[') {
        if let Some(end) = host_port.find(']') {
            return &host_port[1..end];
        }
    }
    host_port.split(':').next().unwrap_or("")
}

fn host_matches_set(host: &str, set: &HashSet<&'static str>) -> bool {
    if host.is_empty() {
        return false;
    }
    if set.contains(host) {
        return true;
    }
    let mut cur = host;
    while let Some(dot) = cur.find('.') {
        cur = &cur[dot + 1..];
        if set.contains(cur) {
            return true;
        }
    }
    false
}

/// Checks subresource requests (script, iframe, XHR, image, media) with exact domain-boundary matching.
pub fn should_block_subresource(uri: &str) -> bool {
    let lower = uri.trim().to_ascii_lowercase();
    if lower.is_empty()
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("about:")
    {
        return false;
    }
    let host = extract_host_lower(&lower);
    if host.is_empty() || host_matches_set(host, allowlist_set()) || host.ends_with(".local") {
        return false;
    }
    if lower.contains("youtube.com/pagead/")
        || lower.contains("youtube.com/api/stats/ads")
        || lower.contains("youtube.com/ptracking")
        || lower.contains("youtube.com/get_midroll_info")
        || lower.contains("connect.facebook.net/signals/")
        || lower.contains("facebook.com/tr?")
        || lower.contains("analytics.tiktok.com/i18n/pixel")
        || lower.contains("vcmedia.vn/ads/")
        || lower.contains("/ads/vast")
        || lower.contains("/pagead/aclk")
    {
        return true;
    }
    host_matches_set(host, blocked_domain_set())
}

/// Returns true if a `window.open` popup URL matches a known popunder / gambling / ad redirect target.
pub fn should_block_popup_url(uri: &str) -> bool {
    let lower = uri.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "about:blank" || lower.starts_with("javascript:") {
        return true;
    }
    let host = extract_host_lower(&lower);
    if !host.is_empty() && host_matches_set(host, allowlist_set()) {
        return false;
    }
    if should_block_subresource(&lower) {
        return true;
    }
    lower.contains("/popunder")
        || lower.contains("/popup")
        || lower.contains("onclickads")
        || lower.contains("popads")
        || lower.contains("adsterra")
        || lower.contains("highperformanceformat")
}

static TAB_MEDIA_URLS: OnceLock<std::sync::Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();

fn tab_media_map() -> &'static std::sync::Mutex<HashMap<String, Vec<String>>> {
    TAB_MEDIA_URLS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn looks_like_downloadable_media(uri: &str, is_media_ctx: bool) -> bool {
    let lower = uri.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    if should_block_subresource(&lower) {
        return false;
    }
    let path_only = lower.split('?').next().unwrap_or(&lower);
    if path_only.ends_with(".mp4")
        || path_only.ends_with(".webm")
        || path_only.ends_with(".m4v")
        || path_only.ends_with(".mov")
        || path_only.ends_with(".m3u8")
    {
        return true;
    }
    if is_media_ctx
        && !path_only.ends_with(".ts")
        && !path_only.ends_with(".m4s")
        && !lower.contains("googlevideo.com/videoplayback")
        && !lower.contains("range=")
    {
        return true;
    }
    false
}

fn record_tab_media_url(tab_id: &str, uri: &str) {
    if tab_id.is_empty() || uri.is_empty() {
        return;
    }
    if let Ok(mut map) = tab_media_map().lock() {
        let list = map.entry(tab_id.to_string()).or_default();
        list.retain(|u| u != uri);
        list.insert(0, uri.to_string());
        if list.len() > 8 {
            list.truncate(8);
        }
    }
}

pub fn recent_tab_media_urls(tab_id: &str) -> Vec<String> {
    tab_media_map()
        .lock()
        .ok()
        .and_then(|m| m.get(tab_id).cloned())
        .unwrap_or_default()
}

pub fn clear_tab_media_urls(tab_id: &str) {
    if let Ok(mut map) = tab_media_map().lock() {
        map.remove(tab_id);
    }
}

/// Installs native COM-level WebView2 ad & tracker interception + passive video stream sniffer.
/// URL filters for the network shield: blocked hosts (and subdomains), ad paths, video file URLs.
fn shield_filter_patterns() -> &'static Vec<String> {
    static PATS: OnceLock<Vec<String>> = OnceLock::new();
    PATS.get_or_init(|| {
        let mut v = Vec::new();
        for d in blocked_domain_set() {
            v.push(format!("*://{d}/*"));
            v.push(format!("*://*.{d}/*"));
        }
        for p in [
            "*://*.youtube.com/pagead/*",
            "*://*.youtube.com/api/stats/ads*",
            "*://*.youtube.com/ptracking*",
            "*://*.youtube.com/get_midroll_info*",
            "*://connect.facebook.net/signals/*",
            "*://*.facebook.com/tr?*",
            "*://analytics.tiktok.com/i18n/pixel*",
            "*vcmedia.vn/ads/*",
            "*/ads/vast*",
            "*/pagead/aclk*",
            "*.mp4*",
            "*.webm*",
            "*.m4v*",
            "*.mov*",
            "*.m3u8*",
        ] {
            v.push(p.to_string());
        }
        v
    })
}

pub fn install_network_shield<F>(
    tab_id: String,
    wv: &WebView,
    store: Arc<BrowserStore>,
    shield_on: Arc<AtomicBool>,
    blocked_count: Arc<AtomicU64>,
    on_block: F,
) where
    F: Fn() + 'static,
{
    let core_wv = wv.webview();
    let env = wv.environment();

    // Only requests that could be blocked (ad/tracker hosts, ad paths) or recorded (video files) are
    // routed to this handler. A catch-all `*://*/*` filter made EVERY image/script/XHR of every page
    // wait for a round trip to the UI thread, which slowed loads and stalled pages when the UI was busy.
    let patterns = shield_filter_patterns();
    unsafe {
        let add = |pat: &str, ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT| {
            let hs = HSTRING::from(pat);
            if let Ok(wv22) = core_wv.cast::<ICoreWebView2_22>() {
                let _ = wv22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &hs,
                    ctx,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                );
            } else {
                let _ = core_wv.AddWebResourceRequestedFilter(&hs, ctx);
            }
        };
        for pat in patterns {
            add(pat, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
        }
        // media elements: every <video>/<audio> source, for the video download button
        add("*", COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA);

        let mut token: i64 = 0;
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
            if args.ResourceContext(&mut ctx).is_ok()
                && ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT
            {
                return Ok(());
            }
            let req = args.Request()?;
            let mut uri_ptr = PWSTR::null();
            req.Uri(&mut uri_ptr)?;
            let uri = take_pwstr(uri_ptr);

            if looks_like_downloadable_media(&uri, ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA) {
                record_tab_media_url(&tab_id, &uri);
            }

            if !shield_on.load(Ordering::Relaxed) {
                return Ok(());
            }
            if !should_block_subresource(&uri) {
                return Ok(());
            }
            if store.has_allowlisted_hosts() {
                if let Some(sv) = sender {
                    let mut page_ptr = PWSTR::null();
                    if sv.Source(&mut page_ptr).is_ok() {
                        let page_url = take_pwstr(page_ptr).to_ascii_lowercase();
                        let page_host = extract_host_lower(&page_url);
                        if !page_host.is_empty() && store.is_host_allowlisted(page_host) {
                            return Ok(());
                        }
                    }
                }
            }

            {
                let resp = if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT {
                    env.CreateWebResourceResponse(
                        None,
                        200,
                        w!("OK"),
                        w!("Content-Type: application/javascript; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store"),
                    )?
                } else {
                    env.CreateWebResourceResponse(
                        None,
                        204,
                        w!("No Content"),
                        w!("Access-Control-Allow-Origin: *\r\nCache-Control: no-store"),
                    )?
                };
                args.SetResponse(&resp)?;
                blocked_count.fetch_add(1, Ordering::Relaxed);
                on_block();
            }
            Ok(())
        }));
        let _ = core_wv.add_WebResourceRequested(&handler, &mut token);
    }
}

fn is_key_down(vk: i32) -> bool {
    unsafe { (GetKeyState(vk) as u16 & 0x8000) != 0 }
}

/// Listens for native Win32/WebView2 focus acquisition (`ICoreWebView2Controller::add_GotFocus`).
/// Fires reliably even when clicking inside cross-origin iframes, `<video>` controls, PDFs, or internal pages.
pub fn install_focus_handler<F>(wv: &WebView, on_focus: F)
where
    F: Fn() + 'static,
{
    let ctrl_wv = wv.controller();
    unsafe {
        let mut token: i64 = 0;
        let handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
            on_focus();
            Ok(())
        }));
        let _ = ctrl_wv.add_GotFocus(&handler, &mut token);
    }
}

/// Intercepts standard browser keyboard shortcuts natively via `ICoreWebView2Controller`.
pub fn install_accelerator_keys<F>(wv: &WebView, on_shortcut: F)
where
    F: Fn(ShortcutAction) + 'static,
{
    let ctrl_wv = wv.controller();
    unsafe {
        let mut token: i64 = 0;
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            args.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }

            let mut vk: u32 = 0;
            args.VirtualKey(&mut vk)?;

            let ctrl = is_key_down(0x11); // VK_CONTROL
            let shift = is_key_down(0x10); // VK_SHIFT
            let alt = is_key_down(0x12); // VK_MENU

            let mut swallow = true;
            let action = match (ctrl, shift, alt, vk) {
                (true, true, false, 0x4E) => Some(ShortcutAction::NewIncognitoTab),        // Ctrl+Shift+N
                (true, true, false, 0x50) | (true, false, false, 0x4B) => {
                    Some(ShortcutAction::OpenCommandPalette)                               // Ctrl+Shift+P / Ctrl+K
                }
                (true, true, false, 0x43) => Some(ShortcutAction::CopyCleanUrl),          // Ctrl+Shift+C
                (false, false, true, 0x53) => Some(ShortcutAction::ToggleSplitView),      // Alt+S
                (false, false, true, 0x50) => Some(ShortcutAction::TogglePiP),            // Alt+P
                (true, true, false, 0x54) => Some(ShortcutAction::ReopenClosedTab),        // Ctrl+Shift+T
                (true, true, false, 0x49) => Some(ShortcutAction::ToggleDevTools),         // Ctrl+Shift+I
                (true, true, false, 0x41) => Some(ShortcutAction::ToggleSidebar),          // Ctrl+Shift+A
                (true, true, false, 0x42) => Some(ShortcutAction::ToggleBookmarksBar),     // Ctrl+Shift+B
                (true, true, false, 0x4F) => Some(ShortcutAction::OpenBookmarks),          // Ctrl+Shift+O
                (true, true, false, 0x53) => Some(ShortcutAction::CapturePage),            // Ctrl+Shift+S
                (true, true, false, 0x2E) => Some(ShortcutAction::ClearBrowsingData),      // Ctrl+Shift+Delete
                (true, true, false, 0x09) => Some(ShortcutAction::PrevTab),                // Ctrl+Shift+Tab
                (true, true, false, 0x52) | (false, true, false, 0x74) | (true, false, false, 0x74) => {
                    Some(ShortcutAction::HardReload)                                       // Ctrl+Shift+R / Shift+F5 / Ctrl+F5
                }
                (true, false, false, 0x50) => Some(ShortcutAction::Print),                 // Ctrl+P
                (true, false, false, 0x55) => Some(ShortcutAction::ViewSource),            // Ctrl+U
                (true, false, false, 0x47) | (false, false, false, 0x72) => Some(ShortcutAction::FindStep(false)), // Ctrl+G / F3
                (true, true, false, 0x47) | (false, true, false, 0x72) => Some(ShortcutAction::FindStep(true)),    // Ctrl+Shift+G / Shift+F3
                (true, false, false, 0x22) => Some(ShortcutAction::NextTab),               // Ctrl+PageDown
                (true, false, false, 0x21) => Some(ShortcutAction::PrevTab),               // Ctrl+PageUp
                (true, true, false, 0x57) => Some(ShortcutAction::CloseWindow),            // Ctrl+Shift+W
                (true, true, false, 0x51) => Some(ShortcutAction::QuitApp),                // Ctrl+Shift+Q
                (false, false, true, 0x24) => Some(ShortcutAction::GoHome),                // Alt+Home
                (true, false, false, 0x4E) => Some(ShortcutAction::NewTab),                // Ctrl+N (single window)
                (true, false, false, 0x54) => Some(ShortcutAction::NewTab),                // Ctrl+T
                (true, false, false, 0x57 | 0x73) => Some(ShortcutAction::CloseTab),       // Ctrl+W / Ctrl+F4
                (true, false, false, 0x48) => Some(ShortcutAction::OpenHistory),           // Ctrl+H
                (true, false, false, 0x4A) => Some(ShortcutAction::OpenDownloads),         // Ctrl+J
                (true, false, false, 0x44) => Some(ShortcutAction::ToggleBookmark),        // Ctrl+D
                (true, false, false, 0xBC) => Some(ShortcutAction::OpenSettings),          // Ctrl+,
                (true, false, false, 0x09) => Some(ShortcutAction::NextTab),               // Ctrl+Tab
                (true, false, false, k @ 0x31..=0x38) => {
                    Some(ShortcutAction::SelectTabIndex((k - 0x31) as usize))
                }
                (true, false, false, 0x39) => Some(ShortcutAction::SelectLastTab),         // Ctrl+9
                (true, false, false, 0x4C) => Some(ShortcutAction::FocusOmnibox),          // Ctrl+L
                (false, false, true, 0x44) => Some(ShortcutAction::FocusOmnibox),          // Alt+D
                (false, false, false, 0x75) => Some(ShortcutAction::FocusOmnibox),         // F6
                (true, false, false, 0x52) | (false, false, false, 0x74) => {
                    Some(ShortcutAction::Reload)                                           // Ctrl+R / F5
                }
                (false, false, true, 0x25) => Some(ShortcutAction::Back),                  // Alt+Left
                (false, false, true, 0x27) => Some(ShortcutAction::Forward),               // Alt+Right
                (false, false, false, 0xA6) => Some(ShortcutAction::Back),                 // VK_BROWSER_BACK
                (false, false, false, 0xA7) => Some(ShortcutAction::Forward),              // VK_BROWSER_FORWARD
                (false, false, false, 0xA8) => Some(ShortcutAction::Reload),               // VK_BROWSER_REFRESH
                (false, false, true, 0x52) => Some(ShortcutAction::ToggleReaderMode),      // Alt+R
                (true, false, false, 0x46) => Some(ShortcutAction::OpenFindBar),           // Ctrl+F
                (false, false, false, 0x1B) => {
                    swallow = false;
                    Some(ShortcutAction::CloseFindBar)                                     // Esc
                }
                (true, false, false, 0xBB | 0x6B) => Some(ShortcutAction::ZoomIn),         // Ctrl+= / +
                (true, false, false, 0xBD | 0x6D) => Some(ShortcutAction::ZoomOut),        // Ctrl+-
                (true, false, false, 0x30 | 0x60) => Some(ShortcutAction::ZoomReset),      // Ctrl+0
                (false, false, false, 0x7A) => Some(ShortcutAction::ToggleFullscreen),     // F11
                (false, false, false, 0x7B) => Some(ShortcutAction::ToggleDevTools),       // F12
                _ => None,
            };

            if let Some(act) = action {
                if swallow {
                    let _ = args.SetHandled(true);
                }
                on_shortcut(act);
            }
            Ok(())
        }));
        let _ = ctrl_wv.add_AcceleratorKeyPressed(&handler, &mut token);
    }
}

fn take_pwstr(pw: PWSTR) -> String {
    if pw.is_null() {
        return String::new();
    }
    let s = unsafe { pw.to_string().unwrap_or_default() };
    unsafe { CoTaskMemFree(pw.as_ptr() as *const c_void) };
    s
}

/// Hooks WebView2 downloads natively, intercepts Chrome Web Store `.crx` downloads, and emits live progress.
pub fn install_download_manager<F, G>(
    wv: &WebView,
    store: Arc<BrowserStore>,
    is_incognito: bool,
    on_update: F,
    on_crx_ready: G,
) where
    F: Fn() + Send + Sync + 'static,
    G: Fn(PathBuf) + Send + Sync + 'static,
{
    let core_wv = wv.webview();
    let cb = Arc::new(on_update);
    let crx_cb = Arc::new(on_crx_ready);

    unsafe {
        let Ok(wv4) = core_wv.cast::<ICoreWebView2_4>() else {
            return;
        };
        let mut token: i64 = 0;
        let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            // Suppress default Edge floating bubble so our Matte Graphite Downloads hub manages UX cleanly.
            let _ = args.SetHandled(true);

            let Ok(op) = args.DownloadOperation() else {
                return Ok(());
            };

            let mut uri_ptr = PWSTR::null();
            let _ = op.Uri(&mut uri_ptr);
            let url = take_pwstr(uri_ptr);

            let mut path_ptr = PWSTR::null();
            let _ = args.ResultFilePath(&mut path_ptr);
            let path = take_pwstr(path_ptr);
            let file_name = Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "download".to_string());

            // Edge WebView2 rewrites Chrome Web Store updates to `permanently-removed.invalid`, failing at 0 bytes.
            // Cancel WebView2's dead request and stream directly from Google's CRX CDN, then unpack & install.
            if let Some((real_url, ext_id)) = nano_browse::storage::rewrite_webstore_crx_url(&url) {
                let _ = args.SetCancel(true);
                let clean_name = ext_id
                    .as_deref()
                    .map(|id| format!("{id}.crx"))
                    .unwrap_or_else(|| {
                        if file_name.to_ascii_lowercase().ends_with(".crx") {
                            file_name.clone()
                        } else {
                            format!("{file_name}.crx")
                        }
                    });
                let dest_path = store.default_user_downloads_dir().join(&clean_name);
                if !is_incognito {
                    store.remove_broken_webstore_downloads(ext_id.as_deref().unwrap_or(&clean_name));
                }

                let dl_id = format!("dl_{}", now_epoch_ms());
                let started_ms = now_epoch_ms();
                if !is_incognito {
                    store.upsert_download_progress(
                        DownloadEntry {
                            id: dl_id.clone(),
                            file_name: clean_name.clone(),
                            url: real_url.clone(),
                            path: dest_path.to_string_lossy().to_string(),
                            total_bytes: 0,
                            received_bytes: 0,
                            state: "in_progress".to_string(),
                            started_ms,
                        },
                        true,
                    );
                    cb();
                }

                let cancel_flag = Arc::new(AtomicBool::new(false));
                register_custom_download_cancel(&dl_id, Arc::clone(&cancel_flag));

                let store_bg = Arc::clone(&store);
                let cb_bg = Arc::clone(&cb);
                let crx_bg = Arc::clone(&crx_cb);
                let dl_id_bg = dl_id.clone();
                std::thread::spawn(move || {
                    let res = nano_browse::storage::download_url_to_path_with_progress(
                        &store_bg,
                        &dl_id_bg,
                        &clean_name,
                        &real_url,
                        &dest_path,
                        Some(&cancel_flag),
                        !is_incognito,
                        || cb_bg(),
                    );
                    unregister_custom_download_cancel(&dl_id_bg);
                    if let Ok(done) = res {
                        crx_bg(PathBuf::from(done.path));
                    }
                });
                return Ok(());
            }

            let mut total_bytes: i64 = 0;
            let _ = op.TotalBytesToReceive(&mut total_bytes);
            let mut received_bytes: i64 = 0;
            let _ = op.BytesReceived(&mut received_bytes);

            let dl_id = format!("dl_{}", now_epoch_ms());
            let started_ms = now_epoch_ms();
            ACTIVE_DOWNLOAD_OPS.with(|m| {
                m.borrow_mut().insert(dl_id.clone(), op.clone());
            });

            if !is_incognito {
                store.upsert_download(DownloadEntry {
                    id: dl_id.clone(),
                    file_name: file_name.clone(),
                    url: url.clone(),
                    path: path.clone(),
                    total_bytes,
                    received_bytes,
                    state: "in_progress".to_string(),
                    started_ms,
                });
                cb();
            }

            if !is_incognito {
                let store_br = Arc::clone(&store);
                let cb_br = Arc::clone(&cb);
                let id_br = dl_id.clone();
                let url_br = url.clone();
                let path_br = path.clone();
                let name_br = file_name.clone();
                let last_emit = Arc::new(AtomicU64::new(0));
                let last_disk = Arc::new(AtomicU64::new(0));
                let mut br_token: i64 = 0;
                let bytes_handler =
                    BytesReceivedChangedEventHandler::create(Box::new(move |sender, _| {
                        let Some(dl_op) = sender else {
                            return Ok(());
                        };
                        let mut dl_state = COREWEBVIEW2_DOWNLOAD_STATE(0);
                        let _ = dl_op.State(&mut dl_state);
                        if dl_state != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                            return Ok(());
                        }
                        let now = now_epoch_ms();
                        let prev = last_emit.load(Ordering::Relaxed);
                        if now.saturating_sub(prev) < 100 {
                            return Ok(());
                        }
                        last_emit.store(now, Ordering::Relaxed);

                        let mut total: i64 = 0;
                        let _ = dl_op.TotalBytesToReceive(&mut total);
                        let mut recv: i64 = 0;
                        let _ = dl_op.BytesReceived(&mut recv);

                        let prev_disk = last_disk.load(Ordering::Relaxed);
                        let persist_disk = now.saturating_sub(prev_disk) >= 1500;
                        if persist_disk {
                            last_disk.store(now, Ordering::Relaxed);
                        }

                        store_br.upsert_download_progress(
                            DownloadEntry {
                                id: id_br.clone(),
                                file_name: name_br.clone(),
                                url: url_br.clone(),
                                path: path_br.clone(),
                                total_bytes: total,
                                received_bytes: recv,
                                state: "in_progress".to_string(),
                                started_ms,
                            },
                            persist_disk,
                        );
                        cb_br();
                        Ok(())
                    }));
                let _ = op.add_BytesReceivedChanged(&bytes_handler, &mut br_token);
            }

            let store_st = Arc::clone(&store);
            let cb_st = Arc::clone(&cb);
            let crx_st = Arc::clone(&crx_cb);
            let crx_triggered = Arc::new(AtomicBool::new(false));
            let id_st = dl_id.clone();
            let url_st = url.clone();
            let path_st = path.clone();
            let name_st = file_name.clone();
            let mut st_token: i64 = 0;
            let state_handler = StateChangedEventHandler::create(Box::new(move |sender, _| {
                let Some(dl_op) = sender else {
                    return Ok(());
                };
                let mut dl_state = COREWEBVIEW2_DOWNLOAD_STATE(0);
                let _ = dl_op.State(&mut dl_state);
                let mut total: i64 = 0;
                let _ = dl_op.TotalBytesToReceive(&mut total);
                let mut recv: i64 = 0;
                let _ = dl_op.BytesReceived(&mut recv);
                let mut can_resume = BOOL(0);
                let _ = dl_op.CanResume(&mut can_resume);
                let state_str = match dl_state {
                    COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => "completed",
                    COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => {
                        if can_resume.as_bool() {
                            "paused"
                        } else {
                            "interrupted"
                        }
                    }
                    _ => "in_progress",
                };
                if state_str == "completed" && total <= 0 {
                    total = recv;
                }
                if matches!(state_str, "completed" | "interrupted") {
                    ACTIVE_DOWNLOAD_OPS.with(|m| {
                        m.borrow_mut().remove(&id_st);
                    });
                }
                if !is_incognito {
                    store_st.upsert_download(DownloadEntry {
                        id: id_st.clone(),
                        file_name: name_st.clone(),
                        url: url_st.clone(),
                        path: path_st.clone(),
                        total_bytes: total,
                        received_bytes: recv,
                        state: state_str.to_string(),
                        started_ms,
                    });
                    cb_st();
                    if state_str == "completed"
                        && path_st.to_ascii_lowercase().ends_with(".crx")
                        && !crx_triggered.swap(true, Ordering::SeqCst)
                    {
                        crx_st(PathBuf::from(&path_st));
                    }
                }
                Ok(())
            }));
            let _ = op.add_StateChanged(&state_handler, &mut st_token);
            Ok(())
        }));
        let _ = wv4.add_DownloadStarting(&handler, &mut token);
    }
}

/// Clears WebView2 profile browsing data (cookies, cache, history, storage) asynchronously.
pub fn clear_webview_browsing_data<F>(wv: &WebView, on_done: F)
where
    F: Fn() + 'static,
{
    let core_wv = wv.webview();
    unsafe {
        if let Ok(wv13) = core_wv.cast::<ICoreWebView2_13>() {
            if let Ok(profile) = wv13.Profile() {
                if let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>() {
                    let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |_| {
                        on_done();
                        Ok(())
                    }));
                    let _ = profile2.ClearBrowsingDataAll(&handler);
                }
            }
        }
    }
}

/// Enables Windows 11 dark-mode styling for native Win32 popup menus via `uxtheme.dll`.
pub fn enable_win32_dark_menus() {
    static INIT: Once = Once::new();
    INIT.call_once(|| unsafe {
        let dll: Vec<u16> = "uxtheme.dll\0".encode_utf16().collect();
        let hmod = LoadLibraryW(dll.as_ptr());
        if hmod.is_null() {
            return;
        }
        // Ordinal 135: SetPreferredAppMode(2 = ForceDark)
        let set_mode = GetProcAddress(hmod, 135usize as *const u8);
        if !set_mode.is_null() {
            let f: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            let _ = f(2);
        }
        // Ordinal 136: FlushMenuThemes()
        let flush = GetProcAddress(hmod, 136usize as *const u8);
        if !flush.is_null() {
            let f: unsafe extern "system" fn() = std::mem::transmute(flush);
            f();
        }
    });
}

/// Captures `ICoreWebView2` navigation failures with WebView2's built-in Edge error page disabled.
pub fn install_error_page_handler<F>(wv: &WebView, on_error: F)
where
    F: Fn(String, i32, i32) + 'static,
{
    let core_wv = wv.webview();
    unsafe {
        if let Ok(settings) = core_wv.Settings() {
            let _ = settings.SetIsBuiltInErrorPageEnabled(false);
            let _ = settings.SetAreDefaultContextMenusEnabled(false);
            if let Ok(settings2) = settings.cast::<ICoreWebView2Settings2>() {
                let mut ua_ptr = PWSTR::null();
                if settings2.UserAgent(&mut ua_ptr).is_ok() {
                    let ua = take_pwstr(ua_ptr);
                    if ua.contains("WebView") {
                        let clean = ua
                            .replace(" WebView", "")
                            .replace("WebView ", "")
                            .replace("WebView", "");
                        let h_clean = HSTRING::from(clean);
                        let _ = settings2.SetUserAgent(&h_clean);
                    }
                }
            }
        }
        let mut token: i64 = 0;
        let handler = NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut ok = BOOL(0);
            if args.IsSuccess(&mut ok).is_err() || ok.as_bool() {
                return Ok(());
            }
            let mut http_code: i32 = 0;
            if let Ok(args2) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                let _ = args2.HttpStatusCode(&mut http_code);
            }
            let mut status = COREWEBVIEW2_WEB_ERROR_STATUS(0);
            let _ = args.WebErrorStatus(&mut status);
            // Let real origin HTTP 4xx/5xx HTML responses (status 8 = ERROR_HTTP_INVALID_SERVER_RESPONSE,
            // e.g. Cloudflare challenges, auth gates, SPA 404s) render directly.
            if http_code > 0 && status.0 == 8 {
                return Ok(());
            }
            if status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED
                || status == COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED
                || status == COREWEBVIEW2_WEB_ERROR_STATUS_VALID_AUTHENTICATION_CREDENTIALS_REQUIRED
                || status == COREWEBVIEW2_WEB_ERROR_STATUS_VALID_PROXY_AUTHENTICATION_REQUIRED
            {
                return Ok(());
            }
            let uri = if let Some(sv) = sender {
                let mut uri_ptr = PWSTR::null();
                if sv.Source(&mut uri_ptr).is_ok() {
                    take_pwstr(uri_ptr)
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            let lower = uri.to_ascii_lowercase();
            if uri.is_empty()
                || lower.starts_with("about:")
                || lower.starts_with("http://127.0.0.1:")
                || lower.starts_with("http://localhost:")
            {
                return Ok(());
            }
            let tunnel_err = nano_browse::tunnel::last_tunnel_error_for_url(&uri);
            let effective_status = if status == COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN {
                if let Some(te) = tunnel_err {
                    te
                } else if http_code == 0 || http_code == 502 {
                    0
                } else {
                    return Ok(());
                }
            } else {
                tunnel_err.unwrap_or(status.0)
            };
            on_error(uri, effective_status, 0);
            Ok(())
        }));
        let _ = core_wv.add_NavigationCompleted(&handler, &mut token);
    }
}

/// Returns whether WebView2 has an active native back-history entry (eligible for instant bfcache restore).
pub fn webview_can_go_back(wv: &WebView) -> bool {
    let core_wv = wv.webview();
    let mut b = BOOL(0);
    unsafe { core_wv.CanGoBack(&mut b).is_ok() && b.as_bool() }
}

/// Returns whether WebView2 has an active native forward-history entry (eligible for instant bfcache restore).
pub fn webview_can_go_forward(wv: &WebView) -> bool {
    let core_wv = wv.webview();
    let mut b = BOOL(0);
    unsafe { core_wv.CanGoForward(&mut b).is_ok() && b.as_bool() }
}

/// Navigates backward using WebView2's native history stack (`bfcache` / preserved scroll & state).
pub fn webview_go_back(wv: &WebView) -> bool {
    let core_wv = wv.webview();
    unsafe { core_wv.GoBack().is_ok() }
}

/// Navigates forward using WebView2's native history stack (`bfcache` / preserved scroll & state).
pub fn webview_go_forward(wv: &WebView) -> bool {
    let core_wv = wv.webview();
    unsafe { core_wv.GoForward().is_ok() }
}

/// Stops any active navigation or resource fetches in the WebView.
pub fn webview_stop(wv: &WebView) {
    let core_wv = wv.webview();
    unsafe {
        let _ = core_wv.Stop();
    }
}

/// Suspends a hidden background WebView (`ICoreWebView2_3::TrySuspend`) to drastically cut idle RAM while keeping DOM state.
pub fn try_suspend_webview(wv: &WebView) {
    let core_wv = wv.webview();
    unsafe {
        if let Ok(wv3) = core_wv.cast::<ICoreWebView2_3>() {
            let handler = TrySuspendCompletedHandler::create(Box::new(|_hr, _ok| Ok(())));
            let _ = wv3.TrySuspend(&handler);
        }
    }
}

/// Resumes a suspended WebView (`ICoreWebView2_3::Resume`) before showing it to the user.
pub fn resume_webview(wv: &WebView) {
    let core_wv = wv.webview();
    unsafe {
        if let Ok(wv3) = core_wv.cast::<ICoreWebView2_3>() {
            let _ = wv3.Resume();
        }
    }
}

/// Listens for WebView2 `HistoryChanged` events (including SPA `pushState`/`replaceState`/`popstate`).
pub fn install_history_changed_handler<F>(wv: &WebView, on_change: F)
where
    F: Fn() + 'static,
{
    let core_wv = wv.webview();
    unsafe {
        let mut token: i64 = 0;
        let handler = HistoryChangedEventHandler::create(Box::new(move |_, _| {
            on_change();
            Ok(())
        }));
        let _ = core_wv.add_HistoryChanged(&handler, &mut token);
    }
}

/// Captures a PNG screenshot via Chrome DevTools Protocol (`Page.captureScreenshot`).
#[derive(Debug, Clone, Copy)]
pub enum CaptureClip {
    Viewport,
    FullPage { width: u32, height: u32 },
}

fn call_cdp_base64_data<F>(
    wv: &WebView,
    method: PCWSTR,
    params: &str,
    err_prefix: &'static str,
    on_done: F,
) where
    F: FnOnce(Result<String, String>) + 'static,
{
    let core_wv = wv.webview();
    let cb_cell = Arc::new(std::sync::Mutex::new(Some(on_done)));
    let cb_cell_err = Arc::clone(&cb_cell);
    let h_params = HSTRING::from(params);

    unsafe {
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, res_json| {
            let result = if let Err(e) = hr {
                Err(format!("{err_prefix}: {e}"))
            } else {
                match serde_json::from_str::<Value>(&res_json) {
                    Ok(v) => v["data"]
                        .as_str()
                        .map(|s| s.to_string())
                        .ok_or_else(|| format!("{err_prefix}: thiếu dữ liệu base64")),
                    Err(e) => Err(format!("Invalid CDP JSON: {e}")),
                }
            };
            if let Some(cb) = cb_cell.lock().unwrap().take() {
                cb(result);
            }
            Ok(())
        }));
        if let Err(e) = core_wv.CallDevToolsProtocolMethod(method, &h_params, &handler) {
            if let Some(cb) = cb_cell_err.lock().unwrap().take() {
                cb(Err(format!("CallDevToolsProtocolMethod failed: {e}")));
            }
        }
    }
}

fn call_cdp_json<F>(
    core_wv: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    method: PCWSTR,
    params: &str,
    on_done: F,
) where
    F: FnOnce(Result<Value, String>) + 'static,
{
    let cb_cell = Arc::new(std::sync::Mutex::new(Some(on_done)));
    let cb_cell_err = Arc::clone(&cb_cell);
    let h_params = HSTRING::from(params);
    unsafe {
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, res_json| {
            let result = if let Err(e) = hr {
                Err(format!("CDP call failed: {e}"))
            } else if res_json.trim().is_empty() {
                Ok(Value::Object(serde_json::Map::new()))
            } else {
                serde_json::from_str::<Value>(&res_json)
                    .map_err(|e| format!("Invalid CDP JSON: {e}"))
            };
            if let Some(cb) = cb_cell.lock().unwrap().take() {
                cb(result);
            }
            Ok(())
        }));
        if let Err(e) = core_wv.CallDevToolsProtocolMethod(method, &h_params, &handler) {
            if let Some(cb) = cb_cell_err.lock().unwrap().take() {
                cb(Err(format!("CallDevToolsProtocolMethod failed: {e}")));
            }
        }
    }
}

/// Attaches one or more local files directly to an `<input type="file">` via CDP
/// (`DOM.getDocument` -> `DOM.querySelector` -> `DOM.setFileInputFiles`).
// ---- Script dialogs in hidden agent mode -------------------------------------------------------------
// A native alert()/confirm()/prompt() on an invisible window would block the page (and every agent call)
// forever. In hidden mode each tab answers dialogs automatically and logs them for the agent to read.
static DIALOG_POLICY: OnceLock<std::sync::Mutex<(bool, Option<String>)>> = OnceLock::new();
static DIALOG_LOG: OnceLock<std::sync::Mutex<Vec<Value>>> = OnceLock::new();

fn dialog_policy() -> &'static std::sync::Mutex<(bool, Option<String>)> {
    DIALOG_POLICY.get_or_init(|| std::sync::Mutex::new((true, None)))
}
fn dialog_log_store() -> &'static std::sync::Mutex<Vec<Value>> {
    DIALOG_LOG.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// `accept` = OK/confirm (true) vs Cancel; `prompt_text` = what prompt() returns (None = its default text).
pub fn set_dialog_policy(accept: bool, prompt_text: Option<String>) {
    if let Ok(mut p) = dialog_policy().lock() {
        *p = (accept, prompt_text);
    }
}

pub fn dialog_state(clear: bool) -> Value {
    let (accept, text) = dialog_policy().lock().map(|p| p.clone()).unwrap_or((true, None));
    let mut log = dialog_log_store().lock().unwrap();
    let entries = log.clone();
    if clear {
        log.clear();
    }
    json!({ "policy": if accept { "accept" } else { "dismiss" }, "prompt_text": text, "dialogs": entries })
}

pub fn install_script_dialog_autohandler(wv: &WebView) {
    let core = wv.webview();
    unsafe {
        if let Ok(settings) = core.Settings() {
            let _ = settings.SetAreDefaultScriptDialogsEnabled(false);
        }
        let handler = ScriptDialogOpeningEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT;
            let _ = args.Kind(&mut kind);
            let mut msg_ptr = PWSTR::null();
            let _ = args.Message(&mut msg_ptr);
            let message = take_pwstr(msg_ptr);
            let mut uri_ptr = PWSTR::null();
            let _ = args.Uri(&mut uri_ptr);
            let uri = take_pwstr(uri_ptr);
            let mut def_ptr = PWSTR::null();
            let _ = args.DefaultText(&mut def_ptr);
            let default_text = take_pwstr(def_ptr);
            let (accept, text) = dialog_policy().lock().map(|p| p.clone()).unwrap_or((true, None));
            let kind_s = if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_CONFIRM {
                "confirm"
            } else if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_PROMPT {
                "prompt"
            } else if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD {
                "beforeunload"
            } else {
                "alert"
            };
            // alert has only OK: always accept it; the policy decides the others.
            let do_accept = accept || kind_s == "alert";
            let mut answered = Value::Bool(do_accept);
            if do_accept {
                if kind_s == "prompt" {
                    let t = text.clone().unwrap_or_else(|| default_text.clone());
                    let _ = args.SetResultText(&HSTRING::from(t.as_str()));
                    answered = Value::String(t);
                }
                let _ = args.Accept();
            }
            if let Ok(mut log) = dialog_log_store().lock() {
                log.push(json!({ "kind": kind_s, "message": message, "url": uri, "default_text": default_text,
                                 "answered": answered, "ts": now_epoch_ms() }));
                let n = log.len();
                if n > 50 {
                    log.drain(..n - 50);
                }
            }
            Ok(())
        }));
        let mut token: i64 = 0;
        let _ = core.add_ScriptDialogOpening(&handler, &mut token);
    }
}

/// Reload bypassing the cache (Ctrl+Shift+R / Ctrl+F5).
pub fn hard_reload(wv: &WebView) {
    let core = wv.webview();
    call_cdp_json(&core, w!("Page.reload"), r#"{"ignoreCache":true}"#, |_| {});
}

/// Trusted mouse move via CDP: unlike synthetic JS events it triggers CSS `:hover`, hover-intent menus
/// and tooltips. `then` runs on the UI thread once the move is dispatched.
pub fn cdp_mouse_move<F>(wv: &WebView, x: f64, y: f64, then: F)
where
    F: FnOnce() + 'static,
{
    let core = wv.webview();
    let p = json!({ "type": "mouseMoved", "x": x, "y": y }).to_string();
    call_cdp_json(&core, w!("Input.dispatchMouseEvent"), &p, move |_| then());
}

/// Drops local files onto an element with trusted CDP drag events (dragEnter → dragOver → drop), the
/// same as dragging them in from Explorer. For upload areas that have no `<input type=file>`.
fn drop_files_on_node<F>(
    core: ICoreWebView2,
    node_id: i64,
    sel: String,
    files: Vec<String>,
    cb: Arc<std::sync::Mutex<Option<F>>>,
) where
    F: FnOnce(Result<Value, String>) + 'static,
{
    let fail = |cb: &Arc<std::sync::Mutex<Option<F>>>, msg: String| {
        if let Some(f) = cb.lock().unwrap().take() {
            f(Err(msg));
        }
    };
    let core2 = core.clone();
    let p = json!({ "nodeId": node_id }).to_string();
    let p2 = p.clone();
    call_cdp_json(&core, w!("DOM.scrollIntoViewIfNeeded"), &p2, move |_| {
        let core3 = core2.clone();
        call_cdp_json(&core2, w!("DOM.getBoxModel"), &p, move |box_res| {
            let quad = match box_res {
                Ok(v) => v["model"]["border"].as_array().cloned().unwrap_or_default(),
                Err(e) => return fail(&cb, format!("Phần tử '{sel}' không phải ô chọn file và không đo được vị trí để thả file: {e}")),
            };
            let n: Vec<f64> = quad.iter().filter_map(|x| x.as_f64()).collect();
            if n.len() < 8 {
                return fail(&cb, format!("Phần tử '{sel}' không hiển thị, không thả file được"));
            }
            let x = (n[0] + n[2] + n[4] + n[6]) / 4.0;
            let y = (n[1] + n[3] + n[5] + n[7]) / 4.0;
            let data = json!({ "items": [], "files": files, "dragOperationsMask": 1 });
            let ev = |t: &str| json!({ "type": t, "x": x, "y": y, "data": data, "modifiers": 0 }).to_string();
            let (enter, over, drop) = (ev("dragEnter"), ev("dragOver"), ev("drop"));
            let core4 = core3.clone();
            call_cdp_json(&core3, w!("Input.dispatchDragEvent"), &enter, move |r1| {
                if let Err(e) = r1 {
                    return fail(&cb, format!("Thả file thất bại (dragEnter): {e}"));
                }
                let core5 = core4.clone();
                call_cdp_json(&core4, w!("Input.dispatchDragEvent"), &over, move |_| {
                    call_cdp_json(&core5, w!("Input.dispatchDragEvent"), &drop, move |r3| {
                        let out = match r3 {
                            Ok(_) => Ok(json!({
                                "ok": true,
                                "method": "drop",
                                "selector": sel,
                                "files": files,
                                "count": files.len(),
                                "at": { "x": x, "y": y }
                            })),
                            Err(e) => Err(format!("Thả file thất bại (drop): {e}")),
                        };
                        if let Some(f) = cb.lock().unwrap().take() {
                            f(out);
                        }
                    });
                });
            });
        });
    });
}

pub fn upload_files_via_cdp<F>(wv: &WebView, selector: &str, files: Vec<String>, on_done: F)
where
    F: FnOnce(Result<Value, String>) + 'static,
{
    let core_wv = wv.webview();
    let core_wv2 = core_wv.clone();
    let sel = selector.to_string();
    let cb_cell = Arc::new(std::sync::Mutex::new(Some(on_done)));
    let cb1 = Arc::clone(&cb_cell);

    call_cdp_json(&core_wv, w!("DOM.getDocument"), r#"{"depth":0,"pierce":true}"#, move |doc_res| {
        let root_id = match doc_res {
            Ok(v) => v["root"]["nodeId"].as_i64().unwrap_or(0),
            Err(e) => {
                if let Some(cb) = cb1.lock().unwrap().take() {
                    cb(Err(format!("DOM.getDocument failed: {e}")));
                }
                return;
            }
        };
        if root_id == 0 {
            if let Some(cb) = cb1.lock().unwrap().take() {
                cb(Err("DOM.getDocument returned empty root nodeId".into()));
            }
            return;
        }
        let q_params = json!({ "nodeId": root_id, "selector": sel }).to_string();
        let core_wv3 = core_wv2.clone();
        let cb2 = Arc::clone(&cb1);
        call_cdp_json(&core_wv2, w!("DOM.querySelector"), &q_params, move |q_res| {
            let node_id = match q_res {
                Ok(v) => v["nodeId"].as_i64().unwrap_or(0),
                Err(e) => {
                    if let Some(cb) = cb2.lock().unwrap().take() {
                        cb(Err(format!("DOM.querySelector failed: {e}")));
                    }
                    return;
                }
            };
            if node_id == 0 {
                if let Some(cb) = cb2.lock().unwrap().take() {
                    cb(Err(format!("Không tìm thấy phần tử upload khớp selector '{sel}'")));
                }
                return;
            }
            let set_params = json!({ "nodeId": node_id, "files": files }).to_string();
            let files_ret = files.clone();
            let sel_ret = sel.clone();
            let cb3 = Arc::clone(&cb2);
            let core_wv4 = core_wv3.clone();
            call_cdp_json(&core_wv3, w!("DOM.setFileInputFiles"), &set_params, move |set_res| {
                match set_res {
                    Ok(_) => {
                        if let Some(cb) = cb3.lock().unwrap().take() {
                            cb(Ok(json!({
                                "ok": true,
                                "method": "file_input",
                                "selector": sel_ret,
                                "files": files_ret,
                                "count": files_ret.len()
                            })));
                        }
                    }
                    // Not an <input type=file>: treat the element as a drop zone and drop the files on it.
                    Err(_) => drop_files_on_node(core_wv4, node_id, sel_ret, files_ret, cb3),
                }
            });
        });
    });
}

pub fn capture_cdp_screenshot<F>(wv: &WebView, clip: CaptureClip, on_done: F)
where
    F: FnOnce(Result<String, String>) + 'static,
{
    let params = match clip {
        CaptureClip::FullPage { width, height } => json!({
            "format": "png",
            "fromSurface": true,
            "captureBeyondViewport": true,
            "clip": {
                "x": 0,
                "y": 0,
                "width": width.max(320),
                "height": height.clamp(200, 10500),
                "scale": 1
            }
        })
        .to_string(),
        CaptureClip::Viewport => json!({
            "format": "png",
            "fromSurface": true
        })
        .to_string(),
    };

    call_cdp_base64_data(wv, w!("Page.captureScreenshot"), &params, "CDP screenshot error", on_done);
}

/// Prints the current page to PDF bytes (base64) via CDP `Page.printToPDF`.
pub fn print_cdp_pdf<F>(wv: &WebView, on_done: F)
where
    F: FnOnce(Result<String, String>) + 'static,
{
    let params = json!({
        "printBackground": true,
        "preferCSSPageSize": true
    })
    .to_string();
    call_cdp_base64_data(wv, w!("Page.printToPDF"), &params, "CDP printToPDF error", on_done);
}

/// Copies a PNG buffer onto the Windows clipboard as both `"PNG"` and `CF_BITMAP`.
pub fn copy_png_to_clipboard(hwnd: isize, png_bytes: &[u8]) -> bool {
    if png_bytes.is_empty() {
        return false;
    }

    #[repr(C)]
    struct GdiplusStartupInput {
        version: u32,
        debug_event_callback: *const c_void,
        suppress_background_thread: i32,
        suppress_external_codecs: i32,
    }

    unsafe {
        if OpenClipboard(hwnd as *mut c_void) == 0 {
            return false;
        }
        let _ = EmptyClipboard();

        let mut any_ok = false;

        // 1. Native "PNG" registered clipboard format (preserves alpha + lossless compression)
        let fmt_w: Vec<u16> = "PNG\0".encode_utf16().collect();
        let png_fmt = RegisterClipboardFormatW(fmt_w.as_ptr());
        if png_fmt != 0 {
            let hmem = GlobalAlloc(0x0002 /* GMEM_MOVEABLE */, png_bytes.len());
            if !hmem.is_null() {
                let ptr = GlobalLock(hmem) as *mut u8;
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(png_bytes.as_ptr(), ptr, png_bytes.len());
                    let _ = GlobalUnlock(hmem);
                    if SetClipboardData(png_fmt, hmem).is_null() {
                        let _ = GlobalFree(hmem);
                    } else {
                        any_ok = true;
                    }
                } else {
                    let _ = GlobalFree(hmem);
                }
            }
        }

        // 2. Standard CF_BITMAP (2) fallback for universal Ctrl+V in Windows apps
        let shlwapi_w: Vec<u16> = "shlwapi.dll\0".encode_utf16().collect();
        let gdiplus_w: Vec<u16> = "gdiplus.dll\0".encode_utf16().collect();
        let h_shl = LoadLibraryW(shlwapi_w.as_ptr());
        let h_gdp = LoadLibraryW(gdiplus_w.as_ptr());
        if !h_shl.is_null() && !h_gdp.is_null() {
            let p_mem_stream = GetProcAddress(h_shl, b"SHCreateMemStream\0".as_ptr());
            let p_startup = GetProcAddress(h_gdp, b"GdiplusStartup\0".as_ptr());
            let p_from_stream = GetProcAddress(h_gdp, b"GdipCreateBitmapFromStream\0".as_ptr());
            let p_to_hbm = GetProcAddress(h_gdp, b"GdipCreateHBITMAPFromBitmap\0".as_ptr());
            let p_dispose = GetProcAddress(h_gdp, b"GdipDisposeImage\0".as_ptr());
            if !p_mem_stream.is_null()
                && !p_startup.is_null()
                && !p_from_stream.is_null()
                && !p_to_hbm.is_null()
                && !p_dispose.is_null()
            {
                static GDP_TOKEN: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
                let startup: unsafe extern "system" fn(
                    *mut usize,
                    *const GdiplusStartupInput,
                    *mut c_void,
                ) -> i32 = std::mem::transmute(p_startup);
                let _tok = *GDP_TOKEN.get_or_init(|| {
                    let mut t: usize = 0;
                    let inp = GdiplusStartupInput {
                        version: 1,
                        debug_event_callback: std::ptr::null(),
                        suppress_background_thread: 0,
                        suppress_external_codecs: 0,
                    };
                    let _ = startup(&mut t, &inp, std::ptr::null_mut());
                    t
                });

                let create_stream: unsafe extern "system" fn(*const u8, u32) -> *mut c_void =
                    std::mem::transmute(p_mem_stream);
                let from_stream: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                    std::mem::transmute(p_from_stream);
                let to_hbm: unsafe extern "system" fn(
                    *mut c_void,
                    *mut *mut c_void,
                    u32,
                ) -> i32 = std::mem::transmute(p_to_hbm);
                let dispose_img: unsafe extern "system" fn(*mut c_void) -> i32 =
                    std::mem::transmute(p_dispose);

                let stream = create_stream(png_bytes.as_ptr(), png_bytes.len() as u32);
                if !stream.is_null() {
                    let mut gp_bmp: *mut c_void = std::ptr::null_mut();
                    if from_stream(stream, &mut gp_bmp) == 0 && !gp_bmp.is_null() {
                        let mut hbitmap: *mut c_void = std::ptr::null_mut();
                        if to_hbm(gp_bmp, &mut hbitmap, 0xFFFF_FFFF) == 0 && !hbitmap.is_null() {
                            if SetClipboardData(2 /* CF_BITMAP */, hbitmap).is_null() {
                                let _ = DeleteObject(hbitmap);
                            } else {
                                any_ok = true;
                            }
                        }
                        let _ = dispose_img(gp_bmp);
                    }
                    // Release COM IStream (IUnknown::Release = vtable slot 2)
                    let vtbl = *(stream as *const *const *const c_void);
                    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*vtbl.add(2));
                    let _ = release(stream);
                }
            }
        }

        let _ = CloseClipboard();
        any_ok
    }
}

fn show_save_file_dialog(
    hwnd: isize,
    default_name: &str,
    filter_wide: &str,
    title_wide: &str,
    def_ext_wide: &str,
) -> Option<PathBuf> {
    let filter: Vec<u16> = filter_wide.encode_utf16().collect();
    let title: Vec<u16> = title_wide.encode_utf16().collect();
    let def_ext: Vec<u16> = def_ext_wide.encode_utf16().collect();

    let mut file_buf = vec![0u16; 1024];
    for (i, unit) in default_name.encode_utf16().take(file_buf.len() - 1).enumerate() {
        file_buf[i] = unit;
    }

    let downloads_dir = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|p| p.join("Downloads"))
        .filter(|p| p.exists());
    let init_dir_w: Option<Vec<u16>> = downloads_dir
        .as_ref()
        .map(|p| p.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect());

    const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

    let mut ofn = OpenFileNameW {
        lStructSize: std::mem::size_of::<OpenFileNameW>() as u32,
        hwndOwner: hwnd as *mut c_void,
        hInstance: std::ptr::null_mut(),
        lpstrFilter: filter.as_ptr(),
        lpstrCustomFilter: std::ptr::null_mut(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: file_buf.as_mut_ptr(),
        nMaxFile: file_buf.len() as u32,
        lpstrFileTitle: std::ptr::null_mut(),
        nMaxFileTitle: 0,
        lpstrInitialDir: init_dir_w.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null()),
        lpstrTitle: title.as_ptr(),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        nFileOffset: 0,
        nFileExtension: 0,
        lpstrDefExt: def_ext.as_ptr(),
        lCustData: 0,
        lpfnHook: std::ptr::null(),
        lpTemplateName: std::ptr::null(),
        pvReserved: std::ptr::null_mut(),
        dwReserved: 0,
        FlagsEx: 0,
    };

    let ok = unsafe { GetSaveFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let s = String::from_utf16_lossy(&file_buf[..len]);
    if s.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

/// Monitors WebView2 audio playback changes (`ICoreWebView2_8::add_IsDocumentPlayingAudioChanged`).
pub fn install_audio_monitor<F>(wv: &WebView, on_change: F)
where
    F: Fn(bool) + 'static,
{
    let core_wv = wv.webview();
    unsafe {
        let Ok(wv8) = core_wv.cast::<ICoreWebView2_8>() else {
            return;
        };
        let mut token: i64 = 0;
        let handler = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(sv) = sender {
                if let Ok(sv8) = sv.cast::<ICoreWebView2_8>() {
                    let mut playing = BOOL(0);
                    if sv8.IsDocumentPlayingAudio(&mut playing).is_ok() {
                        on_change(playing.as_bool());
                    }
                }
            }
            Ok(())
        }));
        let _ = wv8.add_IsDocumentPlayingAudioChanged(&handler, &mut token);
    }
}

/// Mutes or unmutes audio for a WebView (`ICoreWebView2_8::SetIsMuted`).
pub fn set_webview_muted(wv: &WebView, muted: bool) {
    let core_wv = wv.webview();
    unsafe {
        if let Ok(wv8) = core_wv.cast::<ICoreWebView2_8>() {
            let _ = wv8.SetIsMuted(muted);
        }
    }
}

/// Copies UTF-8 text to the Windows clipboard (`CF_UNICODETEXT`).
pub fn copy_text_to_clipboard(hwnd: isize, text: &str) -> bool {
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * 2;
    unsafe {
        if OpenClipboard(hwnd as *mut c_void) == 0 {
            return false;
        }
        let _ = EmptyClipboard();
        let hmem = GlobalAlloc(0x0002, byte_len);
        let mut ok = false;
        if !hmem.is_null() {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                let _ = GlobalUnlock(hmem);
                if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                    let _ = GlobalFree(hmem);
                } else {
                    ok = true;
                }
            } else {
                let _ = GlobalFree(hmem);
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

/// Reads UTF-16 text from the Windows clipboard (`CF_UNICODETEXT`), if available.
pub fn read_text_from_clipboard(hwnd: isize) -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(hwnd as *mut c_void) == 0 {
            return None;
        }
        let hmem = GetClipboardData(CF_UNICODETEXT);
        let out = if !hmem.is_null() {
            let max_u16 = GlobalSize(hmem) / 2;
            let ptr = GlobalLock(hmem) as *const u16;
            let text = if !ptr.is_null() && max_u16 > 0 {
                let slice = std::slice::from_raw_parts(ptr, max_u16);
                let nul = slice.iter().position(|&c| c == 0).unwrap_or(max_u16);
                Some(String::from_utf16_lossy(&slice[..nul]))
            } else {
                None
            };
            let _ = GlobalUnlock(hmem);
            text
        } else {
            None
        };
        let _ = CloseClipboard();
        out
    }
}

/// Opens a native Windows Save-As file dialog for saving captured PNG images.
pub fn show_save_png_dialog(hwnd: isize, default_name: &str) -> Option<PathBuf> {
    show_save_file_dialog(
        hwnd,
        default_name,
        "PNG Image (*.png)\0*.png\0All Files (*.*)\0*.*\0\0",
        "Lưu ảnh chụp trang web\0",
        "png\0",
    )
}

/// Opens a native Windows Save-As file dialog for saving printed PDF pages.
pub fn show_save_pdf_dialog(hwnd: isize, default_name: &str) -> Option<PathBuf> {
    show_save_file_dialog(
        hwnd,
        default_name,
        "PDF Document (*.pdf)\0*.pdf\0All Files (*.*)\0*.*\0\0",
        "Lưu trang web dạng PDF\0",
        "pdf\0",
    )
}

/// Opens a native Windows file picker for selecting a custom wallpaper (video, GIF, or image).
pub fn show_open_wallpaper_dialog(hwnd: isize) -> Option<PathBuf> {
    let filter: Vec<u16> =
        "Media & Images (*.mp4;*.webm;*.ogg;*.mov;*.gif;*.png;*.jpg;*.jpeg;*.webp;*.avif;*.svg)\0*.mp4;*.webm;*.ogg;*.mov;*.m4v;*.gif;*.png;*.jpg;*.jpeg;*.webp;*.avif;*.svg\0Videos (*.mp4;*.webm;*.ogg;*.mov)\0*.mp4;*.webm;*.ogg;*.mov;*.m4v\0Images & GIF (*.gif;*.png;*.jpg;*.webp;*.svg)\0*.gif;*.png;*.jpg;*.jpeg;*.webp;*.avif;*.svg\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
    let title: Vec<u16> = "Chọn hình nền (Video, GIF hoặc Ảnh)\0".encode_utf16().collect();
    let mut file_buf = vec![0u16; 1024];

    let init_dir_w: Option<Vec<u16>> = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|p| {
            let pics = p.join("Pictures");
            if pics.exists() { pics } else { p }
        })
        .map(|p| p.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect());

    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

    let mut ofn = OpenFileNameW {
        lStructSize: std::mem::size_of::<OpenFileNameW>() as u32,
        hwndOwner: hwnd as *mut c_void,
        hInstance: std::ptr::null_mut(),
        lpstrFilter: filter.as_ptr(),
        lpstrCustomFilter: std::ptr::null_mut(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: file_buf.as_mut_ptr(),
        nMaxFile: file_buf.len() as u32,
        lpstrFileTitle: std::ptr::null_mut(),
        nMaxFileTitle: 0,
        lpstrInitialDir: init_dir_w.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null()),
        lpstrTitle: title.as_ptr(),
        Flags: OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        nFileOffset: 0,
        nFileExtension: 0,
        lpstrDefExt: std::ptr::null(),
        lCustData: 0,
        lpfnHook: std::ptr::null(),
        lpTemplateName: std::ptr::null(),
        pvReserved: std::ptr::null_mut(),
        dwReserved: 0,
        FlagsEx: 0,
    };

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let s = String::from_utf16_lossy(&file_buf[..len]);
    if s.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

thread_local! {
    static ACTIVE_DOWNLOAD_OPS: RefCell<HashMap<String, ICoreWebView2DownloadOperation>> = RefCell::new(HashMap::new());
}

static CUSTOM_DOWNLOAD_CANCELS: OnceLock<std::sync::Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();

fn custom_download_cancels() -> &'static std::sync::Mutex<HashMap<String, Arc<AtomicBool>>> {
    CUSTOM_DOWNLOAD_CANCELS.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub fn register_custom_download_cancel(id: &str, flag: Arc<AtomicBool>) {
    if let Ok(mut map) = custom_download_cancels().lock() {
        map.insert(id.to_string(), flag);
    }
}

pub fn unregister_custom_download_cancel(id: &str) {
    if let Ok(mut map) = custom_download_cancels().lock() {
        map.remove(id);
    }
}

/// Controls an active WebView2 or custom CRX download (`pause`, `resume`, `cancel`) on the UI thread.
pub fn control_download_operation(id: &str, cmd: &str) -> Result<String, String> {
    if cmd == "cancel" {
        if let Ok(mut map) = custom_download_cancels().lock() {
            if let Some(flag) = map.remove(id) {
                flag.store(true, Ordering::Relaxed);
                return Ok("interrupted".to_string());
            }
        }
    }
    ACTIVE_DOWNLOAD_OPS.with(|m| {
        let mut map = m.borrow_mut();
        let Some(op) = map.get(id).cloned() else {
            return Err("Tác vụ tải xuống đã kết thúc hoặc không còn hoạt động".to_string());
        };
        unsafe {
            match cmd {
                "pause" => {
                    op.Pause().map_err(|e| format!("Không thể tạm dừng: {e}"))?;
                    Ok("paused".to_string())
                }
                "resume" => {
                    op.Resume().map_err(|e| format!("Không thể tiếp tục: {e}"))?;
                    Ok("in_progress".to_string())
                }
                "cancel" => {
                    op.Cancel().map_err(|e| format!("Không thể huỷ: {e}"))?;
                    map.remove(id);
                    Ok("interrupted".to_string())
                }
                _ => Err("Lệnh tải xuống không hợp lệ".to_string()),
            }
        }
    })
}

/// Injects imported session cookies into WebView2's cookie jar via CDP (`Network.setCookie`).
pub fn inject_cdp_cookies(wv: &WebView, cookies: &[nano_browse::storage::ImportedCookie]) {
    if cookies.is_empty() {
        return;
    }
    let core_wv = wv.webview();
    for c in cookies {
        let raw_host = c.domain.trim().trim_start_matches('.');
        if raw_host.is_empty() || c.name.trim().is_empty() {
            continue;
        }
        let is_host_only = !c.domain.starts_with('.') || c.name.starts_with("__Host-");
        let secure = c.secure || c.name.starts_with("__Host-") || c.name.starts_with("__Secure-");
        let path = if c.name.starts_with("__Host-") || c.path.trim().is_empty() {
            "/"
        } else {
            c.path.trim()
        };
        let norm_path = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        };
        let scheme = if secure { "https" } else { "http" };
        let url = format!("{scheme}://{raw_host}{norm_path}");

        let mut m = serde_json::Map::new();
        m.insert("name".to_string(), json!(c.name));
        m.insert("value".to_string(), json!(c.value));
        m.insert("url".to_string(), json!(url));
        // Host-only and `__Host-` cookies must omit `domain` or CDP rejects them.
        if !is_host_only {
            m.insert("domain".to_string(), json!(c.domain));
        }
        m.insert("path".to_string(), json!(norm_path));
        m.insert("secure".to_string(), json!(secure));
        m.insert("httpOnly".to_string(), json!(c.http_only));
        if !c.same_site.is_empty() && (c.same_site != "None" || secure) {
            m.insert("sameSite".to_string(), json!(c.same_site));
        }
        if c.expires > 0.0 {
            m.insert("expires".to_string(), json!(c.expires));
        }
        let params = Value::Object(m).to_string();
        let h_params = HSTRING::from(params);
        unsafe {
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
            let _ = core_wv.CallDevToolsProtocolMethod(
                w!("Network.setCookie"),
                &h_params,
                &handler,
            );
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportedCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub expires: f64,
}

/// Exports cookies from the live WebView2 session (including HttpOnly cookies) via CDP `Network.getCookies`.
/// Always invokes `on_done` once (with an empty Vec on any error) so callers never stall.
pub fn export_webview_cookies_async<F>(wv: &WebView, on_done: F)
where
    F: FnOnce(Vec<ExportedCookie>) + Send + 'static,
{
    let cb_cell = Arc::new(std::sync::Mutex::new(Some(on_done)));
    let cb_err = Arc::clone(&cb_cell);
    let core_wv = wv.webview();
    let h_params = HSTRING::from("{}");
    unsafe {
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, res_json| {
            let mut out = Vec::new();
            if hr.is_ok() {
                if let Ok(v) = serde_json::from_str::<Value>(&res_json) {
                    if let Some(arr) = v["cookies"].as_array() {
                        for item in arr {
                            let name = item["name"].as_str().unwrap_or("").to_string();
                            let domain = item["domain"].as_str().unwrap_or("").to_string();
                            if name.is_empty() || domain.is_empty() {
                                continue;
                            }
                            out.push(ExportedCookie {
                                name,
                                value: item["value"].as_str().unwrap_or("").to_string(),
                                domain,
                                path: item["path"].as_str().unwrap_or("/").to_string(),
                                secure: item["secure"].as_bool().unwrap_or(false),
                                expires: item["expires"].as_f64().unwrap_or(0.0),
                            });
                        }
                    }
                }
            }
            if let Some(cb) = cb_cell.lock().unwrap().take() {
                cb(out);
            }
            Ok(())
        }));
        if core_wv
            .CallDevToolsProtocolMethod(w!("Network.getCookies"), &h_params, &handler)
            .is_err()
        {
            if let Some(cb) = cb_err.lock().unwrap().take() {
                cb(Vec::new());
            }
        }
    }
}

fn sanitize_cookie_field(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\t')
        .collect()
}

/// Writes exported cookies in Netscape HTTP Cookie File format (accepted by `yt-dlp --cookies`).
pub fn write_netscape_cookies_file(cookies: &[ExportedCookie], dest: &Path) -> bool {
    if cookies.is_empty() {
        return false;
    }
    let mut out = String::from("# Netscape HTTP Cookie File\n");
    let mut written = 0usize;
    for c in cookies {
        let domain = sanitize_cookie_field(c.domain.trim());
        let name = sanitize_cookie_field(c.name.trim());
        if domain.is_empty() || name.is_empty() {
            continue;
        }
        let value = sanitize_cookie_field(&c.value);
        let raw_path = sanitize_cookie_field(c.path.trim());
        let path = if raw_path.starts_with('/') {
            raw_path
        } else {
            format!("/{raw_path}")
        };
        let include_subdomains = if domain.starts_with('.') { "TRUE" } else { "FALSE" };
        let secure = if c.secure { "TRUE" } else { "FALSE" };
        let expires = if c.expires > 0.0 && c.expires.is_finite() {
            c.expires.floor() as i64
        } else {
            0
        };
        out.push_str(&format!(
            "{domain}\t{include_subdomains}\t{path}\t{secure}\t{expires}\t{name}\t{value}\n"
        ));
        written += 1;
    }
    if written == 0 {
        return false;
    }
    std::fs::write(dest, out.as_bytes()).is_ok()
}

/// Builds a `Cookie` HTTP header matching `target_url`'s host, scheme, and path.
pub fn cookie_header_for_url(cookies: &[ExportedCookie], target_url: &str) -> Option<String> {
    if cookies.is_empty() {
        return None;
    }
    let trimmed = target_url.trim();
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };
    let (host_port, req_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let req_path = req_path.split(['?', '#']).next().unwrap_or("/");
    let host = host_port
        .split('@')
        .next_back()
        .unwrap_or(host_port)
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let mut pairs: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for c in cookies {
        if c.secure && !is_https {
            continue;
        }
        let raw_dom = c.domain.trim().to_ascii_lowercase();
        let dom = raw_dom.trim_start_matches('.');
        if dom.is_empty() || c.name.trim().is_empty() {
            continue;
        }
        let host_match = if raw_dom.starts_with('.') {
            host == dom || host.ends_with(&format!(".{dom}"))
        } else {
            host == dom
        };
        if !host_match {
            continue;
        }
        let cpath = if c.path.trim().is_empty() { "/" } else { c.path.trim() };
        let path_match = cpath == "/"
            || req_path == cpath
            || (req_path.starts_with(cpath)
                && (cpath.ends_with('/') || req_path.as_bytes().get(cpath.len()) == Some(&b'/')));
        if !path_match {
            continue;
        }
        let name = sanitize_cookie_field(c.name.trim());
        let val = sanitize_cookie_field(&c.value);
        if !name.is_empty() && seen.insert(name.clone()) {
            pairs.push(format!("{name}={val}"));
        }
    }
    if pairs.is_empty() {
        None
    } else {
        Some(pairs.join("; "))
    }
}

/// Opens a local file with its default Windows application via ShellExecuteW (no console flash, Unicode & metacharacter safe).
pub fn shell_open_file(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() || !Path::new(trimmed).exists() {
        return false;
    }
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let file_w: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let rc = ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        );
        rc > 32
    }
}

/// Opens Windows Explorer with `path` selected (no console flash, space/Unicode safe).
pub fn shell_reveal_in_folder(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return false;
    }
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{trimmed}\""))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
}

/// Opens a native Windows file picker for `.crx`, `.zip`, or `manifest.json` Chrome extensions.
pub fn show_open_extension_package_dialog(hwnd: isize) -> Option<PathBuf> {
    let filter: Vec<u16> =
        "Chrome Extensions (*.crx;*.zip;manifest.json)\0*.crx;*.zip;manifest.json\0CRX / ZIP Package (*.crx;*.zip)\0*.crx;*.zip\0Manifest (manifest.json)\0manifest.json\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
    let title: Vec<u16> = "Chọn gói tiện ích Chrome (.crx, .zip hoặc manifest.json)\0"
        .encode_utf16()
        .collect();
    let mut file_buf = vec![0u16; 1024];

    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

    let mut ofn = OpenFileNameW {
        lStructSize: std::mem::size_of::<OpenFileNameW>() as u32,
        hwndOwner: hwnd as *mut c_void,
        hInstance: std::ptr::null_mut(),
        lpstrFilter: filter.as_ptr(),
        lpstrCustomFilter: std::ptr::null_mut(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: file_buf.as_mut_ptr(),
        nMaxFile: file_buf.len() as u32,
        lpstrFileTitle: std::ptr::null_mut(),
        nMaxFileTitle: 0,
        lpstrInitialDir: std::ptr::null(),
        lpstrTitle: title.as_ptr(),
        Flags: OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        nFileOffset: 0,
        nFileExtension: 0,
        lpstrDefExt: std::ptr::null(),
        lCustData: 0,
        lpfnHook: std::ptr::null(),
        lpTemplateName: std::ptr::null(),
        pvReserved: std::ptr::null_mut(),
        dwReserved: 0,
        FlagsEx: 0,
    };

    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return None;
    }
    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let s = String::from_utf16_lossy(&file_buf[..len]);
    if s.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

/// Opens a native Windows folder picker for unpacked Chrome extensions.
pub fn show_pick_extension_folder_dialog(hwnd: isize) -> Option<PathBuf> {
    const BIF_RETURNONLYFSDIRS: u32 = 0x0001;
    const BIF_NEWDIALOGSTYLE: u32 = 0x0040;
    let title: Vec<u16> = "Chọn thư mục tiện ích Chrome (chứa manifest.json)\0"
        .encode_utf16()
        .collect();
    let mut disp = vec![0u16; 320];
    let mut bi = BrowseInfoW {
        hwndOwner: hwnd as *mut c_void,
        pidlRoot: std::ptr::null(),
        pszDisplayName: disp.as_mut_ptr(),
        lpszTitle: title.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        lpfn: std::ptr::null(),
        lParam: 0,
        iImage: 0,
    };
    unsafe {
        let pidl = SHBrowseForFolderW(&mut bi);
        if pidl.is_null() {
            return None;
        }
        let mut path_buf = vec![0u16; 1024];
        let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr());
        CoTaskMemFree(pidl as *const c_void);
        if ok == 0 {
            return None;
        }
        let len = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
        let s = String::from_utf16_lossy(&path_buf[..len]);
        if s.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    }
}

unsafe fn extract_extension_tuple(
    ext: &ICoreWebView2BrowserExtension,
) -> windows::core::Result<(String, String, bool)> {
    unsafe {
        let mut id_w = PWSTR::null();
        ext.Id(&mut id_w)?;
        let id = take_pwstr(id_w);
        let mut name_w = PWSTR::null();
        ext.Name(&mut name_w)?;
        let name = take_pwstr(name_w);
        let mut enabled: BOOL = true.into();
        ext.IsEnabled(&mut enabled)?;
        Ok((id, name, enabled.as_bool()))
    }
}

fn webview_profile7(wv: &WebView) -> Result<ICoreWebView2Profile7, String> {
    unsafe {
        wv.webview()
            .cast::<ICoreWebView2_13>()
            .map_err(|e| format!("WebView2_13 không khả dụng: {e}"))?
            .Profile()
            .map_err(|e| format!("Không truy cập được WebView2 Profile: {e}"))?
            .cast::<ICoreWebView2Profile7>()
            .map_err(|e| {
                format!("WebView2 Runtime trên máy chưa hỗ trợ Browser Extensions (cần v120+): {e}")
            })
    }
}

/// Loads an unpacked Chrome extension directory into WebView2 Profile7 asynchronously.
pub fn add_browser_extension_async<F>(wv: &WebView, folder: &Path, done: F)
where
    F: FnOnce(Result<(String, String, bool), String>) + 'static,
{
    let prof = match webview_profile7(wv) {
        Ok(p) => p,
        Err(e) => {
            done(Err(e));
            return;
        }
    };
    let h_folder = HSTRING::from(folder);
    let done_cell = std::rc::Rc::new(RefCell::new(Some(done)));
    let done_cb = std::rc::Rc::clone(&done_cell);
    let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |err, ext| {
        let res = match err {
            Err(e) => Err(format!("WebView2 từ chối nạp tiện ích: {e}")),
            Ok(()) => match ext {
                Some(ex) => unsafe { extract_extension_tuple(&ex) }
                    .map_err(|e| format!("Lỗi đọc thông tin tiện ích: {e}")),
                None => Err("WebView2 không trả về đối tượng tiện ích.".to_string()),
            },
        };
        if let Some(cb) = done_cb.borrow_mut().take() {
            cb(res);
        }
        Ok(())
    }));
    if let Err(e) = unsafe { prof.AddBrowserExtension(&h_folder, &handler) } {
        if let Some(cb) = done_cell.borrow_mut().take() {
            cb(Err(format!("AddBrowserExtension thất bại: {e}")));
        }
    }
}

/// Enumerates loaded browser extensions in the WebView2 profile asynchronously.
pub fn list_browser_extensions_async<F>(wv: &WebView, done: F)
where
    F: FnOnce(Result<Vec<(String, String, bool)>, String>) + 'static,
{
    let prof = match webview_profile7(wv) {
        Ok(p) => p,
        Err(e) => {
            done(Err(e));
            return;
        }
    };
    let done_cell = std::rc::Rc::new(RefCell::new(Some(done)));
    let done_cb = std::rc::Rc::clone(&done_cell);
    let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |err, list| {
        let res = match err {
            Err(e) => Err(format!("GetBrowserExtensions lỗi: {e}")),
            Ok(()) => unsafe {
                let mut out = Vec::new();
                if let Some(list) = list {
                    let mut cnt: u32 = 0;
                    if list.Count(&mut cnt).is_ok() {
                        for idx in 0..cnt {
                            if let Ok(ext) = list.GetValueAtIndex(idx) {
                                if let Ok(tup) = extract_extension_tuple(&ext) {
                                    out.push(tup);
                                }
                            }
                        }
                    }
                }
                Ok(out)
            },
        };
        if let Some(cb) = done_cb.borrow_mut().take() {
            cb(res);
        }
        Ok(())
    }));
    if let Err(e) = unsafe { prof.GetBrowserExtensions(&handler) } {
        if let Some(cb) = done_cell.borrow_mut().take() {
            cb(Err(format!("GetBrowserExtensions thất bại: {e}")));
        }
    }
}

fn find_browser_extension_async<F, E>(
    wv: &WebView,
    ext_id: &str,
    on_found: F,
    on_err: E,
) where
    F: FnOnce(Option<ICoreWebView2BrowserExtension>) + 'static,
    E: FnOnce(String) + 'static,
{
    let prof = match webview_profile7(wv) {
        Ok(p) => p,
        Err(e) => {
            on_err(e);
            return;
        }
    };
    let target = ext_id.to_string();
    let cb_cell = std::rc::Rc::new(RefCell::new(Some((on_found, on_err))));
    let cb_in = std::rc::Rc::clone(&cb_cell);
    let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |err, list| {
        let Some((found_fn, err_fn)) = cb_in.borrow_mut().take() else {
            return Ok(());
        };
        if let Err(e) = err {
            err_fn(format!("GetBrowserExtensions lỗi: {e}"));
            return Ok(());
        }
        let mut found: Option<ICoreWebView2BrowserExtension> = None;
        if let Some(list) = list {
            unsafe {
                let mut cnt: u32 = 0;
                if list.Count(&mut cnt).is_ok() {
                    for idx in 0..cnt {
                        if let Ok(ext) = list.GetValueAtIndex(idx) {
                            let mut id_w = PWSTR::null();
                            if ext.Id(&mut id_w).is_ok() && take_pwstr(id_w) == target {
                                found = Some(ext);
                                break;
                            }
                        }
                    }
                }
            }
        }
        found_fn(found);
        Ok(())
    }));
    if let Err(e) = unsafe { prof.GetBrowserExtensions(&handler) } {
        if let Some((_f, err_fn)) = cb_cell.borrow_mut().take() {
            err_fn(format!("GetBrowserExtensions thất bại: {e}"));
        }
    }
}

/// Enables or disables a loaded WebView2 extension by ID asynchronously.
pub fn set_browser_extension_enabled_async<F>(wv: &WebView, ext_id: &str, enabled: bool, done: F)
where
    F: FnOnce(Result<(), String>) + 'static,
{
    let done_cell = std::rc::Rc::new(RefCell::new(Some(done)));
    let err_cell = std::rc::Rc::clone(&done_cell);
    find_browser_extension_async(
        wv,
        ext_id,
        move |maybe_ext| {
            let Some(ext) = maybe_ext else {
                if let Some(cb) = done_cell.borrow_mut().take() {
                    cb(Err("Không tìm thấy tiện ích trong WebView2 Runtime.".to_string()));
                }
                return;
            };
            let cb_in = std::rc::Rc::clone(&done_cell);
            let en_handler = BrowserExtensionEnableCompletedHandler::create(Box::new(move |e2| {
                let r = e2.map_err(|e| format!("Không đổi được trạng thái tiện ích: {e}"));
                if let Some(cb) = cb_in.borrow_mut().take() {
                    cb(r);
                }
                Ok(())
            }));
            if let Err(e) = unsafe { ext.Enable(enabled, &en_handler) } {
                if let Some(cb) = done_cell.borrow_mut().take() {
                    cb(Err(format!("Extension Enable lỗi: {e}")));
                }
            }
        },
        move |err| {
            if let Some(cb) = err_cell.borrow_mut().take() {
                cb(Err(err));
            }
        },
    );
}

/// Removes a loaded WebView2 extension by ID asynchronously.
pub fn remove_browser_extension_async<F>(wv: &WebView, ext_id: &str, done: F)
where
    F: FnOnce(Result<(), String>) + 'static,
{
    let done_cell = std::rc::Rc::new(RefCell::new(Some(done)));
    let err_cell = std::rc::Rc::clone(&done_cell);
    find_browser_extension_async(
        wv,
        ext_id,
        move |maybe_ext| {
            let Some(ext) = maybe_ext else {
                if let Some(cb) = done_cell.borrow_mut().take() {
                    cb(Ok(()));
                }
                return;
            };
            let cb_in = std::rc::Rc::clone(&done_cell);
            let rm_handler = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |e2| {
                let r = e2.map_err(|e| format!("Không gỡ được tiện ích: {e}"));
                if let Some(cb) = cb_in.borrow_mut().take() {
                    cb(r);
                }
                Ok(())
            }));
            if let Err(e) = unsafe { ext.Remove(&rm_handler) } {
                if let Some(cb) = done_cell.borrow_mut().take() {
                    cb(Err(format!("Extension Remove lỗi: {e}")));
                }
            }
        },
        move |err| {
            if let Some(cb) = err_cell.borrow_mut().take() {
                cb(Err(err));
            }
        },
    );
}

/// Elevates a child WebView2 controller's host window above sibling WebViews in Win32 Z-order.
pub fn bring_webview_to_top(wv: &WebView) {
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    let ctrl = wv.controller();
    unsafe {
        let mut parent = windows::Win32::Foundation::HWND::default();
        if ctrl.ParentWindow(&mut parent).is_ok() && !parent.0.is_null() {
            let _ = SetWindowPos(
                parent.0,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
            );
        }
    }
}

/// Applies a rounded Win32 window region to a child WebView2 host HWND so floating panels have crisp rounded corners over sibling WebViews.
/// Main window: never paint the window background over the web views (WS_CLIPCHILDREN). Without it,
/// every resize/maximize step first filled the page area with the frame colour, then the page
/// repainted on top: the flicker you see while dragging the window edge.
pub fn enable_clip_children(hwnd: isize) {
    const GWL_STYLE: i32 = -16;
    const WS_CLIPCHILDREN: isize = 0x0200_0000;
    unsafe {
        let h = hwnd as *mut c_void;
        let cur = GetWindowLongPtrW(h, GWL_STYLE);
        if cur & WS_CLIPCHILDREN == 0 {
            SetWindowLongPtrW(h, GWL_STYLE, cur | WS_CLIPCHILDREN);
        }
    }
}

/// Last region applied per web-view host window: (width, height, radius). Re-applying an unchanged
/// region on every layout pass forced a full repaint of the page (bRedraw) for nothing.
fn rgn_cache() -> &'static std::sync::Mutex<HashMap<isize, (i32, i32, i32)>> {
    static C: OnceLock<std::sync::Mutex<HashMap<isize, (i32, i32, i32)>>> = OnceLock::new();
    C.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub fn apply_webview_rounded_rgn(wv: &WebView, radius_px: i32) {
    let ctrl = wv.controller();
    unsafe {
        let mut parent = windows::Win32::Foundation::HWND::default();
        if ctrl.ParentWindow(&mut parent).is_ok() && !parent.0.is_null() {
            let key = parent.0 as isize;
            if radius_px <= 0 {
                let mut c = rgn_cache().lock().unwrap();
                if c.get(&key).is_some_and(|v| v.2 <= 0) {
                    return;
                }
                c.insert(key, (0, 0, 0));
                drop(c);
                let _ = SetWindowRgn(parent.0, std::ptr::null_mut(), 1);
                return;
            }
            let mut cr = WinRect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetClientRect(parent.0, &mut cr) != 0 {
                let w = (cr.right - cr.left).max(1);
                let h = (cr.bottom - cr.top).max(1);
                {
                    let mut c = rgn_cache().lock().unwrap();
                    if c.get(&key) == Some(&(w, h, radius_px)) {
                        return;
                    }
                    c.insert(key, (w, h, radius_px));
                }
                let d = (radius_px * 2).max(2);
                let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d);
                if !rgn.is_null() && SetWindowRgn(parent.0, rgn, 1) == 0 {
                    let _ = DeleteObject(rgn);
                }
            }
        }
    }
}

/// Applies Windows 11 native DWM rounded corners (`DWMWCP_ROUND`) and dark caption framing.
pub fn apply_win11_rounded_corners(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: u32 = 2;
    let pref: u32 = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd as *mut c_void,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&pref as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// Applies pure borderless WS_POPUP styles (zero Win32 non-client frame) plus Windows 11 DWM
/// rounded corners, immersive theme, and crisp 1px rounded border color to a top-level owned popup
/// window so DWM clips the WebView cleanly with zero thick white border or square corners.
pub fn apply_win11_popover_frame(hwnd: isize, is_light: bool) {
    if hwnd == 0 {
        return;
    }
    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;
    const WS_FRAME_STRIP: isize = 0x00CF_0000; // WS_CAPTION | WS_THICKFRAME | WS_BORDER | WS_DLGFRAME
    const WS_POPUP_BIT: isize = 0x8000_0000_u32 as isize;
    const WS_EX_FRAME_STRIP: isize = 0x0002_0301; // WS_EX_DLGMODALFRAME | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE
    const SWP_FRAME_ONLY: u32 = 0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020; // NOSIZE | NOMOVE | NOZORDER | NOACTIVATE | FRAMECHANGED
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_BORDER_COLOR: u32 = 34;
    let dark_mode: u32 = if is_light { 0 } else { 1 };
    // COLORREF (0x00BBGGRR): #C8D6D8 Frost Air light / #26373E Glacial Dusk dark
    let border_col: u32 = if is_light { 0x00D8_D6C8 } else { 0x003E_3726 };
    unsafe {
        let h = hwnd as *mut c_void;
        let cur_style = GetWindowLongPtrW(h, GWL_STYLE);
        let new_style = (cur_style & !WS_FRAME_STRIP) | WS_POPUP_BIT;
        let cur_ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let new_ex = cur_ex & !WS_EX_FRAME_STRIP;
        let mut frame_changed = false;
        if new_style != cur_style {
            SetWindowLongPtrW(h, GWL_STYLE, new_style);
            frame_changed = true;
        }
        if new_ex != cur_ex {
            SetWindowLongPtrW(h, GWL_EXSTYLE, new_ex);
            frame_changed = true;
        }
        if frame_changed {
            let _ = SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, SWP_FRAME_ONLY);
        }
    }
    apply_win11_rounded_corners(hwnd);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd as *mut c_void,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark_mode as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd as *mut c_void,
            DWMWA_BORDER_COLOR,
            (&border_col as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// Positions, resizes, and reveals an owned top-level popup window relative to `owner_hwnd`'s client
/// coordinates without stealing keyboard focus from the omnibox.
pub fn show_owned_popover(
    owner_hwnd: isize,
    pop_hwnd: isize,
    client_x_px: i32,
    client_y_px: i32,
    width_px: i32,
    height_px: i32,
) {
    if owner_hwnd == 0 || pop_hwnd == 0 {
        return;
    }
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    let mut pt = WinPoint {
        x: client_x_px,
        y: client_y_px,
    };
    let mut wr = WinRect { left: 0, top: 0, right: 0, bottom: 0 };
    let mut cr = WinRect { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe {
        let _ = ClientToScreen(owner_hwnd as *mut c_void, &mut pt);
        let (nc_w, nc_h) = if GetWindowRect(pop_hwnd as *mut c_void, &mut wr) != 0
            && GetClientRect(pop_hwnd as *mut c_void, &mut cr) != 0
        {
            (
                ((wr.right - wr.left) - (cr.right - cr.left)).clamp(0, 48),
                ((wr.bottom - wr.top) - (cr.bottom - cr.top)).clamp(0, 48),
            )
        } else {
            (0, 0)
        };
        let _ = SetWindowPos(
            pop_hwnd as *mut c_void,
            std::ptr::null_mut(),
            pt.x - (nc_w / 2),
            pt.y,
            width_px.max(44) + nc_w,
            height_px.max(26) + nc_h,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
        );
    }
}

/// Hides an owned top-level popup window without changing active window focus.
pub fn hide_owned_popover(pop_hwnd: isize) {
    if pop_hwnd == 0 {
        return;
    }
    const SW_HIDE: i32 = 0;
    unsafe {
        let _ = ShowWindow(pop_hwnd as *mut c_void, SW_HIDE);
    }
}

/// Returns true when the cursor currently rests inside `pop_hwnd` or `pop_hwnd` is the foreground window.
pub fn is_cursor_or_focus_in_popover(pop_hwnd: isize) -> bool {
    if pop_hwnd == 0 {
        return false;
    }
    unsafe {
        let ph = pop_hwnd as *mut c_void;
        if GetForegroundWindow() == ph {
            return true;
        }
        let mut wr = WinRect { left: 0, top: 0, right: 0, bottom: 0 };
        let mut pt = WinPoint { x: 0, y: 0 };
        if GetWindowRect(ph, &mut wr) != 0 && GetCursorPos(&mut pt) != 0 {
            return pt.x >= wr.left && pt.x < wr.right && pt.y >= wr.top && pt.y < wr.bottom;
        }
    }
    false
}

/// Returns true when either the main browser window or its owned popover currently holds foreground focus.
pub fn is_app_foreground(main_hwnd: isize, pop_hwnd: isize) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        (!fg.is_null()) && (fg == main_hwnd as *mut c_void || fg == pop_hwnd as *mut c_void)
    }
}

/// Hooks HTML5 Fullscreen API transitions (`element.requestFullscreen()`, YouTube fullscreen, etc.).
pub fn install_fullscreen_handler<F>(wv: &WebView, on_change: F)
where
    F: Fn(bool) + 'static,
{
    let core_wv = wv.webview();
    unsafe {
        let mut token: i64 = 0;
        let handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(
            move |sender, _| {
                if let Some(sv) = sender {
                    let mut is_fs = BOOL(0);
                    if sv.ContainsFullScreenElement(&mut is_fs).is_ok() {
                        on_change(is_fs.as_bool());
                    }
                }
                Ok(())
            },
        ));
        let _ = core_wv.add_ContainsFullScreenElementChanged(&handler, &mut token);
    }
}

/// Dynamically updates WebView2's preferred color scheme (`prefers-color-scheme`, native scrollbars)
/// and default background color at runtime so theme switches take effect in 0ms without reload.
/// Web pages get a white canvas like in Chrome/Edge: a page that paints no background of its own
/// (e.g. vnexpress.net) must not show the dark browser-theme colour behind its dark text.
pub fn set_web_page_canvas(wv: &WebView) {
    unsafe {
        if let Ok(ctrl2) = wv.controller().cast::<ICoreWebView2Controller2>() {
            let _ = ctrl2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 255, G: 255, B: 255 });
        }
    }
}

pub fn apply_webview_theme(
    wv: &WebView,
    theme_mode: &str,
    effective_light: bool,
    incognito: bool,
    transparent: bool,
    sync_shared_profile: bool,
) {
    let scheme = if incognito || theme_mode == "dark" {
        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK
    } else if theme_mode == "light" {
        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT
    } else {
        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO
    };
    let bg = if transparent {
        COREWEBVIEW2_COLOR {
            A: 0,
            R: 0,
            G: 0,
            B: 0,
        }
    } else if incognito {
        COREWEBVIEW2_COLOR {
            A: 255,
            R: 16,
            G: 23,
            B: 27,
        }
    } else if effective_light {
        COREWEBVIEW2_COLOR {
            A: 255,
            R: 229,
            G: 237,
            B: 238,
        }
    } else {
        COREWEBVIEW2_COLOR {
            A: 255,
            R: 18,
            G: 26,
            B: 30,
        }
    };
    unsafe {
        if let Ok(ctrl2) = wv.controller().cast::<ICoreWebView2Controller2>() {
            let _ = ctrl2.SetDefaultBackgroundColor(bg);
        }
        if sync_shared_profile && !incognito {
            if let Ok(wv13) = wv.webview().cast::<ICoreWebView2_13>() {
                if let Ok(profile) = wv13.Profile() {
                    let _ = profile.SetPreferredColorScheme(scheme);
                }
            }
        }
    }
}

#[cfg(test)]
mod video_download_helper_tests {
    use super::*;

    #[test]
    fn cookie_header_matches_subdomain_exact_host_secure_and_path() {
        let cookies = vec![
            ExportedCookie {
                name: "tt_chain_token".to_string(),
                value: "abc123".to_string(),
                domain: ".tiktok.com".to_string(),
                path: "/".to_string(),
                secure: true,
                expires: 1_900_000_000.0,
            },
            ExportedCookie {
                name: "host_only".to_string(),
                value: "v1".to_string(),
                domain: "www.tiktok.com".to_string(),
                path: "/@user".to_string(),
                secure: false,
                expires: 0.0,
            },
            ExportedCookie {
                name: "other".to_string(),
                value: "nope".to_string(),
                domain: ".youtube.com".to_string(),
                path: "/".to_string(),
                secure: false,
                expires: 0.0,
            },
        ];
        let hdr_https = cookie_header_for_url(&cookies, "https://v16.tiktok.com/video.mp4").unwrap();
        assert_eq!(hdr_https, "tt_chain_token=abc123");
        let hdr_http = cookie_header_for_url(&cookies, "http://v16.tiktok.com/video.mp4");
        assert!(hdr_http.is_none());
        let hdr_exact = cookie_header_for_url(&cookies, "https://www.tiktok.com/@user/video/1").unwrap();
        assert!(hdr_exact.contains("tt_chain_token=abc123"));
        assert!(hdr_exact.contains("host_only=v1"));
    }

    #[test]
    fn netscape_cookies_file_writes_expected_tsv_format() {
        let cookies = vec![ExportedCookie {
            name: "sid".to_string(),
            value: "tok\nval".to_string(),
            domain: ".facebook.com".to_string(),
            path: "/".to_string(),
            secure: true,
            expires: 1_800_000_000.9,
        }];
        let p = std::env::temp_dir().join(format!("nb_test_ck_{}.txt", now_epoch_ms()));
        assert!(write_netscape_cookies_file(&cookies, &p));
        let txt = std::fs::read_to_string(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert!(txt.starts_with("# Netscape HTTP Cookie File\n"));
        assert!(txt.contains(".facebook.com\tTRUE\t/\tTRUE\t1800000000\tsid\ttokval\n"));
    }

    #[test]
    fn custom_download_cancel_signals_atomic_flag() {
        let id = format!("vdl_test_{}", now_epoch_ms());
        let flag = Arc::new(AtomicBool::new(false));
        register_custom_download_cancel(&id, Arc::clone(&flag));
        let res = control_download_operation(&id, "cancel");
        assert_eq!(res.as_deref(), Ok("interrupted"));
        assert!(flag.load(Ordering::Relaxed));
        unregister_custom_download_cancel(&id);
    }
}
