# Simple File Explorer

Ứng dụng chia sẻ, duyệt, xem trước, tải xuống và upload tệp tin qua mạng nội bộ (LAN) hoặc Internet, được viết bằng **Rust** (`Axum`, `Tokio`, `MiniJinja`) kết hợp giao diện desktop chuẩn **Windows Native UI (Win32 + Common Controls v6)**.

---

## Giao diện ứng dụng

### 1. Server UI (`simple-file-explorer.exe`)
![Server UI](docs/images/server-ui.png)

### 2. Giao diện Web File Explorer
![Web File Explorer](docs/images/web-ui.png)

### 3. Upload Client UI (`upload-client.exe`)
![Upload Client UI](docs/images/client-ui.png)

---

## Tính năng nổi bật

- **Duyệt & quản lý file qua Web:**
  - Hiển thị danh sách thư mục/tệp tin theo dạng bảng, sắp xếp theo **Tên**, **Ngày sửa đổi**, **Loại tệp**, **Kích thước** (thư mục luôn ưu tiên xếp trên).
  - Xem trước trực tiếp nhiều định dạng ngay trên trình duyệt (ảnh, video, âm thanh, văn bản, mã nguồn, PDF) với hỗ trợ **HTTP Range streaming** (tua video/audio mượt mà).
  - Nút **Tải xuống**, **Sao chép link tải**, **Xem trước**, hiển thị tổng dung lượng thư mục gốc và hỗ trợ **Upload nhiều tệp** trực tiếp từ trình duyệt.
  - Hỗ trợ nén phản hồi HTTP (`gzip`/`brotli`/`deflate`), sinh `sitemap.xml` động và chặn truy cập ngoài thư mục chia sẻ (path traversal).
- **Server Desktop UI (`simple-file-explorer.exe`):**
  - Giao diện chuẩn Windows gọn nhẹ, hiển thị trạng thái chạy, địa chỉ truy cập nội bộ & LAN, nhật ký hoạt động (access log + upload log) theo thời gian thực.
  - **Autostart Server:** Tự động bật HTTP server ngay khi mở ứng dụng hoặc ngay khi tích chọn `Autostart Server`.
  - **Khởi động cùng Windows:** Đăng ký/gỡ bỏ tự khởi động trong `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
  - **Minimize khi tắt server (bấm X):** Thu nhỏ cửa sổ xuống **System Tray** (hoặc Taskbar) giữ server tiếp tục chạy nền; hỗ trợ menu chuột phải trên icon khay hệ thống (*Mở giao diện*, *Bật / Tắt Server*, *Thoát hẳn*).
- **Upload Client UI (`upload-client.exe`):**
  - Kéo thả file/thư mục trực tiếp từ Windows Explorer vào cửa sổ (hoặc kéo thả lên file `upload-client.exe`), hoặc chọn qua hộp thoại Windows.
  - Hỗ trợ **nén thư mục thành `*-clientzip.zip`** trước khi gửi để server tự động giải nén tại đích, đổi tên tự động khi trùng file (`_YYYYMMDDHHMMSS`).
  - Hỗ trợ kiểm tra kết nối và lưu địa chỉ server.
- **Tự động cập nhật phiên bản khi build:** Phiên bản định dạng `yy.mmdd.hhMM` được sinh tự động theo thời gian build và nhúng vào tab **Properties → Details** của Windows cùng icon riêng cho Server & Client.

---

## Cài đặt & Triển khai

### Cách 1: Dùng bản đóng gói sẵn (Không cần cài Rust)

Thư mục `release/` được tách thành 2 gói độc lập để copy nguyên thư mục sang máy khác và chạy ngay:

1. **Máy chạy Server:** Copy nguyên thư mục `release/server/` sang máy đích:
   - `simple-file-explorer.exe`
   - `config.toml`
   - `run.bat`
   - `templates/` và `static/` (giao diện web, nằm rời bên ngoài để tùy chỉnh)
   - `robots.txt`
   - Chạy `simple-file-explorer.exe` hoặc `run.bat`. Ở lần chạy đầu tiên, ứng dụng tự tạo thư mục chia sẻ `files/` và `files/Temps/`.

2. **Máy gửi file (Client):** Copy nguyên thư mục `release/client/` sang máy cần gửi file:
   - `upload-client.exe`
   - `client.toml`
   - `upload.bat`
   - Chạy `upload-client.exe` (hoặc `upload.bat`).

> **Lưu ý Windows Firewall:** Nếu máy khác trong mạng LAN không truy cập được vào server, hãy mở cổng tương ứng (mặc định `5006` TCP) trong Windows Defender Firewall trên máy chạy server.

### Cách 2: Biên dịch từ mã nguồn

**Yêu cầu:**
- Đã cài đặt [Rust & Cargo](https://www.rust-lang.org/tools/install).
- Trên Windows: Đã cài Windows SDK (`rc.exe` và MSVC build tools để nhúng icon, manifest và VersionInfo).

**Các bước build:**
```sh
git clone https://github.com/caophuocdanh/Simple-File-Explorer.git
cd Simple-File-Explorer
cargo test
cargo build --release --bins
```
File thực thi sau khi build nằm trong `target/release/simple-file-explorer.exe` và `target/release/upload-client.exe`.

---

## Cấu hình

### 1. Cấu hình Server (`config.toml`)

File `config.toml` nằm cùng thư mục với `simple-file-explorer.exe` (nếu thiếu sẽ tự tạo bản mặc định). Có thể sửa trực tiếp trên Server UI hoặc bằng trình soạn thảo văn bản:

```toml
[server]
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
```

### 2. Cấu hình Client (`client.toml`)

File `client.toml` nằm cùng thư mục với `upload-client.exe`:

```toml
[client]
# Địa chỉ server (IP và port) mà upload-client kết nối tới
server = "http://127.0.0.1:5006"
```

Khi kết nối qua mạng LAN, đổi `127.0.0.1` thành IP LAN của máy chạy server (ví dụ `http://192.168.1.52:5006`) rồi nhấn **Lưu** trên giao diện Client.

