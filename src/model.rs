use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// Một ván thô (trước khi ghi vào DB).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Round {
    pub round_id: Option<String>,
    pub shoe: Option<i64>,
    pub round_no: Option<i64>,
    pub result: Option<String>,
    pub player_score: Option<i32>,
    pub banker_score: Option<i32>,
    pub player_pair: bool,
    pub banker_pair: bool,
    pub natural: bool,
    pub player_cards: Option<Value>,
    pub banker_cards: Option<Value>,
    pub created_at: Option<String>,
    pub source: Option<String>,
}

/// Một ván đã lưu trong DB.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoundRecord {
    pub id: i64,
    pub table: String,
    pub round_id: String,
    pub shoe: Option<i64>,
    pub round_no: Option<i64>,
    pub result: String,
    pub player_score: Option<i32>,
    pub banker_score: Option<i32>,
    pub player_pair: bool,
    pub banker_pair: bool,
    pub natural: bool,
    pub player_cards: Option<Value>,
    pub banker_cards: Option<Value>,
    pub source: Option<String>,
    pub created_at: String,
    pub ingested_at: String,
}

pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Chuẩn hoá kết quả về P / B / T.
pub fn normalize_result(s: &str) -> Option<String> {
    let t = s.trim().to_uppercase();
    let t = t.replace([' ', '_'], "");
    let r = match t.as_str() {
        "P" | "PLAYER" | "1" | "CON" | "NHACON" | "NHÀCON" | "闲" | "閒" | "閒家" | "闲家" => "P",
        "B" | "BANKER" | "2" | "CAI" | "NHACAI" | "NHÀCÁI" | "庄" | "莊" | "庄家" | "莊家" => "B",
        "T" | "TIE" | "0" | "3" | "DRAW" | "HOA" | "HÒA" | "和" | "和局" => "T",
        _ => return None,
    };
    Some(r.to_string())
}

impl Round {
    /// Kết quả cuối cùng dùng để ghi DB. Nếu nguồn không có field result
    /// thì suy ra từ điểm.
    pub fn resolved_result(&self) -> Option<String> {
        if let Some(r) = &self.result {
            if let Some(n) = normalize_result(r) {
                return Some(n);
            }
        }
        match (self.player_score, self.banker_score) {
            (Some(p), Some(b)) if p > b => Some("P".into()),
            (Some(p), Some(b)) if b > p => Some("B".into()),
            (Some(_), Some(_)) => Some("T".into()),
            _ => None,
        }
    }

    pub fn effective_round_id(&self) -> String {
        if let Some(id) = &self.round_id {
            let id = id.trim();
            if !id.is_empty() {
                return id.to_string();
            }
        }
        // Không có id từ nguồn -> dựng id ổn định từ nội dung để khử trùng lặp.
        let cards = |v: &Option<Value>| match v {
            Some(x) => serde_json::to_string(x).unwrap_or_default(),
            None => String::new(),
        };
        format!(
            "auto:{}:{}:{}:{}:{}:{}",
            self.created_at.clone().unwrap_or_default(),
            self.resolved_result().unwrap_or_default(),
            self.player_score.map(|x| x.to_string()).unwrap_or_default(),
            self.banker_score.map(|x| x.to_string()).unwrap_or_default(),
            cards(&self.player_cards),
            cards(&self.banker_cards),
        )
    }
}

/// Đi theo đường dẫn kiểu "a.b.0.c" trên JSON.
pub fn get_path<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() || path == "." {
        return Some(v);
    }
    let mut cur = v;
    for part in path.split('.') {
        if part.is_empty() {
            continue;
        }
        cur = match cur {
            Value::Object(m) => m.get(part)?,
            Value::Array(a) => {
                let i: usize = part.parse().ok()?;
                a.get(i)?
            }
            _ => return None,
        };
    }
    Some(cur)
}

fn val_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn val_to_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f as i64),
        Value::Bool(b) => Some(if *b { 1 } else { 0 }),
        _ => None,
    }
}

fn val_to_bool(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
        Value::String(s) => {
            let t = s.trim().to_lowercase();
            matches!(t.as_str(), "true" | "1" | "yes" | "y" | "pair" | "natural")
        }
        _ => false,
    }
}

fn pick_val(item: &Value, fields: &HashMap<String, String>, key: &str, candidates: &[&str]) -> Option<Value> {
    if let Some(p) = fields.get(key) {
        return get_path(item, p).cloned();
    }
    for c in candidates {
        if let Some(v) = item.get(*c) {
            if !v.is_null() {
                return Some(v.clone());
            }
        }
    }
    None
}

