use std::net::SocketAddr;

use tracing::{Level, info, span};

use crate::{constant::DASH_PORT, error::Error};

pub mod auth;
pub mod constant;
pub mod database;
pub mod error;
pub mod extractor;
pub mod handler;
pub mod logger;
pub mod model;
pub mod router;
pub mod sql;
pub mod test;

#[tokio::main]
async fn main() -> Result<(), Error> {
    // 日志初始化
    logger::init();

    let span = span!(Level::INFO, "startup");
    let _enter = span.enter();

    // ---------------- 数据库 ----------------
    let db = database::LogDatabase::new()?;
    let app_state = router::AppState {
        auth: auth::AuthConfig::from_env(&db)?,
        db,
    };

    // ---------------- HTTP 面板服务（axum） ----------------
    let http_addr = format!("{}:{}", constant::ADDR, DASH_PORT);
    info!(%http_addr, "HTTP 面板服务已启动");

    let app = router::builder(app_state);

    info!("Running on http://{}", http_addr);
    let listener = tokio::net::TcpListener::bind(http_addr).await?;

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
