#[cfg(test)]
mod constant {
    use crate::constant;
    #[test]
    fn test_addr() {
        let addr = if cfg!(debug_assertions) {
            "127.0.0.1"
        } else {
            "0.0.0.0"
        };

        assert_eq!(addr, constant::ADDR)
    }
}

#[cfg(test)]
mod syslog {
    use std::str::FromStr;

    use crate::{
        error::ParseError,
        syslog::{Severity, SyslogFormat, SyslogMessage},
    };

    #[test]
    fn test_parse_rfc5424_nil_fields() {
        let message =
            SyslogMessage::parse("<34>1 - - - - - -").expect("应能解析合法的 RFC 5424 报文");

        assert_eq!(message.format, SyslogFormat::Rfc5424);
        assert_eq!(message.facility, 4);
        assert_eq!(message.severity, Severity::Critical);
        assert_eq!(message.version, Some(1));
        assert_eq!(message.timestamp, None);
        assert_eq!(message.hostname, None);
        assert_eq!(message.app_name, None);
        assert_eq!(message.process_id, None);
        assert_eq!(message.message_id, None);
        assert!(message.structured_data.is_empty());
        assert_eq!(message.message, None);
    }

    #[test]
    fn test_parse_rfc5424_full_message() {
        let raw = concat!(
            "<165>1 2003-10-11T22:14:15.003Z mymachine.example.com evntslog - ID47 ",
            "[exampleSDID@32473 iut=\"3\" eventSource=\"Application\" eventID=\"1011\"]",
            "[examplePriority@32473 class=\"high\"] ",
            "An application event log entry..."
        );

        let message = SyslogMessage::parse(raw).expect("应能解析完整的 RFC 5424 报文");

        assert_eq!(message.facility, 20);
        assert_eq!(message.severity, Severity::Notice);
        assert_eq!(message.version, Some(1));
        assert_eq!(
            message.timestamp.as_deref(),
            Some("2003-10-11T22:14:15.003Z")
        );
        assert_eq!(message.hostname.as_deref(), Some("mymachine.example.com"));
        assert_eq!(message.app_name.as_deref(), Some("evntslog"));
        assert_eq!(message.process_id, None);
        assert_eq!(message.message_id.as_deref(), Some("ID47"));
        assert_eq!(message.structured_data.len(), 2);

        let first = &message.structured_data[0];
        assert_eq!(first.id, "exampleSDID@32473");
        assert_eq!(
            first.parameters,
            vec![
                ("iut".to_owned(), "3".to_owned()),
                ("eventSource".to_owned(), "Application".to_owned()),
                ("eventID".to_owned(), "1011".to_owned()),
            ]
        );

        let second = &message.structured_data[1];
        assert_eq!(second.id, "examplePriority@32473");
        assert_eq!(second.get("class"), Some("high"));
        assert_eq!(
            message.message.as_deref(),
            Some("An application event log entry...")
        );
    }

    #[test]
    fn test_parse_structured_data_escapes_and_utf8() {
        let raw = r#"<34>1 - - - - - [meta seq="1" quote="a\"b" slash="a\\b" bracket="a\]b" cn="中文"] 你好"#;

        let message = SyslogMessage::parse(raw).expect("应能解析带转义的结构化数据");
        let element = &message.structured_data[0];

        assert_eq!(element.get("seq"), Some("1"));
        assert_eq!(element.get("quote"), Some("a\"b"));
        assert_eq!(element.get("slash"), Some("a\\b"));
        assert_eq!(element.get("bracket"), Some("a]b"));
        assert_eq!(element.get("cn"), Some("中文"));
        assert_eq!(message.message.as_deref(), Some("你好"));
    }

