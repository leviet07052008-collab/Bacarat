use crate::config::{HtmlCfg, TableCfg};
use crate::db::Db;
use crate::ingest::store_and_publish;
use crate::model::{Round, RoundRecord};
use regex::Regex;
use std::time::Duration;
use tokio::sync::broadcast;

pub fn spawn(table: TableCfg, cfg: HtmlCfg, db: Db, tx: broadcast::Sender<RoundRecord>) {
    tokio::spawn(async move {
        let re = match Regex::new(&cfg.regex) {
            Ok(r) => r,
            Err(e) => {
                tracing::error!("bàn {}: regex html sai: {}", table.code, e);
                return;
            }
        };
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(cfg.timeout_secs.max(5)))
            .build()
        {
            Ok(c) => c,
            Err(_) => return,
        };
        let interval = Duration::from_secs(cfg.interval_secs.max(1));

        loop {
            match fetch_html(&client, &cfg).await {
                Ok(body) => {
                    let mut rounds = Vec::new();
                    for (i, caps) in re.captures_iter(&body).enumerate() {
                        let g = |name: &str| caps.name(name).map(|m| m.as_str().trim().to_string());
                        let mut r = Round::default();
                        r.source = Some("html".to_string());
                        r.round_id = g("round_id").or_else(|| g("id"));
                        r.result = g("result");
                        r.player_score = g("player_score").and_then(|s| s.parse().ok());
                        r.banker_score = g("banker_score").and_then(|s| s.parse().ok());
                        r.shoe = g("shoe").and_then(|s| s.parse().ok());
                        r.round_no = g("round_no").and_then(|s| s.parse().ok());
                        r.created_at = g("created_at").or_else(|| g("time"));

                        if r.result.is_none() && !cfg.result_cycle.is_empty() {
                            r.result = Some(cfg.result_cycle[i % cfg.result_cycle.len()].clone());
                        }
                        if r.result.is_some() || r.player_score.is_some() {
                            rounds.push(r);
                        }
                    }
                    let n = store_and_publish(&db, &tx, &table.code, rounds);
                    if n > 0 {
                        tracing::info!("bàn {}: +{} ván mới (html)", table.code, n);
                    }
                }
                Err(e) => {
                    tracing::warn!("bàn {}: lỗi lấy html: {}", table.code, e);
                }
            }
            tokio::time::sleep(interval).await;
        }
    });
}

async fn fetch_html(client: &reqwest::Client, cfg: &HtmlCfg) -> anyhow::Result<String> {
    let mut req = client.get(&cfg.url);
    for (k, v) in &cfg.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let resp = req.send().await?.error_for_status()?;
    Ok(resp.text().await?)
}
