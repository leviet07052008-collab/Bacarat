use crate::config::Config;
use crate::db::{self, Db};
use crate::ingest::{rounds_from_values, store_and_publish};
use crate::model::RoundRecord;
use crate::roads;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub cfg: Arc<Config>,
    pub tx: broadcast::Sender<RoundRecord>,
}

type ApiError = (StatusCode, Json<Value>);

fn err(status: StatusCode, msg: impl Into<String>) -> ApiError {
    (status, Json(json!({ "ok": false, "error": msg.into() })))
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(dashboard))
        .route("/api/health", get(health))
        .route("/api/tables", get(tables))
        .route("/api/baccarat", get(baccarat_all))
        .route("/api/baccarat/:table", get(baccarat_one))
        .route("/api/results/:table", get(results))
        .route("/api/roads/:table", get(get_roads))
        .route("/api/stats/:table", get(get_stats))
        .route("/api/ingest", post(ingest))
        .route("/api/ws", get(ws_handler))
        .layer(axum::middleware::from_fn(cors_mw))
        .with_state(state)
}

/// Cho phép gọi API từ mọi website (CORS *) + trả lời preflight OPTIONS.
async fn cors_mw(
    req: axum::http::Request<axum::body::Body>,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::{header, HeaderValue, Method, StatusCode};
    if req.method() == Method::OPTIONS {
        let mut resp = axum::response::Response::new(axum::body::Body::empty());
        *resp.status_mut() = StatusCode::NO_CONTENT;
        let h = resp.headers_mut();
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
        h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET,POST,OPTIONS"));
        h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("*"));
        return resp;
    }
    let mut res = next.run(req).await;
    res.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    res
}

async fn dashboard() -> Html<&'static str> {
    Html(include_str!("dashboard.html"))
}

async fn health(State(st): State<AppState>) -> Json<Value> {
    let conn = st.db.lock().unwrap_or_else(|p| p.into_inner());
    let states = db::list_states(&conn).unwrap_or_default();
    let total_rounds: i64 = states
        .iter()
        .filter_map(|s| db::count(&conn, &s.table).ok())
        .sum();
    let last_update = states.iter().map(|s| s.updated_at.clone()).max().unwrap_or_default();
    Json(json!({
        "ok": true,
        "service": "baccarat-api",
        "version": env!("CARGO_PKG_VERSION"),
        "tables": states.len(),
        "total_rounds": total_rounds,
        "last_update": last_update,
        "sexy_source": st.cfg.sexy.url,
    }))
}

async fn tables(State(st): State<AppState>) -> Json<Value> {
    let conn = st.db.lock().unwrap_or_else(|p| p.into_inner());
    let states = db::list_states(&conn).unwrap_or_default();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for s in &states {
        let total = db::count(&conn, &s.table).unwrap_or(0);
        let last = s.result.chars().last().map(|c| c.to_string());
        out.push(json!({
            "code": s.table,
            "name": s.table,
            "source": "sexy",
            "total": total,
            "round": s.result.chars().count(),
            "shoe": s.shoe,
            "last_result": last,
            "last_at": s.updated_at,
        }));
        seen.insert(s.table.clone());
    }

    for t in &st.cfg.tables {
        if seen.contains(&t.code) {
            continue;
        }
        let stat = db::table_stats(&conn, &t.code).unwrap_or(db::TableStat {
            table: t.code.clone(),
            total: 0,
            last_result: None,
            last_at: None,
        });
        out.push(json!({
            "code": t.code,
            "name": t.name,
            "source": t.source,
            "total": stat.total,
            "last_result": stat.last_result,
            "last_at": stat.last_at,
        }));
    }
    Json(json!({ "ok": true, "count": out.len(), "tables": out }))
}

/// Toàn bộ bàn trong sảnh Sexy + chuỗi kết quả shoe hiện tại (mới nhất ở cuối).
/// Tương thích với định dạng nguồn: { success, total, lastUpdate, data: [...] }.
async fn baccarat_all(State(st): State<AppState>) -> Json<Value> {
    let conn = st.db.lock().unwrap_or_else(|p| p.into_inner());
    let states = db::list_states(&conn).unwrap_or_default();
    let last_update = states
        .iter()
        .map(|s| s.updated_at.clone())
        .max()
        .unwrap_or_default();
    let mut data = Vec::with_capacity(states.len());
    for s in &states {
        data.push(json!({
            "table": s.table,
            "result": s.result,
            "shoe": s.shoe,
            "round": s.result.chars().count(),
        }));
    }
    Json(json!({
        "success": true,
        "total": data.len(),
        "lastUpdate": last_update,
        "data": data,
    }))
}

async fn baccarat_one(
    State(st): State<AppState>,
    Path(table): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let conn = st.db.lock().unwrap_or_else(|p| p.into_inner());
    match db::get_state(&conn, &table)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        Some(s) => Ok(Json(json!({
            "success": true,
            "data": {
                "table": s.table,
                "result": s.result,
                "shoe": s.shoe,
                "round": s.result.chars().count(),
            }
        }))),
        None => Err(err(StatusCode::NOT_FOUND, format!("không tìm thấy bàn {}", table))),
    }
}

#[derive(Debug, Deserialize)]
struct ResultsQuery {
    #[serde(default = "default_limit")]
    limit: u32,
    #[serde(default)]
    before_id: Option<i64>,
}

fn default_limit() -> u32 {
    100
}

