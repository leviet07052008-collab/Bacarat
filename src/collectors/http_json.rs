use crate::config::{HttpCfg, TableCfg};
use crate::db::Db;
use crate::ingest::{rounds_from_values, store_and_publish};
use crate::model::{extract_list, RoundRecord};
use serde_json::Value;
use std::time::Duration;
use tokio::sync::broadcast;

pub fn spawn(table: TableCfg, cfg: HttpCfg, db: Db, tx: broadcast::Sender<RoundRecord>) {
    tokio::spawn(async move {
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(cfg.timeout_secs.max(5)))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                tracing::error!("bàn {}: không tạo được HTTP client: {}", table.code, e);
                return;
            }
        };

        let interval = Duration::from_secs(cfg.interval_secs.max(1));
        let mut fails: u32 = 0;

        loop {
            match fetch(&client, &cfg).await {
                Ok(items) => {
                    fails = 0;
                    let rounds = rounds_from_values(&table.code, &items, &cfg.fields, "http");
                    let n = store_and_publish(&db, &tx, &table.code, rounds);
                    if n > 0 {
                        tracing::info!("bàn {}: +{} ván mới", table.code, n);
                    }
                }
                Err(e) => {
                    fails += 1;
                    if fails == 1 || fails % 10 == 0 {
                        tracing::warn!("bàn {}: lỗi lấy dữ liệu ({} lần): {}", table.code, fails, e);
                    }
                }
            }
            tokio::time::sleep(interval).await;
        }
    });
}

async fn fetch(client: &reqwest::Client, cfg: &HttpCfg) -> anyhow::Result<Vec<Value>> {
    let is_post = cfg.method.eq_ignore_ascii_case("POST");
    let mut req = if is_post {
        client.post(&cfg.url)
    } else {
        client.get(&cfg.url)
    };

    for (k, v) in &cfg.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    if let Some(body) = &cfg.body {
        req = req.json(body);
    }

    let resp = req.send().await?.error_for_status()?;
    let v: Value = resp.json().await?;
    Ok(extract_list(&v, &cfg.list_path))
}
