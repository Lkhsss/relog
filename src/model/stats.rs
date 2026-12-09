//! # 日志统计模型
//!
//! [`Bucket`] 描述统计分桶粒度，[`StatsResponse`] 是 `/api/stats` 的响应结构。

use serde::Serialize;

use crate::model::log::Level;

/// 统计分桶粒度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    /// 按小时。
    Hour,
    /// 按天。
    Day,
    /// 按周（周一为起点）。
    Week,
    /// 按月。
    Month,
}

impl Bucket {
    /// 解析分桶粒度，大小写不敏感。
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "hour" => Self::Hour,
            "day" => Self::Day,
            "week" => Self::Week,
            "month" => Self::Month,
            _ => return None,
        })
    }

    /// DuckDB `date_trunc` 使用的单位。
    pub const fn trunc_unit(&self) -> &'static str {
        match self {
            Self::Hour => "hour",
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    /// 桶起点的输出格式。
    pub const fn format(&self) -> &'static str {
        match self {
            Self::Hour => "%Y-%m-%dT%H:00:00",
            Self::Day | Self::Week => "%Y-%m-%d",
            Self::Month => "%Y-%m",
        }
    }
}

/// 各日志等级的计数，未出现的等级不会序列化。
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct LevelCounts {
    #[serde(skip_serializing_if = "is_zero")]
    pub fatal: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub error: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub warn: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub info: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub debug: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub trace: u64,
    /// 未设置等级的日志。
    #[serde(skip_serializing_if = "is_zero")]
    pub unknown: u64,
}

impl LevelCounts {
    /// 累加一个等级的计数，`None` 归入 `unknown`。
    pub fn add(&mut self, level: Option<Level>, count: u64) {
        match level {
            Some(Level::Fatal) => self.fatal += count,
            Some(Level::Error) => self.error += count,
            Some(Level::Warn) => self.warn += count,
            Some(Level::Info) => self.info += count,
            Some(Level::Debug) => self.debug += count,
            Some(Level::Trace) => self.trace += count,
            None => self.unknown += count,
        }
    }

    /// 所有等级计数之和。
    pub const fn total(&self) -> u64 {
        self.fatal + self.error + self.warn + self.info + self.debug + self.trace + self.unknown
    }
}

/// 一个统计桶。
#[derive(Debug, Clone, Serialize)]
pub struct StatsBucket {
    /// 本地时间的桶起点，格式随粒度变化。
    pub date: String,
    /// 桶内日志总数。
    pub total: u64,
    /// 桶内各等级计数。
    pub levels: LevelCounts,
}

/// `/api/stats` 的响应。
#[derive(Debug, Clone, Serialize)]
pub struct StatsResponse {
    /// 筛选范围内的日志总数。
    pub total: u64,
    /// 各等级计数。
    pub by_level: LevelCounts,
    /// 去重后的应用数。
    pub apps: u64,
    /// 去重后的主机数。
    pub hosts: u64,
    /// 分桶统计，仅包含有数据的桶。
    pub buckets: Vec<StatsBucket>,
}

const fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[cfg(test)]
mod tests {
    use super::{Bucket, LevelCounts};
    use crate::model::log::Level;

    #[test]
    fn test_bucket_parse() {
        assert_eq!(Bucket::parse("hour"), Some(Bucket::Hour));
        assert_eq!(Bucket::parse("DAY"), Some(Bucket::Day));
        assert_eq!(Bucket::parse("week"), Some(Bucket::Week));
        assert_eq!(Bucket::parse("month"), Some(Bucket::Month));
        assert_eq!(Bucket::parse("year"), None);
    }

    #[test]
    fn test_level_counts_add() {
        let mut counts = LevelCounts::default();
        counts.add(Some(Level::Warn), 2);
        counts.add(Some(Level::Error), 1);
        counts.add(None, 3);

        assert_eq!(counts.warn, 2);
        assert_eq!(counts.error, 1);
        assert_eq!(counts.unknown, 3);
        assert_eq!(counts.total(), 6);

        let value = serde_json::to_value(counts).expect("应能序列化");
        assert_eq!(value["warn"], 2);
        assert_eq!(value["unknown"], 3);
        assert!(value.get("fatal").is_none());
    }
}
