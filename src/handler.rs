use crate::{
    database::LogFilter,
    error::{DatabaseError, Error},
    extractor::LogsQuery,
    model::PageResponse,
    router::AppState,
};
use axum::{Json, extract::State};

/// 按筛选条件分页查询最近写入的 syslog 日志。
pub async fn list_logs(
    State(state): State<AppState>,
    query: LogsQuery,
) -> Result<Json<PageResponse>, Error> {
    let page = query.page();
    let size = query.size();
    let offset = query.offset();
    let filter = LogFilter::from(query);

    let database = state.db.clone();
    let (total, data) = tokio::task::spawn_blocking(move || {
        let total = database.count_logs_filtered(&filter)?;
        let data = database.query_logs_filtered(&filter, size, offset)?;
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
    let filter = LogFilter::from(query);
    let database = state.db.clone();

    let count =
        tokio::task::spawn_blocking(move || database.count_logs_filtered(&filter)).await??;

    Ok(Json(count))
}
