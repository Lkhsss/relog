/// 建表语句。
pub const INIT_SQL: &str = r#"
CREATE SEQUENCE IF NOT EXISTS logs_id_seq START 1;

CREATE TABLE IF NOT EXISTS logs (
    id BIGINT PRIMARY KEY DEFAULT nextval('logs_id_seq'),
    source VARCHAR,
    host VARCHAR,
    app VARCHAR NOT NULL,
    pid VARCHAR,
    level UTINYINT,
    msg VARCHAR NOT NULL,
    fields VARCHAR,
    timestamp VARCHAR,
    ingest_time VARCHAR NOT NULL,
    remote_ip VARCHAR NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    setting_key VARCHAR PRIMARY KEY,
    setting_value VARCHAR NOT NULL
);
"#;

/// 读取单个配置项。
pub const SELECT_SETTING_SQL: &str = "SELECT setting_value FROM settings WHERE setting_key = ?";

/// 仅在配置项不存在时写入，避免并发启动时互相覆盖。
pub const INSERT_SETTING_IF_ABSENT_SQL: &str = "INSERT INTO settings (setting_key, setting_value) VALUES (?, ?) ON CONFLICT (setting_key) DO NOTHING";

/// 写入一条日志记录（`ingest_time` 为 RFC 3339 字符串）。
pub const INSERT_LOG_SQL: &str = r#"
INSERT INTO logs (source, host, app, pid, level, msg, fields, timestamp, ingest_time, remote_ip)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
"#;

/// 查询日志的字段与来源表，供动态 WHERE 条件拼接。
pub const SELECT_LOGS_BASE_SQL: &str = r#"
SELECT
    id,
    ingest_time,
    remote_ip,
    source,
    host,
    app,
    pid,
    level,
    msg,
    fields,
    timestamp
FROM logs
"#;

/// 日志查询的排序与分页子句。
pub const SELECT_LOGS_ORDER_SQL: &str = "ORDER BY id DESC LIMIT ? OFFSET ?";

/// 游标查询：返回指定 ID 之前（更旧）的日志。
pub const SELECT_LOGS_CURSOR_ORDER_SQL: &str = "ORDER BY id DESC LIMIT ?";
pub const SELECT_LOGS_AFTER_ORDER_SQL: &str = "ORDER BY id ASC LIMIT ?";

/// 统计日志数量的基础语句。
pub const COUNT_LOGS_BASE_SQL: &str = "SELECT COUNT(*) FROM logs";

/// 统计总量、应用数与主机数的基础语句。
pub const STATS_TOTALS_BASE_SQL: &str =
    "SELECT COUNT(*), COUNT(DISTINCT app), COUNT(DISTINCT host) FROM logs";

/// 统计分桶的基础语句模板。
///
/// `{unit}` 与 `{format}` 只由 [`crate::model::stats::Bucket`] 的受信任枚举值填充。
pub const STATS_BUCKETS_BASE_SQL: &str = r#"
SELECT
    strftime(
        date_trunc('{unit}', CAST(ingest_time AS TIMESTAMP) - to_minutes(CAST(? AS INTEGER))),
        '{format}'
    ) AS bucket,
    level,
    COUNT(*) AS count
FROM logs
"#;
