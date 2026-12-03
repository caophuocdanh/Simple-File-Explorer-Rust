pub mod server_core;
#[cfg(target_os = "windows")]
pub mod win32_ui;

use chrono::{DateTime, Local};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;
use walkdir::WalkDir;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AppConfig {
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub storage: StorageConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ServerConfig {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_true")]
    pub auto_start: bool,
    #[serde(default)]
    pub start_with_windows: bool,
    #[serde(default = "default_true")]
    pub minimize_on_close: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct StorageConfig {
    #[serde(default = "default_shared_dir")]
    pub shared_dir: String,
    #[serde(default = "default_upload_dir")]
    pub upload_dir: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            storage: StorageConfig::default(),
        }
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            auto_start: true,
            start_with_windows: false,
            minimize_on_close: true,
            minimize_to_tray: true,
        }
    }
}

fn default_true() -> bool {
    true
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            shared_dir: default_shared_dir(),
            upload_dir: default_upload_dir(),
        }
    }
}

fn default_host() -> String {
    "0.0.0.0".to_string()
}

fn default_port() -> u16 {
    5006
}

fn default_shared_dir() -> String {
    "files".to_string()
}

fn default_upload_dir() -> String {
    "files/Temps".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ClientConfigFile {
    #[serde(default)]
    pub client: ClientSettings,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ClientSettings {
    #[serde(default = "default_client_server")]
    pub server: String,
}

impl Default for ClientConfigFile {
    fn default() -> Self {
        Self {
            client: ClientSettings::default(),
        }
    }
}

impl Default for ClientSettings {
    fn default() -> Self {
        Self {
            server: default_client_server(),
        }
    }
}

fn default_client_server() -> String {
    "http://127.0.0.1:5006".to_string()
}

const DEFAULT_SERVER_CONFIG_TEXT: &str = r#"[server]
# IP lắng nghe: "0.0.0.0" cho phép truy cập từ mọi máy trong LAN, "127.0.0.1" chỉ chạy nội bộ
host = "0.0.0.0"
# Cổng chạy server (tham số dòng lệnh nếu truyền sẽ ghi đè giá trị này)
port = 5006
# Tự động chạy server ngay khi mở ứng dụng
auto_start = true
# Tự động khởi động ứng dụng cùng Windows (HKCU\...\Run)
start_with_windows = false
# Thu nhỏ cửa sổ thay vì tắt server khi bấm nút Đóng (X)
minimize_on_close = true
# Thu nhỏ vào khay hệ thống (System Tray) khi đóng
minimize_to_tray = true

[storage]
# Thư mục gốc chia sẻ file
shared_dir = "files"
# Thư mục lưu file upload từ upload-client / POST /upload
upload_dir = "files/Temps"
"#;

/// Saves `config.toml` into `app_root`.
pub fn save_server_config(app_root: &Path, cfg: &AppConfig) -> Result<(), String> {
    let config_path = app_root.join("config.toml");
    let text = toml::to_string_pretty(cfg).map_err(|e| format!("Lỗi serialize config: {}", e))?;
    std::fs::write(&config_path, text)
        .map_err(|e| format!("Không thể ghi '{}': {}", config_path.display(), e))
}

/// Saves `client.toml` into `app_root`.
pub fn save_client_config(app_root: &Path, cfg: &ClientConfigFile) -> Result<(), String> {
    let config_path = app_root.join("client.toml");
    let text = toml::to_string_pretty(cfg).map_err(|e| format!("Lỗi serialize config: {}", e))?;
    std::fs::write(&config_path, text)
        .map_err(|e| format!("Không thể ghi '{}': {}", config_path.display(), e))
}

#[cfg(target_os = "windows")]
const RUN_REG_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const RUN_REG_VALUE: &str = "SimpleFileExplorerServer";

/// Enables or disables Windows startup autostart for the current executable in HKCU\...\Run.
#[cfg(target_os = "windows")]
pub fn set_windows_autostart(enabled: bool) -> Result<(), String> {
    use winreg::enums::*;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(RUN_REG_PATH)
        .map_err(|e| format!("Không mở được Registry Run: {}", e))?;

    if enabled {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("Không xác định được đường dẫn exe: {}", e))?;
        let cmd = format!("\"{}\"", exe_path.display());
        key.set_value(RUN_REG_VALUE, &cmd)
            .map_err(|e| format!("Không ghi được Registry Run: {}", e))?;
    } else {
        match key.delete_value(RUN_REG_VALUE) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Không xóa được Registry Run: {}", e)),
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn is_windows_autostart_enabled() -> bool {
    use winreg::enums::*;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey_with_flags(RUN_REG_PATH, KEY_READ) {
        let val: Result<String, _> = key.get_value(RUN_REG_VALUE);
        return val.is_ok();
    }
    false
}

/// Resolves the first local non-loopback IPv4 address for display convenience.
pub fn detect_lan_ipv4() -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let addr = sock.local_addr().ok()?;
    Some(addr.ip().to_string())
}

const DEFAULT_CLIENT_CONFIG_TEXT: &str = r#"[client]
# Địa chỉ server (IP và port) mà upload-client kết nối tới
server = "http://127.0.0.1:5006"
"#;

/// Loads `config.toml` from `app_root`, creating a default file if missing.
pub fn load_or_create_server_config(app_root: &Path) -> AppConfig {
    let config_path = app_root.join("config.toml");
    if !config_path.exists() {
        let _ = std::fs::write(&config_path, DEFAULT_SERVER_CONFIG_TEXT);
        return AppConfig::default();
    }
    match std::fs::read_to_string(&config_path) {
        Ok(content) => match toml::from_str::<AppConfig>(content.trim_start_matches('\u{FEFF}')) {
            Ok(cfg) => cfg,
            Err(e) => {
                eprintln!(
                    "Cảnh báo: Không thể đọc '{}': {}. Dùng cấu hình mặc định.",
                    config_path.display(),
                    e
                );
                AppConfig::default()
            }
        },
        Err(e) => {
            eprintln!(
                "Cảnh báo: Không thể mở '{}': {}. Dùng cấu hình mặc định.",
                config_path.display(),
                e
            );
            AppConfig::default()
        }
    }
}

/// Loads `client.toml` from `app_root`, creating a default file if missing.
pub fn load_or_create_client_config(app_root: &Path) -> ClientConfigFile {
    let config_path = app_root.join("client.toml");
    if !config_path.exists() {
        let _ = std::fs::write(&config_path, DEFAULT_CLIENT_CONFIG_TEXT);
        return ClientConfigFile::default();
    }
    match std::fs::read_to_string(&config_path) {
        Ok(content) => match toml::from_str::<ClientConfigFile>(content.trim_start_matches('\u{FEFF}')) {
            Ok(cfg) => cfg,
            Err(e) => {
                eprintln!(
                    "Cảnh báo: Không thể đọc '{}': {}. Dùng cấu hình mặc định.",
                    config_path.display(),
                    e
                );
                ClientConfigFile::default()
            }
        },
        Err(_) => ClientConfigFile::default(),
    }
}

/// Characters to percent-encode in URL path segments (preserving `/`).
const PATH_SEGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'&')
    .add(b'\'')
    .add(b'+')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// Resolves the application base directory: checks the executable's parent directory first
/// when running as a packaged bundle (containing `templates/`, `config.toml`, or `client.toml`),
/// otherwise falls back to the current working directory (e.g. during `cargo run`).
pub fn resolve_app_root() -> PathBuf {
    let has_marker = |dir: &Path| {
        dir.join("templates").is_dir()
            || dir.join("config.toml").is_file()
            || dir.join("client.toml").is_file()
    };

    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            if has_marker(parent) {
                return parent.to_path_buf();
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        if has_marker(&cwd) {
            return cwd;
        }
        return cwd;
    }
    PathBuf::from(".")
}

/// Parses an optional port number from CLI arguments, falling back to `default_port`.
pub fn parse_port_from_args(default_port: u16) -> u16 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = args.first() {
        match first.parse::<u16>() {
            Ok(port) if port > 0 => return port,
            _ => {
                eprintln!(
                    "Lỗi: '{}' không phải là một số cổng hợp lệ. Dùng cổng {}.",
                    first, default_port
                );
            }
        }
    }
    default_port
}

