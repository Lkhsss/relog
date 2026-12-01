//! # 常量库

pub const PORT: u16 = 8080;

pub const ADDR: &str = if cfg!(debug_assertions) {
    "127.0.0.1"
} else {
    "0.0.0.0"
};

pub const LOG_LEVEL: tracing::Level = tracing::Level::INFO;
