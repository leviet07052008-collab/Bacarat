use serde::Serialize;

/// 1 ô trên Big Road / Bead Plate.
#[derive(Debug, Clone, Serialize)]
pub struct Cell {
    pub r: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub ties: u32,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Serialize)]
pub struct Grid {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<usize>,
    pub cols: Vec<Vec<Cell>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DerivedGrid {
    /// Mỗi cột là mảng "R" (đỏ) / "B" (xanh).
    pub cols: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Roads {
    pub table: String,
    pub count: usize,
    /// chuỗi kết quả thô, cũ -> mới (P/B/T)
    pub sequence: Vec<String>,
    /// Bảng điểm (6 hàng, đổ theo cột)
    pub bead_plate: Grid,
    pub big_road: Grid,
    pub big_eye_boy: DerivedGrid,
    pub small_road: DerivedGrid,
    pub cockroach_pig: DerivedGrid,
}

/// Big Road: cột cùng kết quả thì dồn dọc, tối đa 6 ô rồi sang cột mới (rồng dài).
/// Hòa (T) không tạo ô mới, chỉ cộng dồn vào ô cuối cùng.
pub fn build_big_road(results: &[String]) -> Vec<Vec<Cell>> {
    let mut cols: Vec<Vec<Cell>> = Vec::new();
    let mut pending_ties: u32 = 0;
    let mut last_side: Option<String> = None;

    for r in results {
        match r.as_str() {
            "T" => {
                if let Some(col) = cols.last_mut() {
                    if let Some(cell) = col.last_mut() {
                        cell.ties += 1;
                    }
                }
                pending_ties = 0;
            }
            side => {
                let same_as_last = last_side.as_deref() == Some(side);
                if same_as_last {
                    // thêm vào cột hiện tại nếu chưa đủ 6 ô
                    if let Some(col) = cols.last_mut() {
                        if col.len() < 6 {
                            col.push(Cell { r: side.to_string(), ties: 0 });
                            last_side = Some(side.to_string());
                            continue;
                        }
                    }
                }
                cols.push(vec![Cell { r: side.to_string(), ties: 0 }]);
                last_side = Some(side.to_string());
            }
        }
    }
    let _ = pending_ties;
    cols
}

/// Bảng điểm: 6 hàng, đổ từ trên xuống, hết cột thì sang cột kế.
pub fn build_bead_plate(results: &[String]) -> Vec<Vec<Cell>> {
    let mut cols: Vec<Vec<Cell>> = Vec::new();
    for (i, r) in results.iter().enumerate() {
        if i % 6 == 0 {
            cols.push(Vec::with_capacity(6));
        }
        cols.last_mut().unwrap().push(Cell { r: r.clone(), ties: 0 });
    }
    cols
}

/// Road phái sinh theo luật chuẩn. offset 1 = Big Eye Boy, 2 = Small Road, 3 = Cockroach Pig.
pub fn build_derived(big_road: &[Vec<Cell>], offset: usize) -> DerivedGrid {
    // Độ dài từng cầu (gộp lại cột bị tách do dài quá 6 ô)
    let mut lens: Vec<usize> = Vec::new();
    let mut last = "";
    for col in big_road {
        let Some(first) = col.first() else { continue };
        if first.r == last {
            *lens.last_mut().unwrap() += col.len();
        } else {
            lens.push(col.len());
            last = first.r.as_str();
        }
    }

    let mut out: Vec<Vec<String>> = Vec::new();
    for (c, &len) in lens.iter().enumerate() {
        for row in 0..len {
            let red = if row == 0 {
                if c <= offset {
                    continue;
                }
                lens[c - 1] == lens[c - 1 - offset]
            } else {
                if c < offset {
                    continue;
                }
                lens[c - offset] != row
            };
            // Cùng màu thì dồn xuống, đổi màu hoặc đủ 6 ô thì sang cột mới
            let mark = if red { "R" } else { "B" };
            if out.last().is_some_and(|col| col[0] == mark && col.len() < 6) {
                out.last_mut().unwrap().push(mark.to_string());
            } else {
                out.push(vec![mark.to_string()]);
            }
        }
    }
    DerivedGrid { cols: out }
}

pub fn build(table: &str, results: &[String]) -> Roads {
    let big = build_big_road(results);
    Roads {
        table: table.to_string(),
        count: results.len(),
        sequence: results.to_vec(),
        bead_plate: Grid {
            rows: Some(6),
            cols: build_bead_plate(results),
        },
        big_road: Grid {
            rows: None,
            cols: big.clone(),
        },
        big_eye_boy: build_derived(&big, 1),
        small_road: build_derived(&big, 2),
        cockroach_pig: build_derived(&big, 3),
    }
}

// ---------- Thống kê ----------

#[derive(Debug, Clone, Serialize)]
pub struct Stats {
    pub table: String,
    pub total: usize,
    pub player: usize,
    pub banker: usize,
    pub tie: usize,
    pub player_pct: f64,
    pub banker_pct: f64,
    pub tie_pct: f64,
    /// Chuỗi thắng hiện tại (bỏ qua hòa)
    pub current_streak_side: Option<String>,
    pub current_streak_len: usize,
    /// Chuỗi dài nhất trong 500 ván gần nhất
    pub longest_streak_side: Option<String>,
    pub longest_streak_len: usize,
    /// Đếm pattern: B-P-B / P-B-P gần đây
    pub pattern_breaks: u32,
    pub last_20: Vec<String>,
    pub player_pair: usize,
    pub banker_pair: usize,
    pub natural: usize,
    /// Tỉ lệ "cầu bệt" = số ván nằm trong chuỗi >= 3
    pub streak3_rounds: usize,
}

pub fn stats(
    table: &str,
    results: &[String],
    player_pair: &[bool],
    banker_pair: &[bool],
    natural: &[bool],
) -> Stats {
    let total = results.len();
    let player = results.iter().filter(|x| x.as_str() == "P").count();
    let banker = results.iter().filter(|x| x.as_str() == "B").count();
    let tie = results.iter().filter(|x| x.as_str() == "T").count();

    let mut cur_side: Option<String> = None;
    let mut cur_len = 0usize;
    let mut best_side: Option<String> = None;
    let mut best_len = 0usize;
    let mut streak3_rounds = 0usize;
    let mut run = 0usize;

    for r in results {
        if r == "T" {
            continue;
        }
        if cur_side.as_deref() == Some(r.as_str()) {
            cur_len += 1;
        } else {
            cur_side = Some(r.clone());
            cur_len = 1;
        }
        if cur_len > best_len {
            best_len = cur_len;
            best_side = cur_side.clone();
        }
    }

    // đếm số ván nằm trong chuỗi >= 3 (tính lại)
    let mut prev: Option<&str> = None;
    for r in results {
        if r == "T" {
            continue;
        }
        if prev == Some(r.as_str()) {
            run += 1;
        } else {
            run = 1;
        }
        if run >= 3 {
            streak3_rounds += 1;
        }
        prev = Some(r.as_str());
    }

    let last_20: Vec<String> = results
        .iter()
        .rev()
        .filter(|x| x.as_str() != "T")
        .take(20)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();

    let pattern_breaks = last_20
        .windows(3)
        .filter(|w| w[0] == w[2] && w[0] != w[1])
        .count() as u32;

    let pct = |n: usize| if total == 0 { 0.0 } else { (n as f64) * 100.0 / (total as f64) };

    Stats {
        table: table.to_string(),
        total,
        player,
        banker,
        tie,
        player_pct: round2(pct(player)),
        banker_pct: round2(pct(banker)),
        tie_pct: round2(pct(tie)),
        current_streak_side: cur_side,
        current_streak_len: cur_len,
        longest_streak_side: best_side,
        longest_streak_len: best_len,
        pattern_breaks,
        last_20,
        player_pair: player_pair.iter().filter(|x| **x).count(),
        banker_pair: banker_pair.iter().filter(|x| **x).count(),
        natural: natural.iter().filter(|x| **x).count(),
        streak3_rounds,
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}