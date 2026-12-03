use crate::{
    encode_url_path, format_local_date, format_local_datetime, get_directory_size,
    get_icon_for_filename, human_readable_size, is_viewable_extension,
    normalize_relative_subpath, resolve_safe_path, system_time_to_secs, AppConfig,
};
use axum::{
    extract::{ConnectInfo, DefaultBodyLimit, Multipart, Path as AxumPath, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::Local;
use minijinja::{path_loader, Environment};
use serde::Serialize;
use std::{
    cmp::Ordering,
    fs::File,
    io::{self, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering},
        mpsc::Sender,
        Arc,
    },
    thread::JoinHandle,
    time::SystemTime,
};
use tokio::sync::oneshot;
use tower::ServiceExt;
use tower_http::{
    compression::CompressionLayer,
    services::{ServeDir, ServeFile},
};
use walkdir::WalkDir;

static UPLOAD_SEQ: AtomicU64 = AtomicU64::new(1);

pub struct ServerHandle {
    shutdown_tx: Option<oneshot::Sender<()>>,
    join_handle: Option<JoinHandle<()>>,
    running: Arc<AtomicBool>,
    pub bind_addr: String,
    pub port: u16,
    pub shared_dir: PathBuf,
    pub upload_dir: PathBuf,
}

impl ServerHandle {
    pub fn is_running(&self) -> bool {
        self.running.load(AtomicOrdering::Relaxed)
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(jh) = self.join_handle.take() {
            let _ = jh.join();
        }
        self.running.store(false, AtomicOrdering::Relaxed);
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Clone)]
struct AppState {
    shared_dir: PathBuf,
    upload_dir: PathBuf,
    jinja: Arc<Environment<'static>>,
    port: u16,
    robots_file: PathBuf,
    logger: LogSink,
}

#[derive(Clone)]
struct LogSink {
    tx: Sender<String>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl LogSink {
    fn log(&self, level: &str, msg: impl std::fmt::Display) {
        let ts = Local::now().format("%H:%M:%S");
        let line = format!("[{}] [{}] {}", ts, level, msg);
        let _ = self.tx.send(line);
        if let Some(wake) = &self.wake {
            wake();
        }
    }
}

#[derive(serde::Deserialize)]
struct ListQuery {
    sort: Option<String>,
    order: Option<String>,
}

#[derive(Serialize)]
struct FileItem {
    is_dir: bool,
    is_viewable: bool,
    icon: &'static str,
    name: String,
    created: String,
    #[serde(rename = "type")]
    file_type: String,
    size: String,
    raw_size: i64,
    raw_date: f64,
    nav_url: String,
    download_url: String,
    download_external_url: String,
    view_url: String,
}

#[derive(Serialize)]
struct Breadcrumb {
    name: String,
    url: String,
}

#[derive(Serialize)]
struct SortUrls {
    name: String,
    date: String,
    #[serde(rename = "type")]
    file_type: String,
    size: String,
}

#[derive(Serialize)]
struct IndexContext {
    items: Vec<FileItem>,
    current_path: String,
    has_current_path: bool,
    parent_url: String,
    breadcrumbs: Vec<Breadcrumb>,
    sort_by: String,
    sort_order: String,
    sort_urls: SortUrls,
    total_size: String,
    request_url: String,
    static_css_url: String,
    static_image_url: String,
    static_icon_url: String,
}

#[derive(Serialize)]
struct SitemapPage {
    loc: String,
    lastmod: String,
    changefreq: &'static str,
    priority: &'static str,
}

#[derive(Serialize)]
struct UploadSuccess {
    message: String,
}

#[derive(Serialize)]
struct UploadError {
    error: String,
}

pub fn resolve_configured_dir(app_root: &Path, configured: &str) -> PathBuf {
    let p = Path::new(configured);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        app_root.join(p)
    }
}

fn ensure_dir_exists(dir: &Path, label: &str) -> Result<(), String> {
    if !dir.exists() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Không thể tạo thư mục {} '{}': {}", label, dir.display(), e))?;
    } else if !dir.is_dir() {
        return Err(format!(
            "Đường dẫn '{}' tồn tại nhưng không phải là thư mục.",
            dir.display()
        ));
    }
    Ok(())
}

