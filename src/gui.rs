use crate::engine::EngineConfig;

#[cfg(target_os = "windows")]
mod win32_gui {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::{copy_nonoverlapping, null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::thread;

    use crate::engine::{BrowserEngine, EngineConfig, MemoryReport, TabSummary};
    use crate::memory;
    use crate::server;
    use crate::snapshot::{ElementRefInfo, SnapshotMode};

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hbrush = *mut c_void;
    type Hpen = *mut c_void;
    type Hfont = *mut c_void;
    type Hbitmap = *mut c_void;
    type Hicon = *mut c_void;
    type Hcursor = *mut c_void;
    type Hmenu = *mut c_void;
    type Hdc = *mut c_void;
    type Hglobal = *mut c_void;
    type Wparam = usize;
    type Lparam = isize;
    type Lresult = isize;

    type WndProc = unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult;

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: WndProc,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Hicon,
        h_cursor: Hcursor,
        hbr_background: Hbrush,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: Hicon,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    impl Rect {
        fn w(self) -> i32 {
            (self.right - self.left).max(0)
        }
        fn h(self) -> i32 {
            (self.bottom - self.top).max(0)
        }
        fn contains(self, x: i32, y: i32) -> bool {
            x >= self.left && x < self.right && y >= self.top && y < self.bottom
        }
        fn inset(self, dx: i32, dy: i32) -> Self {
            Self {
                left: self.left + dx,
                top: self.top + dy,
                right: (self.right - dx).max(self.left + dx),
                bottom: (self.bottom - dy).max(self.top + dy),
            }
        }
    }

    #[repr(C)]
    #[derive(Default)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: Wparam,
        l_param: Lparam,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct PaintStruct {
        hdc: Hdc,
        f_erase: i32,
        rc_paint: Rect,
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
    }

    #[repr(C)]
    struct TrackMouseEventStruct {
        cb_size: u32,
        dw_flags: u32,
        hwnd_track: Hwnd,
        dw_hover_time: u32,
    }

    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    // Obsidian Dark-Mode Design System
    const BG_APP: u32 = rgb(10, 14, 23); // #0A0E17
    const BG_CHROME: u32 = rgb(15, 21, 34); // #0F1522
    const BG_SURFACE: u32 = rgb(16, 23, 38); // #101726
    const BG_CARD: u32 = rgb(23, 32, 51); // #172033
    const BG_CARD_HOVER: u32 = rgb(31, 44, 69); // #1F2C45
    const BG_CARD_ACTIVE: u32 = rgb(20, 52, 88); // #143458
    const BG_INPUT: u32 = rgb(9, 13, 22); // #090D16
    const BG_SCROLL_TRACK: u32 = rgb(14, 20, 33);
    const BG_SCROLL_THUMB: u32 = rgb(46, 63, 94);

    const BORDER_SUBTLE: u32 = rgb(34, 47, 72); // #222F48
    const BORDER_STRONG: u32 = rgb(51, 70, 105);
    const BORDER_FOCUS: u32 = rgb(56, 189, 248); // #38BDF8

    const ACCENT: u32 = rgb(14, 165, 233); // #0EA5E9
    const ACCENT_HOVER: u32 = rgb(56, 189, 248); // #38BDF8
    const ACCENT_DARK: u32 = rgb(12, 46, 74);

    const TEXT_PRIMARY: u32 = rgb(241, 245, 249); // #F1F5F9
    const TEXT_SECONDARY: u32 = rgb(148, 163, 184); // #94A3B8
    const TEXT_MUTED: u32 = rgb(100, 116, 139); // #64748B
    const TEXT_WHITE: u32 = rgb(255, 255, 255);

    const OK_BG: u32 = rgb(12, 54, 42);
    const OK_FG: u32 = rgb(52, 211, 153);
    const WARN_BG: u32 = rgb(66, 42, 11);
    const WARN_FG: u32 = rgb(251, 191, 36);
    const PURPLE_BG: u32 = rgb(46, 26, 71);
    const PURPLE_FG: u32 = rgb(192, 132, 252);
    const ERR_BG: u32 = rgb(69, 20, 30);
    const ERR_FG: u32 = rgb(251, 113, 133);

    const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const ES_AUTOHSCROLL: u32 = 0x0080;
    const EM_SETCUEBANNER: u32 = 0x1501;

    const CW_USEDEFAULT: i32 = -2147483648;
    const GWLP_WNDPROC: i32 = -4;
    const GWLP_USERDATA: i32 = -21;

    const WM_DESTROY: u32 = 0x0002;
    const WM_SIZE: u32 = 0x0005;
    const WM_SETFOCUS: u32 = 0x0007;
    const WM_KILLFOCUS: u32 = 0x0008;
    const WM_PAINT: u32 = 0x000F;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_SETCURSOR: u32 = 0x0020;
    const WM_SETFONT: u32 = 0x0030;
    const WM_NCDESTROY: u32 = 0x0082;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_CHAR: u32 = 0x0102;
    const WM_TIMER: u32 = 0x0113;
    const WM_CTLCOLOREDIT: u32 = 0x0133;
    const WM_MOUSEMOVE: u32 = 0x0200;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_MOUSEWHEEL: u32 = 0x020A;
    const WM_MOUSELEAVE: u32 = 0x02A3;
    const WM_APP: u32 = 0x8000;
    const WM_TASK_DONE: u32 = WM_APP + 1;
    const WM_EDIT_ENTER: u32 = WM_APP + 2;

    const VK_RETURN: usize = 0x0D;
    const CS_DBLCLKS: u32 = 0x0008;
    const CS_HREDRAW: u32 = 0x0002;
    const CS_VREDRAW: u32 = 0x0001;
    const TME_LEAVE: u32 = 0x0000_0002;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const IDC_ARROW: usize = 32512;
    const IDC_HAND: usize = 32649;

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: i32 = 2;

    const PS_SOLID: i32 = 0;
    const TRANSPARENT: i32 = 1;
    const SRCCOPY: u32 = 0x00CC_0020;

    const DT_LEFT: u32 = 0x0000_0000;
    const DT_CENTER: u32 = 0x0000_0001;
    const DT_RIGHT: u32 = 0x0000_0002;
    const DT_VCENTER: u32 = 0x0000_0004;
    const DT_WORDBREAK: u32 = 0x0000_0010;
    const DT_SINGLELINE: u32 = 0x0000_0020;
    const DT_CALCRECT: u32 = 0x0000_0400;
    const DT_NOPREFIX: u32 = 0x0000_0800;
    const DT_END_ELLIPSIS: u32 = 0x0000_8000;

    const GMEM_MOVEABLE: u32 = 0x0002;
    const CF_UNICODETEXT: u32 = 13;

    const ID_URL_EDIT: u16 = 1001;
    const ID_FILL_EDIT: u16 = 1002;
    const ID_EVAL_EDIT: u16 = 1003;
    const TIMER_SYNC_ID: usize = 1;

    static ORIG_EDIT_PROC: AtomicUsize = AtomicUsize::new(0);

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> Hglobal;
        fn GlobalLock(h_mem: Hglobal) -> *mut c_void;
        fn GlobalUnlock(h_mem: Hglobal) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetProcessDPIAware() -> i32;
        fn LoadCursorW(h_instance: Hinstance, lp_cursor_name: *const u16) -> Hcursor;
        fn SetCursor(h_cursor: Hcursor) -> Hcursor;
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: Hwnd,
            h_menu: Hmenu,
            h_instance: Hinstance,
            lp_param: *mut c_void,
        ) -> Hwnd;
        fn ShowWindow(h_wnd: Hwnd, n_cmd_show: i32) -> i32;
        fn UpdateWindow(h_wnd: Hwnd) -> i32;
        fn SetForegroundWindow(h_wnd: Hwnd) -> i32;
        fn DefWindowProcW(h_wnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> Lresult;
        fn CallWindowProcW(
            lp_prev_wnd_func: WndProc,
            h_wnd: Hwnd,
            msg: u32,
            w_param: Wparam,
            l_param: Lparam,
        ) -> Lresult;
        fn GetMessageW(lp_msg: *mut Msg, h_wnd: Hwnd, w_min: u32, w_max: u32) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> Lresult;
        fn PostQuitMessage(n_exit_code: i32);
        fn PostMessageW(h_wnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> i32;
        fn SendMessageW(h_wnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> Lresult;
        fn SetWindowLongPtrW(h_wnd: Hwnd, n_index: i32, dw_new_long: isize) -> isize;
        fn GetWindowLongPtrW(h_wnd: Hwnd, n_index: i32) -> isize;
        fn GetClientRect(h_wnd: Hwnd, lp_rect: *mut Rect) -> i32;
        fn MoveWindow(
            h_wnd: Hwnd,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            b_repaint: i32,
        ) -> i32;
        fn SetWindowTextW(h_wnd: Hwnd, lp_string: *const u16) -> i32;
        fn GetWindowTextLengthW(h_wnd: Hwnd) -> i32;
        fn GetWindowTextW(h_wnd: Hwnd, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetFocus() -> Hwnd;
        fn SetFocus(h_wnd: Hwnd) -> Hwnd;
        fn GetParent(h_wnd: Hwnd) -> Hwnd;
        fn GetDlgCtrlID(h_wnd: Hwnd) -> i32;
        fn InvalidateRect(h_wnd: Hwnd, lp_rect: *const Rect, b_erase: i32) -> i32;
        fn ScreenToClient(h_wnd: Hwnd, lp_point: *mut Point) -> i32;
        fn BeginPaint(h_wnd: Hwnd, lp_paint: *mut PaintStruct) -> Hdc;
        fn EndPaint(h_wnd: Hwnd, lp_paint: *const PaintStruct) -> i32;
        fn DrawTextW(hdc: Hdc, lpch_text: *const u16, cch_text: i32, lprc: *mut Rect, format: u32)
        -> i32;
        fn FillRect(hdc: Hdc, lprc: *const Rect, hbr: Hbrush) -> i32;
        fn TrackMouseEvent(lp_event_track: *mut TrackMouseEventStruct) -> i32;
        fn SetTimer(h_wnd: Hwnd, n_id_event: usize, u_elapse: u32, lp_timer_func: *const c_void)
        -> usize;
        fn KillTimer(h_wnd: Hwnd, u_id_event: usize) -> i32;
        fn OpenClipboard(h_wnd_new_owner: Hwnd) -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(u_format: u32, h_mem: Hglobal) -> Hglobal;
        fn CloseClipboard() -> i32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateSolidBrush(color: u32) -> Hbrush;
        fn CreatePen(i_style: i32, c_width: i32, color: u32) -> Hpen;
        fn SelectObject(hdc: Hdc, h: *mut c_void) -> *mut c_void;
        fn DeleteObject(ho: *mut c_void) -> i32;
        fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
        fn DeleteDC(hdc: Hdc) -> i32;
        fn CreateCompatibleBitmap(hdc: Hdc, cx: i32, cy: i32) -> Hbitmap;
        fn BitBlt(
            hdc: Hdc,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            hdc_src: Hdc,
            x1: i32,
            y1: i32,
            rop: u32,
        ) -> i32;
        fn RoundRect(
            hdc: Hdc,
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
            width: i32,
            height: i32,
        ) -> i32;
        fn SetTextColor(hdc: Hdc, color: u32) -> u32;
        fn SetBkColor(hdc: Hdc, color: u32) -> u32;
        fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
        fn SaveDC(hdc: Hdc) -> i32;
        fn RestoreDC(hdc: Hdc, n_saved_dc: i32) -> i32;
        fn IntersectClipRect(hdc: Hdc, left: i32, top: i32, right: i32, bottom: i32) -> i32;
        fn CreateFontW(
            c_height: i32,
            c_width: i32,
            c_escapement: i32,
            c_orientation: i32,
            c_weight: i32,
            b_italic: u32,
            b_underline: u32,
            b_strike_out: u32,
            i_char_set: u32,
            i_out_precision: u32,
            i_clip_precision: u32,
            i_quality: u32,
            i_pitch_and_family: u32,
            psz_face_name: *const u16,
        ) -> Hfont;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: Hwnd,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: Hwnd,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn set_text(hwnd: Hwnd, s: &str) {
        let w = wide(s);
        unsafe {
            SetWindowTextW(hwnd, w.as_ptr());
        }
    }

    unsafe fn get_text(hwnd: Hwnd) -> String {
        unsafe {
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (len as usize) + 1];
            let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if copied <= 0 {
                return String::new();
            }
            String::from_utf16_lossy(&buf[..copied as usize])
        }
    }

    unsafe fn copy_to_clipboard(hwnd: Hwnd, text: &str) -> bool {
        let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = utf16.len() * size_of::<u16>();
        unsafe {
            if OpenClipboard(hwnd) == 0 {
                return false;
            }
            EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if hmem.is_null() {
                CloseClipboard();
                return false;
            }
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
                GlobalUnlock(hmem);
                SetClipboardData(CF_UNICODETEXT, hmem);
            }
            CloseClipboard();
            !ptr.is_null()
        }
    }

    unsafe fn fill_rect_solid(hdc: Hdc, r: Rect, color: u32) {
        unsafe {
            let brush = CreateSolidBrush(color);
            FillRect(hdc, &r, brush);
            DeleteObject(brush);
        }
    }

    unsafe fn fill_round_rect(hdc: Hdc, r: Rect, radius: i32, fill: u32, border: u32) {
        unsafe {
            let brush = CreateSolidBrush(fill);
            let pen = CreatePen(PS_SOLID, 1, border);
            let old_brush = SelectObject(hdc, brush);
            let old_pen = SelectObject(hdc, pen);
            RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
            SelectObject(hdc, old_pen);
            SelectObject(hdc, old_brush);
            DeleteObject(pen);
            DeleteObject(brush);
        }
    }

    unsafe fn draw_text(hdc: Hdc, text: &str, mut r: Rect, font: Hfont, color: u32, flags: u32) {
        if text.is_empty() || r.w() <= 0 || r.h() <= 0 {
            return;
        }
        let w: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let old_font = SelectObject(hdc, font);
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, color);
            DrawTextW(hdc, w.as_ptr(), w.len() as i32, &mut r, flags);
            SelectObject(hdc, old_font);
        }
    }

