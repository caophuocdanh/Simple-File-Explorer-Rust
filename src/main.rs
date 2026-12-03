#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use simple_file_explorer::{
    detect_lan_ipv4, is_windows_autostart_enabled, load_or_create_server_config, resolve_app_root,
    save_server_config,
    server_core::{resolve_configured_dir, start_http_server, ServerHandle},
    set_windows_autostart,
    win32_ui::{
        add_tray_icon, append_edit_log, attach_parent_console, create_control, create_mono_font,
        create_ui_fonts, get_dpi_scale, get_text, hinstance, init_common_controls, is_checked,
        load_embedded_icon, open_shell, remove_tray_icon, rgb, send_to_bottom_z, set_checked,
        set_text, show_message_box, to_wide,
    },
    AppConfig,
};
use std::{
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc,
    },
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    FillRect, GetSysColor, GetSysColorBrush, SetBkColor, SetBkMode, SetTextColor, COLOR_BTNFACE,
    COLOR_WINDOW, HBRUSH, HDC, HFONT, OPAQUE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW, GetWindowLongPtrW, LoadCursorW,
    MoveWindow, PostMessageW, PostQuitMessage, RegisterClassExW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, BS_AUTOCHECKBOX,
    BS_DEFPUSHBUTTON, BS_GROUPBOX, BS_PUSHBUTTON, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT,
    ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, GWLP_USERDATA, IDC_ARROW, MF_STRING,
    MSG, SWP_NOMOVE, SWP_NOZORDER, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_CTLCOLORBTN,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_SIZE, WNDCLASSEXW, WS_CHILD, WS_CLIPSIBLINGS,
    WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT, WS_EX_TRANSPARENT, WS_OVERLAPPEDWINDOW, WS_TABSTOP,
    WS_VISIBLE, WS_VSCROLL,
};

const WM_APP_LOG: u32 = WM_APP + 1;
const WM_APP_TRAY: u32 = WM_APP + 2;
const TRAY_UID: u32 = 1001;

const SS_RIGHT: u32 = 0x0002;
const SS_NOPREFIX: u32 = 0x0080;
const SS_CENTERIMAGE: u32 = 0x0200;
const SS_ENDELLIPSIS: u32 = 0x4000;

// Control IDs
const ID_HOST_EDIT: usize = 101;
const ID_PORT_EDIT: usize = 102;
const ID_SHARED_EDIT: usize = 103;
const ID_SHARED_BROWSE: usize = 104;
const ID_UPLOAD_EDIT: usize = 105;
const ID_UPLOAD_BROWSE: usize = 106;
const ID_CHK_AUTOSTART: usize = 107;
const ID_CHK_WIN_STARTUP: usize = 108;
const ID_CHK_MIN_CLOSE: usize = 109;
const ID_CHK_MIN_TRAY: usize = 110;
const ID_BTN_START_STOP: usize = 111;
const ID_BTN_SAVE: usize = 112;
const ID_BTN_OPEN_WEB: usize = 113;
const ID_BTN_OPEN_DIR: usize = 114;
const ID_BTN_CLEAR_LOG: usize = 115;
const ID_BTN_EXIT: usize = 116;

// Tray Menu IDs
const ID_TRAY_OPEN: usize = 201;
const ID_TRAY_TOGGLE: usize = 202;
const ID_TRAY_EXIT: usize = 203;

struct ServerWinState {
    hwnd: HWND,
    app_root: PathBuf,
    config: AppConfig,
    port_override: Option<u16>,
    server: Option<ServerHandle>,
    log_tx: Sender<String>,
    log_rx: Receiver<String>,
    lan_ip: Option<String>,
    force_exit: bool,
    scale: f32,

    font_ui: HFONT,
    font_bold: HFONT,
    font_title: HFONT,
    font_mono: HFONT,

    lbl_title: HWND,
    lbl_status: HWND,
    lbl_urls: HWND,
    grp_config: HWND,
    lbl_host: HWND,
    edt_host: HWND,
    lbl_host_hint: HWND,
    lbl_port: HWND,
    edt_port: HWND,
    lbl_port_hint: HWND,
    lbl_shared: HWND,
    edt_shared: HWND,
    btn_shared_browse: HWND,
    lbl_upload: HWND,
    edt_upload: HWND,
    btn_upload_browse: HWND,
    chk_autostart: HWND,
    chk_win_startup: HWND,
    chk_min_close: HWND,
    chk_min_tray: HWND,
    btn_start_stop: HWND,
    btn_save: HWND,
    btn_open_web: HWND,
    btn_open_dir: HWND,
    btn_clear_log: HWND,
    btn_exit: HWND,
    lbl_logs: HWND,
    edt_logs: HWND,
}