pub fn start_http_server(
    config: &AppConfig,
    app_root: &Path,
    port_override: Option<u16>,
    log_tx: Sender<String>,
    wake_cb: Option<Arc<dyn Fn() + Send + Sync>>,
) -> Result<ServerHandle, String> {
    let shared_dir = resolve_configured_dir(app_root, &config.storage.shared_dir);
    let upload_dir = resolve_configured_dir(app_root, &config.storage.upload_dir);

    ensure_dir_exists(&shared_dir, "chia sẻ")?;
    ensure_dir_exists(&upload_dir, "upload")?;

    let port = port_override.unwrap_or(config.server.port);
    let bind_addr = format!("{}:{}", config.server.host, port);

    let mut jinja = Environment::new();
    jinja.set_loader(path_loader(app_root.join("templates")));

    let logger = LogSink {
        tx: log_tx,
        wake: wake_cb,
    };

    let state = AppState {
        shared_dir: shared_dir.clone(),
        upload_dir: upload_dir.clone(),
        jinja: Arc::new(jinja),
        port,
        robots_file: app_root.join("robots.txt"),
        logger: logger.clone(),
    };

    let static_dir = app_root.join("static");
    let (startup_tx, startup_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let running = Arc::new(AtomicBool::new(true));
    let running_clone = running.clone();
    let bind_addr_clone = bind_addr.clone();
    let shared_for_log = shared_dir.clone();
    let upload_for_log = upload_dir.clone();

    let join_handle = std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                running_clone.store(false, AtomicOrdering::Relaxed);
                let _ = startup_tx.send(Err(format!("Không thể tạo Tokio runtime: {}", e)));
                return;
            }
        };

        rt.block_on(async move {
            let listener = match tokio::net::TcpListener::bind(&bind_addr_clone).await {
                Ok(l) => l,
                Err(e) => {
                    running_clone.store(false, AtomicOrdering::Relaxed);
                    let _ = startup_tx.send(Err(format!(
                        "Không thể mở {}: {}",
                        bind_addr_clone, e
                    )));
                    return;
                }
            };

            let _ = startup_tx.send(Ok(()));
            logger.log("INFO", format!("Server đang chạy tại http://{}", bind_addr_clone));
            logger.log("INFO", format!("Thư mục chia sẻ: {}", shared_for_log.display()));
            logger.log("INFO", format!("Thư mục upload: {}", upload_for_log.display()));

            let app = Router::new()
                .route("/robots.txt", get(serve_robots))
                .route("/sitemap.xml", get(sitemap))
                .route(
                    "/upload",
                    post(upload_file).layer(DefaultBodyLimit::disable()),
                )
                .route("/view/{*filepath}", get(view_file))
                .route("/download/{*filepath}", get(download_file))
                .nest_service("/static", ServeDir::new(static_dir))
                .route("/", get(list_root))
                .route("/{*subpath}", get(list_subpath))
                .fallback(handle_404)
                .layer(CompressionLayer::new())
                .layer(middleware::from_fn_with_state(
                    logger.clone(),
                    access_log_middleware,
                ))
                .with_state(state);

            let serve_res = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async {
                let _ = shutdown_rx.await;
            })
            .await;

            if let Err(e) = serve_res {
                logger.log("ERROR", format!("Lỗi server: {}", e));
            } else {
                logger.log("INFO", "Server đã dừng.");
            }
            running_clone.store(false, AtomicOrdering::Relaxed);
        });
    });

    match startup_rx.recv() {
        Ok(Ok(())) => Ok(ServerHandle {
            shutdown_tx: Some(shutdown_tx),
            join_handle: Some(join_handle),
            running,
            bind_addr,
            port,
            shared_dir,
            upload_dir,
        }),
        Ok(Err(e)) => {
            let _ = join_handle.join();
            Err(e)
        }
        Err(e) => {
            let _ = join_handle.join();
            Err(format!("Lỗi khởi động server: {}", e))
        }
    }
}