async fn results(
    State(st): State<AppState>,
    Path(table): Path<String>,
    Query(q): Query<ResultsQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = q.limit.clamp(1, 2000);
    let conn = st.db.lock().unwrap_or_else(|p| p.into_inner());
    let rows = db::latest(&conn, &table, limit, q.before_id)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let total = db::count(&conn, &table).unwrap_or(0);
    Ok(Json(json!({
        "ok": true,
        "table": table,
        "total": total,
        "count": rows.len(),
        "results": rows,
    })))
}

#[derive(Debug, Deserialize)]
struct LimitQuery {
    #[serde(default = "default_road_limit")]
    limit: u32,
}

fn default_road_limit() -> u32 {
    400
}

async fn get_roads(
    State(st): State<AppState>,
    Path(table): Path<String>,
    Query(q): Query<LimitQuery>,
) -> Result<Json<Value>, ApiError> {
    let conn = st.db.lock().unwrap_or_else(|p| p.into_inner());
    let rows = if q.limit == 0 {
        db::all_asc(&conn, &table)
    } else {
        db::recent_asc(&conn, &table, q.limit.min(5000))
    }
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let seq: Vec<String> = rows.iter().map(|r| r.result.clone()).collect();
    let roads = roads::build(&table, &seq);
    Ok(Json(json!({ "ok": true, "roads": roads })))
}

async fn get_stats(
    State(st): State<AppState>,
    Path(table): Path<String>,
    Query(q): Query<LimitQuery>,
) -> Result<Json<Value>, ApiError> {
    let conn = st.db.lock().unwrap_or_else(|p| p.into_inner());
    let rows = recent_or_all(&conn, &table, q.limit)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let seq: Vec<String> = rows.iter().map(|r| r.result.clone()).collect();
    let pp: Vec<bool> = rows.iter().map(|r| r.player_pair).collect();
    let bp: Vec<bool> = rows.iter().map(|r| r.banker_pair).collect();
    let nat: Vec<bool> = rows.iter().map(|r| r.natural).collect();
    let s = roads::stats(&table, &seq, &pp, &bp, &nat);
    let mut v = serde_json::to_value(&s).unwrap_or(Value::Null);
    if let Some(obj) = v.as_object_mut() {
        obj.insert("ok".into(), json!(true));
    }
    Ok(Json(v))
}

fn recent_or_all(
    conn: &rusqlite::Connection,
    table: &str,
    limit: u32,
) -> anyhow::Result<Vec<RoundRecord>> {
    if limit == 0 {
        db::all_asc(conn, table)
    } else {
        db::recent_asc(conn, table, limit.min(5000))
    }
}

async fn ingest(
    State(st): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    // Kiểm tra API key nếu có cấu hình.
    if !st.cfg.server.api_key.is_empty() {
        let got = headers
            .get("x-api-key")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if got != st.cfg.server.api_key {
            return Err(err(StatusCode::UNAUTHORIZED, "sai hoặc thiếu X-API-Key"));
        }
    }

    let default_table = q
        .get("table")
        .cloned()
        .or_else(|| body.get("table").and_then(|v| v.as_str()).map(|s| s.to_string()));

    // Lấy danh sách item: body là array, hoặc {rounds:[...]}, hoặc {items:[...]}, hoặc 1 ván lẻ.
    let items: Vec<Value> = if let Some(arr) = body.as_array() {
        arr.clone()
    } else if let Some(r) = body.get("rounds").or_else(|| body.get("items")) {
        match r {
            Value::Array(a) => a.clone(),
            other => vec![other.clone()],
        }
    } else {
        vec![body.clone()]
    };

    if items.is_empty() {
        return Ok(Json(json!({ "ok": true, "inserted": 0 })));
    }

    let mut by_table: HashMap<String, Vec<Value>> = HashMap::new();
    for it in items {
        let t = it
            .get("table")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| default_table.clone());
        match t {
            Some(t) => by_table.entry(t).or_default().push(it),
            None => {
                return Err(err(
                    StatusCode::BAD_REQUEST,
                    "thiếu 'table' (trong body hoặc query ?table=...)",
                ))
            }
        }
    }

    let mut report = serde_json::Map::new();
    let mut total_inserted = 0usize;
    for (table, vals) in by_table {
        let rounds = rounds_from_values(&table, &vals, &HashMap::new(), "ingest");
        let n = store_and_publish(&st.db, &st.tx, &table, rounds);
        total_inserted += n;
        report.insert(table, json!(n));
    }

    Ok(Json(json!({
        "ok": true,
        "inserted": total_inserted,
        "by_table": report,
    })))
}

async fn ws_handler(ws: WebSocketUpgrade, State(st): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| ws_loop(socket, st))
}

async fn ws_loop(socket: WebSocket, st: AppState) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = st.tx.subscribe();

    let mut recv_task = tokio::spawn(async move {
        while let Some(Ok(_)) = receiver.next().await {}
    });

    loop {
        tokio::select! {
            msg = rx.recv() => {
                match msg {
                    Ok(rec) => {
                        let txt = match serde_json::to_string(&rec) {
                            Ok(t) => t,
                            Err(_) => continue,
                        };
                        if sender.send(Message::Text(txt)).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        tracing::warn!("ws client lagged {} messages", n);
                    }
                    Err(_) => break,
                }
            }
            _ = &mut recv_task => break,
        }
    }
}
