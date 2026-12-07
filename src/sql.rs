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
"#;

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

/// 统计日志数量的基础语句。
pub const COUNT_LOGS_BASE_SQL: &str = "SELECT COUNT(*) FROM logs";