impl ServerWinState {
    fn is_running(&self) -> bool {
        self.server.as_ref().is_some_and(|s| s.is_running())
    }

    fn s(&self, v: i32) -> i32 {
        ((v as f32) * self.scale).round() as i32
    }

    fn init_controls(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
        self.scale = get_dpi_scale(hwnd);
        let (f_ui, f_bold, f_title) = create_ui_fonts(self.scale);
        self.font_ui = f_ui;
        self.font_bold = f_bold;
        self.font_title = f_title;
        self.font_mono = create_mono_font(self.scale);

        let lbl_style = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | SS_NOPREFIX;
        let lbl_row_style = lbl_style | SS_CENTERIMAGE;
        let edt_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | ES_AUTOHSCROLL as u32;
        let btn_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | BS_PUSHBUTTON as u32;
        let chk_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | BS_AUTOCHECKBOX as u32;

        self.lbl_title = create_control(
            "STATIC",
            &format!("Simple File Explorer Server v{}", env!("APP_BUILD_VERSION")),
            lbl_row_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_title,
        );

        self.lbl_status = create_control(
            "STATIC",
            "● Đã dừng",
            lbl_row_style | SS_RIGHT,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_bold,
        );

        self.lbl_urls = create_control(
            "STATIC",
            "Truy cập: (Server chưa chạy)",
            lbl_row_style | SS_ENDELLIPSIS,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );

        self.lbl_host = create_control("STATIC", "Host (IP):", lbl_row_style, 0, 0, 0, 0, 0, hwnd, 0, self.font_ui);
        self.edt_host = create_control(
            "EDIT",
            &self.config.server.host,
            edt_style,
            WS_EX_CLIENTEDGE,
            0,
            0,
            0,
            0,
            hwnd,
            ID_HOST_EDIT,
            self.font_ui,
        );
        self.lbl_host_hint = create_control(
            "STATIC",
            "(0.0.0.0 cho LAN, 127.0.0.1 nội bộ)",
            lbl_row_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );

        self.lbl_port = create_control("STATIC", "Port:", lbl_row_style, 0, 0, 0, 0, 0, hwnd, 0, self.font_ui);
        self.edt_port = create_control(
            "EDIT",
            &self.config.server.port.to_string(),
            edt_style,
            WS_EX_CLIENTEDGE,
            0,
            0,
            0,
            0,
            hwnd,
            ID_PORT_EDIT,
            self.font_ui,
        );
        self.lbl_port_hint = create_control(
            "STATIC",
            "(Mặc định 5006)",
            lbl_row_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );

        self.lbl_shared = create_control(
            "STATIC",
            "Thư mục chia sẻ:",
            lbl_row_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );
        self.edt_shared = create_control(
            "EDIT",
            &self.config.storage.shared_dir,
            edt_style,
            WS_EX_CLIENTEDGE,
            0,
            0,
            0,
            0,
            hwnd,
            ID_SHARED_EDIT,
            self.font_ui,
        );
        self.btn_shared_browse = create_control(
            "BUTTON",
            "Chọn...",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_SHARED_BROWSE,
            self.font_ui,
        );

        self.lbl_upload = create_control(
            "STATIC",
            "Thư mục upload:",
            lbl_row_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );
        self.edt_upload = create_control(
            "EDIT",
            &self.config.storage.upload_dir,
            edt_style,
            WS_EX_CLIENTEDGE,
            0,
            0,
            0,
            0,
            hwnd,
            ID_UPLOAD_EDIT,
            self.font_ui,
        );
        self.btn_upload_browse = create_control(
            "BUTTON",
            "Chọn...",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_UPLOAD_BROWSE,
            self.font_ui,
        );

        self.chk_autostart = create_control(
            "BUTTON",
            "Autostart Server (tự bật khi mở)",
            chk_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_CHK_AUTOSTART,
            self.font_ui,
        );
        set_checked(self.chk_autostart, self.config.server.auto_start);

        self.chk_win_startup = create_control(
            "BUTTON",
            "Khởi động cùng Windows",
            chk_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_CHK_WIN_STARTUP,
            self.font_ui,
        );
        set_checked(self.chk_win_startup, self.config.server.start_with_windows);

        self.chk_min_close = create_control(
            "BUTTON",
            "Minimize khi tắt server (bấm X)",
            chk_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_CHK_MIN_CLOSE,
            self.font_ui,
        );
        set_checked(self.chk_min_close, self.config.server.minimize_on_close);

        self.chk_min_tray = create_control(
            "BUTTON",
            "Thu nhỏ xuống System Tray",
            chk_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_CHK_MIN_TRAY,
            self.font_ui,
        );
        set_checked(self.chk_min_tray, self.config.server.minimize_to_tray);

        // Create GroupBox AFTER inner controls and push it to bottom of Z-order
        self.grp_config = create_control(
            "BUTTON",
            "Cấu hình Server (config.toml)",
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | BS_GROUPBOX as u32,
            WS_EX_TRANSPARENT,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_bold,
        );
        send_to_bottom_z(self.grp_config);

        self.btn_start_stop = create_control(
            "BUTTON",
            "Khởi động Server",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | BS_DEFPUSHBUTTON as u32,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_START_STOP,
            self.font_ui,
        );
        self.btn_save = create_control(
            "BUTTON",
            "Lưu cấu hình",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_SAVE,
            self.font_ui,
        );
        self.btn_open_web = create_control(
            "BUTTON",
            "Mở trình duyệt",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_OPEN_WEB,
            self.font_ui,
        );
        self.btn_open_dir = create_control(
            "BUTTON",
            "Mở thư mục",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_OPEN_DIR,
            self.font_ui,
        );
        self.btn_exit = create_control(
            "BUTTON",
            "Thoát hẳn",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_EXIT,
            self.font_ui,
        );

        self.lbl_logs = create_control(
            "STATIC",
            "Nhật ký hoạt động:",
            lbl_row_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_bold,
        );
        self.btn_clear_log = create_control(
            "BUTTON",
            "Xóa log",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_CLEAR_LOG,
            self.font_ui,
        );

        self.edt_logs = create_control(
            "EDIT",
            "",
            WS_CHILD
                | WS_VISIBLE
                | WS_VSCROLL
                | WS_CLIPSIBLINGS
                | ES_MULTILINE as u32
                | ES_AUTOVSCROLL as u32
                | ES_READONLY as u32,
            WS_EX_CLIENTEDGE,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_mono,
        );

        add_tray_icon(
            hwnd,
            TRAY_UID,
            WM_APP_TRAY,
            &format!("Simple File Explorer Server v{}", env!("APP_BUILD_VERSION")),
        );

        self.layout();
        self.refresh_ui_state();

        if self.config.server.auto_start || self.port_override.is_some() {
            self.start_server();
        } else {
            append_edit_log(
                self.edt_logs,
                "[INFO] Sẵn sàng. Nhấn 'Khởi động Server' hoặc tích 'Autostart Server'.",
            );
        }
    }

