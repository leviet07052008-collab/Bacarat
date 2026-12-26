mod api;
mod collectors;
mod config;
mod db;
mod ingest;
mod model;
mod roads;

use api::AppState;
use config::Config;
use std::sync::Arc;
use tokio::sync::broadcast;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();

    let args: Vec<String> = std::env::args().collect();
    let cfg_path = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "config.toml".to_string());

    // Không có config.toml vẫn chạy được: dùng mặc định + biến môi trường.
    let cfg = Config::load(&cfg_path)?;

    let db = db::open(&cfg.server.db)?;
    let (tx, _rx) = broadcast::channel::<model::RoundRecord>(4096);

    collectors::spawn_all(&cfg, &db, &tx);

    let state = AppState {
        db,
        cfg: Arc::new(cfg.clone()),
        tx,
    };

    let app = api::router(state);

    let addr = format!("{}:{}", cfg.server.host, cfg.server.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("Baccarat API dang chay tai http://{}/", addr);
    tracing::info!(
        "Nguon Sexy: {} | DB: {} | REST: /api/baccarat, /api/tables, /api/results/:ban, /api/roads/:ban | WS: /api/ws",
        cfg.sexy.url,
        cfg.server.db
    );

    axum::serve(listener, app).await?;
    Ok(())
}