/// Normalizes a URL subpath (percent-decodes, splits on `/` or `\`, rejects traversal).
/// Returns `None` if the path attempts directory traversal (`..`) or contains invalid components.
pub fn normalize_relative_subpath(raw_subpath: &str) -> Option<Vec<String>> {
    let decoded = percent_decode_str(raw_subpath).decode_utf8().ok()?;
    let mut segments = Vec::new();

    for part in decoded.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains('\0') {
            return None;
        }
        // Reject Windows drive prefixes or root-like components
        let p = Path::new(part);
        let mut comps = p.components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(_)), None) => segments.push(part.to_string()),
            _ => return None,
        }
    }

    Some(segments)
}

/// Safely resolves `raw_subpath` relative to `base_dir`, preventing path traversal
/// and verifying canonical containment when the target exists.
pub fn resolve_safe_path(base_dir: &Path, raw_subpath: &str) -> Option<PathBuf> {
    let segments = normalize_relative_subpath(raw_subpath)?;
    let mut joined = base_dir.to_path_buf();
    for seg in segments {
        joined.push(seg);
    }

    // If base_dir and joined both exist on disk, verify canonical containment to guard symlinks.
    if let Ok(canon_base) = std::fs::canonicalize(base_dir) {
        if joined.exists() {
            let canon_target = std::fs::canonicalize(&joined).ok()?;
            if !canon_target.starts_with(&canon_base) {
                return None;
            }
        }
    }

    Some(joined)
}