### 3. Cấu hình SEO (`robots.txt`)

Nếu chia sẻ công khai qua tên miền/DDNS, bạn có thể sửa URL sitemap trong `robots.txt`:
```txt
User-agent: *
Allow: /

Sitemap: http://your-domain-or-ip:5006/sitemap.xml
```

---

## Hướng dẫn sử dụng

### Server (`simple-file-explorer.exe`)
1. Đặt các tệp và thư mục cần chia sẻ vào thư mục `files/` (hoặc chọn thư mục khác tại mục **Thư mục chia sẻ** trên giao diện).
2. Chạy `simple-file-explorer.exe`:
   - Nếu bật **Autostart Server**, server sẽ tự khởi động ngay lập tức.
   - Nhấn **Mở trình duyệt** để xem giao diện web, hoặc chia sẻ link LAN (hiển thị ngay trên cửa sổ) cho người dùng khác.
   - Bấm nút **X** khi **Minimize khi tắt server** đang bật để thu nhỏ xuống System Tray; bấm **Thoát hẳn** (hoặc chuột phải icon Tray → **Thoát hẳn**) để tắt hoàn toàn server.
3. **Chế độ dòng lệnh (Headless):**
   ```sh
   simple-file-explorer.exe --headless
   simple-file-explorer.exe --headless 8080
   simple-file-explorer.exe --version
   ```

### Giao diện Web
- Mở `http://<IP-Server>:<Port>` trên trình duyệt máy tính hoặc điện thoại.
- Nhấn vào tiêu đề cột (**Name**, **Date modified**, **Type**, **Size**) để đổi thứ tự sắp xếp tăng/giảm dần.
- Các nút thao tác trên từng tệp: **Download** (tải về), **Copy link** (sao chép đường dẫn tải trực tiếp), **View** (xem trước trên tab mới nếu trình duyệt hỗ trợ).
- Nhấn nút **Upload** ở góc trên bên phải để chọn và tải tệp trực tiếp vào thư mục đang xem.

### Upload Client (`upload-client.exe`)
1. Mở `upload-client.exe`, nhập địa chỉ server (ví dụ `http://192.168.1.52:5006`), nhấn **Kiểm tra** và **Lưu**.
2. Chọn đích lưu:
   - **Thư mục Upload (Temps):** lưu vào `upload_dir` cấu hình trên server (mặc định `files/Temps`).
   - **Thư mục chia sẻ chính (Shared):** lưu thẳng vào `shared_dir` (mặc định `files`).
3. Thêm tệp/thư mục bằng cách **kéo thả từ Windows Explorer vào cửa sổ** hoặc nhấn **+ Chọn File...** / **+ Chọn Thư mục...**, sau đó nhấn **Gửi lên Server**.
4. **Chế độ dòng lệnh (CLI):**
   ```sh
   upload-client.exe --cli --server http://192.168.1.52:5006 --zip C:\duong-dan\thu-muc
   upload-client.exe --cli --target shared --dest backups C:\duong-dan\file.zip
   upload-client.exe --help
   ```

---

## Cấu trúc dự án

```text
Simple-File-Explorer/
├── assets/                 # Icon cho Server (server.ico) và Client (client.ico)
├── docs/images/            # Hình ảnh minh họa cho README
├── src/
│   ├── lib.rs              # Cấu hình TOML, xử lý đường dẫn an toàn, Registry autostart
│   ├── server_core.rs      # Lõi HTTP server Axum (duyệt, xem, tải, upload, sitemap)
│   ├── win32_ui.rs         # Tiện ích giao diện Win32 Native & System Tray
│   ├── main.rs             # Giao diện Server UI (simple-file-explorer)
│   └── bin/
│       └── upload_client.rs # Giao diện & CLI Upload Client (upload-client)
├── static/                 # CSS, ảnh tĩnh cho giao diện Web
├── templates/              # Template HTML (index, 403, 404, 500) và sitemap.xml
├── build.rs                # Sinh version theo ngày giờ build, nhúng icon/manifest/VersionInfo
├── Cargo.toml              # Khai báo dependencies và 2 binary
├── config.toml             # Cấu hình mặc định của Server
├── client.toml             # Cấu hình mặc định của Client
├── robots.txt              # Cấu hình robots/sitemap
└── run.bat                 # Script chạy nhanh Server
```
