//! # 常量库

pub const DASH_PORT: u16 = 8080;

pub const ADDR: &str = if cfg!(debug_assertions) {
    "127.0.0.1"
} else {
    "0.0.0.0"
};

pub const LOG_LEVEL: tracing::Level = if cfg!(debug_assertions) {
    tracing::Level::DEBUG
} else {
    tracing::Level::INFO
};

/// 数据目录（相对当前工作目录）。
pub const DATA_DIR: &str = "./data";

/// DuckDB 数据库文件名。
pub const DATABASE_FILE: &str = "relog.duckdb";
