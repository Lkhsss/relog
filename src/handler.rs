use std::net::SocketAddr;

use axum::{
    Json,
    extract::{ConnectInfo, State},
    http::StatusCode,
};
use time::OffsetDateTime;

use crate::{
    database::RecordFilter,
    error::{DatabaseError, Error},
    extractor::{LogsQuery, StatsQuery},
    model::{
        log::{Log, Record, StoredRecord},
        response::{IngestResponse, PageResponse},
        stats::StatsResponse,
    },
    router::AppState,
};

/// 按筛选条件分页查询最近的日志。
pub async fn list_logs(
    State(state): State<AppState>,
    query: LogsQuery,
) -> Result<Json<PageResponse>, Error> {
    let page = query.page();
    let size = query.size();
    let offset = query.offset();
    let filter = RecordFilter::from(query);

    let database = state.db.clone();
    let (total, data) = tokio::task::spawn_blocking(move || {
        let total = database.count_records_filtered(&filter)?;
        let data: Vec<StoredRecord> = database.query_records_filtered(&filter, size, offset)?;
        Ok::<_, DatabaseError>((total, data))
    })
    .await??;

    Ok(Json(PageResponse {
        page,
        size,
        total,
        data,
    }))
}

/// 按筛选条件统计日志数量。
pub async fn count(State(state): State<AppState>, query: LogsQuery) -> Result<Json<u64>, Error> {
    let filter = RecordFilter::from(query);
    let database = state.db.clone();

    let count =
        tokio::task::spawn_blocking(move || database.count_records_filtered(&filter)).await??;

    Ok(Json(count))
}

/// 按筛选条件聚合日志统计信息。
pub async fn stats(
    State(state): State<AppState>,
    query: StatsQuery,
) -> Result<Json<StatsResponse>, Error> {
    let (filter, bucket, offset_minutes) = query.into_parts();
    let database = state.db.clone();

    let stats = tokio::task::spawn_blocking(move || {
        database.stats_records_filtered(&filter, bucket, offset_minutes)
    })
    .await??;

    Ok(Json(stats))
}

/// 接收一条上报日志并写入数据库。
pub async fn ingest_log(
    State(state): State<AppState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Json(log): Json<Log>,
) -> Result<(StatusCode, Json<IngestResponse>), Error> {
    if log.app.trim().is_empty() {
        return Err(Error::Validation("app 不能为空".to_owned()));
    }
    if log.msg.trim().is_empty() {
        return Err(Error::Validation("msg 不能为空".to_owned()));
    }

    let record = Record::new(log, OffsetDateTime::now_utc(), remote.ip().to_string());
    let database = state.db.clone();
    let id = tokio::task::spawn_blocking(move || database.insert_record(&record)).await??;

    Ok((StatusCode::CREATED, Json(IngestResponse { id })))
}
