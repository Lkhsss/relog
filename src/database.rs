//! # DuckDB 数据库模块
//!
//! 使用 `r2d2` 连接池管理 DuckDB 连接，数据库文件位于 `./data` 目录。

use std::{
    fs,
    path::{Path, PathBuf},
};

use duckdb::{DuckdbConnectionManager, ToSql, params, params_from_iter};
use r2d2::{Pool, PooledConnection};
use serde::Serialize;
use serde_json::Value;
use tracing::info;

use crate::{
    constant,
    error::DatabaseError,
    syslog::{Severity, StructuredDataElement, SyslogMessage},
};

use crate::sql::*;

/// 连接池最大连接数。
const POOL_MAX_SIZE: u32 = 8;

/// 单次查询默认返回条数。
const DEFAULT_LOG_LIMIT: u32 = 100;

/// 单次查询最多返回条数。
const MAX_LOG_LIMIT: u32 = 500;

/// 查询返回的一条日志记录。
#[derive(Debug, Clone, Serialize)]
pub struct LogRecord {
    /// 自增主键。
    pub id: i64,
    /// 入库时间，由 DuckDB 以字符串返回。
    pub received_at: String,
    /// `rfc5424`、`rfc3164` 或 `raw`。
    pub format: String,
    /// 设施；原始报文为 `None`。
    pub facility: Option<u8>,
    /// 严重级别数值；原始报文为 `None`。
    pub severity: Option<u8>,
    /// 严重级别名称。
    pub severity_name: Option<String>,
    /// RFC 5424 VERSION。
    pub version: Option<u16>,
    /// 报文中的原始时间戳。
    pub timestamp: Option<String>,
    /// 主机名。
    pub hostname: Option<String>,
    /// 应用名。
    pub app_name: Option<String>,
    /// 进程号。
    pub process_id: Option<String>,
    /// 消息 ID。
    pub message_id: Option<String>,
    /// 结构化数据（JSON）。
    pub structured_data: Value,
    /// 消息正文。
    pub message: Option<String>,
    /// 来源地址。
    pub peer: String,
}
/// 日志查询筛选条件。
///
/// 同一字段内的多个值之间是 OR 关系，不同字段之间是 AND 关系。
/// 文本字段使用大小写不敏感的包含匹配；`keyword` 会同时搜索正文、格式、
/// 时间戳、主机名、应用名、进程号、消息 ID、结构化数据和来源地址。
#[derive(Debug, Clone, Default)]
pub struct LogFilter {
    /// 严重级别（0~7），多选。
    pub severity: Vec<u8>,
    /// 设施（0~23），多选。
    pub facility: Vec<u8>,
    /// 报文格式：`rfc5424`、`rfc3164` 或 `raw`，多选。
    pub format: Vec<String>,
    /// 主机名，多选。
    pub hostname: Vec<String>,
    /// 应用名，多选。
    pub app_name: Vec<String>,
    /// 进程号，多选。
    pub process_id: Vec<String>,
    /// 消息 ID，多选。
    pub message_id: Vec<String>,
    /// 来源地址，多选。
    pub peer: Vec<String>,
    /// RFC 5424 VERSION，多选。
    pub version: Vec<u16>,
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

