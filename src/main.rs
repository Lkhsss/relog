use tracing::{Level, info, span};
pub mod constant;
pub mod logger;
pub mod model;
pub mod router;
pub mod test;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 日志初始化
    logger::init();

    let span = span!(Level::INFO, "startup");
    let _enter = span.enter();

    let app = router::builder();

    info!("Running on http://{}:{}", constant::ADDR, constant::PORT);
    let listener =
        tokio::net::TcpListener::bind(format!("{}:{}", constant::ADDR, constant::PORT)).await?;

    axum::serve(listener, app).await?;
    Ok(())
}
