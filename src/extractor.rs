//! # 日志查询参数提取器
//!
//! 将 HTTP query string 解析为 [`LogsQuery`]，并转换为 [`RecordFilter`]。

use axum::{
    extract::{FromRequestParts, Query},
    http::request::Parts,
};

use crate::{
    database::RecordFilter,
    error::{Error, QueryError},
    model::{log::Level, stats::Bucket},
};

/// 默认页码。
const DEFAULT_PAGE: u32 = 1;

/// 默认每页条数。
const DEFAULT_PAGE_SIZE: u32 = 100;

/// 最大每页条数。
const MAX_PAGE_SIZE: u32 = 500;

/// 统计接口默认时区偏移（分钟）。
const DEFAULT_OFFSET_MINUTES: i32 = 0;

/// 统计接口允许的最小/最大时区偏移（分钟）。
const MIN_OFFSET_MINUTES: i32 = -840;
const MAX_OFFSET_MINUTES: i32 = 720;

/// 日志查询参数。
#[derive(Debug)]
pub struct LogsQuery {
    page: u32,
    size: u32,
    before_id: Option<i64>,
    after_id: Option<Option<i64>>,
    level: Vec<u8>,
    source: Vec<String>,
    host: Vec<String>,
    app: Vec<String>,
    pid: Vec<String>,
    msg: Vec<String>,
    remote_ip: Vec<String>,
    keyword: Option<String>,
    start: Option<String>,
    end: Option<String>,
}

impl LogsQuery {
    /// 从原始查询参数构建。
    ///
    /// 支持 `level=warn,error` 和 `level=warn&level=error` 两种多值写法。
    pub(crate) fn from_pairs(pairs: Vec<(String, String)>) -> Result<Self, QueryError> {
        let mut query = Self {
            page: DEFAULT_PAGE,
            size: DEFAULT_PAGE_SIZE,
            before_id: None,
            after_id: None,
            level: Vec::new(),
            source: Vec::new(),
            host: Vec::new(),
            app: Vec::new(),
            pid: Vec::new(),
            msg: Vec::new(),
            remote_ip: Vec::new(),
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
                "before_id" => {
                    let id = value
                        .parse::<i64>()
                        .ok()
                        .filter(|id| *id >= 0)
                        .ok_or_else(|| {
                            QueryError::Invalid(format!("before_id 必须是非负整数: {value}"))
                        })?;
                    query.before_id = Some(id);
                }
                "after_id" => {
                    if value == "latest" {
                        query.after_id = Some(None);
                        continue;
                    }
                    let id = value
                        .parse::<i64>()
                        .ok()
                        .filter(|id| *id >= 0)
                        .ok_or_else(|| {
                            QueryError::Invalid(format!(
                                "after_id 必须是非负整数或 latest: {value}"
                            ))
                        })?;
                    query.after_id = Some(Some(id));
                }
                "level" => {
                    for part in split_values(&value) {
                        query.level.push(parse_level(part)?);
                    }
                }
                "source" => append_values(&mut query.source, &value),
                "host" => append_values(&mut query.host, &value),
                "app" | "application" => append_values(&mut query.app, &value),
                "pid" => append_values(&mut query.pid, &value),
                "msg" | "message" => append_values(&mut query.msg, &value),
                "remote_ip" | "ip" => append_values(&mut query.remote_ip, &value),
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

    /// 返回游标查询边界（更旧记录的排他 ID）。
    pub const fn before_id(&self) -> Option<i64> {
        self.before_id
    }

    pub const fn after_id(&self) -> Option<Option<i64>> {
        self.after_id
    }

    /// 返回当前页对应的偏移量。
    pub fn offset(&self) -> u32 {
        (self.page - 1).saturating_mul(self.size)
    }
}

/// 统计接口查询参数。
#[derive(Debug)]
pub struct StatsQuery {
    filter: RecordFilter,
    bucket: Bucket,
    offset_minutes: i32,
}

impl StatsQuery {
    /// 从原始查询参数构建。
    ///
    /// `bucket` 与 `offset` 由本结构解析，其余参数复用 [`LogsQuery`] 的解析逻辑。
    /// `offset` 采用 JS `Date#getTimezoneOffset()` 语义（UTC - 本地，如 UTC+8 为 `-480`）。
    pub(crate) fn from_pairs(pairs: Vec<(String, String)>) -> Result<Self, QueryError> {
        let mut bucket = Bucket::Day;
        let mut offset_minutes = DEFAULT_OFFSET_MINUTES;

        for (key, value) in &pairs {
            match key.as_str() {
                "bucket" => {
                    bucket = Bucket::parse(value).ok_or_else(|| {
                        QueryError::Invalid(format!(
                            "无法识别的 bucket: {value}（可用 hour/day/week/month）"
                        ))
                    })?;
                }
                "offset" => {
                    let parsed = value
                        .parse::<i32>()
                        .map_err(|_| QueryError::Invalid(format!("offset 必须是整数: {value}")))?;
                    if !(MIN_OFFSET_MINUTES..=MAX_OFFSET_MINUTES).contains(&parsed) {
                        return Err(QueryError::Invalid(format!(
                            "offset 必须在 {MIN_OFFSET_MINUTES}~{MAX_OFFSET_MINUTES} 之间: {parsed}"
                        )));
                    }
                    offset_minutes = parsed;
                }
                _ => {}
            }
        }

        let filter = RecordFilter::from(LogsQuery::from_pairs(pairs)?);
        Ok(Self {
            filter,
            bucket,
            offset_minutes,
        })
    }

    /// 拆分为筛选条件、分桶粒度与时区偏移。
    pub fn into_parts(self) -> (RecordFilter, Bucket, i32) {
        (self.filter, self.bucket, self.offset_minutes)
    }
}

impl From<LogsQuery> for RecordFilter {
    fn from(query: LogsQuery) -> Self {
        Self {
            level: query.level,
            source: query.source,
            host: query.host,
            app: query.app,
            pid: query.pid,
            msg: query.msg,
            remote_ip: query.remote_ip,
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

impl<S> FromRequestParts<S> for StatsQuery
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

fn parse_level(value: &str) -> Result<u8, QueryError> {
    Level::parse(value).map(|level| level as u8).ok_or_else(|| {
        QueryError::Invalid(format!(
            "无法识别的 level: {value}（可用 0~5 或 fatal/error/warn/info/debug/trace）"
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