    fn layout(&self) {
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(self.hwnd, &mut rc) };
        let cw = rc.right - rc.left;
        let ch = rc.bottom - rc.top;
        if cw <= 0 || ch <= 0 {
            return;
        }

        let m = self.s(16);
        let full_w = cw - 2 * m;

        unsafe {
            MoveWindow(self.lbl_title, m, self.s(12), full_w - self.s(170), self.s(24), 1);
            MoveWindow(self.lbl_status, cw - m - self.s(160), self.s(12), self.s(160), self.s(24), 1);
            MoveWindow(self.lbl_urls, m, self.s(38), full_w, self.s(20), 1);

            let grp_y = self.s(64);
            let grp_h = self.s(210);
            MoveWindow(self.grp_config, m, grp_y, full_w, grp_h, 1);

            let gx = m + self.s(16);
            let gright = cw - m - self.s(16);
            let lbl_w = self.s(112);
            let edt_x = gx + lbl_w;
            let browse_w = self.s(80);
            let path_w = (gright - edt_x - browse_w - self.s(8)).max(self.s(140));

            let r1 = grp_y + self.s(26);
            MoveWindow(self.lbl_host, gx, r1, lbl_w, self.s(24), 1);
            MoveWindow(self.edt_host, edt_x, r1, self.s(140), self.s(24), 1);
            MoveWindow(
                self.lbl_host_hint,
                edt_x + self.s(150),
                r1,
                (gright - (edt_x + self.s(150))).max(self.s(100)),
                self.s(24),
                1,
            );

            let r2 = r1 + self.s(32);
            MoveWindow(self.lbl_port, gx, r2, lbl_w, self.s(24), 1);
            MoveWindow(self.edt_port, edt_x, r2, self.s(90), self.s(24), 1);
            MoveWindow(
                self.lbl_port_hint,
                edt_x + self.s(100),
                r2,
                self.s(180),
                self.s(24),
                1,
            );

            let r3 = r2 + self.s(32);
            MoveWindow(self.lbl_shared, gx, r3, lbl_w, self.s(24), 1);
            MoveWindow(self.edt_shared, edt_x, r3, path_w, self.s(24), 1);
            MoveWindow(
                self.btn_shared_browse,
                edt_x + path_w + self.s(8),
                r3,
                browse_w,
                self.s(24),
                1,
            );

            let r4 = r3 + self.s(32);
            MoveWindow(self.lbl_upload, gx, r4, lbl_w, self.s(24), 1);
            MoveWindow(self.edt_upload, edt_x, r4, path_w, self.s(24), 1);
            MoveWindow(
                self.btn_upload_browse,
                edt_x + path_w + self.s(8),
                r4,
                browse_w,
                self.s(24),
                1,
            );

            // Checkboxes cleanly arranged in 2 non-overlapping columns inside groupbox
            let inner_w = gright - gx;
            let col_gap = self.s(16);
            let col1_w = (inner_w - col_gap) / 2;
            let col2_x = gx + col1_w + col_gap;
            let col2_w = inner_w - col1_w - col_gap;

            let r5 = r4 + self.s(34);
            MoveWindow(self.chk_autostart, gx, r5, col1_w, self.s(22), 1);
            MoveWindow(self.chk_win_startup, col2_x, r5, col2_w, self.s(22), 1);

            let r6 = r5 + self.s(26);
            MoveWindow(self.chk_min_close, gx, r6, col1_w, self.s(22), 1);
            MoveWindow(self.chk_min_tray, col2_x, r6, col2_w, self.s(22), 1);

            // Button bar
            let by = grp_y + grp_h + self.s(12);
            let bh = self.s(30);
            let mut bx = m;
            MoveWindow(self.btn_start_stop, bx, by, self.s(136), bh, 1);
            bx += self.s(144);
            MoveWindow(self.btn_save, bx, by, self.s(106), bh, 1);
            bx += self.s(114);
            MoveWindow(self.btn_open_web, bx, by, self.s(112), bh, 1);
            bx += self.s(120);
            MoveWindow(self.btn_open_dir, bx, by, self.s(100), bh, 1);
            MoveWindow(self.btn_exit, cw - m - self.s(92), by, self.s(92), bh, 1);

            // Logs header + edit
            let ly = by + bh + self.s(14);
            MoveWindow(self.lbl_logs, m, ly, self.s(200), self.s(24), 1);
            MoveWindow(self.btn_clear_log, cw - m - self.s(80), ly, self.s(80), self.s(24), 1);

            let log_y = ly + self.s(28);
            let log_h = (ch - log_y - m).max(self.s(80));
            MoveWindow(self.edt_logs, m, log_y, full_w, log_h, 1);
        }
    }

    fn read_inputs_into_config(&mut self) -> Result<(), String> {
        let host = get_text(self.edt_host).trim().to_string();
        if host.is_empty() {
            return Err("Host không được để trống.".to_string());
        }
        let port_str = get_text(self.edt_port);
        let port = port_str
            .trim()
            .parse::<u16>()
            .map_err(|_| format!("Cổng '{}' không hợp lệ (1-65535).", port_str))?;
        if port == 0 {
            return Err("Cổng phải lớn hơn 0.".to_string());
        }
        let shared = get_text(self.edt_shared).trim().to_string();
        let upload = get_text(self.edt_upload).trim().to_string();
        if shared.is_empty() || upload.is_empty() {
            return Err("Thư mục chia sẻ và upload không được để trống.".to_string());
        }

        self.config.server.host = host;
        self.config.server.port = port;
        self.config.storage.shared_dir = shared;
        self.config.storage.upload_dir = upload;
        self.config.server.auto_start = is_checked(self.chk_autostart);
        self.config.server.start_with_windows = is_checked(self.chk_win_startup);
        self.config.server.minimize_on_close = is_checked(self.chk_min_close);
        self.config.server.minimize_to_tray = is_checked(self.chk_min_tray);
        Ok(())
    }

    fn refresh_ui_state(&self) {
        let running = self.is_running();
        let edit_enabled = if running { 0 } else { 1 };
        unsafe {
            EnableWindow(self.edt_host, edit_enabled);
            EnableWindow(self.edt_port, edit_enabled);
            EnableWindow(self.edt_shared, edit_enabled);
            EnableWindow(self.btn_shared_browse, edit_enabled);
            EnableWindow(self.edt_upload, edit_enabled);
            EnableWindow(self.btn_upload_browse, edit_enabled);
            EnableWindow(self.btn_save, edit_enabled);
            EnableWindow(
                self.chk_min_tray,
                if is_checked(self.chk_min_close) { 1 } else { 0 },
            );
        }

        if let Some(handle) = &self.server {
            if handle.is_running() {
                set_text(self.lbl_status, "● ĐANG CHẠY");
                set_text(self.btn_start_stop, "Dừng Server");
                let url_str = match &self.lan_ip {
                    Some(ip) => format!(
                        "Truy cập: http://127.0.0.1:{}   |   LAN: http://{}:{}",
                        handle.port, ip, handle.port
                    ),
                    None => format!("Truy cập: http://127.0.0.1:{}", handle.port),
                };
                set_text(self.lbl_urls, &url_str);
                return;
            }
        }

        set_text(self.lbl_status, "● Đã dừng");
        set_text(self.btn_start_stop, "Khởi động Server");
        set_text(self.lbl_urls, "Truy cập: (Server chưa chạy)");
    }

    fn start_server(&mut self) {
        if self.is_running() {
            return;
        }
        if let Err(e) = self.read_inputs_into_config() {
            show_message_box(self.hwnd, "Lỗi cấu hình", &e, true);
            return;
        }

        let hwnd_raw = self.hwnd as isize;
        let wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || unsafe {
            PostMessageW(hwnd_raw as HWND, WM_APP_LOG, 0, 0);
        });

        match start_http_server(
            &self.config,
            &self.app_root,
            None,
            self.log_tx.clone(),
            Some(wake_cb),
        ) {
            Ok(handle) => {
                self.server = Some(handle);
                self.drain_logs();
                self.refresh_ui_state();
            }
            Err(e) => {
                append_edit_log(self.edt_logs, &format!("[ERROR] {}", e));
                show_message_box(self.hwnd, "Không thể khởi động Server", &e, true);
            }
        }
    }

    fn stop_server(&mut self) {
        if let Some(mut handle) = self.server.take() {
            handle.stop();
        }
        self.drain_logs();
        self.refresh_ui_state();
    }

    fn drain_logs(&self) {
        while let Ok(line) = self.log_rx.try_recv() {
            append_edit_log(self.edt_logs, &line);
        }
    }

    fn save_config(&mut self) {
        if let Err(e) = self.read_inputs_into_config() {
            show_message_box(self.hwnd, "Lỗi cấu hình", &e, true);
            return;
        }
        match save_server_config(&self.app_root, &self.config) {
            Ok(()) => {
                append_edit_log(self.edt_logs, "[INFO] Đã lưu cấu hình vào config.toml.");
            }
            Err(e) => {
                show_message_box(self.hwnd, "Lỗi lưu cấu hình", &e, true);
            }
        }
    }

    fn restore_from_tray(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            ShowWindow(self.hwnd, SW_RESTORE);
            SetForegroundWindow(self.hwnd);
        }
    }

    fn show_tray_menu(&self) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let open_w = to_wide("Mở giao diện");
            let toggle_w = to_wide(if self.is_running() {
                "Dừng Server"
            } else {
                "Khởi động Server"
            });
            let exit_w = to_wide("Thoát hẳn");

            AppendMenuW(menu, MF_STRING, ID_TRAY_OPEN, open_w.as_ptr());
            AppendMenuW(menu, MF_STRING, ID_TRAY_TOGGLE, toggle_w.as_ptr());
            AppendMenuW(menu, MF_STRING, ID_TRAY_EXIT, exit_w.as_ptr());

            let mut pt: POINT = std::mem::zeroed();
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.hwnd);
            TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                null(),
            );
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam as *const windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
        let state_ptr = cs.lpCreateParams as *mut ServerWinState;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        (*state_ptr).init_controls(hwnd);
        return 0;
    }

    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ServerWinState;
    if state_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *state_ptr;

    match msg {
        WM_ERASEBKGND => {
            let hdc = wparam as HDC;
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            FillRect(hdc, &rc, GetSysColorBrush(COLOR_BTNFACE));
            1
        }
        WM_SIZE => {
            state.layout();
            0
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam as *mut windows_sys::Win32::UI::WindowsAndMessaging::MINMAXINFO);
            mmi.ptMinTrackSize.x = state.s(640);
            mmi.ptMinTrackSize.y = state.s(490);
            0
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wparam as HDC;
            let ctrl = lparam as HWND;
            if ctrl == state.edt_logs {
                SetTextColor(hdc, rgb(30, 30, 30));
                SetBkColor(hdc, GetSysColor(COLOR_WINDOW));
                SetBkMode(hdc, OPAQUE as i32);
                return GetSysColorBrush(COLOR_WINDOW) as LRESULT;
            }
            if ctrl == state.lbl_status {
                let color = if state.is_running() {
                    rgb(22, 130, 58)
                } else {
                    rgb(110, 110, 110)
                };
                SetTextColor(hdc, color);
            } else {
                SetTextColor(hdc, rgb(24, 24, 24));
            }
            SetBkColor(hdc, GetSysColor(COLOR_BTNFACE));
            SetBkMode(hdc, OPAQUE as i32);
            GetSysColorBrush(COLOR_BTNFACE) as LRESULT
        }
        WM_CTLCOLORBTN => {
            let hdc = wparam as HDC;
            SetBkColor(hdc, GetSysColor(COLOR_BTNFACE));
            SetBkMode(hdc, OPAQUE as i32);
            GetSysColorBrush(COLOR_BTNFACE) as LRESULT
        }
        WM_APP_LOG => {
            state.drain_logs();
            state.refresh_ui_state();
            0
        }
        WM_APP_TRAY => {
            let ev = lparam as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                state.restore_from_tray();
            } else if ev == WM_RBUTTONUP {
                state.show_tray_menu();
            }
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            match id {
                ID_SHARED_BROWSE => {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        set_text(state.edt_shared, &dir.display().to_string());
                    }
                }
                ID_UPLOAD_BROWSE => {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        set_text(state.edt_upload, &dir.display().to_string());
                    }
                }
                ID_CHK_AUTOSTART => {
                    state.config.server.auto_start = is_checked(state.chk_autostart);
                    let _ = save_server_config(&state.app_root, &state.config);
                    if state.config.server.auto_start && !state.is_running() {
                        state.start_server();
                    }
                }
                ID_CHK_WIN_STARTUP => {
                    let want = is_checked(state.chk_win_startup);
                    match set_windows_autostart(want) {
                        Ok(()) => {
                            state.config.server.start_with_windows = want;
                            let _ = save_server_config(&state.app_root, &state.config);
                            append_edit_log(
                                state.edt_logs,
                                if want {
                                    "[INFO] Đã bật khởi động cùng Windows."
                                } else {
                                    "[INFO] Đã tắt khởi động cùng Windows."
                                },
                            );
                        }
                        Err(e) => {
                            set_checked(state.chk_win_startup, !want);
                            show_message_box(hwnd, "Lỗi Registry", &e, true);
                        }
                    }
                }
                ID_CHK_MIN_CLOSE => {
                    state.config.server.minimize_on_close = is_checked(state.chk_min_close);
                    let _ = save_server_config(&state.app_root, &state.config);
                    state.refresh_ui_state();
                }
                ID_CHK_MIN_TRAY => {
                    state.config.server.minimize_to_tray = is_checked(state.chk_min_tray);
                    let _ = save_server_config(&state.app_root, &state.config);
                }
                ID_BTN_START_STOP | ID_TRAY_TOGGLE => {
                    if state.is_running() {
                        state.stop_server();
                    } else {
                        state.start_server();
                    }
                }
                ID_BTN_SAVE => {
                    state.save_config();
                }
                ID_BTN_OPEN_WEB => {
                    let port = state
                        .server
                        .as_ref()
                        .map(|s| s.port)
                        .unwrap_or(state.config.server.port);
                    open_shell(&format!("http://127.0.0.1:{}", port));
                }
                ID_BTN_OPEN_DIR => {
                    let dir = resolve_configured_dir(
                        &state.app_root,
                        &get_text(state.edt_shared),
                    );
                    let _ = std::fs::create_dir_all(&dir);
                    open_shell(&dir.display().to_string());
                }
                ID_BTN_CLEAR_LOG => {
                    set_text(state.edt_logs, "");
                }
                ID_TRAY_OPEN => {
                    state.restore_from_tray();
                }
                ID_BTN_EXIT | ID_TRAY_EXIT => {
                    state.force_exit = true;
                    state.stop_server();
                    DestroyWindow(hwnd);
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            if !state.force_exit && state.config.server.minimize_on_close {
                if state.config.server.minimize_to_tray {
                    ShowWindow(hwnd, SW_HIDE);
                } else {
                    ShowWindow(hwnd, SW_MINIMIZE);
                }
                return 0;
            }
            state.stop_server();
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            state.stop_server();
            remove_tray_icon(hwnd, TRAY_UID);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        attach_parent_console();
        println!("simple-file-explorer {}", env!("APP_BUILD_VERSION"));
        return;
    }

    let app_root = resolve_app_root();
    let mut config = load_or_create_server_config(&app_root);

    if args.iter().any(|a| a == "--headless") {
        attach_parent_console();
        let port_override = args.iter().find_map(|a| a.parse::<u16>().ok());
        let (log_tx, log_rx) = mpsc::channel::<String>();
        match start_http_server(&config, &app_root, port_override, log_tx, None) {
            Ok(_handle) => {
                while let Ok(line) = log_rx.recv() {
                    println!("{}", line);
                }
            }
            Err(e) => {
                eprintln!("{}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    let port_override = args.first().and_then(|a| a.parse::<u16>().ok());
    if let Some(p) = port_override {
        config.server.port = p;
    }
    config.server.start_with_windows = is_windows_autostart_enabled();

    init_common_controls();

    let (log_tx, log_rx) = mpsc::channel::<String>();
    let state = Box::new(ServerWinState {
        hwnd: null_mut(),
        app_root,
        config,
        port_override,
        server: None,
        log_tx,
        log_rx,
        lan_ip: detect_lan_ipv4(),
        force_exit: false,
        scale: 1.0,
        font_ui: null_mut(),
        font_bold: null_mut(),
        font_title: null_mut(),
        font_mono: null_mut(),
        lbl_title: null_mut(),
        lbl_status: null_mut(),
        lbl_urls: null_mut(),
        grp_config: null_mut(),
        lbl_host: null_mut(),
        edt_host: null_mut(),
        lbl_host_hint: null_mut(),
        lbl_port: null_mut(),
        edt_port: null_mut(),
        lbl_port_hint: null_mut(),
        lbl_shared: null_mut(),
        edt_shared: null_mut(),
        btn_shared_browse: null_mut(),
        lbl_upload: null_mut(),
        edt_upload: null_mut(),
        btn_upload_browse: null_mut(),
        chk_autostart: null_mut(),
        chk_win_startup: null_mut(),
        chk_min_close: null_mut(),
        chk_min_tray: null_mut(),
        btn_start_stop: null_mut(),
        btn_save: null_mut(),
        btn_open_web: null_mut(),
        btn_open_dir: null_mut(),
        btn_clear_log: null_mut(),
        btn_exit: null_mut(),
        lbl_logs: null_mut(),
        edt_logs: null_mut(),
    });
    let state_raw = Box::into_raw(state);

    let class_name = to_wide("SimpleFileExplorerServerWinClass");
    let title = to_wide(&format!(
        "Simple File Explorer Server v{}",
        env!("APP_BUILD_VERSION")
    ));

    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance(),
            hIcon: load_embedded_icon(true),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE) as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: load_embedded_icon(false),
        };
        RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            740,
            580,
            null_mut(),
            null_mut(),
            hinstance(),
            state_raw as *const _,
        );

        if !hwnd.is_null() {
            let scale = get_dpi_scale(hwnd);
            if (scale - 1.0).abs() > 0.05 {
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    ((740.0 * scale).round()) as i32,
                    ((580.0 * scale).round()) as i32,
                    SWP_NOMOVE | SWP_NOZORDER,
                );
            }
            ShowWindow(hwnd, SW_SHOW);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        drop(Box::from_raw(state_raw));
    }
}
