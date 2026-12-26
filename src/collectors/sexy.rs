//! Collector cho sảnh Sexy Baccarat.
//!
//! Nguồn: API công khai trả về kết quả (chuỗi B/P/T) của tất cả các bàn,
//! mới nhất ở cuối chuỗi. Mỗi lần poll ta so chuỗi mới với chuỗi cũ:
//!   - dài ra ở cuối   -> thêm ván mới vào shoe hiện tại
//!   - ngắn hẳn đi      -> sang shoe mới, tạo shoe +1
//!   - bị trượt vài ván (lag / cắt đầu chuỗi) -> tìm đoạn chồng lớn nhất rồi bù phần thiếu
//! Toàn bộ ván được ghi vào SQLite và phát ra WebSocket.

use crate::config::SexyCfg;
use crate::db::{self, Db};
use crate::ingest::store_and_publish;
use crate::model::{now_iso, Round, RoundRecord};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::broadcast;

#[derive(Debug, Clone, Default)]
struct State {
    shoe: i64,
    result: String,
    round_no: i64,
}

pub fn spawn(cfg: SexyCfg, db: Db, tx: broadcast::Sender<RoundRecord>) {
    if !cfg.enabled {
        tracing::info!("sexy: collector tắt (sexy.enabled=false)");
        return;
    }
    let urls: Vec<String> = cfg
        .url
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if urls.is_empty() {
        tracing::error!("sexy: chưa cấu hình url nguồn");
        return;
    }

    tokio::spawn(async move {
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(cfg.timeout_secs.max(5)))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0 Safari/537.36")
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                tracing::error!("sexy: không tạo được HTTP client: {}", e);
                return;
            }
        };

        let mut states = load_states(&db);
        tracing::info!(
            "sexy: bắt đầu thu thập từ {:?} ({} bàn đã có trong DB, poll {}s)",
            urls,
            states.len(),
            cfg.interval_secs
        );

        let interval = Duration::from_secs(cfg.interval_secs.max(1));
        let mut fails: u32 = 0;

        loop {
            let mut fetched: Option<Vec<(String, String)>> = None;
            let mut last_err: Option<anyhow::Error> = None;
            for u in &urls {
                match fetch(&client, u).await {
                    Ok(v) if !v.is_empty() => {
                        fetched = Some(v);
                        break;
                    }
                    Ok(_) => last_err = Some(anyhow::anyhow!("nguồn {} trả danh sách rỗng", u)),
                    Err(e) => last_err = Some(e),
                }
            }

            match fetched {
                Some(items) => {
                    fails = 0;
                    let mut tables_seen = 0usize;
                    let mut new_rounds = 0usize;
                    for (table, result) in items {
                        tables_seen += 1;
                        new_rounds += process(&table, &result, &mut states, &db, &tx);
                    }
                    if new_rounds > 0 {
                        tracing::info!("sexy: +{} ván mới ({} bàn)", new_rounds, tables_seen);
                    }
                }
                None => {
                    fails += 1;
                    if fails == 1 || fails % 12 == 0 {
                        let msg = last_err
                            .map(|e| e.to_string())
                            .unwrap_or_else(|| "không rõ".to_string());
                        tracing::warn!("sexy: lỗi lấy dữ liệu ({} lần): {}", fails, msg);
                    }
                }
            }
            tokio::time::sleep(interval).await;
        }
    });
}

fn load_states(db: &Db) -> HashMap<String, State> {
    let mut out = HashMap::new();
    let conn = db.lock().unwrap_or_else(|p| p.into_inner());
    if let Ok(list) = db::list_states(&conn) {
        for s in list {
            let round_no = s.result.chars().count() as i64;
            out.insert(
                s.table,
                State {
                    shoe: s.shoe,
                    result: s.result,
                    round_no,
                },
            );
        }
    }
    out
}

