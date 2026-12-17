//! # DuckDB 数据库模块
//!
//! 使用 `r2d2` 连接池管理 DuckDB 连接，数据库文件位于 `./data` 目录。

use std::{
    fs,
    path::{Path, PathBuf},
};

use duckdb::{DuckdbConnectionManager, ToSql, params, params_from_iter};
use r2d2::{Pool, PooledConnection};
use serde_json::{Value, to_string};
use time::format_description::well_known::Rfc3339;
use tracing::info;

use crate::{
    constant,
    error::DatabaseError,
    model::{
        log::{Level, Log, Record, StoredRecord},
        stats::{Bucket, LevelCounts, StatsBucket, StatsResponse},
    },
};

use crate::sql::*;

/// 连接池最大连接数。
const POOL_MAX_SIZE: u32 = 8;

/// 单次查询默认返回条数。
const DEFAULT_LOG_LIMIT: u32 = 100;

/// 单次查询最多返回条数。
const MAX_LOG_LIMIT: u32 = 500;

/// 日志查询筛选条件。
///
/// 同一字段内的多个值之间是 OR 关系，不同字段之间是 AND 关系。
/// 文本字段使用大小写不敏感的包含匹配；`keyword` 会同时搜索来源类型、
/// 应用名、进程号、结构化字段、发送端时间与来源 IP。
#[derive(Debug, Clone, Default)]
pub struct RecordFilter {
    /// 日志等级（0~5），多选。
    pub level: Vec<u8>,
    /// 来源类型，多选。
    pub source: Vec<String>,
    /// 主机名，多选。
    pub host: Vec<String>,
    /// 应用名，多选。
    pub app: Vec<String>,
    /// 进程号，多选。
    pub pid: Vec<String>,
    /// 日志信息，多选。
    pub msg: Vec<String>,
    /// 来源 IP，多选。
    pub remote_ip: Vec<String>,
    /// 全文关键字。
    pub keyword: Option<String>,
    /// 入库时间下界（含），如 `2026-12-01 00:00:00`。
    pub start: Option<String>,
    /// 入库时间上界（含）。
    pub end: Option<String>,
}

/// 连接池中的 DuckDB 连接。
pub type LogConnection = PooledConnection<DuckdbConnectionManager>;

/// DuckDB 连接池。
pub type LogPool = Pool<DuckdbConnectionManager>;

/// 数据库操作结果。
pub type DbResult<T> = Result<T, DatabaseError>;

/// 日志数据库句柄，克隆成本很低（内部共享同一个连接池）。
#[derive(Clone)]
pub struct LogDatabase {
    pool: LogPool,
}

impl LogDatabase {
    /// 使用默认路径打开数据库。
    pub fn new() -> DbResult<Self> {
        Self::ensure_data_dir()?;
        Self::open(Self::path())
    }

    /// 打开（或创建）指定路径的数据库并初始化表结构。
    pub fn open(path: impl AsRef<Path>) -> DbResult<Self> {
        let path = path.as_ref();
        let manager =
            DuckdbConnectionManager::file(path).map_err(|source| DatabaseError::Open {
                path: path.display().to_string(),
                source,
            })?;

        let pool = Pool::builder()
            .max_size(POOL_MAX_SIZE)
            .test_on_check_out(true)
            .build(manager)
            .map_err(|source| DatabaseError::CreatePool {
                path: path.display().to_string(),
                source,
            })?;

        let database = Self { pool };
        database.init_schema()?;

        info!(path = %path.display(), "DuckDB 数据库已就绪");
        Ok(database)
    }

    /// 数据库文件的完整路径（`./data/relog.duckdb`）。
    pub fn path() -> PathBuf {
        Path::new(constant::DATA_DIR).join(constant::DATABASE_FILE)
    }

    /// 获取连接池引用。
    pub fn pool(&self) -> &LogPool {
        &self.pool
    }

    /// 从连接池获取一个连接。
    pub fn connection(&self) -> DbResult<LogConnection> {
        self.pool.get().map_err(|source| DatabaseError::R2d2 {
            context: "无法从 DuckDB 连接池获取连接",
            source,
        })
    }

    /// 创建 `logs`、`settings` 表与自增序列。
    fn init_schema(&self) -> DbResult<()> {
        let connection = self.connection()?;
        connection
            .execute_batch(INIT_SQL)
            .map_err(|source| DatabaseError::DuckDb {
                context: "初始化数据库表失败",
                source,
            })?;
        Ok(())
    }

