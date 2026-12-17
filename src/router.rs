use axum::{
    Router,
    http::StatusCode,
    middleware,
    routing::{get, post},
};
use memory_serve::MemoryServe;

use crate::{
    auth::{self, AuthConfig, require_auth},
    database::LogDatabase,
    handler::{count, ingest_log, list_logs, stats, version},
};

/// 全局应用状态。
#[derive(Clone)]
pub struct AppState {
    /// 日志数据库。
    pub db: LogDatabase,
    /// 鉴权配置。
    pub auth: AuthConfig,
}

pub fn builder(state: AppState) -> Router {
    let spa = spa().into_router();
    // 先为 API 路由注入状态，再与无状态的 SPA 路由合并
    let api = api(state);

    Router::new().nest("/api", api).merge(spa)
}

pub fn spa() -> MemoryServe {
    // 前端使用 history 路由，未匹配的路径回退到 index.html；
    // /api 下的未知路径由 `api()` 的 fallback 返回 404，不会落到这里。
    memory_serve::load!()
        .fallback(Some("/index.html"))
        .fallback_status(StatusCode::OK)
}

pub fn api(state: AppState) -> Router {
    // 需要登录才能访问的接口
    let protected = Router::new()
        .route("/auth", get(auth::auth_status))
        .route("/logs", get(list_logs))
        .route("/count", get(count))
        .route("/stats", get(stats))
        .route_layer(middleware::from_fn_with_state(
            state.auth.clone(),
            require_auth,
        ));

    Router::new()
        // 日志上报保持公开，供 fluent-bit 等采集端直接写入
        .route("/logs", post(ingest_log))
        .route("/login", post(auth::login))
        .route("/logout", post(auth::logout))
        .route("/health", get(async || StatusCode::OK))
        .route("/version", get(version))
        .merge(protected)
        .fallback(api_not_found)
        .with_state(state)
}

/// `/api` 下未匹配的路径返回 404，避免被 SPA 回退成 index.html。
async fn api_not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}
