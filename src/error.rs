//! # 项目统一错误类型

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use thiserror::Error as ThisError;

/// 应用统一错误。
#[derive(Debug, ThisError)]
pub enum Error {
    /// syslog 解析错误。
    #[error(transparent)]
    Parse(#[from] ParseError),

    /// HTTP 查询参数错误。
    #[error(transparent)]
    Query(#[from] QueryError),

    /// 数据库错误。
    #[error(transparent)]
    Database(#[from] DatabaseError),

    /// IO 错误。
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),

    /// 后台任务异常终止。
    #[error("后台任务异常终止: {0}")]
    Join(#[from] tokio::task::JoinError),
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::Parse(_) | Self::Query(_) => StatusCode::BAD_REQUEST,
            Self::Database(_) | Self::Io(_) | Self::Join(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };

        if status.is_server_error() {
            tracing::error!(error = %self, "请求处理失败");
            (status, "服务器内部错误").into_response()
        } else {
            (status, self.to_string()).into_response()
        }
    }
}

/// HTTP 查询参数错误。
#[derive(Debug, ThisError)]
pub enum QueryError {
    /// Axum/serde 无法解析 query string。
    #[error("查询参数格式错误")]
    Format,

    /// 参数值非法。
    #[error("{0}")]
    Invalid(String),
}

/// 数据库错误。
#[derive(Debug, ThisError)]
pub enum DatabaseError {
    /// 创建数据目录失败。
    #[error("无法创建数据目录: {source}")]
    CreateDataDir {
        #[source]
        source: std::io::Error,
    },

    /// 打开数据库失败。
    #[error("无法打开 DuckDB 数据库 {path}: {source}")]
    Open {
        path: String,
        #[source]
        source: duckdb::Error,
    },

    /// 创建连接池失败。
    #[error("无法创建 DuckDB 连接池 {path}: {source}")]
    CreatePool {
        path: String,
        #[source]
        source: r2d2::Error,
    },

    /// DuckDB 操作失败。
    #[error("{context}: {source}")]
    DuckDb {
        context: &'static str,
        #[source]
        source: duckdb::Error,
    },

    /// 连接池操作失败。
    #[error("{context}: {source}")]
    R2d2 {
        context: &'static str,
        #[source]
        source: r2d2::Error,
    },

    /// 写入影响行数不符合预期。
    #[error("{operation}失败：影响行数为 {affected}")]
    UnexpectedRowCount {
        operation: &'static str,
        affected: usize,
    },
}

/// syslog 反序列化错误。
#[derive(ThisError, Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    #[error("报文为空")]
    Empty,
    #[error("缺少 `<PRI>` 前缀。")]
    MissingPriority,
    #[error("PRI 不是合法数字")]
    InvalidPriority,
    #[error("PRI {0} 超出 RFC 规定的 0~191")]
    PriorityOutOfRange(u16),
    #[error("RFC 5424 VERSION 非法")]
    InvalidVersion,
    #[error("缺少字段 {0}")]
    MissingHeaderField(&'static str),
    #[error("字段 {0} 非法")]
    InvalidHeaderField(&'static str),
    #[error("结构化数据非法: {0}")]
    InvalidStructuredData(&'static str),
    #[error("结构化数据结束后存在非法字符")]
    TrailingData,
    #[error("既不是 RFC 5424 也不是 RFC 3164")]
    UnsupportedFormat,
}
