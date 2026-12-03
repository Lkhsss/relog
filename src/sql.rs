/// 建表语句。
pub const INIT_SQL: &str = r#"
CREATE SEQUENCE IF NOT EXISTS logs_id_seq START 1;

CREATE TABLE IF NOT EXISTS logs (
    id BIGINT PRIMARY KEY DEFAULT nextval('logs_id_seq'),
    received_at TIMESTAMP NOT NULL DEFAULT CAST(now() AS TIMESTAMP),
    format VARCHAR NOT NULL,
    facility UTINYINT,
    severity UTINYINT,
    version USMALLINT,
    timestamp VARCHAR,
    hostname VARCHAR,
    app_name VARCHAR,
    process_id VARCHAR,
    message_id VARCHAR,
    structured_data VARCHAR NOT NULL DEFAULT '[]',
    message VARCHAR,
    peer VARCHAR NOT NULL
);
"#;

/// 写入已解析的 syslog 报文。
pub const INSERT_LOG_SQL: &str = r#"
INSERT INTO logs (
    format, facility, severity, version, timestamp, hostname, app_name,
    process_id, message_id, structured_data, message, peer
) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
"#;

/// 写入无法解析的原始报文。
pub const INSERT_RAW_SQL: &str = r#"
INSERT INTO logs (format, structured_data, message, peer)
VALUES ('raw', '[]', ?, ?)
"#;

/// 查询日志的字段与来源表，供动态 WHERE 条件拼接。
pub const SELECT_LOGS_BASE_SQL: &str = r#"
SELECT
    id,
    CAST(received_at AS VARCHAR),
    format,
    facility,
    severity,
    version,
    timestamp,
    hostname,
    app_name,
    process_id,
    message_id,
    structured_data,
    message,
    peer
FROM logs
"#;

/// 日志查询的排序与分页子句。
pub const SELECT_LOGS_ORDER_SQL: &str = "ORDER BY id DESC LIMIT ? OFFSET ?";

/// 统计日志数量的基础语句。
pub const COUNT_LOGS_BASE_SQL: &str = "SELECT COUNT(*) FROM logs";
