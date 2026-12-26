use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Config {
    #[serde(default)]
    pub server: ServerCfg,
    #[serde(default)]
    pub sexy: SexyCfg,
    #[serde(default)]
    pub tables: Vec<TableCfg>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ServerCfg {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_db")]
    pub db: String,
    /// Nếu khác rỗng: /api/ingest bắt buộc header `X-API-Key` đúng giá trị này.
    #[serde(default)]
    pub api_key: String,
}

impl Default for ServerCfg {
    fn default() -> Self {
        ServerCfg {
            host: default_host(),
            port: default_port(),
            db: default_db(),
            api_key: String::new(),
        }
    }
}

/// Nguồn mặc định: API công khai trả kết quả tất cả bàn sảnh Sexy.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SexyCfg {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_sexy_url")]
    pub url: String,
    #[serde(default = "default_sexy_interval")]
    pub interval_secs: u64,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

fn default_true() -> bool {
    true
}
fn default_sexy_url() -> String {
    "https://bcrsexy.onrender.com/api/baccarat".to_string()
}
fn default_sexy_interval() -> u64 {
    10
}

impl Default for SexyCfg {
    fn default() -> Self {
        SexyCfg {
            enabled: true,
            url: default_sexy_url(),
            interval_secs: default_sexy_interval(),
            timeout_secs: default_timeout(),
        }
    }
}

fn default_host() -> String {
    "0.0.0.0".to_string()
}
fn default_port() -> u16 {
    8080
}
fn default_db() -> String {
    "data/baccarat.db".to_string()
}
fn default_interval() -> u64 {
    10
}
fn default_method() -> String {
    "GET".to_string()
}
fn default_source() -> String {
    "manual".to_string()
}
fn default_timeout() -> u64 {
    20
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TableCfg {
    pub code: String,
    #[serde(default)]
    pub name: String,
    /// manual | http | ws | html
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default)]
    pub http: Option<HttpCfg>,
    #[serde(default)]
    pub ws: Option<WsCfg>,
    #[serde(default)]
    pub html: Option<HtmlCfg>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HttpCfg {
    pub url: String,
    #[serde(default = "default_method")]
    pub method: String,
    #[serde(default = "default_interval")]
    pub interval_secs: u64,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub list_path: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub body: Option<Value>,
    #[serde(default)]
    pub fields: HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct WsCfg {
    pub url: String,
    #[serde(default)]
    pub subscribe: String,
    #[serde(default)]
    pub list_path: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub fields: HashMap<String, String>,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HtmlCfg {
    pub url: String,
    /// Regex có named group: (?P<result>..), (?P<round_id>..), ...
    pub regex: String,
    #[serde(default = "default_interval")]
    pub interval_secs: u64,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    /// Giá trị mặc định cho result nếu regex chỉ bắt được mỗi id
    #[serde(default)]
    pub result_cycle: Vec<String>,
}

impl Config {
    /// Đọc file cấu hình nếu có, không có thì dùng mặc định (chạy được ngay trên Render).
    pub fn load(path: &str) -> anyhow::Result<Config> {
        let cfg = if std::path::Path::new(path).exists() {
            let text = std::fs::read_to_string(path)
                .map_err(|e| anyhow::anyhow!("không đọc được file cấu hình '{}': {}", path, e))?;
            toml::from_str(&text)?
        } else {
            Config {
                server: ServerCfg::default(),
                sexy: SexyCfg::default(),
                tables: Vec::new(),
            }
        };
        Ok(cfg.apply_env())
    }

    /// Ghi đè bằng biến môi trường (Render / Railway / Docker đều set PORT...).
    pub fn apply_env(mut self) -> Config {
        if let Ok(v) = std::env::var("PORT") {
            if let Ok(p) = v.trim().parse::<u16>() {
                self.server.port = p;
            }
        }
        if let Ok(v) = std::env::var("HOST") {
            if !v.trim().is_empty() {
                self.server.host = v.trim().to_string();
            }
        }
        if let Ok(v) = std::env::var("DB_PATH") {
            if !v.trim().is_empty() {
                self.server.db = v.trim().to_string();
            }
        }
        if let Ok(v) = std::env::var("API_KEY") {
            self.server.api_key = v.trim().to_string();
        }
        if let Ok(v) = std::env::var("SEXY_ENABLED") {
            let t = v.trim().to_ascii_lowercase();
            self.sexy.enabled = !(t == "0" || t == "false" || t == "no" || t == "off");
        }
        if let Ok(v) = std::env::var("SEXY_URL") {
            if !v.trim().is_empty() {
                self.sexy.url = v.trim().to_string();
            }
        }
        if let Ok(v) = std::env::var("SEXY_POLL_SECS") {
            if let Ok(n) = v.trim().parse::<u64>() {
                self.sexy.interval_secs = n.max(1);
            }
        }
        self
    }
}
