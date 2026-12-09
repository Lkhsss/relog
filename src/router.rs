use axum::{Router, routing::get};
use memory_serve::MemoryServe;

use crate::{
    database::LogDatabase,
    handler::{count, ingest_log, list_logs, stats},
};

/// 全局应用状态。
#[derive(Clone)]
pub struct AppState {
    /// 日志数据库。
    pub db: LogDatabase,
}

pub fn builder(state: AppState) -> Router {
    let spa = spa().into_router();
    // 先为 API 路由注入状态，再与无状态的 SPA 路由合并
    let api = api().with_state(state);

    Router::new().nest("/api", api).merge(spa)
}

pub fn spa() -> MemoryServe {
    memory_serve::load!()
}

pub fn api() -> Router<AppState> {
    Router::new()
        // .route("/hello", get(|| async { "Hello!" }))
        .route("/logs", get(list_logs).post(ingest_log))
        .route("/count", get(count))
        .route("/stats", get(stats))
}
