pub mod html;
pub mod http_json;
pub mod sexy;
pub mod ws;

use crate::config::Config;
use crate::db::Db;
use crate::model::RoundRecord;
use tokio::sync::broadcast;

pub fn spawn_all(cfg: &Config, db: &Db, tx: &broadcast::Sender<RoundRecord>) {
    // Nguồn mặc định: sảnh Sexy (tất cả các bàn).
    sexy::spawn(cfg.sexy.clone(), db.clone(), tx.clone());

    for t in &cfg.tables {
        match t.source.as_str() {
            "http" => {
                if let Some(h) = &t.http {
                    http_json::spawn(t.clone(), h.clone(), db.clone(), tx.clone());
                } else {
                    tracing::warn!("bàn {}: source=http nhưng thiếu [tables.http]", t.code);
                }
            }
            "ws" => {
                if let Some(w) = &t.ws {
                    ws::spawn(t.clone(), w.clone(), db.clone(), tx.clone());
                } else {
                    tracing::warn!("bàn {}: source=ws nhưng thiếu [tables.ws]", t.code);
                }
            }
            "html" => {
                if let Some(h) = &t.html {
                    html::spawn(t.clone(), h.clone(), db.clone(), tx.clone());
                } else {
                    tracing::warn!("bàn {}: source=html nhưng thiếu [tables.html]", t.code);
                }
            }
            _ => {} // manual: chỉ nhận qua POST /api/ingest
        }
    }
}
