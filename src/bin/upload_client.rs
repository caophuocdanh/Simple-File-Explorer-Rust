#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::Local;
use reqwest::blocking::{multipart, Client};
use serde::Deserialize;
use simple_file_explorer::{
    load_or_create_client_config, resolve_app_root, save_client_config,
    win32_ui::{
        append_edit_log, attach_parent_console, create_control, create_mono_font, create_ui_fonts,
        get_dpi_scale, get_text, hinstance, init_common_controls, is_checked, load_embedded_icon,
        rgb, send_to_bottom_z, set_checked, set_text, show_message_box, to_wide,
    },
    ClientConfigFile, ClientSettings,
};
use std::{
    env,
    fs::File,
    io,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};
use walkdir::WalkDir;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    FillRect, GetSysColor, GetSysColorBrush, SetBkColor, SetBkMode, SetTextColor, COLOR_BTNFACE,
    COLOR_WINDOW, HBRUSH, HDC, HFONT, OPAQUE,
};
use windows_sys::Win32::UI::Controls::{PBM_SETPOS, PBM_SETRANGE32};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, LoadCursorW, MoveWindow, PostMessageW, PostQuitMessage, RegisterClassExW,
    SendMessageW, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, BS_AUTOCHECKBOX,
    BS_AUTORADIOBUTTON, BS_DEFPUSHBUTTON, BS_GROUPBOX, BS_PUSHBUTTON, CS_HREDRAW, CS_VREDRAW,
    CW_USEDEFAULT, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, GWLP_USERDATA,
    IDC_ARROW, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, LB_ADDSTRING, LB_DELETESTRING, LB_GETCURSEL,
    LB_RESETCONTENT, MSG, SWP_NOMOVE, SWP_NOZORDER, SW_SHOW, WM_APP, WM_CLOSE, WM_COMMAND,
    WM_CREATE, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DROPFILES, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_SIZE, WNDCLASSEXW, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_CLIENTEDGE,
    WS_EX_CONTROLPARENT, WS_EX_TRANSPARENT, WS_GROUP, WS_HSCROLL, WS_OVERLAPPEDWINDOW, WS_TABSTOP,
    WS_VISIBLE, WS_VSCROLL,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

const WM_APP_UPLOAD_EVENT: u32 = WM_APP + 10;
const SS_NOPREFIX: u32 = 0x0080;
const SS_CENTERIMAGE: u32 = 0x0200;
const SS_ENDELLIPSIS: u32 = 0x4000;

// Control IDs
const ID_SERVER_EDIT: usize = 301;
const ID_BTN_SAVE_CFG: usize = 302;
const ID_BTN_TEST_CONN: usize = 303;
const ID_RADIO_TEMPS: usize = 304;
const ID_RADIO_SHARED: usize = 305;
const ID_DEST_EDIT: usize = 306;
const ID_CHK_ZIP: usize = 307;
const ID_BTN_ADD_FILES: usize = 308;
const ID_BTN_ADD_FOLDER: usize = 309;
const ID_BTN_REMOVE_SEL: usize = 310;
const ID_BTN_CLEAR_QUEUE: usize = 311;
const ID_BTN_UPLOAD: usize = 312;
const ID_BTN_CLEAR_LOG: usize = 313;
const ID_LIST_QUEUE: usize = 314;

#[derive(Deserialize)]
struct ServerMessage {
    message: Option<String>,
    error: Option<String>,
}

enum UploadEvent {
    Log(String),
    Progress(usize, usize),
    Banner(String, bool),
    Done,
}

struct ClientWinState {
    hwnd: HWND,
    app_root: PathBuf,
    server_url: String,
    queue: Vec<PathBuf>,
    uploading: bool,
    scale: f32,
    event_rx: Option<Receiver<UploadEvent>>,

    font_ui: HFONT,
    font_bold: HFONT,
    font_title: HFONT,
    font_mono: HFONT,

    lbl_title: HWND,
    grp_conn: HWND,
    lbl_server: HWND,
    edt_server: HWND,
    btn_save_cfg: HWND,
    btn_test_conn: HWND,

    grp_opts: HWND,
    lbl_target: HWND,
    rad_temps: HWND,
    rad_shared: HWND,
    lbl_dest: HWND,
    edt_dest: HWND,
    chk_zip: HWND,

    btn_add_files: HWND,
    btn_add_folder: HWND,
    btn_remove_sel: HWND,
    btn_clear_queue: HWND,
    btn_upload: HWND,

