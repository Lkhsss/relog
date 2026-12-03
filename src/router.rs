use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::get,
};
use memory_serve::MemoryServe;
use serde::Deserialize;

use crate::{
    database::{LogDatabase, LogFilter, LogRecord},
    syslog::Severity,
};

/// 全局应用状态。
#[derive(Clone)]
pub struct AppState {
    /// 日志数据库。
    pub db: LogDatabase,
}

pub fn builder(state: AppState) -> Router {
    let spa = spa().into_router();
    // 先为 API 路由注入状态，再与无状态的 SPA 路由合并
    let api = api().with_state(state);

    Router::new().nest("/api", api).merge(spa)
}

pub fn spa() -> MemoryServe {
    memory_serve::load!()
}

pub fn api() -> Router<AppState> {
    Router::new()
        .route("/hello", get(|| async { "Hello!" }))
        .route("/logs", get(list_logs))
}

/// 日志查询参数。
#[derive(Debug, Deserialize)]
struct LogsQuery {
    /// 返回条数，默认 100，最大 500。
    #[serde(default = "default_log_limit")]
    limit: u32,
    /// 跳过条数。
    #[serde(default)]
    offset: u32,
    /// 严重级别：`0~7` 或名称/缩写，如 `warning`、`warn`。
    severity: Option<String>,
    /// 设施编号（0~23）。
    facility: Option<u8>,
    /// 报文格式：`rfc5424`、`rfc3164` 或 `raw`。
    format: Option<String>,
    /// 主机名（包含匹配，忽略大小写）。
    hostname: Option<String>,
    /// 应用名（包含匹配，忽略大小写）。
    app_name: Option<String>,
    /// 进程号（包含匹配，忽略大小写）。
    process_id: Option<String>,
    /// 消息 ID（包含匹配，忽略大小写）。
    message_id: Option<String>,
    /// 来源地址（包含匹配，忽略大小写）。
    peer: Option<String>,
    /// RFC 5424 VERSION。
    version: Option<u16>,
    /// 全文关键字，搜索正文、格式、时间戳、主机名等文本字段。
    #[serde(alias = "q", alias = "search")]
    keyword: Option<String>,
    /// 入库时间下界（含），如 `2026-12-01 00:00:00`。
    #[serde(alias = "from", alias = "start_time")]
    start: Option<String>,
    /// 入库时间上界（含）。
    #[serde(alias = "to", alias = "end_time")]
    end: Option<String>,
}

impl LogsQuery {
    fn into_filter(self) -> Result<LogFilter, String> {
        let severity = match non_empty(self.severity) {
            Some(value) => Some(parse_severity(&value)?),
            None => None,
        };

        Ok(LogFilter {
            severity,
            facility: self.facility,
            format: non_empty(self.format),
            hostname: non_empty(self.hostname),
            app_name: non_empty(self.app_name),
            process_id: non_empty(self.process_id),
            message_id: non_empty(self.message_id),
            peer: non_empty(self.peer),
            version: self.version,
            keyword: non_empty(self.keyword),
            start: non_empty(self.start),
            end: non_empty(self.end),
        })
    }
}

fn default_log_limit() -> u32 {
    100
}

fn parse_severity(value: &str) -> Result<u8, String> {
    Severity::parse(value)
        .map(|severity| severity as u8)
        .ok_or_else(|| {
            format!(
                "无法识别的 severity: {value}（可用 0~7 或 emergency/alert/critical/error/warning/notice/informational/debug）"
            )
        })
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// 按筛选条件查询最近写入的 syslog 日志。
async fn list_logs(
    State(state): State<AppState>,
    Query(query): Query<LogsQuery>,
) -> Result<Json<Vec<LogRecord>>, (StatusCode, String)> {
    let limit = query.limit;
    let offset = query.offset;
    let filter = query
        .into_filter()
        .map_err(|message| (StatusCode::BAD_REQUEST, message))?;

    let database = state.db.clone();
    let logs =
        tokio::task::spawn_blocking(move || database.query_logs_filtered(&filter, limit, offset))
            .await
            .map_err(internal_error)?
            .map_err(internal_error)?;

    Ok(Json(logs))
}

/// 把内部错误转换为 HTTP 500 响应。
fn internal_error(error: impl std::fmt::Display) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}