    /// 读取配置项，不存在时返回 `None`。
    pub fn get_setting(&self, key: &str) -> DbResult<Option<String>> {
        let connection = self.connection()?;
        connection
            .query_row(SELECT_SETTING_SQL, params![key], |row| row.get(0))
            .map(Some)
            .or_else(|source| match source {
                duckdb::Error::QueryReturnedNoRows => Ok(None),
                source => Err(DatabaseError::DuckDb {
                    context: "读取配置项失败",
                    source,
                }),
            })
    }

    /// 仅在配置项不存在时写入。
    pub fn insert_setting_if_absent(&self, key: &str, value: &str) -> DbResult<()> {
        let connection = self.connection()?;
        connection
            .execute(INSERT_SETTING_IF_ABSENT_SQL, params![key, value])
            .map_err(|source| DatabaseError::DuckDb {
                context: "初始化配置项失败",
                source,
            })?;
        Ok(())
    }

    /// 确保默认数据目录存在。
    fn ensure_data_dir() -> DbResult<()> {
        fs::create_dir_all(constant::DATA_DIR)
            .map_err(|source| DatabaseError::CreateDataDir { source })
    }
}

impl LogDatabase {
    /// 写入一条日志记录，返回自增 ID。
    pub fn insert_record(&self, record: &Record) -> DbResult<i64> {
        let fields = record
            .log
            .fields
            .as_ref()
            .map(to_string)
            .transpose()
            .map_err(|source| DatabaseError::Serialize { source })?;
        let level = record.log.level.map(|level| level as u8);
        // 截断到毫秒：RFC 3339 允许任意小数位，但部分前端 Date 只稳定支持 3 位。
        let ingest_time = record
            .ingest_time
            .replace_millisecond(record.ingest_time.millisecond())
            .unwrap_or(record.ingest_time)
            .format(&Rfc3339)
            .map_err(|source| DatabaseError::FormatTime { source })?;

        let connection = self.connection()?;
        let inserted = connection
            .execute(
                INSERT_LOG_SQL,
                params![
                    record.log.source,
                    record.log.host,
                    record.log.app,
                    record.log.pid,
                    level,
                    record.log.msg,
                    fields,
                    record.log.time,
                    ingest_time,
                    record.remote_ip,
                ],
            )
            .map_err(|source| DatabaseError::DuckDb {
                context: "写入日志失败",
                source,
            })?;

        if inserted != 1 {
            return Err(DatabaseError::UnexpectedRowCount {
                operation: "写入日志",
                affected: inserted,
            });
        }

        connection
            .query_row("SELECT currval('logs_id_seq')", [], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|source| DatabaseError::DuckDb {
                context: "读取新日志 ID 失败",
                source,
            })
    }

    /// 分页查询日志，按 ID 倒序返回。
    ///
    /// 不带筛选条件，保留给只需要分页的调用方。
    pub fn query_records(&self, limit: u32, offset: u32) -> DbResult<Vec<StoredRecord>> {
        self.query_records_filtered(&RecordFilter::default(), limit, offset)
    }

    /// 按筛选条件分页查询日志，按 ID 倒序返回。
    pub fn query_records_filtered(
        &self,
        filter: &RecordFilter,
        limit: u32,
        offset: u32,
    ) -> DbResult<Vec<StoredRecord>> {
        self.select_records_ordered(
            filter,
            normalize_limit(limit),
            Some(offset),
            None,
            "<",
            SELECT_LOGS_ORDER_SQL,
        )
    }

    /// 查询一批日志，多取一条以判断是否还有更旧的匹配记录。
    pub fn query_records_before_filtered(
        &self,
        filter: &RecordFilter,
        before_id: Option<i64>,
        size: u32,
    ) -> DbResult<Vec<StoredRecord>> {
        self.select_records_ordered(
            filter,
            normalize_limit(size) + 1,
            None,
            before_id,
            "<",
            SELECT_LOGS_CURSOR_ORDER_SQL,
        )
    }

    /// 查询指定 ID 之后（更新）的日志，按 ID 正序返回。
    pub fn query_records_after_filtered(
        &self,
        filter: &RecordFilter,
        after_id: i64,
        size: u32,
    ) -> DbResult<Vec<StoredRecord>> {
        self.select_records_ordered(
            filter,
            normalize_limit(size) + 1,
            None,
            Some(after_id),
            ">",
            SELECT_LOGS_AFTER_ORDER_SQL,
        )
    }

