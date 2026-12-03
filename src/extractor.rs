//! # 日志查询参数提取器
//!
//! 将 HTTP query string 解析为 [`LogsQuery`]，并转换为 [`LogFilter`]。

use axum::{
    extract::{FromRequestParts, Query},
    http::request::Parts,
};

use crate::{
    database::LogFilter,
    error::{Error, QueryError},
    syslog::Severity,
};

/// 默认页码。
const DEFAULT_PAGE: u32 = 1;

/// 默认每页条数。
const DEFAULT_PAGE_SIZE: u32 = 100;

/// 最大每页条数。
const MAX_PAGE_SIZE: u32 = 500;

/// 日志查询参数。
#[derive(Debug)]
pub struct LogsQuery {
    page: u32,
    size: u32,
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
    pub(crate) fn from_pairs(pairs: Vec<(String, String)>) -> Result<Self, QueryError> {
        let mut query = Self {
            page: DEFAULT_PAGE,
            size: DEFAULT_PAGE_SIZE,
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
                "page" => {
                    let page = value
                        .parse::<u32>()
                        .map_err(|_| QueryError::Invalid(format!("page 必须是整数: {value}")))?;
                    if page == 0 {
                        return Err(QueryError::Invalid("page 必须大于 0".to_owned()));
                    }
                    query.page = page;
                }
                "size" => {
                    let size = value
                        .parse::<u32>()
                        .map_err(|_| QueryError::Invalid(format!("size 必须是整数: {value}")))?;
                    if !(1..=MAX_PAGE_SIZE).contains(&size) {
                        return Err(QueryError::Invalid(format!(
                            "size 必须在 1~{MAX_PAGE_SIZE} 之间: {size}"
                        )));
                    }
                    query.size = size;
                }
                "severity" => {
                    for part in split_values(&value) {
                        query.severity.push(parse_severity(part)?);
                    }
                }
                "facility" => {
                    for part in split_values(&value) {
                        let facility = part.parse::<u8>().map_err(|_| {
                            QueryError::Invalid(format!("facility 必须是 0~23 的整数: {part}"))
                        })?;
                        if facility > 23 {
                            return Err(QueryError::Invalid(format!(
                                "facility 超出 0~23: {facility}"
                            )));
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
                        query.version.push(part.parse::<u16>().map_err(|_| {
                            QueryError::Invalid(format!("version 必须是 0~65535 的整数: {part}"))
                        })?);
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

    /// 返回当前页码。
    pub const fn page(&self) -> u32 {
        self.page
    }

    /// 返回每页条数。
    pub const fn size(&self) -> u32 {
        self.size
    }

    /// 返回当前页对应的偏移量。
    pub fn offset(&self) -> u32 {
        (self.page - 1).saturating_mul(self.size)
    }
}

impl From<LogsQuery> for LogFilter {
    fn from(query: LogsQuery) -> Self {
        Self {
            severity: query.severity,
            facility: query.facility,
            format: query.format,
            hostname: query.hostname,
            app_name: query.app_name,
            process_id: query.process_id,
            message_id: query.message_id,
            peer: query.peer,
            version: query.version,
            keyword: query.keyword,
            start: query.start,
            end: query.end,
        }
    }
}

impl<S> FromRequestParts<S> for LogsQuery
where
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Query(pairs) = Query::<Vec<(String, String)>>::from_request_parts(parts, state)
            .await
            .map_err(|_| Error::Query(QueryError::Format))?;

        Self::from_pairs(pairs).map_err(Error::from)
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

fn parse_severity(value: &str) -> Result<u8, QueryError> {
    Severity::parse(value)
        .map(|severity| severity as u8)
        .ok_or_else(|| {
            QueryError::Invalid(format!(
                "无法识别的 severity: {value}（可用 0~7 或 emergency/alert/critical/error/warning/notice/informational/debug）"
            ))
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
