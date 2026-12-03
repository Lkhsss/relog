use crate::{
    database::{LogFilter, LogRecord},
    router::AppState,
    syslog::Severity,
};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};

/// 日志查询参数。
#[derive(Debug)]
pub struct LogsQuery {
    limit: u32,
    offset: u32,
    severity: Vec<u8>,
    facility: Vec<u8>,
    format: Vec<String>,
    hostname: Vec<String>,
    app_name: Vec<String>,
    process_id: Vec<String>,
    message_id: Vec<String>,
    peer: Vec<String>,
    version: Vec<u16>,
    keyword: Option<String>,
    start: Option<String>,
    end: Option<String>,
}

impl LogsQuery {
    /// 从原始查询参数构建。
    ///
    /// 支持 `severity=warning,error` 和 `severity=warning&severity=error` 两种多值写法。
    fn from_pairs(pairs: Vec<(String, String)>) -> Result<Self, String> {
        let mut query = Self {
            limit: 100,
            offset: 0,
            severity: Vec::new(),
            facility: Vec::new(),
            format: Vec::new(),
            hostname: Vec::new(),
            app_name: Vec::new(),
            process_id: Vec::new(),
            message_id: Vec::new(),
            peer: Vec::new(),
            version: Vec::new(),
            keyword: None,
            start: None,
            end: None,
        };

        for (key, value) in pairs {
            match key.as_str() {
                "limit" => {
                    query.limit = value
                        .parse()
                        .map_err(|_| format!("limit 必须是整数: {value}"))?;
                }
                "offset" => {
                    query.offset = value
                        .parse()
                        .map_err(|_| format!("offset 必须是整数: {value}"))?;
                }
                "severity" => {
                    for part in split_values(&value) {
                        query.severity.push(parse_severity(part)?);
                    }
                }
                "facility" => {
                    for part in split_values(&value) {
                        let facility = part
                            .parse::<u8>()
                            .map_err(|_| format!("facility 必须是 0~23 的整数: {part}"))?;
                        if facility > 23 {
                            return Err(format!("facility 超出 0~23: {facility}"));
                        }
                        query.facility.push(facility);
                    }
                }
                "format" => append_values(&mut query.format, &value),
                "hostname" => append_values(&mut query.hostname, &value),
                "app_name" => append_values(&mut query.app_name, &value),
                "process_id" => append_values(&mut query.process_id, &value),
                "message_id" => append_values(&mut query.message_id, &value),
                "peer" => append_values(&mut query.peer, &value),
                "version" => {
                    for part in split_values(&value) {
                        query.version.push(
                            part.parse::<u16>()
                                .map_err(|_| format!("version 必须是 0~65535 的整数: {part}"))?,
                        );
                    }
                }
                "keyword" | "q" | "search" => query.keyword = non_empty(value),
                "start" | "from" | "start_time" => query.start = non_empty(value),
                "end" | "to" | "end_time" => query.end = non_empty(value),
                _ => {}
            }
        }

        Ok(query)
    }

    fn into_filter(self) -> LogFilter {
        LogFilter {
            severity: self.severity,
            facility: self.facility,
            format: self.format,
            hostname: self.hostname,
            app_name: self.app_name,
            process_id: self.process_id,
            message_id: self.message_id,
            peer: self.peer,
            version: self.version,
            keyword: self.keyword,
            start: self.start,
            end: self.end,
        }
    }
}

fn split_values(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn append_values(target: &mut Vec<String>, raw: &str) {
    for value in split_values(raw) {
        target.push(value.to_owned());
    }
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

fn non_empty(value: String) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

/// 按筛选条件查询最近写入的 syslog 日志。
pub async fn list_logs(
    State(state): State<AppState>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Result<Json<Vec<LogRecord>>, (StatusCode, String)> {
    let query =
        LogsQuery::from_pairs(pairs).map_err(|message| (StatusCode::BAD_REQUEST, message))?;
    let limit = query.limit;
    let offset = query.offset;
    let filter = query.into_filter();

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

#[cfg(test)]
mod tests {
    use super::LogsQuery;

    #[test]
    fn test_multi_value_query_parameters() {
        let query = LogsQuery::from_pairs(vec![
            ("severity".to_owned(), "warning,error".to_owned()),
            ("hostname".to_owned(), "host-a".to_owned()),
            ("hostname".to_owned(), "host-b".to_owned()),
            ("version".to_owned(), "1,2".to_owned()),
        ])
        .expect("多值参数应能解析");

        assert_eq!(query.severity, vec![4, 3]);
        assert_eq!(
            query.hostname,
            vec!["host-a".to_owned(), "host-b".to_owned()]
        );
        assert_eq!(query.version, vec![1, 2]);
    }

    #[test]
    fn test_invalid_multi_value_severity() {
        let error =
            LogsQuery::from_pairs(vec![("severity".to_owned(), "warning,bogus".to_owned())])
                .expect_err("非法 severity 应返回错误");

        assert!(error.contains("severity"));
    }
}
