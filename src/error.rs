use thiserror::Error;

/// syslog 反序列化错误。
#[derive(Error, Debug, Clone, PartialEq, Eq)]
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