    lbl_queue: HWND,
    lst_queue: HWND,
    progress_bar: HWND,
    lbl_status: HWND,
    lbl_logs: HWND,
    btn_clear_log: HWND,
    edt_logs: HWND,
}

impl ClientWinState {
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

        let lbl_style = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | SS_NOPREFIX | SS_CENTERIMAGE;
        let edt_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | ES_AUTOHSCROLL as u32;
        let btn_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | BS_PUSHBUTTON as u32;

        self.lbl_title = create_control(
            "STATIC",
            &format!("Simple File Explorer - Upload Client v{}", env!("APP_BUILD_VERSION")),
            lbl_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_title,
        );

        self.lbl_server = create_control(
            "STATIC",
            "Địa chỉ Server:",
            lbl_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );
        self.edt_server = create_control(
            "EDIT",
            &self.server_url,
            edt_style,
            WS_EX_CLIENTEDGE,
            0,
            0,
            0,
            0,
            hwnd,
            ID_SERVER_EDIT,
            self.font_ui,
        );
        self.btn_save_cfg = create_control(
            "BUTTON",
            "Lưu",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_SAVE_CFG,
            self.font_ui,
        );
        self.btn_test_conn = create_control(
            "BUTTON",
            "Kiểm tra",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_TEST_CONN,
            self.font_ui,
        );

