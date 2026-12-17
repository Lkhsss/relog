use super::*;

use crate::model::log::StoredRecord;

/// 分页响应。
#[derive(Debug, Clone, Serialize)]
pub struct PageResponse {
    /// 当前页码，从 1 开始。
    pub page: u32,
    /// 每页条数。
    pub size: u32,
    /// 当前筛选条件下的总条数。
    pub total: u64,
    /// 当前页数据。
    pub data: Vec<StoredRecord>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum LogsResponse {
    Page(PageResponse),
    Cursor {
        total: u64,
        data: Vec<StoredRecord>,
        has_more: bool,
        next_cursor: Option<String>,
    },
}

/// 日志上报成功的响应。
#[derive(Debug, Clone, Serialize)]
pub struct IngestResponse {
    /// 新记录的自增 ID。
    pub id: i64,
}