/// Gọi API nguồn -> danh sách (mã bàn, chuỗi kết quả).
async fn fetch(client: &reqwest::Client, url: &str) -> anyhow::Result<Vec<(String, String)>> {
    let v: Value = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    if let Some(ok) = v.get("success").and_then(|x| x.as_bool()) {
        if !ok {
            anyhow::bail!("nguồn trả success=false");
        }
    }

    let arr = v
        .get("data")
        .and_then(|d| d.as_array())
        .cloned()
        .or_else(|| v.as_array().cloned())
        .unwrap_or_default();

    let mut out = Vec::with_capacity(arr.len());
    for it in arr {
        let table = it
            .get("table")
            .or_else(|| it.get("table_id"))
            .or_else(|| it.get("tableId"))
            .or_else(|| it.get("table_name"))
            .map(value_to_string)
            .unwrap_or_default();
        let table = table.trim().to_string();
        if table.is_empty() {
            continue;
        }
        let result = it.get("result").map(value_to_string).unwrap_or_default();
        out.push((table, result));
    }
    Ok(out)
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn clean_result(s: &str) -> String {
    s.chars()
        .filter_map(|c| {
            let u = c.to_ascii_uppercase();
            match u {
                'P' | 'B' | 'T' => Some(u),
                _ => None,
            }
        })
        .collect()
}

/// Độ dài đoạn chồng lớn nhất: phần ĐẦU của `new` trùng với phần CUỐI của `old`.
fn overlap(old: &str, new: &str) -> usize {
    let o: Vec<char> = old.chars().collect();
    let n: Vec<char> = new.chars().collect();
    let max_k = o.len().min(n.len()).saturating_sub(1);
    for k in (1..=max_k).rev() {
        if o[o.len() - k..] == n[..k] {
            return k;
        }
    }
    0
}

/// So chuỗi mới với state cũ. Trả về (các ký tự kết quả mới cần thêm, có phải shoe mới không).
fn diff_state(st: &mut State, result: &str) -> (String, bool) {
    if st.result.is_empty() {
        if st.shoe == 0 {
            st.shoe = 1;
        }
        st.round_no = 0;
        // Chưa có chuỗi cũ -> lần đầu thấy bàn, không phải xào bài.
        return (result.to_string(), false);
    }
    if result == st.result {
        return (String::new(), false);
    }
    if result.starts_with(&st.result) {
        return (result[st.result.len()..].to_string(), false);
    }
    // Chuỗi mới ngắn hẳn so với chuỗi cũ -> bàn đã sang shoe mới.
    if st.result.chars().count() >= 12 && result.chars().count() <= 8 {
        st.shoe += 1;
        st.round_no = 0;
        return (result.to_string(), true);
    }
    let count = result.chars().count();
    let k = overlap(&st.result, result);
    if k > 0 && k < count {
        // Trượt vài ván (lag / cắt bớt đầu chuỗi) -> bù phần còn thiếu.
        let skip = result
            .char_indices()
            .nth(k)
            .map(|(i, _)| i)
            .unwrap_or(result.len());
        return (result[skip..].to_string(), false);
    }
    // Không khớp được -> coi như shoe mới.
    st.shoe += 1;
    st.round_no = 0;
    (result.to_string(), true)
}

/// Xử lý chuỗi mới của 1 bàn. Trả về số ván mới đã ghi.
fn process(
    table: &str,
    raw: &str,
    states: &mut HashMap<String, State>,
    db: &Db,
    tx: &broadcast::Sender<RoundRecord>,
) -> usize {
    let result = clean_result(raw);
    if result.is_empty() {
        return 0;
    }
    let st = states.entry(table.to_string()).or_default();

    let (new_chars, new_shoe) = diff_state(st, &result);
    st.result = result;

    if new_chars.is_empty() {
        persist_state(db, table, st);
        return 0;
    }

    // Bàn xào bài (sang shoe mới): xoá hết lịch sử shoe cũ cho nhẹ DB,
    // rồi lưu lại kết quả shoe mới từ ván 1.
    if new_shoe {
        let cleared = {
            let conn = db.lock().unwrap_or_else(|p| p.into_inner());
            db::clear_rounds(&conn, table)
        };
        match cleared {
            Ok(n) if n > 0 => tracing::info!(
                "sexy: bàn {} xào bài -> đã xoá {} ván của shoe cũ, lưu lại từ đầu (shoe #{})",
                table,
                n,
                st.shoe
            ),
            Ok(_) => {}
            Err(e) => tracing::warn!("sexy: bàn {} không xoá được lịch sử cũ: {}", table, e),
        }
    }

    let now = now_iso();
    let mut rounds = Vec::with_capacity(new_chars.len());
    for ch in new_chars.chars() {
        st.round_no += 1;
        rounds.push(Round {
            round_id: Some(format!("{}#{}#{}", table, st.shoe, st.round_no)),
            shoe: Some(st.shoe),
            round_no: Some(st.round_no),
            result: Some(ch.to_string()),
            created_at: Some(now.clone()),
            source: Some("sexy".to_string()),
            ..Default::default()
        });
    }

    let n = store_and_publish(db, tx, table, rounds);
    persist_state(db, table, st);

    if new_shoe && st.round_no > 0 {
        tracing::info!(
            "sexy: bàn {} sang shoe mới #{} ({} ván)",
            table,
            st.shoe,
            st.round_no
        );
    }
    n
}

fn persist_state(db: &Db, table: &str, st: &State) {
    let conn = db.lock().unwrap_or_else(|p| p.into_inner());
    if let Err(e) = db::save_state(&conn, table, st.shoe, &st.result) {
        tracing::warn!("sexy: không lưu được state bàn {}: {}", table, e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(result: &str, shoe: i64) -> State {
        State {
            shoe,
            result: result.to_string(),
            round_no: result.chars().count() as i64,
        }
    }

    #[test]
    fn append_binh_thuong() {
        let mut s = st("PB", 1);
        let (delta, new_shoe) = diff_state(&mut s, "PBP");
        assert_eq!(delta, "P");
        assert!(!new_shoe);
        assert_eq!(s.shoe, 1);
    }

    #[test]
    fn sang_shoe_moi() {
        let mut s = st("PBPBPBPBPBPBPB", 1);
        let (delta, new_shoe) = diff_state(&mut s, "PB");
        assert_eq!(delta, "PB");
        assert!(new_shoe);
        assert_eq!(s.shoe, 2);
        assert_eq!(s.round_no, 0);
    }

    #[test]
    fn shoe_moi_trung_duoi_chuoi_cu() {
        let mut s = st("BBBBBBBBBBBBBB", 1);
        let (delta, new_shoe) = diff_state(&mut s, "BBBB");
        assert_eq!(delta, "BBBB");
        assert!(new_shoe);
        assert_eq!(s.shoe, 2);
    }

    #[test]
    fn chuoi_bi_cat_dau() {
        // Chuỗi nguồn bị giới hạn độ dài: mất 1 ký tự đầu, thêm 1 ký tự cuối.
        let old = "PBPBPBBPPBPBPBPBPPBP";
        let new = format!("{}P", &old[1..]);
        let mut s = st(old, 3);
        let (delta, new_shoe) = diff_state(&mut s, &new);
        assert_eq!(delta, "P");
        assert!(!new_shoe);
        assert_eq!(s.shoe, 3);
    }

    #[test]
    fn trung_nhau_khong_doi() {
        let mut s = st("PBP", 1);
        let (delta, new_shoe) = diff_state(&mut s, "PBP");
        assert!(delta.is_empty());
        assert!(!new_shoe);
    }

    #[test]
    fn lam_sach_chuoi() {
        assert_eq!(clean_result("p b t-x"), "PBT");
    }

    #[test]
    fn lan_dau_khong_phai_xao_bai() {
        let mut s = State::default();
        let (delta, new_shoe) = diff_state(&mut s, "PBP");
        assert_eq!(delta, "PBP");
        assert!(!new_shoe);
        assert_eq!(s.shoe, 1);
    }

    #[test]
    fn xao_bai_xoa_lich_su_cu_va_luu_lai_tu_dau() {
        let db = crate::db::open(":memory:").unwrap();
        let (tx, _rx) = broadcast::channel(64);

        // Giả lập shoe #1 đã có 20 ván trong DB.
        let old_result = "PBPBPBPBPBPBPBPBPBPB";
        {
            let mut conn = db.lock().unwrap_or_else(|p| p.into_inner());
            let rounds: Vec<Round> = old_result
                .chars()
                .enumerate()
                .map(|(i, ch)| Round {
                    round_id: Some(format!("8#1#{}", i + 1)),
                    shoe: Some(1),
                    round_no: Some((i + 1) as i64),
                    result: Some(ch.to_string()),
                    ..Default::default()
                })
                .collect();
            crate::db::insert_rounds(&mut conn, "8", &rounds).unwrap();
            // Bàn khác có lịch sử riêng, không được bị xoá theo.
            let other: Vec<Round> = (1..=3)
                .map(|i| Round {
                    round_id: Some(format!("9#1#{}", i)),
                    shoe: Some(1),
                    round_no: Some(i),
                    result: Some("P".to_string()),
                    ..Default::default()
                })
                .collect();
            crate::db::insert_rounds(&mut conn, "9", &other).unwrap();
            assert_eq!(crate::db::count(&conn, "8").unwrap(), 20);
        }

        let mut states: HashMap<String, State> = HashMap::new();
        states.insert(
            "8".to_string(),
            State {
                shoe: 1,
                result: old_result.to_string(),
                round_no: 20,
            },
        );

        // Bàn xào bài: chuỗi mới chỉ có 2 ván.
        let n = process("8", "PB", &mut states, &db, &tx);
        assert_eq!(n, 2);
        assert_eq!(states["8"].shoe, 2);

        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        assert_eq!(crate::db::count(&conn, "8").unwrap(), 2);
        let rows = crate::db::all_asc(&conn, "8").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].result, "P");
        assert_eq!(rows[0].shoe, Some(2));
        assert_eq!(rows[0].round_no, Some(1));
        assert_eq!(rows[1].result, "B");
        assert_eq!(rows[1].round_no, Some(2));
        // Không đụng tới dữ liệu bàn khác.
        assert_eq!(crate::db::count(&conn, "9").unwrap(), 3);
    }
}