async fn access_log_middleware(
    State(logger): State<LogSink>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_string();
    if !path.starts_with("/static/") {
        logger.log(
            "INFO",
            format!("{} - \"{} {}\"", addr.ip(), request.method(), path),
        );
    }
    next.run(request).await
}

fn json_upload_error(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(UploadError { error: msg.into() })).into_response()
}

fn extract_base_url(headers: &HeaderMap, port: u16) -> String {
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http");
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("localhost:{}", port));
    format!("{}://{}", proto, host)
}

fn render_error(state: &AppState, status: StatusCode) -> Response {
    let template_name = match status {
        StatusCode::FORBIDDEN => "403.html",
        StatusCode::NOT_FOUND => "404.html",
        _ => "500.html",
    };

    let ctx = minijinja::context! {
        static_css_url => "/static/style.css",
        home_url => "/",
    };

    match state.jinja.get_template(template_name) {
        Ok(tmpl) => match tmpl.render(ctx) {
            Ok(html) => (status, Html(html)).into_response(),
            Err(e) => {
                state
                    .logger
                    .log("ERROR", format!("Error rendering {}: {}", template_name, e));
                (status, Html(format!("<h1>{}</h1>", status.as_u16()))).into_response()
            }
        },
        Err(e) => {
            state
                .logger
                .log("ERROR", format!("Error loading {}: {}", template_name, e));
            (status, Html(format!("<h1>{}</h1>", status.as_u16()))).into_response()
        }
    }
}

async fn handle_404(State(state): State<AppState>, request: Request) -> Response {
    state
        .logger
        .log("WARN", format!("404 Not Found: {}", request.uri().path()));
    render_error(&state, StatusCode::NOT_FOUND)
}

async fn serve_robots(State(state): State<AppState>) -> Response {
    let robots_path = &state.robots_file;
    if robots_path.is_file() {
        match tokio::fs::read_to_string(robots_path).await {
            Ok(content) => (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                content,
            )
                .into_response(),
            Err(_) => render_error(&state, StatusCode::INTERNAL_SERVER_ERROR),
        }
    } else {
        render_error(&state, StatusCode::NOT_FOUND)
    }
}

