use crate::model::{now_iso, Round, RoundRecord};
use rusqlite::{params, Connection, OptionalExtension};
use std::sync::{Arc, Mutex};

pub type Db = Arc<Mutex<Connection>>;

const SCHEMA: &str = r#"
PRAGMA journal_mode=WAL;
PRAGMA synchronous=NORMAL;

CREATE TABLE IF NOT EXISTS rounds (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    table_code   TEXT NOT NULL,
    round_id     TEXT NOT NULL,
    shoe         INTEGER,
    round_no     INTEGER,
    result       TEXT NOT NULL,
    player_score INTEGER,
    banker_score INTEGER,
    player_pair  INTEGER NOT NULL DEFAULT 0,
    banker_pair  INTEGER NOT NULL DEFAULT 0,
    natural      INTEGER NOT NULL DEFAULT 0,
    player_cards TEXT,
    banker_cards TEXT,
    source       TEXT,
    created_at   TEXT NOT NULL,
    ingested_at  TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_rounds_uniq ON rounds(table_code, round_id);
CREATE INDEX IF NOT EXISTS idx_rounds_table_id ON rounds(table_code, id);

CREATE TABLE IF NOT EXISTS table_state (
    table_code  TEXT PRIMARY KEY,
    shoe        INTEGER NOT NULL DEFAULT 0,
    last_result TEXT NOT NULL DEFAULT '',
    updated_at  TEXT NOT NULL DEFAULT ''
);
"#;

pub fn open(path: &str) -> anyhow::Result<Db> {
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let conn = Connection::open(path)?;
    // Bật auto_vacuum=INCREMENTAL (cần VACUUM 1 lần với DB đã có sẵn) để khi xoá lịch sử
    // shoe cũ thì file DB cũng nhẹ đi, không giữ lại trang trống.
    let auto_vacuum: i64 = conn
        .query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
        .unwrap_or(0);
    if auto_vacuum != 2 {
        conn.execute_batch("PRAGMA auto_vacuum=INCREMENTAL; VACUUM;")?;
    }
    conn.execute_batch(SCHEMA)?;
    Ok(Arc::new(Mutex::new(conn)))
}

pub fn insert_rounds(conn: &mut Connection, table: &str, rounds: &[Round]) -> anyhow::Result<Vec<RoundRecord>> {
    let tx = conn.transaction()?;
    let mut inserted = Vec::new();
    let now = now_iso();

    for r in rounds {
        let Some(result) = r.resolved_result() else {
            continue;
        };
        let rid = r.effective_round_id();
        let exists: Option<i64> = tx
            .query_row(
                "SELECT id FROM rounds WHERE table_code = ?1 AND round_id = ?2",
                params![table, rid],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_some() {
            continue;
        }

        let created_at = r.created_at.clone().unwrap_or_else(|| now.clone());
        let player_cards = r.player_cards.as_ref().map(|v| v.to_string());
        let banker_cards = r.banker_cards.as_ref().map(|v| v.to_string());

        tx.execute(
            "INSERT OR IGNORE INTO rounds
             (table_code, round_id, shoe, round_no, result, player_score, banker_score,
              player_pair, banker_pair, natural, player_cards, banker_cards, source, created_at, ingested_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![
                table,
                rid,
                r.shoe,
                r.round_no,
                result,
                r.player_score,
                r.banker_score,
                r.player_pair as i64,
                r.banker_pair as i64,
                r.natural as i64,
                player_cards,
                banker_cards,
                r.source,
                created_at,
                now,
            ],
        )?;

        let id = tx.last_insert_rowid();
        if id > 0 {
            inserted.push(RoundRecord {
                id,
                table: table.to_string(),
                round_id: rid,
                shoe: r.shoe,
                round_no: r.round_no,
                result,
                player_score: r.player_score,
                banker_score: r.banker_score,
                player_pair: r.player_pair,
                banker_pair: r.banker_pair,
                natural: r.natural,
                player_cards: r.player_cards.clone(),
                banker_cards: r.banker_cards.clone(),
                source: r.source.clone(),
                created_at,
                ingested_at: now.clone(),
            });
        }
    }

    tx.commit()?;
    Ok(inserted)
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<RoundRecord> {
    let player_cards: Option<String> = row.get("player_cards")?;
    let banker_cards: Option<String> = row.get("banker_cards")?;
    Ok(RoundRecord {
        id: row.get("id")?,
        table: row.get("table_code")?,
        round_id: row.get("round_id")?,
        shoe: row.get("shoe")?,
        round_no: row.get("round_no")?,
        result: row.get("result")?,
        player_score: row.get("player_score")?,
        banker_score: row.get("banker_score")?,
        player_pair: row.get::<_, i64>("player_pair")? != 0,
        banker_pair: row.get::<_, i64>("banker_pair")? != 0,
        natural: row.get::<_, i64>("natural")? != 0,
        player_cards: player_cards.and_then(|s| serde_json::from_str(&s).ok()),
        banker_cards: banker_cards.and_then(|s| serde_json::from_str(&s).ok()),
        source: row.get("source")?,
        created_at: row.get("created_at")?,
        ingested_at: row.get("ingested_at")?,
    })
}

/// Lấy các ván mới nhất (mới -> cũ).
pub fn latest(conn: &Connection, table: &str, limit: u32, before_id: Option<i64>) -> anyhow::Result<Vec<RoundRecord>> {
    let mut out = Vec::new();
    if let Some(before) = before_id {
        let mut stmt = conn.prepare(
            "SELECT * FROM rounds WHERE table_code = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![table, before, limit], row_to_record)?;
        for r in rows {
            out.push(r?);
        }
    } else {
        let mut stmt =
            conn.prepare("SELECT * FROM rounds WHERE table_code = ?1 ORDER BY id DESC LIMIT ?2")?;
        let rows = stmt.query_map(params![table, limit], row_to_record)?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

/// Lấy N ván gần nhất theo thứ tự cũ -> mới (dùng để tính road).
pub fn recent_asc(conn: &Connection, table: &str, limit: u32) -> anyhow::Result<Vec<RoundRecord>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM rounds WHERE table_code = ?1 ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![table, limit], row_to_record)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    out.reverse();
    Ok(out)
}

pub fn all_asc(conn: &Connection, table: &str) -> anyhow::Result<Vec<RoundRecord>> {
    let mut stmt = conn.prepare("SELECT * FROM rounds WHERE table_code = ?1 ORDER BY id ASC")?;
    let rows = stmt.query_map(params![table], row_to_record)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn count(conn: &Connection, table: &str) -> anyhow::Result<i64> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM rounds WHERE table_code = ?1",
        params![table],
        |row| row.get(0),
    )?;
    Ok(n)
}

pub fn count_all(conn: &Connection, table: &str) -> anyhow::Result<i64> {
    count(conn, table)
}

/// Xoá toàn bộ lịch sử ván của 1 bàn (gọi khi bàn xào bài / sang shoe mới).
/// Trả về số ván đã xoá. Sau khi xoá thì trả trang trống lại cho file DB
/// (incremental_vacuum + checkpoint) để DB nhẹ đi thật sự.
pub fn clear_rounds(conn: &Connection, table: &str) -> anyhow::Result<usize> {
    let n = conn.execute("DELETE FROM rounds WHERE table_code = ?1", params![table])?;
    if n > 0 {
        let _ = conn.execute_batch("PRAGMA incremental_vacuum; PRAGMA wal_checkpoint(TRUNCATE);");
    }
    Ok(n)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct TableStat {
    pub table: String,
    pub total: i64,
    pub last_result: Option<String>,
    pub last_at: Option<String>,
}

pub fn table_stats(conn: &Connection, table: &str) -> anyhow::Result<TableStat> {
    let total = count(conn, table)?;
    let last: Option<(String, String)> = conn
        .query_row(
            "SELECT result, created_at FROM rounds WHERE table_code = ?1 ORDER BY id DESC LIMIT 1",
            params![table],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(TableStat {
        table: table.to_string(),
        total,
        last_result: last.as_ref().map(|x| x.0.clone()),
        last_at: last.as_ref().map(|x| x.1.clone()),
    })
}

// ---------- Trạng thái hiện tại của từng bàn (chuỗi kết quả shoe đang chạy) ----------

#[derive(Debug, Clone, serde::Serialize)]
pub struct TableState {
    pub table: String,
    pub shoe: i64,
    pub result: String,
    pub updated_at: String,
}

pub fn list_states(conn: &Connection) -> anyhow::Result<Vec<TableState>> {
    let mut stmt = conn.prepare(
        "SELECT table_code, shoe, last_result, updated_at FROM table_state ORDER BY table_code",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(TableState {
            table: row.get(0)?,
            shoe: row.get(1)?,
            result: row.get(2)?,
            updated_at: row.get(3)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn get_state(conn: &Connection, table: &str) -> anyhow::Result<Option<TableState>> {
    let s = conn
        .query_row(
            "SELECT table_code, shoe, last_result, updated_at FROM table_state WHERE table_code = ?1",
            params![table],
            |row| {
                Ok(TableState {
                    table: row.get(0)?,
                    shoe: row.get(1)?,
                    result: row.get(2)?,
                    updated_at: row.get(3)?,
                })
            },
        )
        .optional()?;
    Ok(s)
}

pub fn save_state(conn: &Connection, table: &str, shoe: i64, result: &str) -> anyhow::Result<()> {
    conn.execute(
        "INSERT INTO table_state (table_code, shoe, last_result, updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(table_code) DO UPDATE SET
             shoe = excluded.shoe,
             last_result = excluded.last_result,
             updated_at = excluded.updated_at",
        params![table, shoe, result, now_iso()],
    )?;
    Ok(())
}