    fn select_records_ordered(
        &self,
        filter: &RecordFilter,
        limit: u32,
        offset: Option<u32>,
        cursor: Option<i64>,
        comparison: &str,
        order: &str,
    ) -> DbResult<Vec<StoredRecord>> {
        let (mut where_clause, mut query_params) = build_filter_clause(filter);
        if let Some(cursor) = cursor {
            if where_clause.is_empty() {
                where_clause.push_str("WHERE ");
            } else {
                where_clause.push_str(" AND ");
            }
            where_clause.push_str("id ");
            where_clause.push_str(comparison);
            where_clause.push_str(" ?");
            query_params.push(Box::new(cursor));
        }
        query_params.push(Box::new(i64::from(limit)));
        if let Some(offset) = offset {
            query_params.push(Box::new(i64::from(offset)));
        }

        let sql = format!("{SELECT_LOGS_BASE_SQL}\n{where_clause}\n{order}");
        let connection = self.connection()?;
        let mut statement = connection
            .prepare(&sql)
            .map_err(|source| DatabaseError::DuckDb {
                context: "准备日志查询失败",
                source,
            })?;

        let rows = statement
            .query_map(params_from_iter(query_params), |row| {
                let level: Option<u8> = row.get(7)?;
                let fields: Option<String> = row.get(9)?;

                Ok(StoredRecord {
                    id: row.get(0)?,
                    ingest_time: row.get(1)?,
                    remote_ip: row.get(2)?,
                    log: Log {
                        source: row.get(3)?,
                        host: row.get(4)?,
                        app: row.get(5)?,
                        pid: row.get(6)?,
                        level: level.and_then(Level::from_value),
                        msg: row.get(8)?,
                        fields: fields.as_deref().map(parse_fields),
                        time: row.get(10)?,
                    },
                })
            })
            .map_err(|source| DatabaseError::DuckDb {
                context: "执行日志查询失败",
                source,
            })?;

        let records =
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|source| DatabaseError::DuckDb {
                    context: "读取日志查询结果失败",
                    source,
                })?;
        Ok(records)
    }

    /// 查询最近的日志。
    pub fn recent_records(&self, limit: u32) -> DbResult<Vec<StoredRecord>> {
        self.query_records(limit, 0)
    }

    /// 统计日志总数。
    pub fn count_records(&self) -> DbResult<u64> {
        self.count_records_filtered(&RecordFilter::default())
    }

    /// 按筛选条件统计日志数量。
    pub fn count_records_filtered(&self, filter: &RecordFilter) -> DbResult<u64> {
        let (where_clause, query_params) = build_filter_clause(filter);
        let sql = format!("{COUNT_LOGS_BASE_SQL}\n{where_clause}");
        let connection = self.connection()?;
        let count: i64 = connection
            .query_row(&sql, params_from_iter(query_params), |row| row.get(0))
            .map_err(|source| DatabaseError::DuckDb {
                context: "统计日志数量失败",
                source,
            })?;
        Ok(count.max(0) as u64)
    }

    /// 按筛选条件统计总量、等级分布、去重应用/主机数与分桶数据。
    ///
    /// `offset_minutes` 采用 JS `Date#getTimezoneOffset()` 语义，
    /// 分桶时按 `ingest_time - offset_minutes` 换算成本地时间。
    pub fn stats_records_filtered(
        &self,
        filter: &RecordFilter,
        bucket: Bucket,
        offset_minutes: i32,
    ) -> DbResult<StatsResponse> {
        let (where_clause, totals_params) = build_filter_clause(filter);
        let connection = self.connection()?;

        let totals_sql = format!("{STATS_TOTALS_BASE_SQL}\n{where_clause}");
        let (total, apps, hosts): (i64, i64, i64) = connection
            .query_row(&totals_sql, params_from_iter(totals_params), |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .map_err(|source| DatabaseError::DuckDb {
                context: "统计日志总量失败",
                source,
            })?;

        let buckets_sql = STATS_BUCKETS_BASE_SQL
            .replace("{unit}", bucket.trunc_unit())
            .replace("{format}", bucket.format());
        let (_, filter_params) = build_filter_clause(filter);
        let mut bucket_params: SqlParameters = vec![Box::new(i64::from(offset_minutes))];
        bucket_params.extend(filter_params);
        let buckets_sql = format!("{buckets_sql}\n{where_clause}\nGROUP BY 1, 2\nORDER BY 1");

        let mut statement =
            connection
                .prepare(&buckets_sql)
                .map_err(|source| DatabaseError::DuckDb {
                    context: "准备日志分桶统计失败",
                    source,
                })?;
        let rows = statement
            .query_map(params_from_iter(bucket_params), |row| {
                let date: String = row.get(0)?;
                let level: Option<u8> = row.get(1)?;
                let count: i64 = row.get(2)?;
                Ok((date, level, count))
            })
            .map_err(|source| DatabaseError::DuckDb {
                context: "执行日志分桶统计失败",
                source,
            })?;

        let mut by_level = LevelCounts::default();
        let mut buckets: Vec<StatsBucket> = Vec::new();
        for row in rows {
            let (date, level, count) = row.map_err(|source| DatabaseError::DuckDb {
                context: "读取日志分桶统计结果失败",
                source,
            })?;
            let count = count.max(0) as u64;
            let level = level.and_then(Level::from_value);
            by_level.add(level, count);

            if let Some(current) = buckets.last_mut()
                && current.date == date
            {
                current.total += count;
                current.levels.add(level, count);
                continue;
            }

            let mut levels = LevelCounts::default();
            levels.add(level, count);
            buckets.push(StatsBucket {
                date,
                total: count,
                levels,
            });
        }

        Ok(StatsResponse {
            total: total.max(0) as u64,
            by_level,
            apps: apps.max(0) as u64,
            hosts: hosts.max(0) as u64,
            buckets,
        })
    }
}

