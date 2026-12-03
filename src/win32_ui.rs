use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontIndirectW, CreateFontW, GetDeviceCaps, GetDC, ReleaseDC, HFONT, LOGPIXELSY,
};
use windows_sys::Win32::System::Console::AttachConsole;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetWindowTextLengthW, GetWindowTextW, LoadImageW, MessageBoxW,
    SendMessageW, SetWindowPos, SetWindowTextW, SystemParametersInfoW, BM_GETCHECK, BM_SETCHECK,
    HWND_BOTTOM, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
    NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNORMAL, WM_SETFONT,
};

pub const BST_UNCHECKED: usize = 0;
pub const BST_CHECKED: usize = 1;

const EM_SETSEL: u32 = 0x00B1;
const EM_REPLACESEL: u32 = 0x00C2;

pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

pub fn attach_parent_console() {
    unsafe {
        let _ = AttachConsole(u32::MAX);
    }
}

pub fn to_wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

pub fn init_common_controls() {
    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS,
    };
    unsafe {
        InitCommonControlsEx(&icc);
    }
}

pub fn get_dpi_scale(hwnd: HWND) -> f32 {
    unsafe {
        let hdc = GetDC(hwnd);
        let dpi = if hdc.is_null() {
            96
        } else {
            let d = GetDeviceCaps(hdc, LOGPIXELSY as i32);
            ReleaseDC(hwnd, hdc);
            if d > 0 { d } else { 96 }
        };
        dpi as f32 / 96.0
    }
}

/// Creates standard Windows UI font and matching bold/title fonts scaled cleanly for DPI.
pub fn create_ui_fonts(scale: f32) -> (HFONT, HFONT, HFONT) {
    let mut ncm: NONCLIENTMETRICSW = unsafe { std::mem::zeroed() };
    ncm.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
    let has_ncm = unsafe {
        SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            ncm.cbSize,
            &mut ncm as *mut _ as *mut _,
            0,
        ) != 0
    };

    if has_ncm {
        let ui_font = unsafe { CreateFontIndirectW(&ncm.lfMessageFont) };
        let mut bold_lf = ncm.lfMessageFont;
        bold_lf.lfWeight = 700;
        let bold_font = unsafe { CreateFontIndirectW(&bold_lf) };

        let mut title_lf = ncm.lfMessageFont;
        title_lf.lfWeight = 600;
        title_lf.lfHeight = if title_lf.lfHeight < 0 {
            (title_lf.lfHeight as f32 * 1.25).round() as i32
        } else {
            -((16.0 * scale).round() as i32)
        };
        let title_font = unsafe { CreateFontIndirectW(&title_lf) };

        if !ui_font.is_null() && !bold_font.is_null() && !title_font.is_null() {
            return (ui_font, bold_font, title_font);
        }
    }

    let face = to_wide("Segoe UI");
    let h_ui = -((13.0 * scale).round() as i32);
    let h_title = -((16.0 * scale).round() as i32);
    unsafe {
        (
            CreateFontW(h_ui, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()),
            CreateFontW(h_ui, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()),
            CreateFontW(h_title, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()),
        )
    }
}

pub fn create_mono_font(scale: f32) -> HFONT {
    let face = to_wide("Consolas");
    let h = -((13.0 * scale).round() as i32);
    unsafe { CreateFontW(h, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 49, face.as_ptr()) }
}

pub fn hinstance() -> windows_sys::Win32::Foundation::HINSTANCE {
    unsafe { GetModuleHandleW(null()) }
}

pub fn load_embedded_icon(big: bool) -> windows_sys::Win32::UI::WindowsAndMessaging::HICON {
    let (w, h) = if big { (0, 0) } else { (16, 16) };
    let flags = if big {
        LR_DEFAULTSIZE | LR_SHARED
    } else {
        LR_SHARED
    };
    unsafe { LoadImageW(hinstance(), 1 as *const u16, IMAGE_ICON, w, h, flags) }
}

#[allow(clippy::too_many_arguments)]
pub fn create_control(
    class: &str,
    text: &str,
    style: u32,
    ex_style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: HWND,
    id: usize,
    font: HFONT,
) -> HWND {
    let cls_w = to_wide(class);
    let txt_w = to_wide(text);
    unsafe {
        let hwnd = CreateWindowExW(
            ex_style,
            cls_w.as_ptr(),
            txt_w.as_ptr(),
            style,
            x,
            y,
            w,
            h,
            parent,
            id as windows_sys::Win32::UI::WindowsAndMessaging::HMENU,
            hinstance(),
            null(),
        );
        if !hwnd.is_null() && !font.is_null() {
            SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 1);
        }
        hwnd
    }
}

/// Pushes a GroupBox to the bottom of the sibling Z-order so it never paints over child controls.
pub fn send_to_bottom_z(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    }
}

pub fn set_text(hwnd: HWND, text: &str) {
    if hwnd.is_null() {
        return;
    }
    let w = to_wide(text);
    unsafe {
        SetWindowTextW(hwnd, w.as_ptr());
    }
}

pub fn get_text(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

pub fn is_checked(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    unsafe { SendMessageW(hwnd, BM_GETCHECK, 0, 0) as usize == BST_CHECKED }
}

pub fn set_checked(hwnd: HWND, checked: bool) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        SendMessageW(
            hwnd,
            BM_SETCHECK,
            if checked { BST_CHECKED } else { BST_UNCHECKED },
            0,
        );
    }
}

pub fn append_edit_log(hwnd: HWND, line: &str) {
    if hwnd.is_null() {
        return;
    }
    let mut formatted = String::with_capacity(line.len() + 2);
    formatted.push_str(line);
    formatted.push_str("\r\n");
    let w = to_wide(&formatted);
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len > 40_000 {
            SendMessageW(hwnd, EM_SETSEL, 0, 15_000);
            let empty = to_wide("");
            SendMessageW(hwnd, EM_REPLACESEL, 0, empty.as_ptr() as LPARAM);
        }
        let end = GetWindowTextLengthW(hwnd) as WPARAM;
        SendMessageW(hwnd, EM_SETSEL, end, end as LPARAM);
        SendMessageW(hwnd, EM_REPLACESEL, 0, w.as_ptr() as LPARAM);
    }
}

pub fn show_message_box(hwnd: HWND, title: &str, msg: &str, is_error: bool) {
    let t = to_wide(title);
    let m = to_wide(msg);
    let flags = MB_OK | if is_error { MB_ICONERROR } else { MB_ICONINFORMATION };
    unsafe {
        MessageBoxW(hwnd, m.as_ptr(), t.as_ptr(), flags);
    }
}

pub fn open_shell(target: &str) {
    let op = to_wide("open");
    let tgt = to_wide(target);
    unsafe {
        ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            tgt.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn add_tray_icon(hwnd: HWND, uid: u32, callback_msg: u32, tooltip: &str) -> bool {
    let icon = load_embedded_icon(false);
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = uid;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = callback_msg;
    nid.hIcon = icon;

    let tip_u16: Vec<u16> = tooltip.encode_utf16().collect();
    let max_copy = tip_u16.len().min(nid.szTip.len() - 1);
    nid.szTip[..max_copy].copy_from_slice(&tip_u16[..max_copy]);

    unsafe { Shell_NotifyIconW(NIM_ADD, &nid) != 0 }
}

pub fn remove_tray_icon(hwnd: HWND, uid: u32) {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = uid;
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}