    #[test]
    fn test_parse_rfc3164_with_pid() {
        let message =
            SyslogMessage::parse("<34>Oct 11 22:14:15 mymachine su[123]: 'su root' failed")
                .expect("应能解析 RFC 3164 报文");

        assert_eq!(message.format, SyslogFormat::Rfc3164);
        assert_eq!(message.facility, 4);
        assert_eq!(message.severity, Severity::Critical);
        assert_eq!(message.version, None);
        assert_eq!(message.timestamp.as_deref(), Some("Oct 11 22:14:15"));
        assert_eq!(message.hostname.as_deref(), Some("mymachine"));
        assert_eq!(message.app_name.as_deref(), Some("su"));
        assert_eq!(message.process_id.as_deref(), Some("123"));
        assert_eq!(message.message_id, None);
        assert!(message.structured_data.is_empty());
        assert_eq!(message.message.as_deref(), Some("'su root' failed"));
    }

    #[test]
    fn test_parse_rfc3164_space_padded_day_and_no_pid() {
        let message = SyslogMessage::parse("<13>Jan  5 00:00:01 host sshd: accepted login")
            .expect("应能解析空格补齐日期的 RFC 3164 报文");

        assert_eq!(message.facility, 1);
        assert_eq!(message.severity, Severity::Notice);
        assert_eq!(message.timestamp.as_deref(), Some("Jan  5 00:00:01"));
        assert_eq!(message.hostname.as_deref(), Some("host"));
        assert_eq!(message.app_name.as_deref(), Some("sshd"));
        assert_eq!(message.process_id, None);
        assert_eq!(message.message.as_deref(), Some("accepted login"));
    }

    #[test]
    fn test_parse_rfc3164_message_without_tag() {
        let message = SyslogMessage::parse("<34>Oct 11 22:14:15 host plain content")
            .expect("无 TAG 的 RFC 3164 报文应回退为正文");

        assert_eq!(message.app_name, None);
        assert_eq!(message.process_id, None);
        assert_eq!(message.message.as_deref(), Some("plain content"));
    }

    #[test]
    fn test_parse_rejects_invalid_priority() {
        assert_eq!(SyslogMessage::parse("").unwrap_err(), ParseError::Empty);
        assert_eq!(
            SyslogMessage::parse("34>1 - - - - - -").unwrap_err(),
            ParseError::MissingPriority
        );
        assert_eq!(
            SyslogMessage::parse("<abc>1 - - - - - -").unwrap_err(),
            ParseError::InvalidPriority
        );
        assert_eq!(
            SyslogMessage::parse("<192>1 - - - - - -").unwrap_err(),
            ParseError::PriorityOutOfRange(192)
        );
    }

    #[test]
    fn test_parse_rejects_invalid_rfc5424_header() {
        assert_eq!(
            SyslogMessage::parse("<34>0 - - - - - -").unwrap_err(),
            ParseError::InvalidVersion
        );
        assert_eq!(
            SyslogMessage::parse("<34>1 - - - - -").unwrap_err(),
            ParseError::MissingHeaderField("structured-data")
        );
        assert_eq!(
            SyslogMessage::parse("<34>1 - - - - - [meta]junk").unwrap_err(),
            ParseError::TrailingData
        );
        assert_eq!(
            SyslogMessage::parse("<34>1 - - - - - junk").unwrap_err(),
            ParseError::InvalidStructuredData("结构化数据必须以 '-' 或 '[' 开始")
        );
    }

    #[test]
    fn test_parse_rejects_invalid_structured_data() {
        assert_eq!(
            SyslogMessage::parse("<34>1 - - - - - [meta key=\"value] tail").unwrap_err(),
            ParseError::InvalidStructuredData("参数值缺少结束引号")
        );
        assert_eq!(
            SyslogMessage::parse("<34>1 - - - - - [meta key=\"a\\x\"]").unwrap_err(),
            ParseError::InvalidStructuredData("非法的转义字符")
        );
        assert_eq!(
            SyslogMessage::parse("<34>1 - - - - - [meta key]").unwrap_err(),
            ParseError::InvalidStructuredData("非法的参数名")
        );
    }

