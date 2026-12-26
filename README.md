# Baccarat Sexy API

API thu thập **kết quả tất cả các bàn của sảnh Sexy Baccarat** (28 bàn: `8`, `11–15`, `C01–C25`), tự cộng dồn lịch sử theo từng shoe, tính cầu và trả về JSON/WebSocket realtime.

- Viết bằng **Rust** (axum + SQLite), chạy được trên **Render** free (runtime Rust native).
- Collector tự poll nguồn công khai, so chuỗi kết quả để phát hiện **ván mới** và **lúc bàn sang shoe mới**.
- Có sẵn dashboard xem cầu (Big Road / Big Eye Boy / Small Road / Cockroach Pig).

---

## 1. API endpoints

| Method | Endpoint | Mô tả |
|---|---|---|
| GET | `/` | Dashboard xem cầu tất cả các bàn |
| GET | `/api/health` | Trạng thái service (số bàn, tổng ván, lần cập nhật cuối) |
| GET | `/api/baccarat` | **Tất cả bàn**: chuỗi kết quả shoe hiện tại (mới nhất ở cuối) |
| GET | `/api/baccarat/:ban` | 1 bàn, ví dụ `/api/baccarat/8`, `/api/baccarat/C01` |
| GET | `/api/tables` | Danh sách bàn + tổng ván + shoe hiện tại |
| GET | `/api/results/:ban?limit=100&before_id=` | Lịch sử ván đã lưu trong DB (mới → cũ) |
| GET | `/api/roads/:ban?limit=400` | Bảng điểm + Big Road + Big Eye Boy + Small Road + Cockroach Pig |
| GET | `/api/stats/:ban?limit=200` | Thống kê P/B/T, chuỗi thắng, 20 ván gần nhất... |
| POST | `/api/ingest` | Đẩy ván thủ công (nếu có `API_KEY` thì gửi header `X-API-Key`) |
| WS | `/api/ws` | Websocket: đẩy từng ván mới ngay khi có |

Ví dụ trả về `/api/baccarat`:

```json
{
  "success": true,
  "total": 28,
  "lastUpdate": "2026-12-26T05:13:06.468Z",
  "data": [
    { "table": "8", "result": "PPPBPBPPBPBBPPBBPPBT...", "shoe": 2, "round": 45 },
    { "table": "C01", "result": "BTPPTPPBBBPBBBBPB...", "shoe": 1, "round": 34 }
  ]
}
```

- `result`: chuỗi kết quả shoe hiện tại, ký tự cuối là **ván mới nhất** (`P` = Player, `B` = Banker, `T` = Hòa).
- `shoe`: số shoe của bàn (tăng mỗi lần bàn sang shoe mới).
- `round`: số ván trong shoe hiện tại.

---

## 2. Chạy local

Cần cài Rust (rustup). Sau đó:

```bash
cargo build --release
./target/release/baccarat-api
```

Mở: http://localhost:8080/ và http://localhost:8080/api/baccarat

Chạy với cổng khác:

```bash
PORT=9000 SEXY_POLL_SECS=10 ./target/release/baccarat-api
```

---

## 3. Đưa lên GitHub + Render (từng bước)

### Bước 1 — Đưa code lên GitHub

Tạo 1 repository mới trên GitHub (private cũng được), ví dụ `baccarat-sexy-api`, rồi đẩy code lên:

```bash
cd baccarat-sexy-api
git init
git add .
git commit -m "Baccarat Sexy API"
git branch -M main
git remote add origin https://github.com/<TEN-BAN>/baccarat-sexy-api.git
git push -u origin main
```

(Cần đăng nhập GitHub sẵn trên máy để push. Không muốn dùng git thì vào repo → **Add file → Upload files** → kéo thả toàn bộ file/thư mục, **bỏ qua** thư mục `target/` và `data/`.)

### Bước 2 — Deploy lên Render

Cách nhanh nhất (dùng luôn file `render.yaml` có sẵn):

1. Đăng nhập https://dashboard.render.com → **New +** → **Blueprint**.
2. Chọn repository GitHub vừa tạo → Render đọc `render.yaml` → bấm **Apply**.
3. Chờ build (`cargo build --release`, vài phút) → service lên tại
   `https://<tên-service>.onrender.com` (ví dụ `https://baccarat-sexy-api.onrender.com`).
4. Kiểm tra: mở `https://<tên-service>.onrender.com/api/baccarat`.

Cách khác (không dùng Blueprint):

1. **New +** → **Web Service** → chọn repo.
2. Language: **Rust**; Build Command: `cargo build --release --locked`; Start Command: `./target/release/baccarat-api`.
3. Instance Type: **Free** → **Create Web Service**.

### Bước 3 — Giữ service luôn chạy (quan trọng với plan Free)

Render Free sẽ **ngủ sau 15 phút không có request** và seed (collector) sẽ dừng trong lúc ngủ. Để thu thập liên tục 24/7, tạo 1 cron miễn phí (cron-job.org hoặc UptimeRobot) ping:

```
https://<tên-service>.onrender.com/api/health
```

mỗi **5 phút** một lần. Có ping đều thì service thức và collector chạy liên tục.

> Lưu ý plan Free: ổ đĩa tạm (ephemeral) — restart/redeploy là mất `data/baccarat.db`.
> Không sao: khi khởi động lại, collector tự lấy lại chuỗi shoe hiện tại từ nguồn.
> Muốn giữ lịch sử lâu dài thì nâng cấp gắn **Persistent Disk** (trỏ `DB_PATH` vào đó), hoặc đổi `DB_PATH` sang Postgres/DB khác (cần sửa code).

