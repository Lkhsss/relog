//! 日志模块
use tracing_subscriber::EnvFilter;

use crate::constant;

pub fn init() {
    let filter = EnvFilter::new(format!(
        "none,{}={}",
        env!("CARGO_PKG_NAME"),
        constant::LOG_LEVEL
    ));

    tracing_subscriber::fmt()
        .with_max_level(constant::LOG_LEVEL)
        .with_env_filter(filter) // 只看 INFO 及以上
        .init();
}
