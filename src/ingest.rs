use crate::db::Db;
use crate::model::{round_from_value, Round, RoundRecord};
use serde_json::Value;
use std::collections::HashMap;
use tokio::sync::broadcast;

/// Chuẩn hoá danh sách value -> Round -> ghi DB -> phát cho WebSocket.
pub fn store_and_publish(
    db: &Db,
    tx: &broadcast::Sender<RoundRecord>,
    table: &str,
    rounds: Vec<Round>,
) -> usize {
    if rounds.is_empty() {
        return 0;
    }
    let inserted = {
        let mut conn = match db.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        match crate::db::insert_rounds(&mut conn, table, &rounds) {
            Ok(v) => v,
            Err(e) => {
                tracing::error!("insert lỗi cho bàn {}: {}", table, e);
                Vec::new()
            }
        }
    };
    let n = inserted.len();
    for rec in inserted {
        let _ = tx.send(rec);
    }
    n
}

pub fn rounds_from_values(
    table: &str,
    items: &[Value],
    fields: &HashMap<String, String>,
    source: &str,
) -> Vec<Round> {
    let mut out = Vec::new();
    for it in items {
        if let Some(r) = round_from_value(it, fields, source) {
            out.push(r);
        }
    }
    let _ = table;
    out
}