/// 规范化分页大小。
fn normalize_limit(limit: u32) -> u32 {
    if limit == 0 {
        DEFAULT_LOG_LIMIT
    } else {
        limit.min(MAX_LOG_LIMIT)
    }
}

/// 动态 SQL 参数集合。
type SqlParameters = Vec<Box<dyn ToSql>>;

/// 生成日志查询的 WHERE 子句与绑定参数。
fn build_filter_clause(filter: &RecordFilter) -> (String, SqlParameters) {
    let mut conditions = Vec::new();
    let mut params: SqlParameters = Vec::new();

    push_in_filter(&mut conditions, &mut params, "level", &filter.level);
    push_text_filter(&mut conditions, &mut params, "source", &filter.source);
    push_text_filter(&mut conditions, &mut params, "host", &filter.host);
    push_text_filter(&mut conditions, &mut params, "app", &filter.app);
    push_text_filter(&mut conditions, &mut params, "pid", &filter.pid);
    push_text_filter(&mut conditions, &mut params, "msg", &filter.msg);
    push_text_filter(&mut conditions, &mut params, "remote_ip", &filter.remote_ip);

    if let Some(keyword) = &filter.keyword {
        let pattern = format!("%{keyword}%");
        conditions.push(
            "(source ILIKE ? OR host ILIKE ? OR app ILIKE ? OR pid ILIKE ? OR msg ILIKE ? \
             OR fields ILIKE ? OR timestamp ILIKE ? OR remote_ip ILIKE ?)"
                .to_owned(),
        );
        for _ in 0..8 {
            params.push(Box::new(pattern.clone()));
        }
    }

    if let Some(start) = &filter.start {
        conditions.push("CAST(ingest_time AS TIMESTAMP) >= CAST(? AS TIMESTAMP)".to_owned());
        params.push(Box::new(start.clone()));
    }
    if let Some(end) = &filter.end {
        conditions.push("CAST(ingest_time AS TIMESTAMP) <= CAST(? AS TIMESTAMP)".to_owned());
        params.push(Box::new(end.clone()));
    }

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };

    (where_clause, params)
}

/// 追加 `column IN (...)` 条件，同一字段内为 OR 关系。
fn push_in_filter<T>(
    conditions: &mut Vec<String>,
    params: &mut SqlParameters,
    column: &str,
    values: &[T],
) where
    T: ToSql + Clone + 'static,
{
    if values.is_empty() {
        return;
    }

    let placeholders = vec!["?"; values.len()].join(", ");
    conditions.push(format!("{column} IN ({placeholders})"));
    for value in values {
        params.push(Box::new(value.clone()));
    }
}

/// 追加同一列的多个包含匹配条件，同一字段内为 OR 关系。
fn push_text_filter(
    conditions: &mut Vec<String>,
    params: &mut SqlParameters,
    column: &str,
    values: &[String],
) {
    if values.is_empty() {
        return;
    }

    let mut clauses = Vec::new();
    for _ in values {
        clauses.push(format!("{column} ILIKE ?"));
    }
    conditions.push(format!("({})", clauses.join(" OR ")));
    for value in values {
        params.push(Box::new(format!("%{value}%")));
    }
}

/// 解析数据库中的结构化字段 JSON；损坏时返回 `null`。
fn parse_fields(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or(Value::Null)
}