    #[test]
    fn test_parse_rejects_unknown_format() {
        assert_eq!(
            SyslogMessage::parse("<34>Foo bar").unwrap_err(),
            ParseError::UnsupportedFormat
        );
    }

    #[test]
    fn test_parse_bytes_trims_line_ending_and_lossy_utf8() {
        let message = SyslogMessage::parse_bytes(b"<34>1 - - - - - - \xff\r\n")
            .expect("非 UTF-8 正文应被容错替换");

        assert_eq!(message.message.as_deref(), Some("\u{fffd}"));
    }

    #[test]
    fn test_parse_strips_message_bom() {
        let message = SyslogMessage::parse("<34>1 - - - - - - \u{feff}hello")
            .expect("应去掉正文开头的 UTF-8 BOM");

        assert_eq!(message.message.as_deref(), Some("hello"));
    }

    #[test]
    fn test_from_str_and_try_from() {
        let message = SyslogMessage::from_str("<34>1 - - - - - -").expect("FromStr 应可用");
        assert_eq!(message.version, Some(1));

        let message =
            SyslogMessage::try_from(&b"<34>1 - - - - - -"[..]).expect("TryFrom<&[u8]> 应可用");
        assert_eq!(message.version, Some(1));
    }

    #[test]
    fn test_severity_from_value() {
        assert_eq!(Severity::from_value(0), Some(Severity::Emergency));
        assert_eq!(Severity::from_value(7), Some(Severity::Debug));
        assert_eq!(Severity::from_value(8), None);
        assert_eq!(Severity::Debug.name(), "debug");
        assert_eq!(Severity::Critical.to_string(), "critical");
    }
}

#[cfg(test)]
mod database {
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::database::{LogDatabase, LogFilter, LogRecord};
    use crate::syslog::SyslogMessage;

