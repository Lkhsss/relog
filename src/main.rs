use std::net::SocketAddr;

use tokio::{
    io::{AsyncBufReadExt, BufReader},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
};
use tokio_util::sync::CancellationToken;
use tracing::{Level, debug, info, span, warn};

use crate::{
    constant::{SYSLOG_MAX_MESSAGE_LEN, SYSLOG_PORT},
    database::LogDatabase,
    error::Error,
    syslog::SyslogMessage,
};

pub mod constant;
pub mod database;
pub mod error;
pub mod extractor;
pub mod handler;
pub mod logger;
pub mod model;
pub mod router;
pub mod sql;
pub mod syslog;
pub mod test;

#[tokio::main]
async fn main() -> Result<(), Error> {
    // 日志初始化
    logger::init();

    let span = span!(Level::INFO, "startup");
    let _enter = span.enter();

    // 全局取消令牌：任意服务需要退出时，统一通知 HTTP 与 syslog 任务
    let shutdown = CancellationToken::new();

    // ---------------- 数据库 ----------------
    let database = database::LogDatabase::new()?;
    let app_state = router::AppState {
        db: database.clone(),
    };

    // ---------------- HTTP 面板服务 ----------------
    let http_addr = format!("{}:{}", constant::ADDR, constant::DASH_PORT);
    let http_listener = TcpListener::bind(&http_addr).await?;
    info!(%http_addr, "HTTP 面板服务已启动");

    let http_token = shutdown.child_token();
    let http_task: JoinHandle<Result<(), Error>> = tokio::spawn(async move {
        axum::serve(http_listener, router::builder(app_state))
            // 取消后停止接收新连接，并等待在途请求完成
            .with_graceful_shutdown(http_token.cancelled_owned())
            .await
            .map_err(Error::from)
    });

    // ---------------- syslog TCP 收集服务 ----------------
    let syslog_addr = format!("{}:{}", constant::ADDR, SYSLOG_PORT);
    let syslog_listener = TcpListener::bind(&syslog_addr).await?;
    info!(%syslog_addr, "syslog TCP 服务已启动");

    let syslog_token = shutdown.child_token();
    let syslog_task: JoinHandle<Result<(), Error>> =
        tokio::spawn(serve_syslog(syslog_listener, syslog_token, database));

    // ---------------- 等待退出信号 ----------------
    wait_for_shutdown_signal().await?;
    info!("收到退出信号，开始关闭服务");

    // 同时通知 HTTP 与 syslog 服务退出
    shutdown.cancel();

    // 等待所有任务结束，并汇总错误
    let mut first_error = None;
    for (name, task) in [("HTTP", http_task), ("syslog", syslog_task)] {
        match task.await {
            Ok(Ok(())) => info!(service = name, "服务已停止"),
            Ok(Err(err)) => {
                warn!(service = name, %err, "服务异常退出");
                first_error.get_or_insert(err);
            }
            Err(err) => {
                warn!(service = name, %err, "服务任务异常终止");
                first_error.get_or_insert(err.into());
            }
        }
    }

    if let Some(err) = first_error {
        return Err(err);
    }

    info!("所有服务已退出");
    Ok(())
}

