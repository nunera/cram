//! CRAM desktop: runs the CRAM server in-process and shows one window on it. The UI talks HTTP to the server like
//! it does in a browser, so the webview gets no Tauri IPC permissions at all. The title bar (minimize, maximize,
//! close) is native chrome in CRAM's colours, not drawn by the page: a GTK header bar on Linux (`titlebar.rs`),
//! a transparent title bar on macOS, DWM caption colours on Windows (`caption.rs`).

// A window only: without this, Windows opens a console beside it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod caption;
mod link;
#[cfg(target_os = "linux")]
mod titlebar;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use cram_server::{CancellationToken, Config, DEFAULT_PORT, Server};
use tauri::webview::{NewWindowResponse, PermissionKind, PermissionResponse};
use tauri::window::Color;
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_deep_link::DeepLinkExt;

const WINDOW: &str = "main";
/// Dusk's ground, so the window doesn't flash white before the UI paints.
const GROUND: Color = Color(6, 8, 12, 255);

/// The server the window shows: ours (stopped on exit) or a `cram` that was already running.
struct Backend {
    base: Url,
    shutdown: CancellationToken,
    server: Mutex<Option<Server>>,
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "cram_server=info,cram_desktop=info,warn".into()),
        )
        .init();

    let app = tauri::Builder::default()
        // First, so a second launch hands over its arguments (and any cram:// link) and exits.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| focus(app)))
        .plugin(tauri_plugin_deep_link::init())
        .setup(|app| {
            let backend = start_backend()?;
            let launched_with = app.deep_link().get_current()?.unwrap_or_default();
            let start = launched_with.iter().find_map(|l| link::target(l, &backend.base));
            let start = start.unwrap_or_else(|| backend.base.clone());
            let origin = backend.base.origin();
            let ours = origin.clone();
            app.manage(backend);

            let builder = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::External(start))
                .title("CRAM")
                .inner_size(1280.0, 840.0)
                .min_inner_size(720.0, 520.0)
                .background_color(GROUND)
                .on_navigation(move |url| url.origin() == origin || !open_outside(url))
                .on_new_window(|url, _| {
                    open_outside(&url);
                    NewWindowResponse::Deny
                })
                // New course's voice and the composer's mic record it (`lib/speech/speech.svelte.ts`): CRAM's own
                // pages may, nothing else
                .on_permission_request(move |webview, kind| match kind {
                    PermissionKind::Microphone if webview.url().is_ok_and(|u| u.origin() == ours) => {
                        PermissionResponse::Allow
                    }
                    _ => PermissionResponse::Default,
                })
                // The title bar shows the page's title ("MATH 251 · CRAM"), and so do the taskbar and window switcher.
                .on_document_title_changed(|window, title| {
                    let title = if title.is_empty() { "CRAM".to_owned() } else { title };
                    if let Err(e) = window.set_title(&title) {
                        tracing::warn!("setting the window title: {e}");
                    }
                })
                // Shown below, once its title bar is in place.
                .visible(false);
            // Traffic lights on the ground colour, beside the title.
            #[cfg(target_os = "macos")]
            let builder = builder.title_bar_style(tauri::TitleBarStyle::Transparent);
            // The dark native frame.
            #[cfg(windows)]
            let builder = builder.theme(Some(tauri::Theme::Dark));
            let window = builder.build()?;
            #[cfg(target_os = "linux")]
            {
                if let Err(e) = titlebar::install(&window) {
                    tracing::warn!("title bar: {e}");
                }
                allow_media_stream(&window)?;
            }
            // Windows 11 only; older versions keep the dark frame.
            #[cfg(windows)]
            if let Err(e) = caption::install(&window) {
                tracing::warn!("caption colours: {e}");
            }
            window.show()?;

            // Installed packages (deb, Nix) ship the scheme handler in their .desktop file; an AppImage registers
            // its own path at runtime.
            if std::env::var_os("APPIMAGE").is_some()
                && let Err(e) = app.deep_link().register_all()
            {
                tracing::warn!("registering cram:// links: {e}");
            }
            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for link in event.urls() {
                    open_link(&handle, &link);
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("starting CRAM");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            stop(app);
        }
    });
}