async fn upload_file(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    mut multipart: Multipart,
) -> Response {
    let pid = std::process::id();
    state
        .logger
        .log("UPLOAD", format!("Nhận yêu cầu upload từ {}", addr.ip()));

    let mut relative_path = String::new();
    let mut target_mode = String::new();
    let mut original_filename: Option<String> = None;
    let mut temp_path: Option<PathBuf> = None;

    loop {
        let field = match multipart.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => {
                if let Some(tmp) = temp_path {
                    let _ = std::fs::remove_file(tmp);
                }
                return json_upload_error(
                    StatusCode::BAD_REQUEST,
                    format!("Invalid multipart payload: {}", e),
                );
            }
        };

        let field_name = field.name().unwrap_or_default().to_string();
        if field_name == "relative_path" {
            relative_path = field.text().await.unwrap_or_default();
        } else if field_name == "target" {
            target_mode = field.text().await.unwrap_or_default();
        } else if field_name == "file" {
            let fname = field.file_name().unwrap_or_default().to_string();
            original_filename = Some(fname.clone());
            if fname.is_empty() {
                continue;
            }

            let seq = UPLOAD_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
            let tmp = state.upload_dir.join(format!(".upload_tmp_{}_{}", pid, seq));
            let mut tmp_file = match File::create(&tmp) {
                Ok(f) => f,
                Err(e) => {
                    return json_upload_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Failed to create temporary upload file: {}", e),
                    );
                }
            };

            let mut field = field;
            while let Ok(Some(chunk)) = field.chunk().await {
                if let Err(e) = tmp_file.write_all(&chunk) {
                    drop(tmp_file);
                    let _ = std::fs::remove_file(&tmp);
                    return json_upload_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Failed to write uploaded chunk: {}", e),
                    );
                }
            }
            temp_path = Some(tmp);
        }
    }

    let Some(raw_filename) = original_filename else {
        if let Some(tmp) = temp_path {
            let _ = std::fs::remove_file(tmp);
        }
        return json_upload_error(StatusCode::BAD_REQUEST, "No file part in the request");
    };

    let clean_filename = Path::new(&raw_filename)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();

    if clean_filename.is_empty() {
        if let Some(tmp) = temp_path {
            let _ = std::fs::remove_file(tmp);
        }
        return json_upload_error(StatusCode::BAD_REQUEST, "No selected file");
    }

    let Some(tmp_file_path) = temp_path else {
        return json_upload_error(StatusCode::BAD_REQUEST, "No selected file");
    };

    let base_dest = if target_mode == "shared" {
        &state.shared_dir
    } else {
        &state.upload_dir
    };

    let rel_parent = Path::new(&relative_path)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    let Some(target_dir) = resolve_safe_path(base_dest, &rel_parent) else {
        let _ = std::fs::remove_file(&tmp_file_path);
        return json_upload_error(StatusCode::BAD_REQUEST, "Invalid relative_path");
    };

    if !target_dir.exists() {
        if let Err(e) = std::fs::create_dir_all(&target_dir) {
            let _ = std::fs::remove_file(&tmp_file_path);
            return json_upload_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to create target directory: {}", e),
            );
        }
    }

    let stem = Path::new(&clean_filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&clean_filename);
    let ext = Path::new(&clean_filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e))
        .unwrap_or_default();

    let mut new_filename = clean_filename.clone();
    let mut filepath = target_dir.join(&new_filename);

    if filepath.exists() {
        let timestamp = Local::now().format("_%Y%m%d%H%M%S");
        new_filename = format!("{}{}{}", stem, timestamp, ext);
        filepath = target_dir.join(&new_filename);
        state.logger.log(
            "UPLOAD",
            format!("File trùng tên, đổi thành: {}", new_filename),
        );
    }

    if let Err(e) = std::fs::rename(&tmp_file_path, &filepath) {
        if let Err(copy_err) = std::fs::copy(&tmp_file_path, &filepath) {
            let _ = std::fs::remove_file(&tmp_file_path);
            return json_upload_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to save uploaded file: {} / {}", e, copy_err),
            );
        }
        let _ = std::fs::remove_file(&tmp_file_path);
    }

    state
        .logger
        .log("UPLOAD", format!("Đã lưu: {}", filepath.display()));

    if new_filename.ends_with("-clientzip.zip") {
        let filepath_clone = filepath.clone();
        let target_dir_clone = target_dir.clone();
        let unzip_res = tokio::task::spawn_blocking(move || {
            extract_zip_safely(&filepath_clone, &target_dir_clone)
        })
        .await;

        match unzip_res {
            Ok(Ok(())) => {
                let _ = std::fs::remove_file(&filepath);
                state.logger.log(
                    "UPLOAD",
                    format!("Đã giải nén {} vào {}", new_filename, target_dir.display()),
                );
                (
                    StatusCode::OK,
                    Json(UploadSuccess {
                        message: format!(
                            "[server respond..] {} unzipped successfully to {}",
                            new_filename,
                            target_dir.display()
                        ),
                    }),
                )
                    .into_response()
            }
            Ok(Err(e)) => {
                state
                    .logger
                    .log("ERROR", format!("Lỗi giải nén {}: {}", new_filename, e));
                json_upload_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Error unzipping file {}: {}", new_filename, e),
                )
            }
            Err(e) => json_upload_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Error unzipping file {}: {}", new_filename, e),
            ),
        }
    } else {
        (
            StatusCode::OK,
            Json(UploadSuccess {
                message: format!(
                    "[server respond..] {} uploaded successfully to {}",
                    new_filename, relative_path
                ),
            }),
        )
            .into_response()
    }
}

