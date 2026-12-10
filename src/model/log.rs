//! # 日志上报与存储模型
//!
//! [`Log`] 是网络请求上报的日志结构，[`Record`] 是补充服务端信息后写入
//! 数据库的条目，[`StoredRecord`] 是查询接口返回的完整记录。

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use time::OffsetDateTime;

/// 用于网络请求反序列化的日志结构体。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Log {
    /// 日志来源类型，如 rsyslog、fluent-bit、docker。
    #[serde(default)]
    pub source: Option<String>,
    /// 主机名，可由发送端指定。
    #[serde(default)]
    pub host: Option<String>,
    /// 应用或服务名。
    pub app: String,
    /// 进程 ID。
    #[serde(default)]
    pub pid: Option<String>,
    /// 日志等级。
    #[serde(default)]
    pub level: Option<Level>,
    /// 日志信息。
    pub msg: String,
    /// 嵌套对象，放原始日志里的结构化键值对。
    #[serde(default)]
    pub fields: Option<Value>,
    /// 发送端声称的时间。
    #[serde(default)]
    pub time: Option<String>,
}

/// 用于写入数据库的条目。
#[derive(Debug, Clone)]
pub struct Record {
    /// 上报的日志内容。
    pub log: Log,
    /// 服务端入库时间。
    pub ingest_time: OffsetDateTime,
    /// 来源 IP。
    pub remote_ip: String,
}

impl Record {
    /// 补充服务端信息，构造一条待入库记录。
    pub fn new(log: Log, ingest_time: OffsetDateTime, remote_ip: String) -> Self {
        Self {
            log,
            ingest_time,
            remote_ip,
        }
    }
}

/// 查询接口返回的一条已入库日志。
#[derive(Debug, Clone, Serialize)]
pub struct StoredRecord {
    /// 自增主键。
    pub id: i64,
    /// 入库时间（RFC 3339），如 `2026-12-07T10:00:00.123Z`。
    pub ingest_time: String,
    /// 来源 IP。
    pub remote_ip: String,
    /// 上报的日志内容。
    pub log: Log,
}

/// 日志等级，数值越小越严重。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Level {
    Fatal = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

impl Level {
    /// 由数值构造日志等级。
    pub const fn from_value(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::Fatal,
            1 => Self::Error,
            2 => Self::Warn,
            3 => Self::Info,
            4 => Self::Debug,
            5 => Self::Trace,
            _ => return None,
        })
    }

    /// 按名称解析日志等级，支持常用长名称与缩写。
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "emergency" | "emerg" | "alert" | "fatal" | "critical" | "crit" => Self::Fatal,
            "error" | "err" => Self::Error,
            "warning" | "warn" => Self::Warn,
            "informational" | "info" | "notice" => Self::Info,
            "debug" => Self::Debug,
            "trace" => Self::Trace,
            _ => return None,
        })
    }

    /// 解析日志等级：支持 `0~5` 或名称/缩写。
    pub fn parse(value: &str) -> Option<Self> {
        match value.parse::<u8>() {
            Ok(number) => Self::from_value(number),
            Err(_) => Self::from_name(value),
        }
    }

    /// 日志等级的小写名称，便于展示或写入数据库。
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Fatal => "fatal",
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl Serialize for Level {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Level {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawLevel {
            Name(String),
            Number(u8),
        }

        match RawLevel::deserialize(deserializer)? {
            RawLevel::Name(name) => Level::from_name(&name)
                .ok_or_else(|| serde::de::Error::custom(format!("无法识别的 level: {name}"))),
            RawLevel::Number(number) => Level::from_value(number)
                .ok_or_else(|| serde::de::Error::custom(format!("level 超出 0~5: {number}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Level, Log};

    #[test]
    fn test_level_from_value() {
        assert_eq!(Level::from_value(0), Some(Level::Fatal));
        assert_eq!(Level::from_value(4), Some(Level::Debug));
        assert_eq!(Level::from_value(5), Some(Level::Trace));
        assert_eq!(Level::from_value(6), None);
    }

    #[test]
    fn test_level_parse() {
        assert_eq!(Level::parse("2"), Some(Level::Warn));
        assert_eq!(Level::parse("WARN"), Some(Level::Warn));
        assert_eq!(Level::parse("crit"), Some(Level::Fatal));
        // syslog 的 alert 等级
        assert_eq!(Level::parse("alert"), Some(Level::Fatal));
        assert_eq!(Level::parse("notice"), Some(Level::Info));
        assert_eq!(Level::parse("bogus"), None);
        assert_eq!(Level::parse("9"), None);
    }

    #[test]
    fn test_level_serde() {
        assert_eq!(
            serde_json::from_str::<Level>("\"warn\"").expect("应能解析名称"),
            Level::Warn
        );
        assert_eq!(
            serde_json::from_str::<Level>("2").expect("应能解析数值"),
            Level::Warn
        );
        assert_eq!(
            serde_json::to_string(&Level::Info).expect("应能序列化"),
            "\"info\""
        );
        assert!(serde_json::from_str::<Level>("\"bogus\"").is_err());
        assert!(serde_json::from_str::<Level>("9").is_err());
    }

    #[test]
    fn test_log_deserialization() {
        let log: Log = serde_json::from_str(
            r#"{"source":"fluent-bit","host":"node-1","app":"nginx","pid":"1","level":"info","msg":"request failed","fields":{"status":200},"time":"2026-12-07T10:00:00Z"}"#,
        )
        .expect("应能反序列化日志");

        assert_eq!(log.source.as_deref(), Some("fluent-bit"));
        assert_eq!(log.host.as_deref(), Some("node-1"));
        assert_eq!(log.app, "nginx");
        assert_eq!(log.pid.as_deref(), Some("1"));
        assert_eq!(log.level, Some(Level::Info));
        assert_eq!(log.msg, "request failed");
        assert_eq!(log.fields.as_ref().unwrap()["status"].as_u64(), Some(200));
        assert_eq!(log.time.as_deref(), Some("2026-12-07T10:00:00Z"));
    }

    #[test]
    fn test_log_deserialization_with_defaults() {
        let log: Log =
            serde_json::from_str(r#"{"app":"worker","msg":"ok"}"#).expect("可选字段应有默认值");

        assert!(log.source.is_none());
        assert!(log.host.is_none());
        assert!(log.pid.is_none());
        assert!(log.level.is_none());
        assert_eq!(log.msg, "ok");
        assert!(log.fields.is_none());
        assert!(log.time.is_none());
    }

    #[test]
    fn test_log_requires_msg() {
        assert!(serde_json::from_str::<Log>(r#"{"app":"worker"}"#).is_err());
    }
}
