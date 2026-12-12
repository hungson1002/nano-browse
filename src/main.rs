#![recursion_limit = "256"]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "windows")]
mod adblock;
#[cfg(target_os = "windows")]
mod browser_app;
#[cfg(target_os = "windows")]
mod setup_wizard;

use nano_browse::cli;

#[cfg(target_os = "windows")]
fn attach_parent_console_if_cli() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn launch_visual_gui(initial_url: Option<String>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let hidden = std::env::var_os("NANOBROWSE_HIDDEN").is_some();
        if !hidden && nano_browse::live::hand_off_to_running(9333, initial_url.as_deref()) {
            return Ok(());
        }
        return browser_app::run_visual_browser(9333, initial_url);
    }
    #[cfg(not(target_os = "windows"))]
    {
        use nano_browse::engine::EngineConfig;
        nano_browse::gui::run_gui(9333, EngineConfig::default(), initial_url)
    }
}

fn main() {
    nano_browse::storage::cleanup_old_update_binary();
    let args: Vec<String> = std::env::args().collect();
    if args.len() <= 1 {
        let is_setup_exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_ascii_lowercase()))
            .is_some_and(|stem| stem.contains("setup") || stem.contains("installer"));
        if is_setup_exe {
            #[cfg(target_os = "windows")]
            {
                if let Err(e) = setup_wizard::run_setup_wizard() {
                    attach_parent_console_if_cli();
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
                return;
            }
            #[cfg(not(target_os = "windows"))]
            {
                if let Err(e) = nano_browse::storage::install_to_windows_system(true, false, true) {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
                return;
            }
        }
        if let Err(e) = launch_visual_gui(None) {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
        return;
    }

    if let Some(a1) = args.get(1) {
        if a1 == "setup" || (a1 == "install" && args.iter().any(|a| a == "--gui")) {
            #[cfg(target_os = "windows")]
            {
                if let Err(e) = setup_wizard::run_setup_wizard() {
                    attach_parent_console_if_cli();
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
                return;
            }
        }
        if a1 == "--silent" || a1.eq_ignore_ascii_case("/S") || a1 == "install" {
            #[cfg(target_os = "windows")]
            attach_parent_console_if_cli();
            let launch_after = !args.iter().any(|a| a == "--no-launch");
            let open_default = args.iter().any(|a| a == "--default");
            match nano_browse::storage::install_to_windows_system(true, open_default, launch_after) {
                Ok(st) => {
                    println!("Installed NanoBrowse {} to {}", st.version, st.installed_exe);
                    return;
                }
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
        }
        if a1 == "uninstall" {
            #[cfg(target_os = "windows")]
            attach_parent_console_if_cli();
            if let Err(e) = nano_browse::storage::uninstall_from_windows_system() {
                eprintln!("Error: {e}");
                std::process::exit(1);
            }
            println!("Uninstalled NanoBrowse.");
            return;
        }
    }

    if let Some(a1) = args.get(1) {
        let lower = a1.to_ascii_lowercase();
        let is_direct_target = lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("nano://")
            || lower.starts_with("file://")
            || lower.ends_with(".html")
            || lower.ends_with(".htm")
            || lower.ends_with(".pdf")
            || lower.ends_with(".svg")
            || lower.ends_with(".webp")
            || std::path::Path::new(a1).exists();
        if is_direct_target {
            if let Err(e) = launch_visual_gui(Some(a1.clone())) {
                eprintln!("Error: {e}");
                std::process::exit(1);
            }
            return;
        }
    }

    if args.get(1).map(|s| s.as_str()) == Some("gui") || args.get(1).map(|s| s.as_str()) == Some("--hidden") {
        if args.iter().any(|a| a == "--hidden") {
            // SAFETY: single-threaded at this point, before any window/thread is created.
            unsafe { std::env::set_var("NANOBROWSE_HIDDEN", "1") };
        }
        let url = args
            .windows(2)
            .find(|w| w[0] == "--url")
            .map(|w| w[1].clone())
            .or_else(|| args.iter().skip(2).find(|a| !a.starts_with('-')).cloned());
        if let Err(e) = launch_visual_gui(url) {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
        return;
    }

    #[cfg(target_os = "windows")]
    {
        if args.get(1).map(|s| s.as_str()) != Some("mcp") {
            attach_parent_console_if_cli();
        }
    }

    if let Err(e) = cli::run_from_env() {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}