/// Encodes each path segment for safe inclusion in URLs while preserving `/` separators.
pub fn encode_url_path(rel_path: &str) -> String {
    rel_path
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|seg| utf8_percent_encode(seg, PATH_SEGMENT_ENCODE_SET).to_string())
        .collect::<Vec<_>>()
        .join("/")
}

/// Formats byte count into a human-readable string matching the Python implementation.
pub fn human_readable_size(size_bytes: u64) -> String {
    if size_bytes == 0 {
        return "0 B".to_string();
    }
    const UNITS: [&str; 9] = ["B", "KB", "MB", "GB", "TB", "PB", "EB", "ZB", "YB"];
    let size_f = size_bytes as f64;
    let idx = (size_f.log(1024.0).floor() as usize).min(UNITS.len() - 1);
    let divisor = 1024_f64.powi(idx as i32);
    let rounded = (size_f / divisor * 100.0).round() / 100.0;

    if (rounded.fract()).abs() < f64::EPSILON {
        if idx == 0 {
            format!("{} {}", rounded as u64, UNITS[idx])
        } else {
            format!("{:.1} {}", rounded, UNITS[idx])
        }
    } else {
        format!("{} {}", rounded, UNITS[idx])
    }
}

/// Formats a `SystemTime` into `%d/%m/%Y %I:%M %p` in local time.
pub fn format_local_datetime(time: SystemTime) -> String {
    let dt: DateTime<Local> = time.into();
    dt.format("%d/%m/%Y %I:%M %p").to_string()
}

/// Formats a `SystemTime` into `YYYY-MM-DD` in local time.
pub fn format_local_date(time: SystemTime) -> String {
    let dt: DateTime<Local> = time.into();
    dt.format("%Y-%m-%d").to_string()
}

/// Converts a `SystemTime` into fractional seconds since UNIX_EPOCH for sorting.
pub fn system_time_to_secs(time: SystemTime) -> f64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Computes total size of all regular files under `directory`, skipping symlinks.
pub fn get_directory_size(directory: &Path) -> u64 {
    let mut total: u64 = 0;
    for entry in WalkDir::new(directory).follow_links(false).into_iter().flatten() {
        let file_type = entry.file_type();
        if file_type.is_file() && !file_type.is_symlink() {
            if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Returns Font Awesome icon class based on file extension.
pub fn get_icon_for_filename(filename: &str) -> &'static str {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());

    match ext.as_deref() {
        Some("png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg") => "fas fa-image",
        Some("mp4" | "mov" | "avi" | "mkv" | "webm") => "fas fa-video",
        Some("mp3" | "wav" | "flac" | "aac" | "ogg") => "fas fa-music",
        Some("exe" | "msi") => "fas fa-cog",
        Some("zip" | "rar" | "7z" | "tar" | "gz") => "fas fa-file-archive",
        Some("iso") => "fas fa-compact-disc",
        Some("gho") => "fas fa-ghost",
        Some("txt" | "md") => "fas fa-file-alt",
        Some("json" | "xml" | "html" | "css" | "js" | "py" | "rs" | "toml") => "fas fa-file-code",
        Some("pdf") => "fas fa-file-pdf",
        Some("doc" | "docx") => "fas fa-file-word",
        Some("xls" | "xlsx") => "fas fa-file-excel",
        Some("ppt" | "pptx") => "fas fa-file-powerpoint",
        _ => "fas fa-file",
    }
}

/// Checks whether a file extension is previewable inline in the browser.
pub fn is_viewable_extension(ext_lower: &str) -> bool {
    matches!(
        ext_lower,
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "bmp"
            | "webp"
            | "svg"
            | "mp4"
            | "webm"
            | "ogg"
            | "mp3"
            | "wav"
            | "flac"
            | "txt"
            | "md"
            | "json"
            | "xml"
            | "html"
            | "css"
            | "js"
            | "py"
            | "rs"
            | "toml"
            | "pdf"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_relative_subpath() {
        assert_eq!(normalize_relative_subpath(""), Some(vec![]));
        assert_eq!(
            normalize_relative_subpath("apps/utils/file.zip"),
            Some(vec![
                "apps".to_string(),
                "utils".to_string(),
                "file.zip".to_string()
            ])
        );
        assert_eq!(
            normalize_relative_subpath("my%20folder/sub%20dir"),
            Some(vec!["my folder".to_string(), "sub dir".to_string()])
        );
        assert_eq!(normalize_relative_subpath("../secret"), None);
        assert_eq!(normalize_relative_subpath("a/../../b"), None);
        assert_eq!(normalize_relative_subpath("a%2F..%2Fb"), None);
    }

    #[test]
    fn test_encode_url_path() {
        assert_eq!(encode_url_path("my folder/a+b'c.txt"), "my%20folder/a%2Bb%27c.txt");
    }

    #[test]
    fn test_human_readable_size() {
        assert_eq!(human_readable_size(0), "0 B");
        assert_eq!(human_readable_size(512), "512 B");
        assert_eq!(human_readable_size(1024), "1.0 KB");
        assert_eq!(human_readable_size(1536), "1.5 KB");
    }
}