fn extract_zip_safely(zip_path: &Path, dest_dir: &Path) -> io::Result<()> {
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| io::Error::other(e.to_string()))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| io::Error::other(e.to_string()))?;

        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };

        let out_path = dest_dir.join(rel_path);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                if !parent.exists() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            let mut outfile = File::create(&out_path)?;
            io::copy(&mut entry, &mut outfile)?;
        }
    }

    Ok(())
}

async fn list_root(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Response {
    list_directory_inner(state, headers, String::new(), query).await
}

async fn list_subpath(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(subpath): AxumPath<String>,
    Query(query): Query<ListQuery>,
) -> Response {
    list_directory_inner(state, headers, subpath, query).await
}

async fn list_directory_inner(
    state: AppState,
    headers: HeaderMap,
    raw_subpath: String,
    query: ListQuery,
) -> Response {
    let Some(segments) = normalize_relative_subpath(&raw_subpath) else {
        state
            .logger
            .log("WARN", format!("Path traversal blocked: '{}'", raw_subpath));
        return render_error(&state, StatusCode::NOT_FOUND);
    };

    let normalized_subpath = segments.join("/");
    let Some(requested_path) = resolve_safe_path(&state.shared_dir, &normalized_subpath) else {
        return render_error(&state, StatusCode::NOT_FOUND);
    };

    if !requested_path.exists() || !requested_path.is_dir() {
        return render_error(&state, StatusCode::NOT_FOUND);
    }

    let sort_by = match query.sort.as_deref() {
        Some("date") => "date",
        Some("type") => "type",
        Some("size") => "size",
        _ => "name",
    }
    .to_string();

    let sort_order = match query.order.as_deref() {
        Some("desc") => "desc",
        _ => "asc",
    }
    .to_string();

    let base_url = extract_base_url(&headers, state.port);
    let shared_dir_clone = state.shared_dir.clone();
    let requested_path_clone = requested_path.clone();
    let current_path_clone = normalized_subpath.clone();
    let sort_by_clone = sort_by.clone();
    let sort_order_clone = sort_order.clone();
    let base_url_clone = base_url.clone();

    let scan_result = tokio::task::spawn_blocking(move || {
        collect_directory_items(
            &shared_dir_clone,
            &requested_path_clone,
            &current_path_clone,
            &sort_by_clone,
            &sort_order_clone,
            &base_url_clone,
        )
    })
    .await;

    let (items, total_size_bytes) = match scan_result {
        Ok(Ok(data)) => data,
        Ok(Err(e)) => {
            state
                .logger
                .log("ERROR", format!("Internal error in list_directory: {}", e));
            return render_error(&state, StatusCode::INTERNAL_SERVER_ERROR);
        }
        Err(e) => {
            state
                .logger
                .log("ERROR", format!("Join error in list_directory: {}", e));
            return render_error(&state, StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    let parent_url = if segments.len() <= 1 {
        "/".to_string()
    } else {
        let parent_rel = segments[..segments.len() - 1].join("/");
        format!("/{}", encode_url_path(&parent_rel))
    };

    let mut breadcrumbs = Vec::with_capacity(segments.len());
    let mut acc = String::new();
    for seg in &segments {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(seg);
        breadcrumbs.push(Breadcrumb {
            name: seg.clone(),
            url: format!("/{}", encode_url_path(&acc)),
        });
    }

    let base_list_url = if normalized_subpath.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", encode_url_path(&normalized_subpath))
    };

    let make_sort_url = |key: &str| {
        let next_order = if sort_by == key && sort_order == "asc" {
            "desc"
        } else {
            "asc"
        };
        format!("{}?sort={}&order={}", base_list_url, key, next_order)
    };

    let sort_urls = SortUrls {
        name: make_sort_url("name"),
        date: make_sort_url("date"),
        file_type: make_sort_url("type"),
        size: make_sort_url("size"),
    };

    let request_url = if normalized_subpath.is_empty() {
        format!("{}/", base_url)
    } else {
        format!("{}/{}", base_url, encode_url_path(&normalized_subpath))
    };

    let ctx = IndexContext {
        items,
        has_current_path: !normalized_subpath.is_empty(),
        current_path: normalized_subpath,
        parent_url,
        breadcrumbs,
        sort_by,
        sort_order,
        sort_urls,
        total_size: human_readable_size(total_size_bytes),
        request_url,
        static_css_url: "/static/style.css".to_string(),
        static_image_url: format!("{}/static/2882550.jpg", base_url),
        static_icon_url: "/static/2882550.jpg".to_string(),
    };

    match state.jinja.get_template("index.html") {
        Ok(tmpl) => match tmpl.render(&ctx) {
            Ok(html) => (StatusCode::OK, Html(html)).into_response(),
            Err(e) => {
                state
                    .logger
                    .log("ERROR", format!("Template render error: {}", e));
                render_error(&state, StatusCode::INTERNAL_SERVER_ERROR)
            }
        },
        Err(e) => {
            state
                .logger
                .log("ERROR", format!("Template load error: {}", e));
            render_error(&state, StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

fn collect_directory_items(
    shared_dir: &Path,
    requested_path: &Path,
    current_path: &str,
    sort_by: &str,
    sort_order: &str,
    base_url: &str,
) -> std::io::Result<(Vec<FileItem>, u64)> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();

    for entry_res in std::fs::read_dir(requested_path)? {
        let entry = match entry_res {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        let meta = match std::fs::metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };

        let name = entry.file_name().to_string_lossy().to_string();
        let rel_path = if current_path.is_empty() {
            name.clone()
        } else {
            format!("{}/{}", current_path, name)
        };
        let encoded_rel = encode_url_path(&rel_path);

        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let created = format_local_datetime(modified);
        let raw_date = system_time_to_secs(modified);

        if meta.is_dir() {
            dirs.push(FileItem {
                is_dir: true,
                is_viewable: false,
                icon: "fas fa-folder",
                name,
                created,
                file_type: "File Folder".to_string(),
                size: "-".to_string(),
                raw_size: -1,
                raw_date,
                nav_url: format!("/{}", encoded_rel),
                download_url: String::new(),
                download_external_url: String::new(),
                view_url: String::new(),
            });
        } else if meta.is_file() {
            let ext_lower = Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();

            let file_type = if ext_lower.is_empty() {
                "File".to_string()
            } else {
                format!("{} File", ext_lower.to_ascii_uppercase())
            };

            let is_viewable = is_viewable_extension(&ext_lower);
            let len = meta.len();
            let download_url = format!("/download/{}", encoded_rel);
            let download_external_url = format!("{}{}", base_url, download_url);
            let view_url = format!("/view/{}", encoded_rel);

            files.push(FileItem {
                is_dir: false,
                is_viewable,
                icon: get_icon_for_filename(&name),
                name,
                created,
                file_type,
                size: human_readable_size(len),
                raw_size: len as i64,
                raw_date,
                nav_url: String::new(),
                download_url,
                download_external_url,
                view_url,
            });
        }
    }

    let desc = sort_order == "desc";
    let comparator = |a: &FileItem, b: &FileItem| -> Ordering {
        let ord = match sort_by {
            "date" => a
                .raw_date
                .partial_cmp(&b.raw_date)
                .unwrap_or(Ordering::Equal),
            "type" => a
                .file_type
                .to_lowercase()
                .cmp(&b.file_type.to_lowercase()),
            "size" => a.raw_size.cmp(&b.raw_size),
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        };
        if desc {
            ord.reverse()
        } else {
            ord
        }
    };

    dirs.sort_by(comparator);
    files.sort_by(comparator);
    dirs.extend(files);

    let total_size_bytes = get_directory_size(shared_dir);
    Ok((dirs, total_size_bytes))
}

async fn view_file(
    State(state): State<AppState>,
    AxumPath(filepath): AxumPath<String>,
    request: Request,
) -> Response {
    serve_shared_file(state, filepath, request, false).await
}

async fn download_file(
    State(state): State<AppState>,
    AxumPath(filepath): AxumPath<String>,
    request: Request,
) -> Response {
    serve_shared_file(state, filepath, request, true).await
}

async fn serve_shared_file(
    state: AppState,
    filepath: String,
    request: Request,
    as_attachment: bool,
) -> Response {
    let Some(resolved_path) = resolve_safe_path(&state.shared_dir, &filepath) else {
        return render_error(&state, StatusCode::NOT_FOUND);
    };

    if !resolved_path.exists() || !resolved_path.is_file() {
        return render_error(&state, StatusCode::NOT_FOUND);
    }

    let filename = resolved_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();

    let mime = mime_guess::from_path(&resolved_path).first_or_octet_stream();

    let mut response = match ServeFile::new_with_mime(&resolved_path, &mime)
        .oneshot(request)
        .await
    {
        Ok(res) => res.into_response(),
        Err(e) => {
            state.logger.log(
                "ERROR",
                format!("Error serving file {}: {}", resolved_path.display(), e),
            );
            return render_error(&state, StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    let disposition_kind = if as_attachment {
        "attachment"
    } else {
        "inline"
    };
    let encoded_name = encode_url_path(&filename);
    let safe_ascii = filename.replace('"', "_");
    let disposition = format!(
        "{}; filename=\"{}\"; filename*=UTF-8''{}",
        disposition_kind, safe_ascii, encoded_name
    );

    if let Ok(val) = HeaderValue::from_str(&disposition) {
        response.headers_mut().insert(header::CONTENT_DISPOSITION, val);
    }

    response
}

async fn sitemap(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let base_url = extract_base_url(&headers, state.port);
    let shared_dir = state.shared_dir.clone();

    let pages = tokio::task::spawn_blocking(move || {
        let mut pages = Vec::new();
        pages.push(SitemapPage {
            loc: format!("{}/", base_url),
            lastmod: format_local_date(SystemTime::now()),
            changefreq: "daily",
            priority: "1.0",
        });

        for entry in WalkDir::new(&shared_dir)
            .follow_links(false)
            .into_iter()
            .flatten()
        {
            if entry.depth() == 0 || !entry.file_type().is_dir() {
                continue;
            }
            if let Ok(rel) = entry.path().strip_prefix(&shared_dir) {
                let rel_str = rel
                    .components()
                    .filter_map(|c| c.as_os_str().to_str())
                    .collect::<Vec<_>>()
                    .join("/");
                if rel_str.is_empty() {
                    continue;
                }
                let lastmod = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(format_local_date)
                    .unwrap_or_else(|| format_local_date(SystemTime::now()));

                pages.push(SitemapPage {
                    loc: format!("{}/{}", base_url, encode_url_path(&rel_str)),
                    lastmod,
                    changefreq: "weekly",
                    priority: "0.8",
                });
            }
        }
        pages
    })
    .await;

    let pages = match pages {
        Ok(p) => p,
        Err(e) => {
            state
                .logger
                .log("ERROR", format!("Error generating sitemap: {}", e));
            return render_error(&state, StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    match state.jinja.get_template("sitemap.xml") {
        Ok(tmpl) => match tmpl.render(minijinja::context! { pages => pages }) {
            Ok(xml) => (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "application/xml; charset=utf-8")],
                xml,
            )
                .into_response(),
            Err(e) => {
                state
                    .logger
                    .log("ERROR", format!("Error rendering sitemap.xml: {}", e));
                render_error(&state, StatusCode::INTERNAL_SERVER_ERROR)
            }
        },
        Err(e) => {
            state
                .logger
                .log("ERROR", format!("Error loading sitemap.xml: {}", e));
            render_error(&state, StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}
