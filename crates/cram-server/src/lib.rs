//! The CRAM study app server as a library: storage, HTTP API, SSE, omp agents and the embedded UI. The `cram` CLI and
//! the desktop app both run it through [`start`].

mod account;
mod agent;
mod api;
mod app;
mod bundle;
mod chat_images;
mod db;
mod error;
mod flags;
mod folders;
mod guard;
mod habits;
mod hear;
mod lab;
mod learning;
mod levels;
mod links;
mod notes;
mod notes_study;
mod ops;
mod pagemap;
mod photo;
mod platform;
mod priming;
mod quick;
mod rewrite;
mod scheduler;
mod share;
mod share_client;
mod sheet;
mod thumbs;
mod titles;
mod together;
mod transcribe;
mod tts;
mod voice;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;
pub use tokio_util::sync::CancellationToken;

use crate::agent::Agents;
pub use crate::agent::find_omp;
use crate::app::App;
use crate::db::Db;
pub use crate::platform::open_url;
use crate::share::Imports;
use crate::share_client::ShareClient;
use crate::together::{Together, TogetherConfig};

/// The port CRAM listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 7357;

/// How to run the server.
#[derive(Clone, Debug)]
pub struct Config {
    /// Port to listen on; 0 picks a free one.
    pub port: u16,
    /// Address to bind.
    pub listen: IpAddr,
    /// Data directory; `None` is [`default_data_dir`].
    pub data: Option<PathBuf>,
    /// The omp executable; `None` is [`find_omp`] (`OMP_BIN`, else `omp` on PATH).
    pub omp: Option<PathBuf>,
    /// Open the app in the browser once it is listening.
    pub open: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config { port: DEFAULT_PORT, listen: IpAddr::V4(Ipv4Addr::LOCALHOST), data: None, omp: None, open: false }
    }
}

/// `$CRAM_DATA`, else `$XDG_DATA_HOME/cram`, else `~/.local/share/cram`.
pub fn default_data_dir() -> anyhow::Result<PathBuf> {
    if let Some(d) = std::env::var_os("CRAM_DATA").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(d));
    }
    if let Some(d) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(d).join("cram"));
    }
    let home = std::env::home_dir().context("no home folder; pass --data")?;
    Ok(home.join(".local/share/cram"))
}

/// A running server.
pub struct Server {
    addr: SocketAddr,
    task: JoinHandle<anyhow::Result<()>>,
}

impl Server {
    /// The address it listens on (the real port when the config asked for 0).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn url(&self) -> String {
        format!("http://{}/", self.addr)
    }

    /// Waits until the server has stopped (after the shutdown token is cancelled) and every omp child is gone.
    pub async fn finished(self) -> anyhow::Result<()> {
        self.task.await.context("server task")?
    }
}

/// Binds, opens the data dir and database, and serves until `shutdown` is cancelled. Binding comes first, so a
/// port in use fails (with an [`std::io::Error`] of kind `AddrInUse` inside) before anything on disk is touched.
pub async fn start(config: Config, shutdown: CancellationToken) -> anyhow::Result<Server> {
    let addr = SocketAddr::new(config.listen, config.port);
    let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| format!("binding {addr}"))?;
    let addr = listener.local_addr()?;
    let guard = guard::Guard::from_env(addr)?;

    let data = match config.data {
        Some(d) => d,
        None => default_data_dir()?,
    };
    std::fs::create_dir_all(data.join("courses")).with_context(|| format!("creating {}", data.display()))?;
    let data = dunce::canonicalize(&data)?;
    // Import previews never outlive the process.
    let _ = std::fs::remove_dir_all(data.join("imports"));
    let db = Db::open(&data.join("cram.db")).context("opening the database")?;
    db.call(|c| {
        db::reset_chat_statuses(c)?;
        db::fail_orphaned_notes(c)?;
        db::fail_orphaned_voices(c)?;
        db::fail_orphaned_quizzes(c)
    })
    .await
    .map_err(|e| anyhow::anyhow!(e.message))?;
    // Card memories the FSRS-6 scheduler saved are rebuilt from their review logs before anything reads them.
    let rebuilt = db.call(scheduler::rebuild_stale).await.map_err(|e| anyhow::anyhow!(e.message))?;
    if rebuilt > 0 {
        tracing::info!("FSRS-7: rebuilt {rebuilt} card memories from their review logs");
    }

    let (events, _) = broadcast::channel(1024);
    let app = Arc::new(App {
        db,
        events,
        data,
        agents: Agents::new(config.omp.or_else(find_omp)),
        shutdown,
        share: ShareClient::from_env(),
        imports: Imports::default(),
        fitting: Default::default(),
        together: Together::new(TogetherConfig::from_env()),
        auth: Default::default(),
    });

    // PDF sources get their page maps in the background, one book at a time.
    pagemap::soon(&app);
    // Twins queued before a restart are made now.
    levels::kick(&app);

    // Profile listing changes reach the account service in the background, retried until they do.
    tokio::spawn(account::run_listings(Arc::clone(&app)));

    // Detect omp in the background; `/api/agent` waits for the answer. With it, courses named before the short-title
    // rule get their long titles shortened, once.
    {
        let app = Arc::clone(&app);
        tokio::spawn(async move {
            let info = app.agents.info(&app).await;
            if info.available {
                tracing::info!("omp {} ready with {} models", info.version, info.models.len());
                titles::shorten_all(&app).await;
            } else {
                tracing::warn!("agents unavailable: {}", info.error);
            }
        });
    }

    let url = format!("http://{addr}/");
    tracing::info!("CRAM on {url} (data: {})", app.data.display());
    if config.open {
        open_url(&url);
    }

    let task = tokio::spawn(async move {
        axum::serve(listener, api::router(Arc::clone(&app), guard))
            .with_graceful_shutdown(app.shutdown.clone().cancelled_owned())
            .await?;
        app.agents.shutdown().await;
        Ok(())
    });
    Ok(Server { addr, task })
}