/// A CRAM already answering on the port (a `cram` started from a terminal), else our own server there, else on a
/// free port when something else holds it. The port is `CRAM_PORT`, else 7357; the data dir is `CRAM_DATA`, else
/// the CLI's default.
fn start_backend() -> anyhow::Result<Backend> {
    let shutdown = CancellationToken::new();
    let port = match std::env::var("CRAM_PORT") {
        Ok(p) if !p.is_empty() => p.parse().map_err(|_| anyhow::anyhow!("CRAM_PORT is not a port: {p}"))?,
        _ => DEFAULT_PORT,
    };
    let wanted = SocketAddr::from(([127, 0, 0, 1], port));
    if cram_answers(wanted) {
        tracing::info!("using the CRAM already running on {wanted}");
        return Ok(Backend { base: base_url(wanted)?, shutdown, server: Mutex::new(None) });
    }
    let config = Config { port, omp: omp(), ..Config::default() };
    let server = tauri::async_runtime::block_on(async {
        match cram_server::start(config.clone(), shutdown.clone()).await {
            Err(e) if addr_in_use(&e) => {
                tracing::warn!("port {port} is taken by something else; using a free port");
                cram_server::start(Config { port: 0, ..config }, shutdown.clone()).await
            }
            started => started,
        }
    })?;
    Ok(Backend { base: base_url(server.addr())?, shutdown, server: Mutex::new(Some(server)) })
}

fn base_url(addr: SocketAddr) -> anyhow::Result<Url> {
    Ok(Url::parse(&format!("http://{addr}/"))?)
}

fn addr_in_use(e: &anyhow::Error) -> bool {
    e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse)
}

/// True when `GET /api/agent` at `addr` answers like CRAM.
fn cram_answers(addr: SocketAddr) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    // A freshly started server answers once omp detection is done.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let request =
        format!("GET /api/agent HTTP/1.1\r\nHost: {addr}\r\nAccept: application/json\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut response = Vec::new();
    let _ = stream.take(64 * 1024).read_to_end(&mut response);
    let response = String::from_utf8_lossy(&response);
    response.starts_with("HTTP/1.1 200") && response.contains("\"available\"")
}

/// WebKitGTK keeps `getUserMedia` behind a setting; New course's voice needs it. When it was off, the page reloads
/// so its first document already has the mic.
#[cfg(target_os = "linux")]
fn allow_media_stream(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|webview| {
        use webkit2gtk::{SettingsExt, WebViewExt};
        let view = webview.inner();
        if let Some(settings) = WebViewExt::settings(&view)
            && !settings.enables_media_stream()
        {
            settings.set_enable_media_stream(true);
            view.reload();
        }
    })
}

/// `OMP_BIN` or `omp` on PATH, else the omp bundled next to this executable.
fn omp() -> Option<PathBuf> {
    cram_server::find_omp().or_else(|| {
        let bundled = std::env::current_exe().ok()?.with_file_name(format!("omp{}", std::env::consts::EXE_SUFFIX));
        bundled.is_file().then_some(bundled)
    })
}

/// Web links leave the app for the browser. False when `url` isn't one to hand over.
fn open_outside(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https" | "mailto") {
        return false;
    }
    cram_server::open_url(url.as_str());
    true
}

fn focus(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn open_link(app: &AppHandle, link: &Url) {
    let Some(backend) = app.try_state::<Backend>() else { return };
    let Some(page) = link::target(link, &backend.base) else {
        tracing::warn!("ignoring link {link}");
        return;
    };
    if let Some(window) = app.get_webview_window(WINDOW)
        && let Err(e) = window.navigate(page)
    {
        tracing::warn!("opening {link}: {e}");
    }
    focus(app);
}

/// Stops our server and waits for every omp child to exit.
fn stop(app: &AppHandle) {
    let Some(backend) = app.try_state::<Backend>() else { return };
    backend.shutdown.cancel();
    let server = backend.server.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(server) = server
        && let Err(e) = tauri::async_runtime::block_on(server.finished())
    {
        tracing::warn!("stopping the server: {e}");
    }
}
