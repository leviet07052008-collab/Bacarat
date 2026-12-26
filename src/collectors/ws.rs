use crate::config::{TableCfg, WsCfg};
use crate::db::Db;
use crate::ingest::{rounds_from_values, store_and_publish};
use crate::model::{extract_list, get_path, RoundRecord};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

pub fn spawn(table: TableCfg, cfg: WsCfg, db: Db, tx: broadcast::Sender<RoundRecord>) {
    tokio::spawn(async move {
        let mut backoff = 1u64;
        loop {
            match run_once(&table, &cfg, &db, &tx).await {
                Ok(()) => {
                    backoff = 1;
                    tracing::info!("bàn {}: websocket đóng, kết nối lại sau 1s", table.code);
                }
                Err(e) => {
                    tracing::warn!("bàn {}: lỗi websocket: {}", table.code, e);
                }
            }
            tokio::time::sleep(Duration::from_secs(backoff)).await;
            backoff = (backoff * 2).min(60);
        }
    });
}

async fn run_once(
    table: &TableCfg,
    cfg: &WsCfg,
    db: &Db,
    tx: &broadcast::Sender<RoundRecord>,
) -> anyhow::Result<()> {
    let mut request = cfg.url.clone().into_client_request()?;
    for (k, v) in &cfg.headers {
        if let Ok(name) = k.parse::<tokio_tungstenite::tungstenite::http::HeaderName>() {
            request.headers_mut().insert(name, v.parse()?);
        }
    }

    let (mut socket, _resp) = tokio_tungstenite::connect_async(request).await?;

    if !cfg.subscribe.trim().is_empty() {
        socket.send(Message::Text(cfg.subscribe.clone())).await?;
    }

    loop {
        let msg = match socket.next().await {
            Some(Ok(m)) => m,
            Some(Err(e)) => return Err(e.into()),
            None => return Ok(()),
        };

        let text = match msg {
            Message::Text(t) => t,
            Message::Binary(b) => String::from_utf8_lossy(&b).to_string(),
            Message::Ping(p) => {
                socket.send(Message::Pong(p)).await?;
                continue;
            }
            Message::Close(_) => return Ok(()),
            _ => continue,
        };

        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let json: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => continue,
        };

        let items = collect_items(&json, &cfg.list_path);
        if items.is_empty() {
            continue;
        }
        let rounds = rounds_from_values(&table.code, &items, &cfg.fields, "ws");
        let n = store_and_publish(db, tx, &table.code, rounds);
        if n > 0 {
            tracing::info!("bàn {}: +{} ván mới (ws)", table.code, n);
        }
    }
}

/// Một message có thể chứa 1 ván hoặc cả mảng ván, hoặc nhiều field con.
fn collect_items(v: &Value, list_path: &str) -> Vec<Value> {
    if !list_path.is_empty() {
        if let Some(t) = get_path(v, list_path) {
            return extract_list(t, "");
        }
    }
    extract_list(v, "")
}