---

## 4. Biến môi trường

| Biến | Mặc định | Ý nghĩa |
|---|---|---|
| `PORT` | `8080` (Render tự set) | Cổng HTTP |
| `HOST` | `0.0.0.0` | Địa chỉ bind |
| `DB_PATH` | `data/baccarat.db` | File SQLite lưu lịch sử ván |
| `SEXY_ENABLED` | `true` | Bật/tắt collector sảnh Sexy |
| `SEXY_URL` | `https://bcrsexy.onrender.com/api/baccarat` | URL nguồn (có thể đặt nhiều URL cách nhau dấu phẩy để dự phòng) |
| `SEXY_POLL_SECS` | `10` | Bao lâu poll nguồn 1 lần |
| `API_KEY` | rỗng | Nếu đặt, `/api/ingest` phải gửi `X-API-Key` |

Nguồn mặc định là 1 API công khai tổng hợp kết quả sảnh Sexy (trả chuỗi B/P/T của cả 28 bàn, cập nhật liên tục). Nếu nguồn đổi địa chỉ hoặc bạn muốn dùng nguồn khác cùng định dạng `{ "data": [{ "table": "...", "result": "..." }] }` thì chỉ cần đổi `SEXY_URL`, không phải sửa code.

Ví dụ `SEXY_URL` nhiều nguồn dự phòng:

```
SEXY_URL=https://nguon1.example/api,https://nguon2.example/api
```

---

## 5. Xử lý kết quả thế nào?

- Mỗi lần poll, collector nhận chuỗi kết quả của từng bàn (mới nhất ở cuối).
- Nếu chuỗi dài thêm → chỉ phần đuôi mới được thêm vào DB (không trùng ván cũ).
- Nếu chuỗi ngắn hẳn đi (hoặc không khớp) → bàn đã **xào bài / sang shoe mới**: `shoe +1`, đặt lại số ván,
  **xoá toàn bộ lịch sử ván của shoe cũ trong DB** (chỉ của bàn đó) rồi lưu lại kết quả shoe mới từ ván 1.
  File SQLite cũng được thu gọn (`auto_vacuum=INCREMENTAL` + `incremental_vacuum` + checkpoint) để DB nhẹ đi thật sự.
- Nếu bị trượt vài ván do lag → tự tìm đoạn chồng nhau để bù phần thiếu.
- Ván lưu theo `round_id = <bàn>#<shoe>#<số ván>` (khoá duy nhất, không bao giờ ghi trùng).
- Vì lịch sử cũ bị xoá khi sang shoe, `/api/results/:ban`, `/api/roads/:ban`, `/api/stats/:ban` luôn chỉ trả dữ liệu của **shoe hiện tại**.

> Ví dụ: bàn 8 đang shoe #7 có 42 ván → nguồn trả về chuỗi mới 3 ván `BPP` → collector xoá 42 ván cũ,
> `shoe` thành 8, lưu 3 ván mới với `round_no` 1, 2, 3 (`8#8#1`, `8#8#2`, `8#8#3`). Các bàn khác không bị ảnh hưởng.

---

## 6. Deploy bằng Docker (dự phòng)

Repo có sẵn `Dockerfile`. Nếu Rust native build lỗi thời điểm nào đó, chọn:

**Render → New Web Service → Runtime: Docker → Dockerfile Path: `./Dockerfile` → Instance Type: Free.**

---

## 7. Cấu trúc thư mục

```
.
├── Cargo.toml            # dependencies Rust
├── Cargo.lock
├── render.yaml           # Blueprint deploy Render
├── Dockerfile            # dự phòng
├── config.example.toml   # mẫu cấu hình (không bắt buộc)
└── src/
    ├── main.rs
    ├── api.rs            # REST + WebSocket + CORS
    ├── config.rs         # cấu hình + biến môi trường
    ├── db.rs             # SQLite (rounds + table_state)
    ├── model.rs
    ├── roads.rs          # Big Road, Big Eye Boy, Small Road, Cockroach Pig
    ├── ingest.rs
    ├── dashboard.html    # dashboard xem cầu
    └── collectors/
        ├── sexy.rs       # collector sảnh Sexy (nguồn chính)
        ├── http_json.rs  # collector HTTP JSON tuỳ chọn
        ├── ws.rs         # collector WebSocket tuỳ chọn
        └── html.rs       # collector HTML/regex tuỳ chọn
```

---

## 8. Lịch sử thay đổi

### v1.1.0
- **Xào bài → xoá lịch sử cũ**: khi một bàn sang shoe mới, toàn bộ ván của shoe cũ trong DB (chỉ bàn đó) bị xoá, `shoe` tăng 1 và kết quả shoe mới được lưu lại từ ván 1 (`round_no` bắt đầu lại từ 1).
- DB bật `auto_vacuum=INCREMENTAL` + chạy `incremental_vacuum` + `wal_checkpoint(TRUNCATE)` sau khi xoá → file DB nhẹ đi thay vì giữ trang trống.
- Lần đầu thấy một bàn (chưa có chuỗi cũ) không bị coi là xào bài → không xoá nhầm dữ liệu.

### v1.0.0
- Bản gốc: collector sảnh Sexy, SQLite, REST + WebSocket, dashboard, roads/stats.