    #[test]
    fn test_insert_and_query_logs() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("系统时间应晚于 UNIX_EPOCH")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("relog-test-{}-{unique}.duckdb", std::process::id()));
        let _ = std::fs::remove_file(&path);

        let database = LogDatabase::open(&path).expect("应能打开测试数据库");

        let message = SyslogMessage::parse(
            "<165>1 2003-10-11T22:14:15.003Z host evntslog - ID47 [test@32473 iut=\"3\"] hello",
        )
        .expect("测试报文应能解析");
        let id = database
            .insert_log("127.0.0.1:5000", &message)
            .expect("应能写入解析后的日志");
        assert!(id > 0);

        let logs = database.recent_logs(10).expect("应能查询日志");
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].id, id);
        assert_eq!(logs[0].format, "rfc5424");
        assert_eq!(logs[0].facility, Some(20));
        assert_eq!(logs[0].severity, Some(5));
        assert_eq!(logs[0].severity_name.as_deref(), Some("notice"));
        assert_eq!(logs[0].hostname.as_deref(), Some("host"));
        assert_eq!(logs[0].message.as_deref(), Some("hello"));
        assert_eq!(
            logs[0].structured_data[0]["id"].as_str(),
            Some("test@32473")
        );

        let raw_id = database
            .insert_raw("127.0.0.1:5001", "not a syslog message")
            .expect("应能写入原始报文");
        assert!(raw_id > id);
        assert_eq!(database.count_logs().expect("应能统计日志数量"), 2);

        let logs = database.recent_logs(10).expect("应能再次查询日志");
        assert_eq!(logs[0].format, "raw");
        assert_eq!(logs[0].facility, None);
        assert_eq!(logs[0].severity, None);
        assert_eq!(logs[0].message.as_deref(), Some("not a syslog message"));

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    fn query(database: &LogDatabase, filter: &LogFilter) -> Vec<LogRecord> {
        database
            .query_logs_filtered(filter, 100, 0)
            .expect("筛选查询应成功")
    }

    #[test]
    fn test_query_logs_with_filters() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("系统时间应晚于 UNIX_EPOCH")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "relog-filter-test-{}-{unique}.duckdb",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);

        let database = LogDatabase::open(&path).expect("应能打开测试数据库");

        let warning =
            SyslogMessage::parse("<132>1 2024-01-01T10:00:00Z host-a app-a - - - first message")
                .expect("warning 报文应能解析");
        let error = SyslogMessage::parse(
            "<131>1 2024-01-01T11:00:00Z host-b app-b 123 ID9 - second message",
        )
        .expect("error 报文应能解析");

        database
            .insert_log("10.0.0.1:1000", &warning)
            .expect("应能写入 warning 日志");
        database
            .insert_log("10.0.0.2:2000", &error)
            .expect("应能写入 error 日志");
        database
            .insert_raw("10.0.0.3:3000", "raw line")
            .expect("应能写入原始日志");

        assert_eq!(query(&database, &LogFilter::default()).len(), 3);

        let logs = query(
            &database,
            &LogFilter {
                severity: vec![4],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].hostname.as_deref(), Some("host-a"));

        let logs = query(
            &database,
            &LogFilter {
                hostname: vec!["host-b".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].severity, Some(3));

        let logs = query(
            &database,
            &LogFilter {
                facility: vec![16],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 2);

        let logs = query(
            &database,
            &LogFilter {
                format: vec!["rfc5424".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 2);

        let logs = query(
            &database,
            &LogFilter {
                format: vec!["raw".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].message.as_deref(), Some("raw line"));

        let logs = query(
            &database,
            &LogFilter {
                version: vec![1],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 2);

        let logs = query(
            &database,
            &LogFilter {
                app_name: vec!["app-b".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].process_id.as_deref(), Some("123"));

        let logs = query(
            &database,
            &LogFilter {
                process_id: vec!["123".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].message_id.as_deref(), Some("ID9"));

        let logs = query(
            &database,
            &LogFilter {
                message_id: vec!["ID9".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 1);

        let logs = query(
            &database,
            &LogFilter {
                peer: vec!["10.0.0.1".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 1);

        let logs = query(
            &database,
            &LogFilter {
                keyword: Some("second".to_owned()),
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 1);

        let logs = query(
            &database,
            &LogFilter {
                keyword: Some("rfc5424".to_owned()),
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 2);

        let logs = query(
            &database,
            &LogFilter {
                start: Some("2000-01-01 00:00:00".to_owned()),
                end: Some("2100-01-01 00:00:00".to_owned()),
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 3);

        let logs = query(
            &database,
            &LogFilter {
                start: Some("2999-01-01 00:00:00".to_owned()),
                ..LogFilter::default()
            },
        );
        assert!(logs.is_empty());

        let logs = query(
            &database,
            &LogFilter {
                severity: vec![3],
                hostname: vec!["host-b".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 1);

        let logs = query(
            &database,
            &LogFilter {
                severity: vec![3, 4],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 2);

        let logs = query(
            &database,
            &LogFilter {
                hostname: vec!["host-a".to_owned(), "host-b".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 2);

        let logs = query(
            &database,
            &LogFilter {
                format: vec!["rfc5424".to_owned(), "raw".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 3);

        let logs = query(
            &database,
            &LogFilter {
                severity: vec![3, 4],
                hostname: vec!["host-a".to_owned()],
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].severity, Some(4));

        let logs = query(
            &database,
            &LogFilter {
                severity: vec![3],
                hostname: vec!["host-a".to_owned()],
                ..LogFilter::default()
            },
        );
        assert!(logs.is_empty());

        let logs = query(
            &database,
            &LogFilter {
                severity: vec![3, 4],
                keyword: Some("message".to_owned()),
                ..LogFilter::default()
            },
        );
        assert_eq!(logs.len(), 2);

        let count = database
            .count_logs_filtered(&LogFilter {
                severity: vec![3, 4],
                ..LogFilter::default()
            })
            .expect("应能按多选条件统计");
        assert_eq!(count, 2);

        drop(database);
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod extractor {
    use crate::{database::LogFilter, extractor::LogsQuery};

    #[test]
    fn test_multi_value_query_parameters() {
        let query = LogsQuery::from_pairs(vec![
            ("severity".to_owned(), "warning,error".to_owned()),
            ("hostname".to_owned(), "host-a".to_owned()),
            ("hostname".to_owned(), "host-b".to_owned()),
            ("version".to_owned(), "1,2".to_owned()),
        ])
        .expect("多值参数应能解析");

        let filter = LogFilter::from(query);

        assert_eq!(filter.severity, vec![4, 3]);
        assert_eq!(
            filter.hostname,
            vec!["host-a".to_owned(), "host-b".to_owned()]
        );
        assert_eq!(filter.version, vec![1, 2]);
    }

    #[test]
    fn test_logs_query_into_log_filter() {
        let query = LogsQuery::from_pairs(vec![
            ("severity".to_owned(), "warning,error".to_owned()),
            ("hostname".to_owned(), "host-a".to_owned()),
            ("hostname".to_owned(), "host-b".to_owned()),
            ("keyword".to_owned(), "error".to_owned()),
        ])
        .expect("查询参数应能解析");

        let filter = LogFilter::from(query);

        assert_eq!(filter.severity, vec![4, 3]);
        assert_eq!(
            filter.hostname,
            vec!["host-a".to_owned(), "host-b".to_owned()]
        );
        assert_eq!(filter.keyword.as_deref(), Some("error"));
    }

    #[test]
    fn test_invalid_multi_value_severity() {
        let error =
            LogsQuery::from_pairs(vec![("severity".to_owned(), "warning,bogus".to_owned())])
                .expect_err("非法 severity 应返回错误");

        assert!(error.to_string().contains("severity"));
    }
}

#[cfg(test)]
mod error {
    use axum::{http::StatusCode, response::IntoResponse};

    use crate::error::{DatabaseError, Error, QueryError};

    #[test]
    fn test_error_status_mapping() {
        let response = Error::Query(QueryError::Invalid("bad".to_owned())).into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let response = Error::Database(DatabaseError::UnexpectedRowCount {
            operation: "写入日志",
            affected: 0,
        })
        .into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}

#[cfg(test)]
mod pagination {
    use crate::{extractor::LogsQuery, model::PageResponse};

    #[test]
    fn test_default_page_and_size() {
        let query = LogsQuery::from_pairs(Vec::new()).expect("默认分页参数应可用");

        assert_eq!(query.page(), 1);
        assert_eq!(query.size(), 100);
        assert_eq!(query.offset(), 0);
    }

    #[test]
    fn test_custom_page_and_size() {
        let query = LogsQuery::from_pairs(vec![
            ("page".to_owned(), "2".to_owned()),
            ("size".to_owned(), "25".to_owned()),
        ])
        .expect("分页参数应能解析");

        assert_eq!(query.page(), 2);
        assert_eq!(query.size(), 25);
        assert_eq!(query.offset(), 25);
    }

    #[test]
    fn test_invalid_page_and_size() {
        let error = LogsQuery::from_pairs(vec![("page".to_owned(), "0".to_owned())])
            .expect_err("page=0 应被拒绝");
        assert_eq!(error.to_string(), "page 必须大于 0");

        let error = LogsQuery::from_pairs(vec![("size".to_owned(), "501".to_owned())])
            .expect_err("size=501 应被拒绝");
        assert!(error.to_string().contains("1~500"));
    }

    #[test]
    fn test_page_response_serialization() {
        let response = PageResponse {
            page: 2,
            size: 10,
            total: 25,
            data: Vec::new(),
        };

        let value = serde_json::to_value(&response).expect("应能序列化");

        assert_eq!(value["page"].as_u64(), Some(2));
        assert_eq!(value["size"].as_u64(), Some(10));
        assert_eq!(value["total"].as_u64(), Some(25));
        assert!(value["data"].as_array().is_some_and(|data| data.is_empty()));
    }
}
