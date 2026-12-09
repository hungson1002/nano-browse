use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::thread;

use serde_json::{Value, json};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Theme as TaoTheme, WindowBuilder};
use wry::{Theme as WryTheme, WebContext, WebViewBuilder, WebViewBuilderExtWindows};

use crate::adblock;
use crate::browser_app::{ICON_64_RGBA, inject_embedded_fonts};
use nano_browse::storage;

const SETUP_HTML: &str = include_str!("ui_setup.html");
const SETUP_ICON_URI: &str = include_str!(concat!(env!("OUT_DIR"), "/setup_icon_uri.txt"));

enum SetupEvent {
    Ipc(String),
    Progress { pct: u8, text: String },
    Done { ok: bool, exe_path: String, err: String },
}

pub fn run_setup_wizard() -> Result<(), String> {
    adblock::enable_win32_dark_menus();

    let event_loop = EventLoopBuilder::<SetupEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let w_logical = 500.0f64;
    let h_logical = 356.0f64;

    let app_icon = Icon::from_rgba(ICON_64_RGBA.to_vec(), 64, 64).ok();

    let setup_lang = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("NanoBrowse").join("settings.json"))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v["language"].as_str().map(|s| s.to_string()))
        .filter(|s| s == "en")
        .unwrap_or_else(|| "vi".to_string());
    let is_en = setup_lang == "en";

    let wb = WindowBuilder::new()
        .with_title(if is_en { "NanoBrowse Setup" } else { "Cài đặt NanoBrowse" })
        .with_inner_size(LogicalSize::new(w_logical, h_logical))
        .with_resizable(false)
        .with_maximizable(false)
        .with_decorations(false)
        .with_undecorated_shadow(false)
        .with_background_color((32, 33, 36, 255))
        .with_window_icon(app_icon.clone())
        .with_taskbar_icon(app_icon)
        .with_visible(false);

    let window = wb
        .build(&event_loop)
        .map_err(|e| format!("Không mở được cửa sổ cài đặt: {e}"))?;

    let ico_loc = std::env::current_exe()
        .ok()
        .map(|p| storage::ensure_installed_icon_file(&p))
        .unwrap_or_default();
    adblock::apply_win11_taskbar_icon(window.hwnd() as isize, &ico_loc);

    let is_light = window.theme() == TaoTheme::Light;
    adblock::apply_win11_popover_frame(window.hwnd() as isize, is_light);
    window.set_inner_size(LogicalSize::new(w_logical, h_logical));

    // Center window on primary monitor after borderless frame + exact size settle
    if let Some(mon) = window.current_monitor().or_else(|| window.primary_monitor()) {
        let mon_pos = mon.position();
        let mon_sz = mon.size();
        let win_sz = window.outer_size();
        let cx = mon_pos.x + ((mon_sz.width as i32 - win_sz.width as i32) / 2);
        let cy = mon_pos.y + ((mon_sz.height as i32 - win_sz.height as i32) / 2);
        window.set_outer_position(PhysicalPosition::new(cx, cy));
    }

    let bg_color = if is_light {
        (247, 248, 250, 255)
    } else {
        (32, 33, 36, 255)
    };
    let wry_theme = if is_light {
        WryTheme::Light
    } else {
        WryTheme::Dark
    };

    let status_init = storage::system_install_status();
    let init_cfg = json!({
        "theme": if is_light { "light" } else { "dark" },
        "language": setup_lang,
        "version": status_init.version,
        "install_dir": status_init.install_dir,
        "already_installed": status_init.installed,
    });
    let init_script = format!(
        "window.addEventListener('DOMContentLoaded', () => {{ window.__initSetup && window.__initSetup({init_cfg}); }});"
    );

    let setup_prof = std::env::temp_dir().join("NanoBrowseSetupWebView");
    let _ = std::fs::create_dir_all(&setup_prof);
    let mut web_ctx = WebContext::new(Some(setup_prof));

    let extra_args = if std::env::var_os("NANOBROWSE_ENABLE_CDP")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        let port = std::env::var("NANOBROWSE_SETUP_CDP_PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(9228);
        format!("--remote-debugging-port={port} --remote-allow-origins=*")
    } else {
        String::new()
    };

    let px_ipc = proxy.clone();
    let html_full = inject_embedded_fonts(SETUP_HTML).replace("__NB_SETUP_ICON_URI__", SETUP_ICON_URI);
    let mut builder = WebViewBuilder::new_with_web_context(&mut web_ctx)
        .with_html(html_full)
        .with_initialization_script(&init_script)
        .with_theme(wry_theme)
        .with_background_color(bg_color)
        .with_browser_accelerator_keys(false)
        .with_ipc_handler(move |req| {
            let _ = px_ipc.send_event(SetupEvent::Ipc(req.body().to_string()));
        });
    if !extra_args.is_empty() {
        builder = builder.with_additional_browser_args(&extra_args);
    }

    let webview = builder
        .build(&window)
        .map_err(|e| format!("Không khởi tạo được giao diện cài đặt: {e}"))?;

    window.set_visible(true);
    let _ = webview.focus();

    let mut installing = false;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if !installing {
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(SetupEvent::Progress { pct, text }) => {
                let txt_j = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into());
                let _ = webview.evaluate_script(&format!(
                    "window.__setupProgress && window.__setupProgress({pct}, {txt_j});"
                ));
            }
            Event::UserEvent(SetupEvent::Done { ok, exe_path, err }) => {
                installing = false;
                let exe_j = serde_json::to_string(&exe_path).unwrap_or_else(|_| "\"\"".into());
                let err_j = serde_json::to_string(&err).unwrap_or_else(|_| "\"\"".into());
                let _ = webview.evaluate_script(&format!(
                    "window.__setupDone && window.__setupDone({ok}, {exe_j}, {err_j});"
                ));
            }
            Event::UserEvent(SetupEvent::Ipc(raw)) => {
                let Ok(msg) = serde_json::from_str::<Value>(&raw) else {
                    return;
                };
                match msg["cmd"].as_str().unwrap_or("") {
                    "drag_window" => {
                        let _ = window.drag_window();
                    }
                    "minimize_setup" => {
                        window.set_minimized(true);
                    }
                    "close_setup" => {
                        if !installing {
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                    "start_install" => {
                        if installing {
                            return;
                        }
                        installing = true;
                        let create_shortcuts = msg["create_shortcuts"].as_bool().unwrap_or(true);
                        let px_w = proxy.clone();
                        thread::spawn(move || {
                            let res = storage::install_to_windows_system_with_progress(
                                create_shortcuts,
                                false,
                                false,
                                |pct, text| {
                                    let mapped = if is_en {
                                        if pct < 45 {
                                            "Copying browser engine & offline fonts...".to_string()
                                        } else if pct < 80 {
                                            "Creating Desktop & Start Menu shortcuts...".to_string()
                                        } else {
                                            "Registering NanoBrowse with Windows...".to_string()
                                        }
                                    } else {
                                        text.to_string()
                                    };
                                    let _ = px_w.send_event(SetupEvent::Progress {
                                        pct,
                                        text: mapped,
                                    });
                                },
                            );
                            match res {
                                Ok(st) => {
                                    let _ = px_w.send_event(SetupEvent::Done {
                                        ok: true,
                                        exe_path: st.installed_exe,
                                        err: String::new(),
                                    });
                                }
                                Err(e) => {
                                    let _ = px_w.send_event(SetupEvent::Done {
                                        ok: false,
                                        exe_path: String::new(),
                                        err: e,
                                    });
                                }
                            }
                        });
                    }
                    "finish_setup" => {
                        let launch = msg["launch"].as_bool().unwrap_or(true);
                        let open_default = msg["open_default"].as_bool().unwrap_or(false);
                        let exe_str = msg["exe_path"].as_str().unwrap_or("").trim();
                        let exe_path = if !exe_str.is_empty() {
                            PathBuf::from(exe_str)
                        } else {
                            storage::installed_program_exe_path()
                        };
                        const CREATE_NO_WINDOW: u32 = 0x08000000;
                        if open_default && exe_path.is_file() {
                            let _ = storage::register_windows_default_browser(&exe_path);
                        }
                        if launch && exe_path.is_file() {
                            let _ = Command::new(&exe_path)
                                .arg("gui")
                                .creation_flags(CREATE_NO_WINDOW)
                                .spawn();
                        }
                        *control_flow = ControlFlow::Exit;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    });
}