        self.grp_conn = create_control(
            "BUTTON",
            "Kết nối tới Server (client.toml)",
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
        send_to_bottom_z(self.grp_conn);

        self.lbl_target = create_control(
            "STATIC",
            "Đích lưu:",
            lbl_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );
        self.rad_temps = create_control(
            "BUTTON",
            "Thư mục Upload (Temps)",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | WS_GROUP | BS_AUTORADIOBUTTON as u32,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_RADIO_TEMPS,
            self.font_ui,
        );
        self.rad_shared = create_control(
            "BUTTON",
            "Thư mục chia sẻ chính (Shared)",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | BS_AUTORADIOBUTTON as u32,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_RADIO_SHARED,
            self.font_ui,
        );
        set_checked(self.rad_temps, true);

        self.lbl_dest = create_control(
            "STATIC",
            "Thư mục con đích:",
            lbl_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );
        self.edt_dest = create_control(
            "EDIT",
            "",
            edt_style,
            WS_EX_CLIENTEDGE,
            0,
            0,
            0,
            0,
            hwnd,
            ID_DEST_EDIT,
            self.font_ui,
        );
        self.chk_zip = create_control(
            "BUTTON",
            "Nén thư mục (.zip) trước khi gửi",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | BS_AUTOCHECKBOX as u32,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_CHK_ZIP,
            self.font_ui,
        );
        set_checked(self.chk_zip, true);

        self.grp_opts = create_control(
            "BUTTON",
            "Tùy chọn Upload",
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
        send_to_bottom_z(self.grp_opts);

        self.btn_add_files = create_control(
            "BUTTON",
            "+ Chọn File...",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_ADD_FILES,
            self.font_ui,
        );
        self.btn_add_folder = create_control(
            "BUTTON",
            "+ Chọn Thư mục...",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_ADD_FOLDER,
            self.font_ui,
        );
        self.btn_remove_sel = create_control(
            "BUTTON",
            "Xóa mục chọn",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_REMOVE_SEL,
            self.font_ui,
        );
        self.btn_clear_queue = create_control(
            "BUTTON",
            "Xóa tất cả",
            btn_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_CLEAR_QUEUE,
            self.font_ui,
        );
        self.btn_upload = create_control(
            "BUTTON",
            "Gửi lên Server",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | BS_DEFPUSHBUTTON as u32,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            ID_BTN_UPLOAD,
            self.font_bold,
        );

        self.lbl_queue = create_control(
            "STATIC",
            "Danh sách tệp / thư mục (Kéo & thả trực tiếp từ Windows Explorer vào đây):",
            lbl_style,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );

        self.lst_queue = create_control(
            "LISTBOX",
            "",
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_VSCROLL
                | WS_HSCROLL
                | WS_CLIPSIBLINGS
                | LBS_NOTIFY as u32
                | LBS_NOINTEGRALHEIGHT as u32,
            WS_EX_CLIENTEDGE,
            0,
            0,
            0,
            0,
            hwnd,
            ID_LIST_QUEUE,
            self.font_ui,
        );

        self.progress_bar = create_control(
            "msctls_progress32",
            "",
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );

        self.lbl_status = create_control(
            "STATIC",
            "Sẵn sàng.",
            lbl_style | SS_ENDELLIPSIS,
            0,
            0,
            0,
            0,
            0,
            hwnd,
            0,
            self.font_ui,
        );

        self.lbl_logs = create_control(
            "STATIC",
            "Nhật ký Upload:",
            lbl_style,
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

        unsafe {
            DragAcceptFiles(hwnd, 1);
        }

        let initial = self.queue.clone();
        self.queue.clear();
        for p in initial {
            self.add_path(p);
        }

        self.layout();
        self.refresh_ui_state();
        append_edit_log(
            self.edt_logs,
            &format!(
                "[{}] Sẵn sàng. Kéo thả file/thư mục vào cửa sổ hoặc nhấn '+ Chọn File...'.",
                Local::now().format("%H:%M:%S")
            ),
        );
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
            MoveWindow(self.lbl_title, m, self.s(12), full_w, self.s(24), 1);

            // Connection group
            let g1_y = self.s(42);
            let g1_h = self.s(64);
            MoveWindow(self.grp_conn, m, g1_y, full_w, g1_h, 1);
            let gx = m + self.s(16);
            let gright = cw - m - self.s(16);
            let btn_save_w = self.s(72);
            let btn_test_w = self.s(86);
            let lbl_srv_w = self.s(100);
            let edt_srv_x = gx + lbl_srv_w;
            let edt_srv_w = (gright - edt_srv_x - btn_save_w - btn_test_w - self.s(16)).max(self.s(120));
            let r1 = g1_y + self.s(26);
            MoveWindow(self.lbl_server, gx, r1, lbl_srv_w, self.s(24), 1);
            MoveWindow(self.edt_server, edt_srv_x, r1, edt_srv_w, self.s(24), 1);
            MoveWindow(
                self.btn_save_cfg,
                edt_srv_x + edt_srv_w + self.s(8),
                r1,
                btn_save_w,
                self.s(24),
                1,
            );
            MoveWindow(
                self.btn_test_conn,
                edt_srv_x + edt_srv_w + btn_save_w + self.s(16),
                r1,
                btn_test_w,
                self.s(24),
                1,
            );

            // Options group
            let g2_y = g1_y + g1_h + self.s(10);
            let g2_h = self.s(92);
            MoveWindow(self.grp_opts, m, g2_y, full_w, g2_h, 1);

            let or1 = g2_y + self.s(26);
            MoveWindow(self.lbl_target, gx, or1, self.s(110), self.s(22), 1);
            MoveWindow(
                self.rad_temps,
                gx + self.s(114),
                or1,
                self.s(190),
                self.s(22),
                1,
            );
            MoveWindow(
                self.rad_shared,
                gx + self.s(312),
                or1,
                (gright - (gx + self.s(312))).max(self.s(180)),
                self.s(22),
                1,
            );

            let or2 = or1 + self.s(30);
            MoveWindow(self.lbl_dest, gx, or2, self.s(110), self.s(24), 1);
            let dest_w = self.s(200);
            MoveWindow(
                self.edt_dest,
                gx + self.s(114),
                or2,
                dest_w,
                self.s(24),
                1,
            );
            let chk_x = gx + self.s(114) + dest_w + self.s(14);
            MoveWindow(
                self.chk_zip,
                chk_x,
                or2 + self.s(1),
                (gright - chk_x).max(self.s(180)),
                self.s(22),
                1,
            );

            // Queue buttons
            let by = g2_y + g2_h + self.s(12);
            let bh = self.s(30);
            let mut bx = m;
            MoveWindow(self.btn_add_files, bx, by, self.s(106), bh, 1);
            bx += self.s(114);
            MoveWindow(self.btn_add_folder, bx, by, self.s(122), bh, 1);
            bx += self.s(130);
            MoveWindow(self.btn_remove_sel, bx, by, self.s(104), bh, 1);
            bx += self.s(112);
            MoveWindow(self.btn_clear_queue, bx, by, self.s(88), bh, 1);
            MoveWindow(
                self.btn_upload,
                cw - m - self.s(130),
                by,
                self.s(130),
                bh,
                1,
            );

            // Queue label + listbox
            let ql_y = by + bh + self.s(12);
            MoveWindow(self.lbl_queue, m, ql_y, full_w, self.s(20), 1);

            let lst_y = ql_y + self.s(24);
            let lst_h = self.s(118);
            MoveWindow(self.lst_queue, m, lst_y, full_w, lst_h, 1);

            // Progress bar + status
            let pb_y = lst_y + lst_h + self.s(10);
            MoveWindow(self.progress_bar, m, pb_y, full_w, self.s(18), 1);
            MoveWindow(self.lbl_status, m, pb_y + self.s(24), full_w, self.s(20), 1);

            // Logs header + edit
            let ly = pb_y + self.s(48);
            MoveWindow(self.lbl_logs, m, ly, self.s(180), self.s(24), 1);
            MoveWindow(self.btn_clear_log, cw - m - self.s(80), ly, self.s(80), self.s(24), 1);

            let log_y = ly + self.s(28);
            let log_h = (ch - log_y - m).max(self.s(80));
            MoveWindow(self.edt_logs, m, log_y, full_w, log_h, 1);
        }
    }

    fn refresh_ui_state(&self) {
        let enabled = if self.uploading { 0 } else { 1 };
        let has_items = if !self.uploading && !self.queue.is_empty() {
            1
        } else {
            0
        };
        unsafe {
            EnableWindow(self.edt_server, enabled);
            EnableWindow(self.btn_save_cfg, enabled);
            EnableWindow(self.btn_test_conn, enabled);
            EnableWindow(self.rad_temps, enabled);
            EnableWindow(self.rad_shared, enabled);
            EnableWindow(self.edt_dest, enabled);
            EnableWindow(self.chk_zip, enabled);
            EnableWindow(self.btn_add_files, enabled);
            EnableWindow(self.btn_add_folder, enabled);
            EnableWindow(self.btn_remove_sel, has_items);
            EnableWindow(self.btn_clear_queue, has_items);
            EnableWindow(self.btn_upload, has_items);
        }
    }

    fn add_path(&mut self, path: PathBuf) {
        if path.exists() && !self.queue.contains(&path) {
            let label = if path.is_dir() {
                format!("[Thư mục]  {}", path.display())
            } else {
                format!("[File]     {}", path.display())
            };
            let w = to_wide(&label);
            unsafe {
                SendMessageW(self.lst_queue, LB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            self.queue.push(path);
        }
    }

    fn remove_selected(&mut self) {
        let idx = unsafe { SendMessageW(self.lst_queue, LB_GETCURSEL, 0, 0) } as isize;
        if idx >= 0 && (idx as usize) < self.queue.len() {
            unsafe {
                SendMessageW(self.lst_queue, LB_DELETESTRING, idx as WPARAM, 0);
            }
            self.queue.remove(idx as usize);
            self.refresh_ui_state();
        }
    }

    fn clear_queue(&mut self) {
        unsafe {
            SendMessageW(self.lst_queue, LB_RESETCONTENT, 0, 0);
        }
        self.queue.clear();
        self.refresh_ui_state();
    }

    fn save_config(&mut self) {
        let url = normalize_server_url(&get_text(self.edt_server));
        self.server_url = url.clone();
        set_text(self.edt_server, &url);
        let cfg = ClientConfigFile {
            client: ClientSettings { server: url },
        };
        match save_client_config(&self.app_root, &cfg) {
            Ok(()) => {
                set_text(self.lbl_status, "Đã lưu địa chỉ server vào client.toml.");
                append_edit_log(
                    self.edt_logs,
                    &format!("[{}] Đã lưu client.toml.", Local::now().format("%H:%M:%S")),
                );
            }
            Err(e) => {
                show_message_box(self.hwnd, "Lỗi lưu cấu hình", &e, true);
            }
        }
    }

    fn test_connection(&mut self) {
        let url = normalize_server_url(&get_text(self.edt_server));
        self.server_url = url.clone();
        set_text(self.edt_server, &url);

        let (tx, rx) = mpsc::channel();
        self.event_rx = Some(rx);
        self.uploading = true;
        self.refresh_ui_state();

        let hwnd_raw = self.hwnd as isize;
        std::thread::spawn(move || {
            let emit = |ev: UploadEvent| {
                let _ = tx.send(ev);
                unsafe {
                    PostMessageW(hwnd_raw as HWND, WM_APP_UPLOAD_EVENT, 0, 0);
                }
            };
            emit(UploadEvent::Log(format!(
                "[{}] Đang kiểm tra kết nối tới {} ...",
                Local::now().format("%H:%M:%S"),
                url
            )));
            let res = Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .and_then(|c| c.get(&url).send());

            match res {
                Ok(resp) => {
                    let msg = format!("Kết nối thành công: {} (HTTP {})", url, resp.status());
                    emit(UploadEvent::Log(format!(
                        "[{}] {}",
                        Local::now().format("%H:%M:%S"),
                        msg
                    )));
                    emit(UploadEvent::Banner(msg, false));
                }
                Err(e) => {
                    let msg = format!("Không kết nối được tới {}: {}", url, e);
                    emit(UploadEvent::Log(format!(
                        "[{}] [LỖI] {}",
                        Local::now().format("%H:%M:%S"),
                        msg
                    )));
                    emit(UploadEvent::Banner(msg, true));
                }
            }
            emit(UploadEvent::Done);
        });
    }

    fn start_upload(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        let server_url = normalize_server_url(&get_text(self.edt_server));
        self.server_url = server_url.clone();
        set_text(self.edt_server, &server_url);

        let upload_url = format!("{}/upload", server_url);
        let items = self.queue.clone();
        let dest = get_text(self.edt_dest)
            .trim()
            .trim_matches(['/', '\\'])
            .replace('\\', "/");
        let target = if is_checked(self.rad_shared) {
            "shared".to_string()
        } else {
            "temps".to_string()
        };
        let zip_folders = is_checked(self.chk_zip);

        unsafe {
            SendMessageW(
                self.progress_bar,
                PBM_SETRANGE32,
                0,
                items.len() as LPARAM,
            );
            SendMessageW(self.progress_bar, PBM_SETPOS, 0, 0);
        }

        let (tx, rx) = mpsc::channel();
        self.event_rx = Some(rx);
        self.uploading = true;
        self.refresh_ui_state();
        set_text(self.lbl_status, "Đang tải lên...");

        let hwnd_raw = self.hwnd as isize;
        std::thread::spawn(move || {
            let emit = |ev: UploadEvent| {
                let _ = tx.send(ev);
                unsafe {
                    PostMessageW(hwnd_raw as HWND, WM_APP_UPLOAD_EVENT, 0, 0);
                }
            };

            let client = match Client::builder().timeout(Duration::from_secs(3600)).build() {
                Ok(c) => c,
                Err(e) => {
                    emit(UploadEvent::Banner(
                        format!("Lỗi khởi tạo HTTP client: {}", e),
                        true,
                    ));
                    emit(UploadEvent::Done);
                    return;
                }
            };

            let mut ok_count = 0usize;
            let mut err_count = 0usize;
            let total = items.len();

            for (idx, path) in items.iter().enumerate() {
                match upload_item(&client, &upload_url, path, &dest, &target, zip_folders, &tx, hwnd_raw) {
                    Ok(()) => ok_count += 1,
                    Err(e) => {
                        err_count += 1;
                        emit(UploadEvent::Log(format!(
                            "[{}] [LỖI] {}: {}",
                            Local::now().format("%H:%M:%S"),
                            path.display(),
                            e
                        )));
                    }
                }
                emit(UploadEvent::Progress(idx + 1, total));
            }

            if err_count == 0 {
                emit(UploadEvent::Banner(
                    format!("Hoàn tất! Đã upload thành công {}/{} mục.", ok_count, total),
                    false,
                ));
            } else {
                emit(UploadEvent::Banner(
                    format!(
                        "Hoàn tất với lỗi: {} thành công, {} lỗi.",
                        ok_count, err_count
                    ),
                    true,
                ));
            }
            emit(UploadEvent::Done);
        });
    }

    fn drain_events(&mut self) {
        let mut events = Vec::new();
        if let Some(rx) = &self.event_rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        let mut done = false;
        for ev in events {
            match ev {
                UploadEvent::Log(line) => append_edit_log(self.edt_logs, &line),
                UploadEvent::Progress(d, t) => unsafe {
                    SendMessageW(self.progress_bar, PBM_SETRANGE32, 0, t as LPARAM);
                    SendMessageW(self.progress_bar, PBM_SETPOS, d as WPARAM, 0);
                },
                UploadEvent::Banner(msg, _is_err) => {
                    set_text(self.lbl_status, &msg);
                }
                UploadEvent::Done => done = true,
            }
        }
        if done {
            self.uploading = false;
            self.event_rx = None;
            self.refresh_ui_state();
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
        let state_ptr = cs.lpCreateParams as *mut ClientWinState;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        (*state_ptr).init_controls(hwnd);
        return 0;
    }

    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ClientWinState;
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
            mmi.ptMinTrackSize.x = state.s(620);
            mmi.ptMinTrackSize.y = state.s(500);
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
            SetTextColor(hdc, rgb(24, 24, 24));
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
        WM_DROPFILES => {
            if !state.uploading {
                let hdrop = wparam as HDROP;
                let count = DragQueryFileW(hdrop, u32::MAX, null_mut(), 0);
                for i in 0..count {
                    let len = DragQueryFileW(hdrop, i, null_mut(), 0);
                    if len > 0 {
                        let mut buf = vec![0u16; (len + 1) as usize];
                        DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32);
                        let p = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
                        state.add_path(p);
                    }
                }
                DragFinish(hdrop);
                state.refresh_ui_state();
            }
            0
        }
        WM_APP_UPLOAD_EVENT => {
            state.drain_events();
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            match id {
                ID_BTN_SAVE_CFG => state.save_config(),
                ID_BTN_TEST_CONN => state.test_connection(),
                ID_BTN_ADD_FILES => {
                    if let Some(files) = rfd::FileDialog::new().pick_files() {
                        for f in files {
                            state.add_path(f);
                        }
                        state.refresh_ui_state();
                    }
                }
                ID_BTN_ADD_FOLDER => {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        state.add_path(dir);
                        state.refresh_ui_state();
                    }
                }
                ID_BTN_REMOVE_SEL => state.remove_selected(),
                ID_BTN_CLEAR_QUEUE => state.clear_queue(),
                ID_BTN_UPLOAD => state.start_upload(),
                ID_BTN_CLEAR_LOG => set_text(state.edt_logs, ""),
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn normalize_server_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{}", trimmed)
    }
}

fn print_help() {
    println!(
        r#"Simple File Explorer - Upload Client v{}

CÁCH DÙNG:
  upload-client.exe                    Mở giao diện Upload Client UI (chuẩn Windows)
  upload-client.exe <FILE_HOẶC_THƯ_MỤC>  Mở UI và nạp sẵn danh sách tệp/thư mục
  upload-client.exe --cli [TÙY CHỌN] <FILE_HOẶC_THƯ_MỤC>...   Chạy chế độ dòng lệnh

TÙY CHỌN CLI:
  -s, --server <URL>       Địa chỉ server (ví dụ: http://192.168.1.10:5006)
  -d, --dest <THƯ_MỤC>     Thư mục con đích trên server
  -t, --target <CHẾ_ĐỘ>    'temps' (mặc định) hoặc 'shared'
  -z, --zip                Nén thư mục thành *-clientzip.zip trước khi gửi
  -V, --version            Hiển thị phiên bản
  -h, --help               Hiển thị hướng dẫn
"#,
        env!("APP_BUILD_VERSION")
    );
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-V" || a == "--version") {
        attach_parent_console();
        println!("upload-client {}", env!("APP_BUILD_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        attach_parent_console();
        print_help();
        return;
    }

    let app_root = resolve_app_root();
    let client_cfg = load_or_create_client_config(&app_root);

    if args.iter().any(|a| a == "--cli") {
        attach_parent_console();
        let code = run_cli_mode(&args, client_cfg);
        std::process::exit(code);
    }

    let initial_paths: Vec<PathBuf> = args
        .into_iter()
        .filter(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect();

    init_common_controls();

    let state = Box::new(ClientWinState {
        hwnd: null_mut(),
        app_root,
        server_url: client_cfg.client.server,
        queue: initial_paths,
        uploading: false,
        scale: 1.0,
        event_rx: None,
        font_ui: null_mut(),
        font_bold: null_mut(),
        font_title: null_mut(),
        font_mono: null_mut(),
        lbl_title: null_mut(),
        grp_conn: null_mut(),
        lbl_server: null_mut(),
        edt_server: null_mut(),
        btn_save_cfg: null_mut(),
        btn_test_conn: null_mut(),
        grp_opts: null_mut(),
        lbl_target: null_mut(),
        rad_temps: null_mut(),
        rad_shared: null_mut(),
        lbl_dest: null_mut(),
        edt_dest: null_mut(),
        chk_zip: null_mut(),
        btn_add_files: null_mut(),
        btn_add_folder: null_mut(),
        btn_remove_sel: null_mut(),
        btn_clear_queue: null_mut(),
        btn_upload: null_mut(),
        lbl_queue: null_mut(),
        lst_queue: null_mut(),
        progress_bar: null_mut(),
        lbl_status: null_mut(),
        lbl_logs: null_mut(),
        btn_clear_log: null_mut(),
        edt_logs: null_mut(),
    });
    let state_raw = Box::into_raw(state);

    let class_name = to_wide("SimpleFileExplorerUploadClientWinClass");
    let title = to_wide(&format!(
        "Simple File Explorer - Upload Client v{}",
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
            700,
            620,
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
                    ((700.0 * scale).round()) as i32,
                    ((620.0 * scale).round()) as i32,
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

fn upload_item(
    client: &Client,
    upload_url: &str,
    path: &Path,
    dest: &str,
    target_mode: &str,
    zip_folders: bool,
    tx: &Sender<UploadEvent>,
    hwnd_raw: isize,
) -> Result<(), String> {
    let emit_log = |msg: String| {
        let _ = tx.send(UploadEvent::Log(format!(
            "[{}] {}",
            Local::now().format("%H:%M:%S"),
            msg
        )));
        unsafe {
            PostMessageW(hwnd_raw as HWND, WM_APP_UPLOAD_EVENT, 0, 0);
        }
    };

    if !path.exists() {
        return Err("Đường dẫn không tồn tại.".to_string());
    }

    if path.is_file() {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let rel_path = join_rel(dest, &file_name);
        emit_log(format!("Đang tải lên: {} -> {}", path.display(), rel_path));
        let msg = send_single_file(client, upload_url, path, &rel_path, target_mode)?;
        emit_log(format!("Thành công: {}", msg));
        Ok(())
    } else if path.is_dir() {
        if zip_folders {
            emit_log(format!("Đang nén thư mục: {}", path.display()));
            let msg = zip_and_send_dir(client, upload_url, path, dest, target_mode)?;
            emit_log(format!("Thành công: {}", msg));
            Ok(())
        } else {
            let folder_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("folder");
            for entry in WalkDir::new(path).into_iter().flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                let Ok(sub_rel) = entry.path().strip_prefix(path) else {
                    continue;
                };
                let sub_rel_str = sub_rel
                    .components()
                    .filter_map(|c| c.as_os_str().to_str())
                    .collect::<Vec<_>>()
                    .join("/");
                let combined = join_rel(folder_name, &sub_rel_str);
                let rel_path = join_rel(dest, &combined);
                emit_log(format!(
                    "Đang tải lên: {} -> {}",
                    entry.path().display(),
                    rel_path
                ));
                let msg = send_single_file(client, upload_url, entry.path(), &rel_path, target_mode)?;
                emit_log(format!("Thành công: {}", msg));
            }
            Ok(())
        }
    } else {
        Err("Không phải file hoặc thư mục hợp lệ.".to_string())
    }
}

fn run_cli_mode(args: &[String], client_cfg: ClientConfigFile) -> i32 {
    let mut server = client_cfg.client.server;
    let mut dest = String::new();
    let mut target = "temps".to_string();
    let mut zip_folders = false;
    let mut paths = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cli" => {}
            "-s" | "--server" => {
                i += 1;
                if i < args.len() {
                    server = normalize_server_url(&args[i]);
                }
            }
            "-d" | "--dest" => {
                i += 1;
                if i < args.len() {
                    dest = args[i].trim_matches(['/', '\\']).replace('\\', "/");
                }
            }
            "-t" | "--target" => {
                i += 1;
                if i < args.len() {
                    target = args[i].to_lowercase();
                }
            }
            "-z" | "--zip" => zip_folders = true,
            other => paths.push(PathBuf::from(other)),
        }
        i += 1;
    }

    if paths.is_empty() {
        eprintln!("Thiếu đường dẫn file/thư mục cho --cli");
        return 1;
    }

    let client = match Client::builder().timeout(Duration::from_secs(3600)).build() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Lỗi khởi tạo HTTP client: {}", e);
            return 1;
        }
    };

    let upload_url = format!("{}/upload", normalize_server_url(&server));
    let mut had_err = false;
    for path in paths {
        if path.is_file() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
            let rel = join_rel(&dest, name);
            match send_single_file(&client, &upload_url, &path, &rel, &target) {
                Ok(m) => println!("{}", m),
                Err(e) => {
                    eprintln!("Lỗi {}: {}", path.display(), e);
                    had_err = true;
                }
            }
        } else if path.is_dir() && zip_folders {
            match zip_and_send_dir(&client, &upload_url, &path, &dest, &target) {
                Ok(m) => println!("{}", m),
                Err(e) => {
                    eprintln!("Lỗi {}: {}", path.display(), e);
                    had_err = true;
                }
            }
        } else if path.is_dir() {
            let folder_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("folder");
            for entry in WalkDir::new(&path).into_iter().flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                if let Ok(sub) = entry.path().strip_prefix(&path) {
                    let sub_str = sub
                        .components()
                        .filter_map(|c| c.as_os_str().to_str())
                        .collect::<Vec<_>>()
                        .join("/");
                    let rel = join_rel(&dest, &join_rel(folder_name, &sub_str));
                    match send_single_file(&client, &upload_url, entry.path(), &rel, &target) {
                        Ok(m) => println!("{}", m),
                        Err(e) => {
                            eprintln!("Lỗi {}: {}", entry.path().display(), e);
                            had_err = true;
                        }
                    }
                }
            }
        }
    }
    if had_err { 1 } else { 0 }
}

fn join_rel(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else if name.is_empty() {
        prefix.to_string()
    } else {
        format!("{}/{}", prefix, name)
    }
}

fn send_single_file(
    client: &Client,
    upload_url: &str,
    file_path: &Path,
    relative_path: &str,
    target_mode: &str,
) -> Result<String, String> {
    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();

    let file = File::open(file_path).map_err(|e| format!("Không thể mở file: {}", e))?;
    let file_part = multipart::Part::reader(file).file_name(file_name);

    let form = multipart::Form::new()
        .text("relative_path", relative_path.to_string())
        .text("target", target_mode.to_string())
        .part("file", file_part);

    let resp = client
        .post(upload_url)
        .multipart(form)
        .send()
        .map_err(|e| format!("Lỗi kết nối tới server: {}", e))?;

    let status = resp.status();
    let body_text = resp.text().unwrap_or_default();
    if let Ok(parsed) = serde_json::from_str::<ServerMessage>(&body_text) {
        if status.is_success() {
            return Ok(parsed.message.unwrap_or(body_text));
        } else {
            return Err(format!(
                "HTTP {}: {}",
                status,
                parsed.error.unwrap_or(body_text)
            ));
        }
    }

    if status.is_success() {
        Ok(body_text)
    } else {
        Err(format!("HTTP {}: {}", status, body_text))
    }
}

fn zip_and_send_dir(
    client: &Client,
    upload_url: &str,
    dir_path: &Path,
    dest: &str,
    target_mode: &str,
) -> Result<String, String> {
    let folder_name = dir_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("folder");
    let zip_name = format!("{}-clientzip.zip", folder_name);
    let temp_zip = env::temp_dir().join(format!("sfe_{}_{}", std::process::id(), zip_name));

    {
        let zip_file =
            File::create(&temp_zip).map_err(|e| format!("Không thể tạo file zip tạm: {}", e))?;
        let mut zip = ZipWriter::new(zip_file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        for entry in WalkDir::new(dir_path).into_iter().flatten() {
            let entry_path = entry.path();
            let Ok(rel) = entry_path.strip_prefix(dir_path) else {
                continue;
            };
            if rel.as_os_str().is_empty() {
                continue;
            }
            let rel_in_zip = format!(
                "{}/{}",
                folder_name,
                rel.components()
                    .filter_map(|c| c.as_os_str().to_str())
                    .collect::<Vec<_>>()
                    .join("/")
            );

            if entry.file_type().is_dir() {
                zip.add_directory(&rel_in_zip, options)
                    .map_err(|e| format!("Lỗi nén thư mục: {}", e))?;
            } else if entry.file_type().is_file() {
                zip.start_file(&rel_in_zip, options)
                    .map_err(|e| format!("Lỗi nén file: {}", e))?;
                let mut f =
                    File::open(entry_path).map_err(|e| format!("Không thể đọc file: {}", e))?;
                io::copy(&mut f, &mut zip).map_err(|e| format!("Lỗi ghi zip: {}", e))?;
            }
        }
        zip.finish()
            .map_err(|e| format!("Lỗi hoàn tất file zip: {}", e))?;
    }

    let rel_path = join_rel(dest, &zip_name);
    let res = send_single_file(client, upload_url, &temp_zip, &rel_path, target_mode);
    let _ = std::fs::remove_file(&temp_zip);
    res
}