fn pick_string(item: &Value, fields: &HashMap<String, String>, key: &str, candidates: &[&str]) -> Option<String> {
    pick_val(item, fields, key, candidates).map(|v| val_to_string(&v)).filter(|s| !s.is_empty())
}

fn pick_i64(item: &Value, fields: &HashMap<String, String>, key: &str, candidates: &[&str]) -> Option<i64> {
    pick_val(item, fields, key, candidates).and_then(|v| val_to_i64(&v))
}

fn pick_bool(item: &Value, fields: &HashMap<String, String>, key: &str, candidates: &[&str]) -> Option<bool> {
    pick_val(item, fields, key, candidates).map(|v| val_to_bool(&v))
}

fn pick_value(item: &Value, fields: &HashMap<String, String>, key: &str, candidates: &[&str]) -> Option<Value> {
    pick_val(item, fields, key, candidates)
}

/// Map một object JSON bất kỳ -> Round, dùng bảng ánh xạ field (nếu có).
pub fn round_from_value(item: &Value, fields: &HashMap<String, String>, source: &str) -> Option<Round> {
    if !item.is_object() {
        return None;
    }

    let mut r = Round::default();
    r.source = Some(source.to_string());

    r.round_id = pick_string(
        item,
        fields,
        "round_id",
        &["round_id", "roundId", "gameCode", "game_code", "gameNo", "id", "uuid", "round"],
    );
    r.shoe = pick_i64(item, fields, "shoe", &["shoe", "shoeId", "shoe_id", "shoeNo"]);
    r.round_no = pick_i64(item, fields, "round_no", &["round_no", "roundNo", "round_number", "index"]);
    r.result = pick_string(
        item,
        fields,
        "result",
        &["result", "winner", "outcome", "res", "kq", "whoWin", "side", "r"],
    );
    r.player_score = pick_i64(item, fields, "player_score", &["player_score", "playerScore", "playerPoint", "pScore", "p"])
        .map(|x| x as i32);
    r.banker_score = pick_i64(item, fields, "banker_score", &["banker_score", "bankerScore", "bankerPoint", "bScore", "b"])
        .map(|x| x as i32);
    r.player_pair = pick_bool(item, fields, "player_pair", &["player_pair", "playerPair", "pPair"]).unwrap_or(false);
    r.banker_pair = pick_bool(item, fields, "banker_pair", &["banker_pair", "bankerPair", "bPair"]).unwrap_or(false);
    r.natural = pick_bool(item, fields, "natural", &["natural", "isNatural"]).unwrap_or(false);
    r.player_cards = pick_value(item, fields, "player_cards", &["player_cards", "playerCards", "pCards", "player"]);
    r.banker_cards = pick_value(item, fields, "banker_cards", &["banker_cards", "bankerCards", "bCards", "banker"]);
    r.created_at = pick_string(
        item,
        fields,
        "created_at",
        &["created_at", "createdAt", "time", "timestamp", "ts", "date", "startTime"],
    );

    // Chuẩn hoá thời gian nếu là epoch (giây hoặc mili giây).
    if let Some(c) = &r.created_at {
        if let Ok(n) = c.parse::<i64>() {
            let millis = if n > 10_000_000_000 { n } else { n * 1000 };
            if let Some(dt) = chrono::DateTime::from_timestamp_millis(millis) {
                r.created_at = Some(dt.to_rfc3339());
            }
        }
    }

    // Không có kết quả và cũng không có điểm -> bỏ qua.
    if r.resolved_result().is_none() {
        return None;
    }
    Some(r)
}

/// Lấy mảng kết quả từ JSON trả về (theo list_path hoặc dò các key phổ biến).
pub fn extract_list(v: &Value, list_path: &str) -> Vec<Value> {
    if !list_path.is_empty() {
        if let Some(t) = get_path(v, list_path) {
            return to_vec(t);
        }
    }
    match v {
        Value::Array(a) => a.clone(),
        Value::Object(m) => {
            for k in ["data", "list", "results", "history", "items", "records", "rounds"] {
                if let Some(x) = m.get(k) {
                    let arr = to_vec(x);
                    if !arr.is_empty() {
                        return arr;
                    }
                }
            }
            vec![v.clone()]
        }
        _ => vec![],
    }
}

fn to_vec(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        Value::Null => vec![],
        other => vec![other.clone()],
    }
}