    /// 创建 `logs` 表与自增序列。
    fn init_schema(&self) -> DbResult<()> {
        let connection = self.connection()?;
        connection
            .execute_batch(INIT_SQL)
            .map_err(|source| DatabaseError::DuckDb {
                context: "初始化 logs 表失败",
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
    /// 写入一条已解析的 syslog 日志，返回自增 ID。
    pub fn insert_log(&self, peer: &str, message: &SyslogMessage) -> DbResult<i64> {
        let structured_data = structured_data_json(&message.structured_data);
        let connection = self.connection()?;

        let inserted = connection
            .execute(
                INSERT_LOG_SQL,
                params![
                    message.format.name(),
                    message.facility,
                    message.severity as u8,
                    message.version,
                    message.timestamp,
                    message.hostname,
                    message.app_name,
                    message.process_id,
                    message.message_id,
                    structured_data,
                    message.message,
                    peer,
                ],
            )
            .map_err(|source| DatabaseError::DuckDb {
                context: "写入 syslog 日志失败",
                source,
            })?;

        if inserted != 1 {
            return Err(DatabaseError::UnexpectedRowCount {
                operation: "写入 syslog 日志",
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

    /// 写入一条无法解析的原始报文。
    pub fn insert_raw(&self, peer: &str, raw: &str) -> DbResult<i64> {
        let connection = self.connection()?;
        let inserted = connection
            .execute(INSERT_RAW_SQL, params![raw, peer])
            .map_err(|source| DatabaseError::DuckDb {
                context: "写入原始 syslog 日志失败",
                source,
            })?;

        if inserted != 1 {
            return Err(DatabaseError::UnexpectedRowCount {
                operation: "写入原始 syslog 日志",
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
    pub fn query_logs(&self, limit: u32, offset: u32) -> DbResult<Vec<LogRecord>> {
        self.query_logs_filtered(&LogFilter::default(), limit, offset)
    }

    /// 按筛选条件分页查询日志，按 ID 倒序返回。
    pub fn query_logs_filtered(
        &self,
        filter: &LogFilter,
        limit: u32,
        offset: u32,
    ) -> DbResult<Vec<LogRecord>> {
        let limit = normalize_limit(limit);
        let (where_clause, mut query_params) = build_filter_clause(filter);
        query_params.push(Box::new(i64::from(limit)));
        query_params.push(Box::new(i64::from(offset)));

        let sql = format!("{SELECT_LOGS_BASE_SQL}\n{where_clause}\n{SELECT_LOGS_ORDER_SQL}");
        let connection = self.connection()?;
        let mut statement = connection
            .prepare(&sql)
            .map_err(|source| DatabaseError::DuckDb {
                context: "准备日志查询失败",
                source,
            })?;

        let rows = statement
            .query_map(params_from_iter(query_params), |row| {
                let severity: Option<u8> = row.get(4)?;
                let severity_name = severity
                    .and_then(Severity::from_value)
                    .map(|severity| severity.name().to_owned());

                Ok(LogRecord {
                    id: row.get(0)?,
                    received_at: row.get(1)?,
                    format: row.get(2)?,
                    facility: row.get(3)?,
                    severity,
                    severity_name,
                    version: row.get(5)?,
                    timestamp: row.get(6)?,
                    hostname: row.get(7)?,
                    app_name: row.get(8)?,
                    process_id: row.get(9)?,
                    message_id: row.get(10)?,
                    structured_data: parse_structured_data(&row.get::<_, String>(11)?),
                    message: row.get(12)?,
                    peer: row.get(13)?,
                })
            })
            .map_err(|source| DatabaseError::DuckDb {
                context: "执行日志查询失败",
                source,
            })?;

        let logs = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|source| DatabaseError::DuckDb {
                context: "读取日志查询结果失败",
                source,
            })?;
        Ok(logs)
    }

    /// 查询最近的日志。
    pub fn recent_logs(&self, limit: u32) -> DbResult<Vec<LogRecord>> {
        self.query_logs(limit, 0)
    }

    /// 统计日志总数。
    pub fn count_logs(&self) -> DbResult<u64> {
        self.count_logs_filtered(&LogFilter::default())
    }

    /// 按筛选条件统计日志数量。
    pub fn count_logs_filtered(&self, filter: &LogFilter) -> DbResult<u64> {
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
fn build_filter_clause(filter: &LogFilter) -> (String, SqlParameters) {
    let mut conditions = Vec::new();
    let mut params: SqlParameters = Vec::new();

    push_in_filter(&mut conditions, &mut params, "severity", &filter.severity);
    push_in_filter(&mut conditions, &mut params, "facility", &filter.facility);
    push_in_filter(&mut conditions, &mut params, "format", &filter.format);
    push_in_filter(&mut conditions, &mut params, "version", &filter.version);

    push_text_filter(&mut conditions, &mut params, "hostname", &filter.hostname);
    push_text_filter(&mut conditions, &mut params, "app_name", &filter.app_name);
    push_text_filter(
        &mut conditions,
        &mut params,
        "process_id",
        &filter.process_id,
    );
    push_text_filter(
        &mut conditions,
        &mut params,
        "message_id",
        &filter.message_id,
    );
    push_text_filter(&mut conditions, &mut params, "peer", &filter.peer);

    if let Some(keyword) = &filter.keyword {
        let pattern = format!("%{keyword}%");
        conditions.push(
            "(message ILIKE ? OR format ILIKE ? OR timestamp ILIKE ? OR hostname ILIKE ? \
             OR app_name ILIKE ? OR process_id ILIKE ? OR message_id ILIKE ? \
             OR structured_data ILIKE ? OR peer ILIKE ?)"
                .to_owned(),
        );
        for _ in 0..9 {
            params.push(Box::new(pattern.clone()));
        }
    }

    if let Some(start) = &filter.start {
        conditions.push("received_at >= CAST(? AS TIMESTAMP)".to_owned());
        params.push(Box::new(start.clone()));
    }
    if let Some(end) = &filter.end {
        conditions.push("received_at <= CAST(? AS TIMESTAMP)".to_owned());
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

/// 将结构化数据序列化为 JSON。
fn structured_data_json(elements: &[StructuredDataElement]) -> String {
    let elements = elements
        .iter()
        .map(|element| {
            let parameters = element
                .parameters
                .iter()
                .map(|(name, value)| {
                    serde_json::json!({
                        "name": name.as_str(),
                        "value": value.as_str(),
                    })
                })
                .collect::<Vec<_>>();

            serde_json::json!({
                "id": element.id.as_str(),
                "parameters": parameters,
            })
        })
        .collect::<Vec<_>>();

    Value::Array(elements).to_string()
}

/// 解析数据库中的结构化数据 JSON；损坏时返回空数组。
fn parse_structured_data(raw: &str) -> Value {
    match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(_) => Value::Array(Vec::new()),
    }
}