/// 接受并分发 syslog TCP 连接。
///
/// 每个连接通过 `child_token()` 派生取消令牌，服务退出时可一并取消；
/// 连接任务由 `JoinSet` 统一回收，避免任务泄漏。
async fn serve_syslog(
    listener: TcpListener,
    token: CancellationToken,
    database: LogDatabase,
) -> Result<(), Error> {
    let mut connections = JoinSet::new();

    loop {
        tokio::select! {
            // 优先响应取消信号
            biased;

            _ = token.cancelled() => break,

            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, peer)) => {
                        let connection_token = token.child_token();
                        let connection_database = database.clone();
                        connections.spawn(handle_syslog_connection(
                            stream,
                            peer,
                            connection_token,
                            connection_database,
                        ));
                    }
                    Err(err) => {
                        // 单次 accept 失败（如 fd 耗尽）不应终止整个服务
                        warn!(%err, "syslog 接受连接失败");
                    }
                }
            }

            // 回收已结束的连接任务
            Some(result) = connections.join_next(), if !connections.is_empty() => {
                if let Err(err) = result {
                    warn!(%err, "syslog 连接任务异常终止");
                }
            }
        }
    }

    // 主动释放监听套接字，拒绝后续连接
    drop(listener);
    info!("syslog 服务已停止接受新连接，等待现有连接关闭");

    // 各连接任务监听到 child token 取消后会自行退出
    while let Some(result) = connections.join_next().await {
        if let Err(err) = result {
            warn!(%err, "syslog 连接任务异常终止");
        }
    }

    info!("syslog 服务已停止");
    Ok(())
}

/// 处理单个 syslog TCP 连接，按换行符切分消息（RFC 6587 非透明帧）。
async fn handle_syslog_connection(
    stream: TcpStream,
    peer: SocketAddr,
    token: CancellationToken,
    database: LogDatabase,
) -> Result<(), Error> {
    // syslog 消息通常较小，禁用 Nagle 以降低延迟
    stream.set_nodelay(true)?;

    debug!(%peer, "syslog 客户端已连接");

    let mut reader = BufReader::new(stream);
    let mut line = Vec::with_capacity(1024);

    loop {
        line.clear();

        let read = tokio::select! {
            biased;
            _ = token.cancelled() => break,
            result = reader.read_until(b'\n', &mut line) => result?,
        };

        // 对端正常关闭连接
        if read == 0 {
            break;
        }

        if line.len() > SYSLOG_MAX_MESSAGE_LEN {
            warn!(%peer, len = line.len(), "syslog 消息超长，已丢弃");
            continue;
        }

        let raw = String::from_utf8_lossy(&line);
        let raw = raw.trim_end_matches(['\r', '\n']);

        if raw.is_empty() {
            continue;
        }

        match SyslogMessage::parse(raw) {
            Ok(message) => {
                save_log(&database, peer, message).await;
            }
            Err(err) => {
                warn!(%peer, %err, "syslog 解析失败，按原始报文存储");
                save_raw_log(&database, peer, raw).await;
            }
        }
    }

    debug!(%peer, "syslog 客户端已断开");
    Ok(())
}

/// 将解析成功的日志异步写入数据库。
async fn save_log(database: &LogDatabase, peer: SocketAddr, message: SyslogMessage) {
    let writer = database.clone();
    let peer_text = peer.to_string();

    match tokio::task::spawn_blocking(move || writer.insert_log(&peer_text, &message)).await {
        Ok(Ok(id)) => debug!(%peer, id, "syslog 已写入数据库"),
        Ok(Err(err)) => warn!(%peer, %err, "syslog 写入数据库失败"),
        Err(err) => warn!(%peer, %err, "syslog 写库任务异常终止"),
    }
}

/// 将无法解析的原始报文异步写入数据库。
async fn save_raw_log(database: &LogDatabase, peer: SocketAddr, raw: &str) {
    let writer = database.clone();
    let peer_text = peer.to_string();
    let raw = raw.to_owned();

    match tokio::task::spawn_blocking(move || writer.insert_raw(&peer_text, &raw)).await {
        Ok(Ok(id)) => debug!(%peer, id, "原始 syslog 已写入数据库"),
        Ok(Err(err)) => warn!(%peer, %err, "原始 syslog 写入数据库失败"),
        Err(err) => warn!(%peer, %err, "原始 syslog 写库任务异常终止"),
    }
}

/// 等待 Ctrl+C（Unix 上同时支持 SIGTERM）。
async fn wait_for_shutdown_signal() -> Result<(), Error> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};

        let mut sigterm = signal(SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result?,
            _ = sigterm.recv() => {}
        }
    }

    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await?;

    Ok(())
}