    unsafe fn measure_wrapped_height(hdc: Hdc, text: &str, width: i32, font: Hfont) -> i32 {
        if text.is_empty() || width <= 8 {
            return 20;
        }
        let w: Vec<u16> = text.encode_utf16().collect();
        let mut r = Rect {
            left: 0,
            top: 0,
            right: width,
            bottom: 0,
        };
        unsafe {
            let old_font = SelectObject(hdc, font);
            DrawTextW(
                hdc,
                w.as_ptr(),
                w.len() as i32,
                &mut r,
                DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_CALCRECT,
            );
            SelectObject(hdc, old_font);
        }
        r.h().max(18)
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum DockTab {
        Elements,
        QuickJs,
        MemoryMcp,
    }

    #[derive(Clone, PartialEq, Eq)]
    enum HitAction {
        SwitchTab(String),
        CloseTab(String),
        NewTab,
        OpenWebUi,
        Back,
        Reload,
        FocusUrl,
        Go,
        SetViewMode(bool), // true = markdown, false = snapshot
        CompactRam,
        CopyMarkdown,
        OpenQuickUrl(String),
        SelectDockTab(DockTab),
        SelectRef(String),
        ClickRef(String),
        FocusFill,
        FillSelected,
        SubmitForm,
        FocusEval,
        RunEval,
        EvalPreset(String),
        CopyMcpJson,
    }

    struct HitBox {
        rect: Rect,
        action: HitAction,
    }

    enum DocBlock {
        Heading { level: u8, text: String },
        Interactive { ref_id: String, role: String, label: String, extra: String },
        Paragraph { text: String },
    }

    struct CachedPage {
        url: String,
        title: String,
        status: u16,
        tabs: Vec<TabSummary>,
        elements: Vec<ElementRefInfo>,
        blocks: Vec<DocBlock>,
        markdown: String,
        memory: MemoryReport,
    }

    enum TaskResult {
        Navigated {
            url: String,
            error: Option<String>,
        },
        Evaluated {
            output: String,
            navigated: bool,
        },
    }

    struct GuiState {
        engine: Arc<Mutex<BrowserEngine>>,
        stop: Arc<AtomicBool>,
        state_seq: Arc<AtomicU64>,
        last_seen_seq: u64,
        daemon_port: Option<u16>,

        markdown_mode: bool,
        dock_tab: DockTab,
        selected_ref: Option<String>,
        busy: bool,
        status_msg: String,
        status_is_error: bool,
        eval_output: String,

        reader_scroll: i32,
        reader_max_scroll: i32,
        reader_rect: Rect,
        dock_scroll: i32,
        dock_max_scroll: i32,
        dock_rect: Rect,

        client_w: i32,
        client_h: i32,
        tracking_mouse: bool,
        hover_action: Option<HitAction>,
        hit_boxes: Vec<HitBox>,

        page: CachedPage,
        tx: Sender<TaskResult>,
        rx: Receiver<TaskResult>,

        input_bg_brush: Hbrush,
        font_ui: Hfont,
        font_ui_bold: Hfont,
        font_h1: Hfont,
        font_h2: Hfont,
        font_mono: Hfont,
        font_small: Hfont,

        hwnd_main: Hwnd,
        hwnd_url: Hwnd,
        hwnd_fill: Hwnd,
        hwnd_eval: Hwnd,
    }

    impl GuiState {
        fn spawn_worker<F>(&mut self, hwnd: Hwnd, loading_label: &str, work: F)
        where
            F: FnOnce(&mut BrowserEngine) -> TaskResult + Send + 'static,
        {
            if self.busy {
                return;
            }
            self.busy = true;
            self.status_is_error = false;
            self.status_msg = loading_label.to_string();
            unsafe {
                InvalidateRect(hwnd, null(), 0);
            }
            let engine = Arc::clone(&self.engine);
            let state_seq = Arc::clone(&self.state_seq);
            let tx = self.tx.clone();
            let hwnd_addr = hwnd as usize;
            thread::spawn(move || {
                let res = {
                    let mut eng = engine.lock().unwrap();
                    work(&mut eng)
                };
                state_seq.fetch_add(1, Ordering::Relaxed);
                let _ = tx.send(res);
                unsafe {
                    PostMessageW(hwnd_addr as Hwnd, WM_TASK_DONE, 0, 0);
                }
            });
        }

        fn refresh_cached_page(&mut self, update_url_edit: bool) {
            let (tabs, active_url, snap_res, md, mem) = {
                let mut eng = self.engine.lock().unwrap();
                let tabs = eng.list_tabs();
                let active_url = tabs
                    .iter()
                    .find(|t| t.active)
                    .map(|t| t.url.clone())
                    .unwrap_or_else(|| "about:blank".to_string());
                let snap = if active_url == "about:blank" {
                    None
                } else {
                    eng.snapshot(None, SnapshotMode::Compact, None).ok()
                };
                let md = if active_url == "about:blank" {
                    String::new()
                } else {
                    eng.markdown(None, true, 32_000).unwrap_or_default()
                };
                let mem = eng.memory_report();
                (tabs, active_url, snap, md, mem)
            };

            let title = snap_res
                .as_ref()
                .map(|s| s.title.clone())
                .unwrap_or_else(|| "(new tab)".to_string());
            let status = snap_res.as_ref().map(|s| s.status).unwrap_or(0);
            let elements = snap_res
                .as_ref()
                .map(|s| s.elements.clone())
                .unwrap_or_default();

            let mut blocks = Vec::new();
            if active_url != "about:blank" {
                if self.markdown_mode {
                    for line in md.lines() {
                        let t = line.trim();
                        if t.is_empty() {
                            continue;
                        }
                        if let Some(h) = t.strip_prefix("### ") {
                            blocks.push(DocBlock::Heading {
                                level: 3,
                                text: h.to_string(),
                            });
                        } else if let Some(h) = t.strip_prefix("## ") {
                            blocks.push(DocBlock::Heading {
                                level: 2,
                                text: h.to_string(),
                            });
                        } else if let Some(h) = t.strip_prefix("# ") {
                            blocks.push(DocBlock::Heading {
                                level: 1,
                                text: h.to_string(),
                            });
                        } else if t != "|" && t != "·" && t != "•" {
                            blocks.push(DocBlock::Paragraph {
                                text: t.to_string(),
                            });
                        }
                    }
                } else if let Some(ref snap) = snap_res {
                    let body_lines = snap.text.split_once("---\n").map(|x| x.1).unwrap_or("");
                    let mut elem_idx = 0usize;
                    for line in body_lines.lines() {
                        let t = line.trim();
                        if t.is_empty() {
                            continue;
                        }
                        if t.starts_with("@e") && elem_idx < elements.len() {
                            let el = &elements[elem_idx];
                            elem_idx += 1;
                            let extra = el
                                .href
                                .clone()
                                .or_else(|| el.placeholder.clone())
                                .or_else(|| el.value.clone())
                                .unwrap_or_else(|| el.selector_hint.clone());
                            blocks.push(DocBlock::Interactive {
                                ref_id: el.ref_id.clone(),
                                role: el.role.clone(),
                                label: if el.label.is_empty() {
                                    el.selector_hint.clone()
                                } else {
                                    el.label.clone()
                                },
                                extra,
                            });
                        } else if let Some(h) = t.strip_prefix("### ") {
                            blocks.push(DocBlock::Heading {
                                level: 3,
                                text: h.to_string(),
                            });
                        } else if let Some(h) = t.strip_prefix("## ") {
                            blocks.push(DocBlock::Heading {
                                level: 2,
                                text: h.to_string(),
                            });
                        } else if let Some(h) = t.strip_prefix("# ") {
                            blocks.push(DocBlock::Heading {
                                level: 1,
                                text: h.to_string(),
                            });
                        } else if t != "|" && t != "·" && t != "•" {
                            blocks.push(DocBlock::Paragraph {
                                text: t.to_string(),
                            });
                        }
                    }
                }
            }

            if let Some(ref sel) = self.selected_ref {
                if !elements.iter().any(|e| &e.ref_id == sel) {
                    self.selected_ref = elements.first().map(|e| e.ref_id.clone());
                }
            } else {
                self.selected_ref = elements.first().map(|e| e.ref_id.clone());
            }

            self.page = CachedPage {
                url: active_url.clone(),
                title: title.clone(),
                status,
                tabs,
                elements,
                blocks,
                markdown: md,
                memory: mem,
            };

            unsafe {
                if update_url_edit && active_url != "about:blank" {
                    set_text(self.hwnd_url, &active_url);
                }
                let win_title = if active_url == "about:blank" {
                    "nano-browse — AI Agent Browser".to_string()
                } else {
                    format!("{title} — nano-browse")
                };
                set_text(self.hwnd_main, &win_title);
                InvalidateRect(self.hwnd_main, null(), 0);
            }
            self.last_seen_seq = self.state_seq.load(Ordering::Relaxed);
        }

        fn refresh_memory_only(&mut self) {
            let mem = {
                let eng = self.engine.lock().unwrap();
                eng.memory_report()
            };
            self.page.memory = mem;
            unsafe {
                InvalidateRect(self.hwnd_main, null(), 0);
            }
        }

        fn sync_child_edits(&self) {
            let w = self.client_w;
            let h = self.client_h;
            if w < 480 || h < 360 {
                return;
            }
            let pad = 12;
            let tab_h = 40;
            let omni_y = tab_h;
            let omni_h = 48;

            // Omnibox input geometry
            let left_btns_w = pad + 34 + 6 + 34 + 10;
            let right_controls_w = 56 + 10 + 186 + 10 + 96 + pad;
            let omni_w = (w - left_btns_w - right_controls_w).max(220);
            let status_badge_w = 70;
            let url_x = left_btns_w + 12;
            let url_y = omni_y + 13;
            let url_w = (omni_w - status_badge_w - 22).max(100);
            let url_h = 22;

            // Right dock bottom input geometry
            let body_y = omni_y + omni_h + 10;
            let footer_h = 26;
            let body_h = (h - body_y - footer_h - 8).max(160);
            let left_w = ((w - pad * 3) * 58 / 100).max(300);
            let right_x = pad + left_w + pad;
            let right_w = (w - right_x - pad).max(260);
            let bar_y = body_y + body_h - 46;

            unsafe {
                MoveWindow(self.hwnd_url, url_x, url_y, url_w, url_h, 1);

                match self.dock_tab {
                    DockTab::Elements => {
                        ShowWindow(self.hwnd_fill, SW_SHOW);
                        ShowWindow(self.hwnd_eval, SW_HIDE);
                        let btns_w = 72 + 8 + 72 + 12;
                        let fill_w = (right_w - 24 - btns_w).max(80);
                        MoveWindow(self.hwnd_fill, right_x + 22, bar_y + 7, fill_w - 14, 22, 1);
                    }
                    DockTab::QuickJs => {
                        ShowWindow(self.hwnd_fill, SW_HIDE);
                        ShowWindow(self.hwnd_eval, SW_SHOW);
                        let run_w = 78 + 10;
                        let eval_w = (right_w - 24 - run_w).max(80);
                        MoveWindow(self.hwnd_eval, right_x + 22, bar_y + 7, eval_w - 14, 22, 1);
                    }
                    DockTab::MemoryMcp => {
                        ShowWindow(self.hwnd_fill, SW_HIDE);
                        ShowWindow(self.hwnd_eval, SW_HIDE);
                    }
                }
            }
        }

        fn is_hovered(&self, action: &HitAction) -> bool {
            self.hover_action.as_ref() == Some(action)
        }

        unsafe fn paint(&mut self, hdc_win: Hdc) {
            let w = self.client_w;
            let h = self.client_h;
            if w <= 0 || h <= 0 {
                return;
            }

            unsafe {
                let mem_dc = CreateCompatibleDC(hdc_win);
                let mem_bmp = CreateCompatibleBitmap(hdc_win, w, h);
                let old_bmp = SelectObject(mem_dc, mem_bmp);

                self.hit_boxes.clear();

                // Background
                fill_rect_solid(
                    mem_dc,
                    Rect {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    },
                    BG_APP,
                );

                // Row 1: Tab Strip (0..40)
                let tab_h = 40;
                fill_rect_solid(
                    mem_dc,
                    Rect {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: tab_h,
                    },
                    BG_CHROME,
                );

                // Brand mark
                let brand_dot = Rect {
                    left: 14,
                    top: 15,
                    right: 24,
                    bottom: 25,
                };
                fill_round_rect(mem_dc, brand_dot, 10, BORDER_FOCUS, BORDER_FOCUS);
                draw_text(
                    mem_dc,
                    "nano-browse",
                    Rect {
                        left: 30,
                        top: 6,
                        right: 132,
                        bottom: 34,
                    },
                    self.font_ui_bold,
                    TEXT_PRIMARY,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                // Right-side telemetry + Web Studio pill
                let web_rect = Rect {
                    left: w - 104,
                    top: 7,
                    right: w - 12,
                    bottom: 33,
                };
                let web_act = HitAction::OpenWebUi;
                fill_round_rect(
                    mem_dc,
                    web_rect,
                    8,
                    if self.is_hovered(&web_act) { BG_CARD_HOVER } else { BG_CARD },
                    BORDER_SUBTLE,
                );
                draw_text(
                    mem_dc,
                    "Web UI ↗",
                    web_rect,
                    self.font_small,
                    TEXT_SECONDARY,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                self.hit_boxes.push(HitBox {
                    rect: web_rect,
                    action: web_act,
                });

                let ram_text = format!(
                    "RAM: {:.1} MB RSS · {:.1} MB Priv",
                    self.page.memory.process.working_set_mb,
                    self.page.memory.process.private_mb
                );
                let ram_rect = Rect {
                    left: web_rect.left - 216,
                    top: 7,
                    right: web_rect.left - 8,
                    bottom: 33,
                };
                fill_round_rect(mem_dc, ram_rect, 8, OK_BG, rgb(20, 83, 65));
                draw_text(
                    mem_dc,
                    &ram_text,
                    ram_rect.inset(8, 0),
                    self.font_small,
                    OK_FG,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                self.hit_boxes.push(HitBox {
                    rect: ram_rect,
                    action: HitAction::SelectDockTab(DockTab::MemoryMcp),
                });

                // Pill Tabs
                let mut tx = 140;
                let max_tx = ram_rect.left - 42;
                for tab in &self.page.tabs {
                    if tx + 90 > max_tx {
                        break;
                    }
                    let tw = 160.min(max_tx - tx);
                    let tr = Rect {
                        left: tx,
                        top: 7,
                        right: tx + tw,
                        bottom: 34,
                    };
                    let sw_act = HitAction::SwitchTab(tab.id.clone());
                    let bg = if tab.active {
                        BG_CARD_ACTIVE
                    } else if self.is_hovered(&sw_act) {
                        BG_CARD_HOVER
                    } else {
                        BG_CARD
                    };
                    let border = if tab.active { BORDER_FOCUS } else { BORDER_SUBTLE };
                    fill_round_rect(mem_dc, tr, 8, bg, border);

                    let label = if tab.url == "about:blank" {
                        format!("{} · New Tab", tab.id)
                    } else {
                        format!("{} · {}", tab.id, tab.title)
                    };
                    draw_text(
                        mem_dc,
                        &label,
                        Rect {
                            left: tr.left + 10,
                            top: tr.top,
                            right: tr.right - 24,
                            bottom: tr.bottom,
                        },
                        if tab.active { self.font_ui_bold } else { self.font_small },
                        if tab.active { TEXT_PRIMARY } else { TEXT_SECONDARY },
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    self.hit_boxes.push(HitBox {
                        rect: Rect {
                            left: tr.left,
                            top: tr.top,
                            right: tr.right - 24,
                            bottom: tr.bottom,
                        },
                        action: sw_act,
                    });

                    let close_r = Rect {
                        left: tr.right - 22,
                        top: tr.top + 3,
                        right: tr.right - 4,
                        bottom: tr.bottom - 3,
                    };
                    let cl_act = HitAction::CloseTab(tab.id.clone());
                    if self.is_hovered(&cl_act) {
                        fill_round_rect(mem_dc, close_r, 6, ERR_BG, ERR_BG);
                    }
                    draw_text(
                        mem_dc,
                        "×",
                        close_r,
                        self.font_ui_bold,
                        if self.is_hovered(&cl_act) { ERR_FG } else { TEXT_MUTED },
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    self.hit_boxes.push(HitBox {
                        rect: close_r,
                        action: cl_act,
                    });
                    tx += tw + 6;
                }

                // New tab '+' pill
                let new_tab_r = Rect {
                    left: tx,
                    top: 7,
                    right: tx + 28,
                    bottom: 34,
                };
                let new_act = HitAction::NewTab;
                fill_round_rect(
                    mem_dc,
                    new_tab_r,
                    8,
                    if self.is_hovered(&new_act) { BG_CARD_HOVER } else { BG_CARD },
                    BORDER_SUBTLE,
                );
                draw_text(
                    mem_dc,
                    "+",
                    new_tab_r,
                    self.font_ui_bold,
                    TEXT_PRIMARY,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                self.hit_boxes.push(HitBox {
                    rect: new_tab_r,
                    action: new_act,
                });

                // Row 2: Omnibox Bar (40..88)
                let omni_y = tab_h;
                let omni_h = 48;
                fill_rect_solid(
                    mem_dc,
                    Rect {
                        left: 0,
                        top: omni_y,
                        right: w,
                        bottom: omni_y + omni_h,
                    },
                    BG_CHROME,
                );
                fill_rect_solid(
                    mem_dc,
                    Rect {
                        left: 0,
                        top: omni_y + omni_h - 1,
                        right: w,
                        bottom: omni_y + omni_h,
                    },
                    BORDER_SUBTLE,
                );

                let pad = 12;
                let back_r = Rect {
                    left: pad,
                    top: omni_y + 7,
                    right: pad + 34,
                    bottom: omni_y + 41,
                };
                let back_act = HitAction::Back;
                fill_round_rect(
                    mem_dc,
                    back_r,
                    8,
                    if self.is_hovered(&back_act) { BG_CARD_HOVER } else { BG_CARD },
                    BORDER_SUBTLE,
                );
                draw_text(
                    mem_dc,
                    "←",
                    back_r,
                    self.font_ui_bold,
                    TEXT_PRIMARY,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                self.hit_boxes.push(HitBox {
                    rect: back_r,
                    action: back_act,
                });

                let rel_r = Rect {
                    left: back_r.right + 6,
                    top: omni_y + 7,
                    right: back_r.right + 40,
                    bottom: omni_y + 41,
                };
                let rel_act = HitAction::Reload;
                fill_round_rect(
                    mem_dc,
                    rel_r,
                    8,
                    if self.is_hovered(&rel_act) { BG_CARD_HOVER } else { BG_CARD },
                    BORDER_SUBTLE,
                );
                draw_text(
                    mem_dc,
                    "↻",
                    rel_r,
                    self.font_ui_bold,
                    TEXT_PRIMARY,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                self.hit_boxes.push(HitBox {
                    rect: rel_r,
                    action: rel_act,
                });

                let left_btns_w = rel_r.right + 10;
                let right_controls_w = 56 + 10 + 186 + 10 + 96 + pad;
                let omni_w = (w - left_btns_w - right_controls_w).max(220);
                let omni_pill = Rect {
                    left: left_btns_w,
                    top: omni_y + 6,
                    right: left_btns_w + omni_w,
                    bottom: omni_y + 42,
                };
                let url_focused = GetFocus() == self.hwnd_url;
                fill_round_rect(
                    mem_dc,
                    omni_pill,
                    10,
                    BG_INPUT,
                    if url_focused { BORDER_FOCUS } else { BORDER_STRONG },
                );
                self.hit_boxes.push(HitBox {
                    rect: omni_pill,
                    action: HitAction::FocusUrl,
                });

                // HTTP status pill inside right side of Omnibox
                let st_badge = Rect {
                    left: omni_pill.right - 74,
                    top: omni_pill.top + 6,
                    right: omni_pill.right - 8,
                    bottom: omni_pill.bottom - 6,
                };
                let (st_txt, st_bg, st_fg) = if self.busy {
                    ("BUSY".to_string(), ACCENT_DARK, BORDER_FOCUS)
                } else if self.page.status == 0 {
                    ("READY".to_string(), BG_CARD, TEXT_MUTED)
                } else if self.page.status < 400 {
                    (format!("{} OK", self.page.status), OK_BG, OK_FG)
                } else {
                    (format!("HTTP {}", self.page.status), ERR_BG, ERR_FG)
                };
                fill_round_rect(mem_dc, st_badge, 6, st_bg, st_bg);
                draw_text(
                    mem_dc,
                    &st_txt,
                    st_badge,
                    self.font_small,
                    st_fg,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                // Go Button
                let go_r = Rect {
                    left: omni_pill.right + 8,
                    top: omni_y + 6,
                    right: omni_pill.right + 64,
                    bottom: omni_y + 42,
                };
                let go_act = HitAction::Go;
                fill_round_rect(
                    mem_dc,
                    go_r,
                    8,
                    if self.is_hovered(&go_act) { ACCENT_HOVER } else { ACCENT },
                    ACCENT,
                );
                draw_text(
                    mem_dc,
                    "Go",
                    go_r,
                    self.font_ui_bold,
                    TEXT_WHITE,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                self.hit_boxes.push(HitBox {
                    rect: go_r,
                    action: go_act,
                });

                // View Mode Segmented Pill: [ Semantic | Reader MD ]
                let seg_r = Rect {
                    left: go_r.right + 10,
                    top: omni_y + 6,
                    right: go_r.right + 196,
                    bottom: omni_y + 42,
                };
                fill_round_rect(mem_dc, seg_r, 8, BG_INPUT, BORDER_SUBTLE);
                let sem_r = Rect {
                    left: seg_r.left + 3,
                    top: seg_r.top + 3,
                    right: seg_r.left + seg_r.w() / 2 - 1,
                    bottom: seg_r.bottom - 3,
                };
                let md_r = Rect {
                    left: sem_r.right + 2,
                    top: seg_r.top + 3,
                    right: seg_r.right - 3,
                    bottom: seg_r.bottom - 3,
                };
                let sem_act = HitAction::SetViewMode(false);
                let md_act = HitAction::SetViewMode(true);
                if !self.markdown_mode {
                    fill_round_rect(mem_dc, sem_r, 6, BG_CARD_ACTIVE, BORDER_FOCUS);
                } else if self.is_hovered(&sem_act) {
                    fill_round_rect(mem_dc, sem_r, 6, BG_CARD_HOVER, BG_CARD_HOVER);
                }
                if self.markdown_mode {
                    fill_round_rect(mem_dc, md_r, 6, BG_CARD_ACTIVE, BORDER_FOCUS);
                } else if self.is_hovered(&md_act) {
                    fill_round_rect(mem_dc, md_r, 6, BG_CARD_HOVER, BG_CARD_HOVER);
                }
                draw_text(
                    mem_dc,
                    "Semantic",
                    sem_r,
                    self.font_small,
                    if !self.markdown_mode { TEXT_PRIMARY } else { TEXT_SECONDARY },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                draw_text(
                    mem_dc,
                    "Markdown",
                    md_r,
                    self.font_small,
                    if self.markdown_mode { TEXT_PRIMARY } else { TEXT_SECONDARY },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                self.hit_boxes.push(HitBox {
                    rect: sem_r,
                    action: sem_act,
                });
                self.hit_boxes.push(HitBox {
                    rect: md_r,
                    action: md_act,
                });

                // Compact RAM button
                let cmp_r = Rect {
                    left: seg_r.right + 8,
                    top: omni_y + 6,
                    right: w - pad,
                    bottom: omni_y + 42,
                };
                let cmp_act = HitAction::CompactRam;
                fill_round_rect(
                    mem_dc,
                    cmp_r,
                    8,
                    if self.is_hovered(&cmp_act) { BG_CARD_HOVER } else { BG_CARD },
                    BORDER_SUBTLE,
                );
                draw_text(
                    mem_dc,
                    "Compact",
                    cmp_r,
                    self.font_small,
                    OK_FG,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                self.hit_boxes.push(HitBox {
                    rect: cmp_r,
                    action: cmp_act,
                });

                // Row 3: Split Workspace
                let body_y = omni_y + omni_h + 10;
                let footer_h = 26;
                let body_h = (h - body_y - footer_h - 8).max(160);
                let left_w = ((w - pad * 3) * 58 / 100).max(300);
                let right_x = pad + left_w + pad;
                let right_w = (w - right_x - pad).max(260);

                let left_card = Rect {
                    left: pad,
                    top: body_y,
                    right: pad + left_w,
                    bottom: body_y + body_h,
                };
                fill_round_rect(mem_dc, left_card, 12, BG_SURFACE, BORDER_SUBTLE);
                self.paint_reader(mem_dc, left_card);

                let right_card = Rect {
                    left: right_x,
                    top: body_y,
                    right: right_x + right_w,
                    bottom: body_y + body_h,
                };
                fill_round_rect(mem_dc, right_card, 12, BG_SURFACE, BORDER_SUBTLE);
                self.paint_dock(mem_dc, right_card);

                // Row 4: Footer Bar
                let foot_r = Rect {
                    left: pad,
                    top: h - footer_h,
                    right: w - pad,
                    bottom: h - 2,
                };
                draw_text(
                    mem_dc,
                    &self.status_msg,
                    Rect {
                        left: foot_r.left + 4,
                        top: foot_r.top,
                        right: foot_r.right - 290,
                        bottom: foot_r.bottom,
                    },
                    self.font_small,
                    if self.status_is_error { ERR_FG } else { TEXT_SECONDARY },
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                let api_info = format!(
                    "API :{} · MCP Ready · QuickJS 4MB Cap",
                    self.daemon_port.unwrap_or(9333)
                );
                draw_text(
                    mem_dc,
                    &api_info,
                    Rect {
                        left: foot_r.right - 285,
                        top: foot_r.top,
                        right: foot_r.right - 4,
                        bottom: foot_r.bottom,
                    },
                    self.font_small,
                    TEXT_MUTED,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                BitBlt(hdc_win, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
                SelectObject(mem_dc, old_bmp);
                DeleteObject(mem_bmp);
                DeleteDC(mem_dc);
            }
        }

        unsafe fn paint_reader(&mut self, hdc: Hdc, card: Rect) {
            unsafe {
                // Header bar inside reader card
                let hdr = Rect {
                    left: card.left + 1,
                    top: card.top + 1,
                    right: card.right - 1,
                    bottom: card.top + 42,
                };
                fill_rect_solid(
                    hdc,
                    Rect {
                        left: hdr.left + 8,
                        top: hdr.bottom,
                        right: hdr.right - 8,
                        bottom: hdr.bottom + 1,
                    },
                    BORDER_SUBTLE,
                );

                if self.busy {
                    fill_rect_solid(
                        hdc,
                        Rect {
                            left: card.left + 12,
                            top: card.top + 1,
                            right: card.right - 12,
                            bottom: card.top + 4,
                        },
                        BORDER_FOCUS,
                    );
                }

                let hdr_title = if self.page.url == "about:blank" {
                    "Launchpad · Zero-Bloat AI Browser".to_string()
                } else {
                    format!(
                        "{}  ·  {} refs",
                        self.page.title,
                        self.page.elements.len()
                    )
                };
                draw_text(
                    hdc,
                    &hdr_title,
                    Rect {
                        left: hdr.left + 16,
                        top: hdr.top,
                        right: hdr.right - 128,
                        bottom: hdr.bottom,
                    },
                    self.font_ui_bold,
                    TEXT_PRIMARY,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );

                if self.page.url != "about:blank" {
                    let copy_r = Rect {
                        left: hdr.right - 118,
                        top: hdr.top + 8,
                        right: hdr.right - 14,
                        bottom: hdr.bottom - 8,
                    };
                    let copy_act = HitAction::CopyMarkdown;
                    fill_round_rect(
                        hdc,
                        copy_r,
                        6,
                        if self.is_hovered(&copy_act) { BG_CARD_HOVER } else { BG_CARD },
                        BORDER_SUBTLE,
                    );
                    draw_text(
                        hdc,
                        "Copy Markdown",
                        copy_r,
                        self.font_small,
                        TEXT_SECONDARY,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    self.hit_boxes.push(HitBox {
                        rect: copy_r,
                        action: copy_act,
                    });
                }

                let viewport = Rect {
                    left: card.left + 16,
                    top: hdr.bottom + 10,
                    right: card.right - 16,
                    bottom: card.bottom - 12,
                };
                self.reader_rect = viewport;

                let saved = SaveDC(hdc);
                IntersectClipRect(
                    hdc,
                    viewport.left,
                    viewport.top,
                    viewport.right,
                    viewport.bottom,
                );

                if self.page.url == "about:blank" {
                    self.reader_max_scroll = 0;
                    self.reader_scroll = 0;
                    self.paint_launchpad(hdc, viewport);
                } else {
                    let content_w = (viewport.w() - 16).max(160);
                    let mut total_h = 0i32;
                    let mut y = viewport.top - self.reader_scroll;

                    for block in &self.page.blocks {
                        match block {
                            DocBlock::Heading { level, text } => {
                                let font = if *level <= 1 { self.font_h1 } else { self.font_h2 };
                                let bh = measure_wrapped_height(hdc, text, content_w, font) + 8;
                                let r = Rect {
                                    left: viewport.left,
                                    top: y + 4,
                                    right: viewport.left + content_w,
                                    bottom: y + bh,
                                };
                                if r.bottom >= viewport.top && r.top <= viewport.bottom {
                                    draw_text(
                                        hdc,
                                        text,
                                        r,
                                        font,
                                        TEXT_PRIMARY,
                                        DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
                                    );
                                }
                                y += bh + 6;
                                total_h += bh + 6;
                            }
                            DocBlock::Interactive {
                                ref_id,
                                role,
                                label,
                                extra,
                            } => {
                                let row_h = 32;
                                let row_r = Rect {
                                    left: viewport.left,
                                    top: y,
                                    right: viewport.left + content_w,
                                    bottom: y + row_h,
                                };
                                let act = HitAction::ClickRef(ref_id.clone());
                                let is_sel = self.selected_ref.as_deref() == Some(ref_id.as_str());
                                if row_r.bottom >= viewport.top && row_r.top <= viewport.bottom {
                                    let bg = if self.is_hovered(&act) {
                                        BG_CARD_HOVER
                                    } else if is_sel {
                                        BG_CARD_ACTIVE
                                    } else {
                                        BG_CARD
                                    };
                                    let brd = if is_sel { BORDER_FOCUS } else { BORDER_SUBTLE };
                                    fill_round_rect(hdc, row_r, 7, bg, brd);

                                    let ref_pill = Rect {
                                        left: row_r.left + 8,
                                        top: row_r.top + 5,
                                        right: row_r.left + 52,
                                        bottom: row_r.bottom - 5,
                                    };
                                    fill_round_rect(hdc, ref_pill, 5, BG_INPUT, BORDER_SUBTLE);
                                    draw_text(
                                        hdc,
                                        ref_id,
                                        ref_pill,
                                        self.font_small,
                                        WARN_FG,
                                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                                    );

                                    let (rbg, rfg) = role_colors(role);
                                    let role_pill = Rect {
                                        left: ref_pill.right + 6,
                                        top: row_r.top + 5,
                                        right: ref_pill.right + 68,
                                        bottom: row_r.bottom - 5,
                                    };
                                    fill_round_rect(hdc, role_pill, 5, rbg, rbg);
                                    draw_text(
                                        hdc,
                                        &role.to_ascii_uppercase(),
                                        role_pill,
                                        self.font_small,
                                        rfg,
                                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                                    );

                                    let line = if extra.is_empty() {
                                        label.clone()
                                    } else {
                                        format!("{label}  ·  {extra}")
                                    };
                                    draw_text(
                                        hdc,
                                        &line,
                                        Rect {
                                            left: role_pill.right + 10,
                                            top: row_r.top,
                                            right: row_r.right - 10,
                                            bottom: row_r.bottom,
                                        },
                                        self.font_ui,
                                        TEXT_PRIMARY,
                                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                                    );

                                    let clipped = Rect {
                                        left: row_r.left.max(viewport.left),
                                        top: row_r.top.max(viewport.top),
                                        right: row_r.right.min(viewport.right),
                                        bottom: row_r.bottom.min(viewport.bottom),
                                    };
                                    if clipped.h() > 0 {
                                        self.hit_boxes.push(HitBox {
                                            rect: clipped,
                                            action: act,
                                        });
                                    }
                                }
                                y += row_h + 6;
                                total_h += row_h + 6;
                            }
                            DocBlock::Paragraph { text } => {
                                let bh = measure_wrapped_height(hdc, text, content_w, self.font_ui);
                                let r = Rect {
                                    left: viewport.left,
                                    top: y,
                                    right: viewport.left + content_w,
                                    bottom: y + bh,
                                };
                                if r.bottom >= viewport.top && r.top <= viewport.bottom {
                                    draw_text(
                                        hdc,
                                        text,
                                        r,
                                        self.font_ui,
                                        TEXT_SECONDARY,
                                        DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
                                    );
                                }
                                y += bh + 8;
                                total_h += bh + 8;
                            }
                        }
                    }

                    self.reader_max_scroll = (total_h - viewport.h()).max(0);
                    if self.reader_scroll > self.reader_max_scroll {
                        self.reader_scroll = self.reader_max_scroll;
                    }
                    if self.reader_max_scroll > 0 {
                        let track = Rect {
                            left: viewport.right - 6,
                            top: viewport.top,
                            right: viewport.right,
                            bottom: viewport.bottom,
                        };
                        fill_round_rect(hdc, track, 4, BG_SCROLL_TRACK, BG_SCROLL_TRACK);
                        let thumb_h =
                            ((viewport.h() * viewport.h()) / total_h.max(1)).clamp(28, viewport.h());
                        let thumb_y = viewport.top
                            + ((viewport.h() - thumb_h) * self.reader_scroll)
                                / self.reader_max_scroll.max(1);
                        fill_round_rect(
                            hdc,
                            Rect {
                                left: track.left,
                                top: thumb_y,
                                right: track.right,
                                bottom: thumb_y + thumb_h,
                            },
                            4,
                            BG_SCROLL_THUMB,
                            BG_SCROLL_THUMB,
                        );
                    }
                }

                RestoreDC(hdc, saved);
            }
        }

        unsafe fn paint_launchpad(&mut self, hdc: Hdc, vp: Rect) {
            unsafe {
                let hero_r = Rect {
                    left: vp.left + 8,
                    top: vp.top + 12,
                    right: vp.right - 8,
                    bottom: vp.top + 48,
                };
                draw_text(
                    hdc,
                    "Ultra-Low-RAM Browser for AI Agents",
                    hero_r,
                    self.font_h1,
                    TEXT_PRIMARY,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                let sub_r = Rect {
                    left: vp.left + 8,
                    top: vp.top + 50,
                    right: vp.right - 8,
                    bottom: vp.top + 92,
                };
                draw_text(
                    hdc,
                    "HTML5 + QuickJS sandbox (4MB cap) + @eN semantic refs + Windows Schannel TLS.\nNo Chromium, no WebView2, no terminal window.",
                    sub_r,
                    self.font_ui,
                    TEXT_SECONDARY,
                    DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
                );

                draw_text(
                    hdc,
                    "QUICK LAUNCH",
                    Rect {
                        left: vp.left + 8,
                        top: vp.top + 112,
                        right: vp.right - 8,
                        bottom: vp.top + 132,
                    },
                    self.font_small,
                    TEXT_MUTED,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                let sites = [
                    ("Hacker News", "https://news.ycombinator.com", "Tech links & @eN click demo"),
                    ("Rust Blog", "https://blog.rust-lang.org", "Long-form Markdown reader test"),
                    ("DuckDuckGo Lite", "https://lite.duckduckgo.com/lite/", "Search form fill & submit"),
                    ("Example Domain", "https://example.com", "Minimal HTTPS Schannel check"),
                ];
                let col_w = ((vp.w() - 28) / 2).max(120);
                let card_h = 74;
                for (idx, (title, url, desc)) in sites.iter().enumerate() {
                    let col = (idx % 2) as i32;
                    let row = (idx / 2) as i32;
                    let x = vp.left + 8 + col * (col_w + 12);
                    let y = vp.top + 140 + row * (card_h + 12);
                    let cr = Rect {
                        left: x,
                        top: y,
                        right: x + col_w,
                        bottom: y + card_h,
                    };
                    let act = HitAction::OpenQuickUrl((*url).to_string());
                    fill_round_rect(
                        hdc,
                        cr,
                        10,
                        if self.is_hovered(&act) { BG_CARD_HOVER } else { BG_CARD },
                        if self.is_hovered(&act) { BORDER_FOCUS } else { BORDER_SUBTLE },
                    );
                    draw_text(
                        hdc,
                        title,
                        Rect {
                            left: cr.left + 14,
                            top: cr.top + 10,
                            right: cr.right - 14,
                            bottom: cr.top + 32,
                        },
                        self.font_ui_bold,
                        TEXT_PRIMARY,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    draw_text(
                        hdc,
                        desc,
                        Rect {
                            left: cr.left + 14,
                            top: cr.top + 32,
                            right: cr.right - 14,
                            bottom: cr.top + 50,
                        },
                        self.font_small,
                        TEXT_SECONDARY,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    draw_text(
                        hdc,
                        url,
                        Rect {
                            left: cr.left + 14,
                            top: cr.top + 50,
                            right: cr.right - 14,
                            bottom: cr.top + 68,
                        },
                        self.font_small,
                        BORDER_FOCUS,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    self.hit_boxes.push(HitBox {
                        rect: cr,
                        action: act,
                    });
                }
            }
        }

        unsafe fn paint_dock(&mut self, hdc: Hdc, card: Rect) {
            unsafe {
                // Segmented Header Tabs
                let hdr = Rect {
                    left: card.left + 10,
                    top: card.top + 8,
                    right: card.right - 10,
                    bottom: card.top + 40,
                };
                fill_round_rect(hdc, hdr, 8, BG_INPUT, BORDER_SUBTLE);
                let tabs = [
                    (DockTab::Elements, format!("Elements ({})", self.page.elements.len())),
                    (DockTab::QuickJs, "QuickJS".to_string()),
                    (DockTab::MemoryMcp, "RAM & MCP".to_string()),
                ];
                let tw = (hdr.w() - 8) / 3;
                for (i, (dt, label)) in tabs.iter().enumerate() {
                    let tr = Rect {
                        left: hdr.left + 4 + (i as i32) * tw,
                        top: hdr.top + 3,
                        right: hdr.left + 4 + ((i as i32) + 1) * tw - 2,
                        bottom: hdr.bottom - 3,
                    };
                    let act = HitAction::SelectDockTab(*dt);
                    let active = self.dock_tab == *dt;
                    if active {
                        fill_round_rect(hdc, tr, 6, BG_CARD_ACTIVE, BORDER_FOCUS);
                    } else if self.is_hovered(&act) {
                        fill_round_rect(hdc, tr, 6, BG_CARD_HOVER, BG_CARD_HOVER);
                    }
                    draw_text(
                        hdc,
                        label,
                        tr,
                        if active { self.font_ui_bold } else { self.font_small },
                        if active { TEXT_PRIMARY } else { TEXT_SECONDARY },
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    self.hit_boxes.push(HitBox {
                        rect: tr,
                        action: act,
                    });
                }

                let bar_h = 46;
                let has_bottom_bar = matches!(self.dock_tab, DockTab::Elements | DockTab::QuickJs);
                let vp = Rect {
                    left: card.left + 12,
                    top: hdr.bottom + 10,
                    right: card.right - 12,
                    bottom: card.bottom - if has_bottom_bar { bar_h + 10 } else { 12 },
                };
                self.dock_rect = vp;

                let saved = SaveDC(hdc);
                IntersectClipRect(hdc, vp.left, vp.top, vp.right, vp.bottom);

                match self.dock_tab {
                    DockTab::Elements => self.paint_dock_elements(hdc, vp),
                    DockTab::QuickJs => self.paint_dock_quickjs(hdc, vp),
                    DockTab::MemoryMcp => self.paint_dock_memory(hdc, vp),
                }

                RestoreDC(hdc, saved);

                // Pinned bottom bar for Elements or QuickJS
                let bar_y = card.bottom - bar_h;
                match self.dock_tab {
                    DockTab::Elements => {
                        let btns_w = 72 + 8 + 72 + 12;
                        let fill_w = (card.w() - 24 - btns_w).max(80);
                        let fill_box = Rect {
                            left: card.left + 12,
                            top: bar_y,
                            right: card.left + 12 + fill_w,
                            bottom: bar_y + 36,
                        };
                        let focused = GetFocus() == self.hwnd_fill;
                        fill_round_rect(
                            hdc,
                            fill_box,
                            8,
                            BG_INPUT,
                            if focused { BORDER_FOCUS } else { BORDER_STRONG },
                        );
                        self.hit_boxes.push(HitBox {
                            rect: fill_box,
                            action: HitAction::FocusFill,
                        });

                        let fill_btn = Rect {
                            left: fill_box.right + 8,
                            top: bar_y,
                            right: fill_box.right + 80,
                            bottom: bar_y + 36,
                        };
                        let f_act = HitAction::FillSelected;
                        fill_round_rect(
                            mem_dc_or(hdc),
                            fill_btn,
                            8,
                            if self.is_hovered(&f_act) { ACCENT_HOVER } else { ACCENT },
                            ACCENT,
                        );
                        draw_text(
                            hdc,
                            "Fill @eN",
                            fill_btn,
                            self.font_small,
                            TEXT_WHITE,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                        self.hit_boxes.push(HitBox {
                            rect: fill_btn,
                            action: f_act,
                        });

                        let sub_btn = Rect {
                            left: fill_btn.right + 8,
                            top: bar_y,
                            right: card.right - 12,
                            bottom: bar_y + 36,
                        };
                        let s_act = HitAction::SubmitForm;
                        fill_round_rect(
                            hdc,
                            sub_btn,
                            8,
                            if self.is_hovered(&s_act) { BG_CARD_HOVER } else { BG_CARD },
                            BORDER_SUBTLE,
                        );
                        draw_text(
                            hdc,
                            "Submit",
                            sub_btn,
                            self.font_small,
                            TEXT_PRIMARY,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                        self.hit_boxes.push(HitBox {
                            rect: sub_btn,
                            action: s_act,
                        });
                    }
                    DockTab::QuickJs => {
                        let run_w = 88;
                        let eval_w = (card.w() - 24 - run_w).max(80);
                        let eval_box = Rect {
                            left: card.left + 12,
                            top: bar_y,
                            right: card.left + 12 + eval_w,
                            bottom: bar_y + 36,
                        };
                        let focused = GetFocus() == self.hwnd_eval;
                        fill_round_rect(
                            hdc,
                            eval_box,
                            8,
                            BG_INPUT,
                            if focused { BORDER_FOCUS } else { BORDER_STRONG },
                        );
                        self.hit_boxes.push(HitBox {
                            rect: eval_box,
                            action: HitAction::FocusEval,
                        });

                        let run_btn = Rect {
                            left: eval_box.right + 8,
                            top: bar_y,
                            right: card.right - 12,
                            bottom: bar_y + 36,
                        };
                        let r_act = HitAction::RunEval;
                        fill_round_rect(
                            hdc,
                            run_btn,
                            8,
                            if self.is_hovered(&r_act) { ACCENT_HOVER } else { ACCENT },
                            ACCENT,
                        );
                        draw_text(
                            hdc,
                            "Run JS",
                            run_btn,
                            self.font_small,
                            TEXT_WHITE,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                        self.hit_boxes.push(HitBox {
                            rect: run_btn,
                            action: r_act,
                        });
                    }
                    DockTab::MemoryMcp => {}
                }
            }
        }

        unsafe fn paint_dock_elements(&mut self, hdc: Hdc, vp: Rect) {
            unsafe {
                if self.page.elements.is_empty() {
                    self.dock_max_scroll = 0;
                    self.dock_scroll = 0;
                    draw_text(
                        hdc,
                        "No interactive @eN elements on this page yet.\nOpen a webpage to inspect links, inputs, buttons, and forms.",
                        vp.inset(10, 16),
                        self.font_ui,
                        TEXT_MUTED,
                        DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
                    );
                    return;
                }

                let row_h = 56;
                let gap = 8;
                let content_w = (vp.w() - 12).max(160);
                let total_h = (self.page.elements.len() as i32) * (row_h + gap);
                self.dock_max_scroll = (total_h - vp.h()).max(0);
                if self.dock_scroll > self.dock_max_scroll {
                    self.dock_scroll = self.dock_max_scroll;
                }

                let mut y = vp.top - self.dock_scroll;
                for el in &self.page.elements {
                    let r = Rect {
                        left: vp.left,
                        top: y,
                        right: vp.left + content_w,
                        bottom: y + row_h,
                    };
                    if r.bottom >= vp.top && r.top <= vp.bottom {
                        let sel_act = HitAction::SelectRef(el.ref_id.clone());
                        let clk_act = HitAction::ClickRef(el.ref_id.clone());
                        let is_sel = self.selected_ref.as_deref() == Some(el.ref_id.as_str());
                        let bg = if is_sel {
                            BG_CARD_ACTIVE
                        } else if self.is_hovered(&sel_act) || self.is_hovered(&clk_act) {
                            BG_CARD_HOVER
                        } else {
                            BG_CARD
                        };
                        let brd = if is_sel { BORDER_FOCUS } else { BORDER_SUBTLE };
                        fill_round_rect(hdc, r, 8, bg, brd);

                        // @eN pill
                        let ref_pill = Rect {
                            left: r.left + 8,
                            top: r.top + 8,
                            right: r.left + 52,
                            bottom: r.top + 28,
                        };
                        fill_round_rect(hdc, ref_pill, 5, BG_INPUT, BORDER_SUBTLE);
                        draw_text(
                            hdc,
                            &el.ref_id,
                            ref_pill,
                            self.font_small,
                            WARN_FG,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );

                        // Role badge
                        let (rbg, rfg) = role_colors(&el.role);
                        let role_pill = Rect {
                            left: ref_pill.right + 6,
                            top: r.top + 8,
                            right: ref_pill.right + 68,
                            bottom: r.top + 28,
                        };
                        fill_round_rect(hdc, role_pill, 5, rbg, rbg);
                        draw_text(
                            hdc,
                            &el.role.to_ascii_uppercase(),
                            role_pill,
                            self.font_small,
                            rfg,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );

                        // Click action pill on right
                        let clk_r = Rect {
                            left: r.right - 64,
                            top: r.top + 13,
                            right: r.right - 8,
                            bottom: r.bottom - 13,
                        };
                        fill_round_rect(
                            hdc,
                            clk_r,
                            6,
                            if self.is_hovered(&clk_act) { ACCENT } else { BG_INPUT },
                            BORDER_SUBTLE,
                        );
                        draw_text(
                            hdc,
                            "Click",
                            clk_r,
                            self.font_small,
                            if self.is_hovered(&clk_act) { TEXT_WHITE } else { TEXT_PRIMARY },
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );

                        let title_txt = if el.label.is_empty() {
                            el.selector_hint.clone()
                        } else {
                            el.label.clone()
                        };
                        draw_text(
                            hdc,
                            &title_txt,
                            Rect {
                                left: role_pill.right + 8,
                                top: r.top + 6,
                                right: clk_r.left - 8,
                                bottom: r.top + 28,
                            },
                            self.font_ui_bold,
                            TEXT_PRIMARY,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                        );

                        let sub_txt = el
                            .href
                            .clone()
                            .or_else(|| el.placeholder.clone())
                            .or_else(|| el.value.clone())
                            .unwrap_or_else(|| el.selector_hint.clone());
                        draw_text(
                            hdc,
                            &sub_txt,
                            Rect {
                                left: r.left + 10,
                                top: r.top + 30,
                                right: clk_r.left - 8,
                                bottom: r.bottom - 6,
                            },
                            self.font_small,
                            TEXT_MUTED,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                        );

                        let card_clip = Rect {
                            left: r.left.max(vp.left),
                            top: r.top.max(vp.top),
                            right: (clk_r.left - 2).min(vp.right),
                            bottom: r.bottom.min(vp.bottom),
                        };
                        if card_clip.h() > 0 && card_clip.w() > 0 {
                            self.hit_boxes.push(HitBox {
                                rect: card_clip,
                                action: sel_act,
                            });
                        }
                        let btn_clip = Rect {
                            left: clk_r.left.max(vp.left),
                            top: clk_r.top.max(vp.top),
                            right: clk_r.right.min(vp.right),
                            bottom: clk_r.bottom.min(vp.bottom),
                        };
                        if btn_clip.h() > 0 && btn_clip.w() > 0 {
                            self.hit_boxes.push(HitBox {
                                rect: btn_clip,
                                action: clk_act,
                            });
                        }
                    }
                    y += row_h + gap;
                }
            }
        }

        unsafe fn paint_dock_quickjs(&mut self, hdc: Hdc, vp: Rect) {
            unsafe {
                self.dock_max_scroll = 0;
                self.dock_scroll = 0;
                let presets = [
                    ("Title", "document.title"),
                    ("Links", "document.querySelectorAll('a').length"),
                    ("URL", "location.href"),
                ];
                let mut px = vp.left;
                for (label, expr) in presets {
                    let pr = Rect {
                        left: px,
                        top: vp.top,
                        right: px + 76,
                        bottom: vp.top + 26,
                    };
                    let act = HitAction::EvalPreset(expr.to_string());
                    fill_round_rect(
                        hdc,
                        pr,
                        6,
                        if self.is_hovered(&act) { BG_CARD_HOVER } else { BG_CARD },
                        BORDER_SUBTLE,
                    );
                    draw_text(
                        hdc,
                        label,
                        pr,
                        self.font_small,
                        BORDER_FOCUS,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    self.hit_boxes.push(HitBox {
                        rect: pr,
                        action: act,
                    });
                    px += 82;
                }

                let out_card = Rect {
                    left: vp.left,
                    top: vp.top + 34,
                    right: vp.right,
                    bottom: vp.bottom,
                };
                fill_round_rect(hdc, out_card, 8, BG_INPUT, BORDER_SUBTLE);
                let out_text = if self.eval_output.is_empty() {
                    "// QuickJS ES2023+ Sandboxed Console\n// Limits: 4 MiB Heap · 512 KiB Stack · 1500ms Watchdog\n// Type a JS expression below and press Enter."
                } else {
                    &self.eval_output
                };
                draw_text(
                    hdc,
                    out_text,
                    out_card.inset(12, 10),
                    self.font_mono,
                    if self.eval_output.starts_with("Error:") {
                        ERR_FG
                    } else {
                        TEXT_PRIMARY
                    },
                    DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
                );
            }
        }

        unsafe fn paint_dock_memory(&mut self, hdc: Hdc, vp: Rect) {
            unsafe {
                self.dock_max_scroll = 0;
                self.dock_scroll = 0;

                let mem = &self.page.memory;
                let rss = mem.process.working_set_mb;
                let priv_mb = mem.process.private_mb;

                // Comparison card
                let cmp_card = Rect {
                    left: vp.left,
                    top: vp.top,
                    right: vp.right,
                    bottom: vp.top + 118,
                };
                fill_round_rect(hdc, cmp_card, 10, BG_CARD, BORDER_SUBTLE);
                draw_text(
                    hdc,
                    "RAM FOOTPRINT VS HEADLESS CHROME",
                    Rect {
                        left: cmp_card.left + 12,
                        top: cmp_card.top + 8,
                        right: cmp_card.right - 12,
                        bottom: cmp_card.top + 28,
                    },
                    self.font_small,
                    TEXT_MUTED,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );

                // Bar 1: nano-browse
                let bar_w = (cmp_card.w() - 24).max(100);
                draw_text(
                    hdc,
                    &format!("nano-browse: {rss:.2} MB RSS ({priv_mb:.2} MB Private)"),
                    Rect {
                        left: cmp_card.left + 12,
                        top: cmp_card.top + 32,
                        right: cmp_card.right - 12,
                        bottom: cmp_card.top + 50,
                    },
                    self.font_small,
                    OK_FG,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                let track1 = Rect {
                    left: cmp_card.left + 12,
                    top: cmp_card.top + 52,
                    right: cmp_card.left + 12 + bar_w,
                    bottom: cmp_card.top + 62,
                };
                fill_round_rect(hdc, track1, 5, BG_INPUT, BG_INPUT);
                let fill1_w = ((rss / 420.0) * (bar_w as f64)).round() as i32;
                fill_round_rect(
                    hdc,
                    Rect {
                        left: track1.left,
                        top: track1.top,
                        right: (track1.left + fill1_w.max(12)).min(track1.right),
                        bottom: track1.bottom,
                    },
                    5,
                    OK_FG,
                    OK_FG,
                );

                // Bar 2: Headless Chrome (~420 MB)
                draw_text(
                    hdc,
                    "Headless Chrome / Playwright: ~420 MB RSS",
                    Rect {
                        left: cmp_card.left + 12,
                        top: cmp_card.top + 70,
                        right: cmp_card.right - 12,
                        bottom: cmp_card.top + 88,
                    },
                    self.font_small,
                    TEXT_SECONDARY,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                let track2 = Rect {
                    left: cmp_card.left + 12,
                    top: cmp_card.top + 90,
                    right: cmp_card.left + 12 + bar_w,
                    bottom: cmp_card.top + 100,
                };
                fill_round_rect(hdc, track2, 5, ERR_BG, ERR_FG);

                // Stats Grid (2 columns x 3 rows)
                let stats = [
                    ("Peak Working Set", format!("{:.2} MB", mem.process.peak_working_set_mb)),
                    ("DOM Nodes", format!("{}", mem.total_dom_nodes)),
                    ("HTTP Requests", format!("{}", mem.total_requests)),
                    ("Blocked Ads/Media", format!("{}", mem.blocked_requests)),
                    ("Cookies Stored", format!("{}", mem.cookies_count)),
                    ("Open Tabs", format!("{}", mem.tabs_open)),
                ];
                let col_w = ((vp.w() - 10) / 2).max(100);
                let stat_h = 52;
                let gy0 = cmp_card.bottom + 12;
                for (i, (k, v)) in stats.iter().enumerate() {
                    let col = (i % 2) as i32;
                    let row = (i / 2) as i32;
                    let sr = Rect {
                        left: vp.left + col * (col_w + 10),
                        top: gy0 + row * (stat_h + 8),
                        right: vp.left + col * (col_w + 10) + col_w,
                        bottom: gy0 + row * (stat_h + 8) + stat_h,
                    };
                    fill_round_rect(hdc, sr, 8, BG_CARD, BORDER_SUBTLE);
                    draw_text(
                        hdc,
                        k,
                        Rect {
                            left: sr.left + 10,
                            top: sr.top + 6,
                            right: sr.right - 10,
                            bottom: sr.top + 24,
                        },
                        self.font_small,
                        TEXT_MUTED,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    draw_text(
                        hdc,
                        v,
                        Rect {
                            left: sr.left + 10,
                            top: sr.top + 24,
                            right: sr.right - 10,
                            bottom: sr.bottom - 6,
                        },
                        self.font_ui_bold,
                        TEXT_PRIMARY,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }

                // Action buttons: Trim RAM + Copy MCP Config
                let btn_y = gy0 + 3 * (stat_h + 8) + 8;
                let trim_r = Rect {
                    left: vp.left,
                    top: btn_y,
                    right: vp.left + col_w,
                    bottom: btn_y + 38,
                };
                let t_act = HitAction::CompactRam;
                fill_round_rect(
                    hdc,
                    trim_r,
                    8,
                    if self.is_hovered(&t_act) { BG_CARD_HOVER } else { OK_BG },
                    OK_FG,
                );
                draw_text(
                    hdc,
                    "Trim RAM Now",
                    trim_r,
                    self.font_ui_bold,
                    OK_FG,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                self.hit_boxes.push(HitBox {
                    rect: trim_r,
                    action: t_act,
                });

                let mcp_r = Rect {
                    left: trim_r.right + 10,
                    top: btn_y,
                    right: vp.right,
                    bottom: btn_y + 38,
                };
                let m_act = HitAction::CopyMcpJson;
                fill_round_rect(
                    hdc,
                    mcp_r,
                    8,
                    if self.is_hovered(&m_act) { ACCENT_HOVER } else { ACCENT },
                    ACCENT,
                );
                draw_text(
                    hdc,
                    "Copy MCP JSON",
                    mcp_r,
                    self.font_ui_bold,
                    TEXT_WHITE,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                self.hit_boxes.push(HitBox {
                    rect: mcp_r,
                    action: m_act,
                });
            }
        }

        fn execute_hit(&mut self, hwnd: Hwnd, action: HitAction, is_dblclick: bool) {
            match action {
                HitAction::SwitchTab(tid) => {
                    {
                        let mut eng = self.engine.lock().unwrap();
                        let _ = eng.switch_tab(&tid);
                    }
                    self.state_seq.fetch_add(1, Ordering::Relaxed);
                    self.reader_scroll = 0;
                    self.dock_scroll = 0;
                    self.refresh_cached_page(true);
                }
                HitAction::CloseTab(tid) => {
                    {
                        let mut eng = self.engine.lock().unwrap();
                        let _ = eng.close_tab(&tid);
                    }
                    self.state_seq.fetch_add(1, Ordering::Relaxed);
                    self.reader_scroll = 0;
                    self.dock_scroll = 0;
                    self.refresh_cached_page(true);
                }
                HitAction::NewTab => {
                    {
                        let mut eng = self.engine.lock().unwrap();
                        eng.new_tab(true);
                    }
                    self.state_seq.fetch_add(1, Ordering::Relaxed);
                    self.reader_scroll = 0;
                    self.dock_scroll = 0;
                    unsafe {
                        set_text(self.hwnd_url, "https://news.ycombinator.com");
                    }
                    self.refresh_cached_page(false);
                }
                HitAction::OpenWebUi => {
                    if let Some(port) = self.daemon_port {
                        let op = wide("open");
                        let url = wide(&format!("http://127.0.0.1:{port}/"));
                        unsafe {
                            ShellExecuteW(hwnd, op.as_ptr(), url.as_ptr(), null(), null(), SW_SHOW);
                        }
                    }
                }
                HitAction::Back => {
                    self.spawn_worker(hwnd, "Going back...", |eng| match eng.back(None) {
                        Ok(rep) => TaskResult::Navigated {
                            url: rep.snapshot.url,
                            error: None,
                        },
                        Err(e) => TaskResult::Navigated {
                            url: String::new(),
                            error: Some(e),
                        },
                    });
                }
                HitAction::Reload => {
                    let cur = if self.page.url != "about:blank" {
                        self.page.url.clone()
                    } else {
                        unsafe { get_text(self.hwnd_url) }
                    };
                    self.trigger_open(hwnd, cur);
                }
                HitAction::FocusUrl => unsafe {
                    SetFocus(self.hwnd_url);
                },
                HitAction::Go => {
                    let u = unsafe { get_text(self.hwnd_url) };
                    self.trigger_open(hwnd, u);
                }
                HitAction::OpenQuickUrl(u) => {
                    unsafe {
                        set_text(self.hwnd_url, &u);
                    }
                    self.trigger_open(hwnd, u);
                }
                HitAction::SetViewMode(md) => {
                    self.markdown_mode = md;
                    self.reader_scroll = 0;
                    self.refresh_cached_page(false);
                }
                HitAction::CompactRam => {
                    {
                        let mut eng = self.engine.lock().unwrap();
                        let _ = eng.compact(true);
                    }
                    self.status_is_error = false;
                    self.status_msg = "Compacted history & trimmed OS working set.".to_string();
                    self.refresh_memory_only();
                }
                HitAction::CopyMarkdown => {
                    let md = self.page.markdown.clone();
                    let ok = unsafe { copy_to_clipboard(hwnd, &md) };
                    self.status_is_error = !ok;
                    self.status_msg = if ok {
                        "Copied Markdown to clipboard.".to_string()
                    } else {
                        "Failed to copy to clipboard.".to_string()
                    };
                    unsafe {
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
                HitAction::SelectDockTab(dt) => {
                    self.dock_tab = dt;
                    self.dock_scroll = 0;
                    self.sync_child_edits();
                    unsafe {
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
                HitAction::SelectRef(rid) => {
                    self.selected_ref = Some(rid.clone());
                    if is_dblclick {
                        self.trigger_click(hwnd, rid);
                    } else {
                        unsafe {
                            InvalidateRect(hwnd, null(), 0);
                        }
                    }
                }
                HitAction::ClickRef(rid) => {
                    self.selected_ref = Some(rid.clone());
                    self.trigger_click(hwnd, rid);
                }
                HitAction::FocusFill => unsafe {
                    SetFocus(self.hwnd_fill);
                },
                HitAction::FillSelected => {
                    if let Some(target) = self.selected_ref.clone() {
                        let val = unsafe { get_text(self.hwnd_fill) };
                        self.spawn_worker(hwnd, &format!("Filling {target}..."), move |eng| {
                            match eng.fill(None, &target, &val) {
                                Ok(rep) => TaskResult::Navigated {
                                    url: rep.snapshot.url,
                                    error: rep.js_error,
                                },
                                Err(e) => TaskResult::Navigated {
                                    url: String::new(),
                                    error: Some(e),
                                },
                            }
                        });
                    } else {
                        self.status_is_error = true;
                        self.status_msg = "Select an @eN element card first.".to_string();
                        unsafe {
                            InvalidateRect(hwnd, null(), 0);
                        }
                    }
                }
                HitAction::SubmitForm => {
                    self.spawn_worker(hwnd, "Submitting form...", |eng| match eng.submit(None, None) {
                        Ok(rep) => TaskResult::Navigated {
                            url: rep.snapshot.url,
                            error: rep.js_error,
                        },
                        Err(e) => TaskResult::Navigated {
                            url: String::new(),
                            error: Some(e),
                        },
                    });
                }
                HitAction::FocusEval => unsafe {
                    SetFocus(self.hwnd_eval);
                },
                HitAction::RunEval => {
                    let script = unsafe { get_text(self.hwnd_eval) };
                    self.trigger_eval(hwnd, script);
                }
                HitAction::EvalPreset(expr) => {
                    unsafe {
                        set_text(self.hwnd_eval, &expr);
                    }
                    self.trigger_eval(hwnd, expr);
                }
                HitAction::CopyMcpJson => {
                    let exe = std::env::current_exe()
                        .map(|p| p.to_string_lossy().replace('\\', "\\\\"))
                        .unwrap_or_else(|_| "nano-browse.exe".to_string());
                    let cfg = format!(
                        "{{\n  \"mcpServers\": {{\n    \"nano-browse\": {{\n      \"command\": \"{exe}\",\n      \"args\": [\"mcp\"]\n    }}\n  }}\n}}"
                    );
                    let ok = unsafe { copy_to_clipboard(hwnd, &cfg) };
                    self.status_is_error = !ok;
                    self.status_msg = if ok {
                        "Copied MCP JSON config to clipboard.".to_string()
                    } else {
                        "Failed to copy MCP JSON.".to_string()
                    };
                    unsafe {
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
            }
        }

        fn trigger_open(&mut self, hwnd: Hwnd, raw_url: String) {
            let trimmed = raw_url.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            self.reader_scroll = 0;
            self.dock_scroll = 0;
            self.spawn_worker(hwnd, &format!("Loading {trimmed}..."), move |eng| {
                match eng.open_url(None, &trimmed, None) {
                    Ok(rep) => TaskResult::Navigated {
                        url: rep.snapshot.url,
                        error: None,
                    },
                    Err(e) => TaskResult::Navigated {
                        url: trimmed,
                        error: Some(e),
                    },
                }
            });
        }

        fn trigger_click(&mut self, hwnd: Hwnd, target: String) {
            self.spawn_worker(hwnd, &format!("Clicking {target}..."), move |eng| {
                match eng.click(None, &target) {
                    Ok(rep) => TaskResult::Navigated {
                        url: rep.snapshot.url,
                        error: rep.js_error,
                    },
                    Err(e) => TaskResult::Navigated {
                        url: String::new(),
                        error: Some(e),
                    },
                }
            });
        }

        fn trigger_eval(&mut self, hwnd: Hwnd, script: String) {
            if script.trim().is_empty() {
                return;
            }
            self.spawn_worker(hwnd, "Running QuickJS...", move |eng| {
                match eng.eval_js(None, &script) {
                    Ok(rep) => {
                        let mut text = String::new();
                        if let Some(ref err) = rep.error {
                            text.push_str(&format!("Error: {err}\n"));
                        } else {
                            text.push_str(&format!(
                                "Value: {}\n",
                                serde_json::to_string_pretty(&rep.value).unwrap_or_default()
                            ));
                        }
                        if !rep.console.is_empty() {
                            text.push_str("\nConsole:\n");
                            for c in &rep.console {
                                text.push_str(&format!("  {c}\n"));
                            }
                        }
                        text.push_str(&format!(
                            "\n[QuickJS heap: {:.1} KB · {} ms]",
                            rep.js_mem_bytes as f64 / 1024.0,
                            rep.elapsed_ms
                        ));
                        TaskResult::Evaluated {
                            output: text,
                            navigated: rep.navigated_to.is_some(),
                        }
                    }
                    Err(e) => TaskResult::Evaluated {
                        output: format!("Error: {e}"),
                        navigated: false,
                    },
                }
            });
        }
    }

    fn mem_dc_or(hdc: Hdc) -> Hdc {
        hdc
    }

    fn role_colors(role: &str) -> (u32, u32) {
        match role {
            "link" => (ACCENT_DARK, BORDER_FOCUS),
            "button" => (OK_BG, OK_FG),
            "textbox" | "searchbox" | "combobox" => (WARN_BG, WARN_FG),
            "checkbox" | "radio" => (PURPLE_BG, PURPLE_FG),
            _ => (BG_INPUT, TEXT_SECONDARY),
        }
    }

    unsafe extern "system" fn edit_subclass_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        unsafe {
            match msg {
                WM_KEYDOWN if w_param == VK_RETURN => {
                    let parent = GetParent(hwnd);
                    let id = GetDlgCtrlID(hwnd) as Wparam;
                    PostMessageW(parent, WM_EDIT_ENTER, id, 0);
                    return 0;
                }
                WM_CHAR if w_param == VK_RETURN => {
                    return 0;
                }
                WM_SETFOCUS | WM_KILLFOCUS => {
                    let parent = GetParent(hwnd);
                    InvalidateRect(parent, null(), 0);
                }
                _ => {}
            }
            let orig = ORIG_EDIT_PROC.load(Ordering::Relaxed);
            let proc_fn: WndProc = std::mem::transmute(orig);
            CallWindowProcW(proc_fn, hwnd, msg, w_param, l_param)
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut GuiState;
            if ptr.is_null() {
                return DefWindowProcW(hwnd, msg, w_param, l_param);
            }
            let st = &mut *ptr;

            match msg {
                WM_ERASEBKGND => 1,
                WM_SIZE => {
                    let mut rc = Rect::default();
                    GetClientRect(hwnd, &mut rc);
                    st.client_w = rc.w();
                    st.client_h = rc.h();
                    st.sync_child_edits();
                    InvalidateRect(hwnd, null(), 0);
                    0
                }
                WM_PAINT => {
                    let mut ps = PaintStruct::default();
                    let hdc = BeginPaint(hwnd, &mut ps);
                    st.paint(hdc);
                    EndPaint(hwnd, &ps);
                    0
                }
                WM_CTLCOLOREDIT => {
                    let hdc = w_param as Hdc;
                    SetTextColor(hdc, TEXT_PRIMARY);
                    SetBkColor(hdc, BG_INPUT);
                    st.input_bg_brush as Lresult
                }
                WM_MOUSEMOVE => {
                    if !st.tracking_mouse {
                        let mut tme = TrackMouseEventStruct {
                            cb_size: size_of::<TrackMouseEventStruct>() as u32,
                            dw_flags: TME_LEAVE,
                            hwnd_track: hwnd,
                            dw_hover_time: 0,
                        };
                        TrackMouseEvent(&mut tme);
                        st.tracking_mouse = true;
                    }
                    let x = (l_param & 0xFFFF) as i16 as i32;
                    let y = ((l_param >> 16) & 0xFFFF) as i16 as i32;
                    let next_hover = st
                        .hit_boxes
                        .iter()
                        .rev()
                        .find(|hb| hb.rect.contains(x, y))
                        .map(|hb| hb.action.clone());
                    if next_hover != st.hover_action {
                        st.hover_action = next_hover;
                        InvalidateRect(hwnd, null(), 0);
                    }
                    0
                }
                WM_MOUSELEAVE => {
                    st.tracking_mouse = false;
                    if st.hover_action.is_some() {
                        st.hover_action = None;
                        InvalidateRect(hwnd, null(), 0);
                    }
                    0
                }
                WM_SETCURSOR => {
                    if (l_param & 0xFFFF) == 1 {
                        let id = if st.hover_action.is_some() {
                            IDC_HAND
                        } else {
                            IDC_ARROW
                        };
                        SetCursor(LoadCursorW(null_mut(), id as *const u16));
                        return 1;
                    }
                    DefWindowProcW(hwnd, msg, w_param, l_param)
                }
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                    let x = (l_param & 0xFFFF) as i16 as i32;
                    let y = ((l_param >> 16) & 0xFFFF) as i16 as i32;
                    if let Some(hb) = st.hit_boxes.iter().rev().find(|hb| hb.rect.contains(x, y)) {
                        let act = hb.action.clone();
                        st.execute_hit(hwnd, act, msg == WM_LBUTTONDBLCLK);
                    }
                    0
                }
                WM_MOUSEWHEEL => {
                    let delta = ((w_param >> 16) & 0xFFFF) as i16 as i32;
                    let step = -(delta / 120) * 48;
                    let mut pt = Point {
                        x: (l_param & 0xFFFF) as i16 as i32,
                        y: ((l_param >> 16) & 0xFFFF) as i16 as i32,
                    };
                    ScreenToClient(hwnd, &mut pt);
                    if st.dock_rect.contains(pt.x, pt.y) && st.dock_max_scroll > 0 {
                        st.dock_scroll = (st.dock_scroll + step).clamp(0, st.dock_max_scroll);
                    } else if st.reader_max_scroll > 0 {
                        st.reader_scroll =
                            (st.reader_scroll + step).clamp(0, st.reader_max_scroll);
                    }
                    InvalidateRect(hwnd, null(), 0);
                    0
                }
                WM_EDIT_ENTER => {
                    match w_param as u16 {
                        ID_URL_EDIT => {
                            let u = get_text(st.hwnd_url);
                            st.trigger_open(hwnd, u);
                        }
                        ID_FILL_EDIT => {
                            st.execute_hit(hwnd, HitAction::FillSelected, false);
                        }
                        ID_EVAL_EDIT => {
                            let script = get_text(st.hwnd_eval);
                            st.trigger_eval(hwnd, script);
                        }
                        _ => {}
                    }
                    0
                }
                WM_TASK_DONE => {
                    st.busy = false;
                    while let Ok(res) = st.rx.try_recv() {
                        match res {
                            TaskResult::Navigated { url, error } => {
                                st.refresh_cached_page(!url.is_empty());
                                if let Some(err) = error {
                                    st.status_is_error = true;
                                    st.status_msg = format!("Error: {err}");
                                    st.eval_output = format!("Error: {err}");
                                } else {
                                    st.status_is_error = false;
                                    st.status_msg = format!(
                                        "Loaded {} · {} interactive refs",
                                        st.page.url,
                                        st.page.elements.len()
                                    );
                                }
                            }
                            TaskResult::Evaluated { output, navigated } => {
                                st.eval_output = output;
                                st.status_is_error = st.eval_output.starts_with("Error:");
                                st.status_msg = "QuickJS evaluation complete.".to_string();
                                st.refresh_cached_page(navigated);
                            }
                        }
                    }
                    InvalidateRect(hwnd, null(), 0);
                    0
                }
                WM_TIMER => {
                    if w_param == TIMER_SYNC_ID && !st.busy {
                        let cur_seq = st.state_seq.load(Ordering::Relaxed);
                        if cur_seq != st.last_seen_seq {
                            st.refresh_cached_page(true);
                            if st.page.url != "about:blank" {
                                st.status_is_error = false;
                                st.status_msg = format!(
                                    "Loaded {} · {} interactive refs",
                                    st.page.url,
                                    st.page.elements.len()
                                );
                            }
                        } else {
                            st.refresh_memory_only();
                        }
                    }
                    0
                }
                WM_DESTROY => {
                    KillTimer(hwnd, TIMER_SYNC_ID);
                    st.stop.store(true, Ordering::Relaxed);
                    PostQuitMessage(0);
                    0
                }
                WM_NCDESTROY => {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let boxed = Box::from_raw(ptr);
                    DeleteObject(boxed.input_bg_brush);
                    DeleteObject(boxed.font_ui);
                    DeleteObject(boxed.font_ui_bold);
                    DeleteObject(boxed.font_h1);
                    DeleteObject(boxed.font_h2);
                    DeleteObject(boxed.font_mono);
                    DeleteObject(boxed.font_small);
                    DefWindowProcW(hwnd, msg, w_param, l_param)
                }
                _ => DefWindowProcW(hwnd, msg, w_param, l_param),
            }
        }
    }

    unsafe fn make_borderless_edit(
        text: &str,
        parent: Hwnd,
        id: u16,
        h_inst: Hinstance,
        font: Hfont,
    ) -> Hwnd {
        let wc = wide("EDIT");
        let wt = wide(text);
        unsafe {
            let h = CreateWindowExW(
                0,
                wc.as_ptr(),
                wt.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL,
                0,
                0,
                100,
                22,
                parent,
                id as usize as Hmenu,
                h_inst,
                null_mut(),
            );
            SendMessageW(h, WM_SETFONT, font as Wparam, 1);
            let prev = SetWindowLongPtrW(h, GWLP_WNDPROC, edit_subclass_proc as *const () as isize);
            ORIG_EDIT_PROC.compare_exchange(0, prev as usize, Ordering::Relaxed, Ordering::Relaxed).ok();
            h
        }
    }

    unsafe fn make_font(height: i32, weight: i32, face: &str) -> Hfont {
        let f = wide(face);
        unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                5, // CLEARTYPE_QUALITY
                0,
                f.as_ptr(),
            )
        }
    }

    pub fn run_gui(
        preferred_port: u16,
        config: EngineConfig,
        initial_url: Option<String>,
    ) -> Result<(), String> {
        let engine = Arc::new(Mutex::new(BrowserEngine::new(config)));
        let stop = Arc::new(AtomicBool::new(false));
        let state_seq = Arc::new(AtomicU64::new(0));

        let daemon = server::spawn_background_daemon(
            preferred_port,
            Arc::clone(&engine),
            Arc::clone(&stop),
            Arc::clone(&state_seq),
        );
        let daemon_port = daemon.as_ref().map(|(p, _)| *p);
        let daemon_handle = daemon.map(|(_, h)| h);

        unsafe {
            SetProcessDPIAware();
            let h_inst = GetModuleHandleW(null());
            let class_name = wide("NanoBrowseStudioWindow");
            let bg_brush = CreateSolidBrush(BG_APP);

            let wc = WndClassExW {
                cb_size: size_of::<WndClassExW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfn_wnd_proc: wnd_proc,
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: h_inst,
                h_icon: null_mut(),
                h_cursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
                hbr_background: bg_brush,
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: null_mut(),
            };

            if RegisterClassExW(&wc) == 0 {
                DeleteObject(bg_brush);
                return Err("Failed to register Win32 window class".into());
            }

            let win_title = wide("nano-browse — AI Agent Browser");
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                win_title.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                1240,
                800,
                null_mut(),
                null_mut(),
                h_inst,
                null_mut(),
            );
            DeleteObject(bg_brush);
            if hwnd.is_null() {
                return Err("Failed to create Win32 window".into());
            }

            let dark_mode: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark_mode as *const i32 as *const c_void,
                size_of::<i32>() as u32,
            );
            let corner_pref: i32 = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_pref as *const i32 as *const c_void,
                size_of::<i32>() as u32,
            );

            let font_ui = make_font(-14, 400, "Segoe UI");
            let font_ui_bold = make_font(-14, 600, "Segoe UI");
            let font_h1 = make_font(-22, 600, "Segoe UI");
            let font_h2 = make_font(-17, 600, "Segoe UI");
            let font_mono = make_font(-13, 400, "Consolas");
            let font_small = make_font(-12, 600, "Segoe UI");
            let input_bg_brush = CreateSolidBrush(BG_INPUT);

            let start_url = initial_url
                .clone()
                .unwrap_or_else(|| "https://news.ycombinator.com".to_string());

            let hwnd_url = make_borderless_edit(&start_url, hwnd, ID_URL_EDIT, h_inst, font_ui);
            let hwnd_fill = make_borderless_edit("", hwnd, ID_FILL_EDIT, h_inst, font_ui);
            let hwnd_eval =
                make_borderless_edit("document.title", hwnd, ID_EVAL_EDIT, h_inst, font_mono);
            let cue_url = wide("Enter URL (e.g. https://news.ycombinator.com)...");
            let cue_fill = wide("Value to fill selected @eN...");
            let cue_eval = wide("JavaScript expression...");
            SendMessageW(hwnd_url, EM_SETCUEBANNER, 1, cue_url.as_ptr() as Lparam);
            SendMessageW(hwnd_fill, EM_SETCUEBANNER, 1, cue_fill.as_ptr() as Lparam);
            SendMessageW(hwnd_eval, EM_SETCUEBANNER, 1, cue_eval.as_ptr() as Lparam);

            let mut rc = Rect::default();
            GetClientRect(hwnd, &mut rc);

            let init_mem = {
                let eng = engine.lock().unwrap();
                eng.memory_report()
            };
            let init_tabs = {
                let eng = engine.lock().unwrap();
                eng.list_tabs()
            };

            let (tx, rx) = mpsc::channel();
            let mut state = Box::new(GuiState {
                engine,
                stop: Arc::clone(&stop),
                state_seq,
                last_seen_seq: 0,
                daemon_port,
                markdown_mode: false,
                dock_tab: DockTab::Elements,
                selected_ref: None,
                busy: false,
                status_msg: "Ready — Click any Quick Launch card or press Enter in the Omnibox.".to_string(),
                status_is_error: false,
                eval_output: String::new(),
                reader_scroll: 0,
                reader_max_scroll: 0,
                reader_rect: Rect::default(),
                dock_scroll: 0,
                dock_max_scroll: 0,
                dock_rect: Rect::default(),
                client_w: rc.w(),
                client_h: rc.h(),
                tracking_mouse: false,
                hover_action: None,
                hit_boxes: Vec::with_capacity(64),
                page: CachedPage {
                    url: "about:blank".to_string(),
                    title: "(new tab)".to_string(),
                    status: 0,
                    tabs: init_tabs,
                    elements: Vec::new(),
                    blocks: Vec::new(),
                    markdown: String::new(),
                    memory: init_mem,
                },
                tx,
                rx,
                input_bg_brush,
                font_ui,
                font_ui_bold,
                font_h1,
                font_h2,
                font_mono,
                font_small,
                hwnd_main: hwnd,
                hwnd_url,
                hwnd_fill,
                hwnd_eval,
            });

            state.sync_child_edits();
            state.refresh_cached_page(false);

            if let Some(url) = initial_url {
                state.trigger_open(hwnd, url);
            } else {
                let _ = memory::trim_working_set();
                state.refresh_memory_only();
            }

            let raw_ptr = Box::into_raw(state);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_ptr as isize);
            SetTimer(hwnd, TIMER_SYNC_ID, 1000, null());

            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
            SetForegroundWindow(hwnd);

            let mut msg: Msg = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        stop.store(true, Ordering::Relaxed);
        if let Some(h) = daemon_handle {
            let _ = h.join();
        }
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
mod win32_gui {
    use crate::engine::EngineConfig;
    use crate::server;

    pub fn run_gui(
        preferred_port: u16,
        config: EngineConfig,
        _initial_url: Option<String>,
    ) -> Result<(), String> {
        eprintln!(
            "Native Win32 GUI is only available on Windows; starting HTTP Inspector UI on http://127.0.0.1:{preferred_port}/"
        );
        server::run_http_daemon(preferred_port, config)
    }
}

/// Launches the ultra-low-RAM FE-Craft Native Desktop GUI + shared HTTP Agent Daemon.
pub fn run_gui(
    preferred_port: u16,
    config: EngineConfig,
    initial_url: Option<String>,
) -> Result<(), String> {
    win32_gui::run_gui(preferred_port, config, initial_url)
}
